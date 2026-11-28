//! The inverted index, BM25 ranking, and incremental updates.

use crate::tokenize::tokenize;
use crate::walk::{self, FileMeta};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// BM25 settings: how quickly repeat mentions stop adding score (K1),
/// and how much long files are penalized (B). These are the standard defaults.
const K1: f64 = 1.2;
const B: f64 = 0.75;

/// One indexed file: where it is, and how often each word appears in it.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub meta: FileMeta,
    /// Number of words in the file.
    pub len: u32,
    /// Each distinct word and how many times it appears, sorted by word.
    pub terms: Vec<(String, u32)>,
}

impl Doc {
    pub fn from_text(meta: FileMeta, text: &str) -> Self {
        let mut counts: HashMap<String, u32> = HashMap::new();
        let mut len = 0;
        for term in tokenize(text) {
            *counts.entry(term).or_insert(0) += 1;
            len += 1;
        }
        let mut terms: Vec<(String, u32)> = counts.into_iter().collect();
        terms.sort();
        Self { meta, len, terms }
    }
}

/// One search result.
#[derive(Debug)]
pub struct Hit {
    pub doc: u32,
    pub score: f64,
}

/// What an update did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct UpdateStats {
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
    pub unchanged: usize,
}

impl UpdateStats {
    pub fn any_changes(&self) -> bool {
        self.added + self.changed + self.removed > 0
    }
}

/// For every word, the files that contain it. This is what makes search fast:
/// a query only looks at the files listed under its words, never at every file.
#[derive(Debug, Default)]
pub struct Index {
    /// The folder this index covers.
    pub root: PathBuf,
    /// Indexed text files, sorted by path. A file's position here is its doc id.
    pub docs: Vec<Doc>,
    /// Files that were looked at but aren't text (binary, not UTF-8). Remembered so
    /// they aren't re-read every run.
    pub skipped: Vec<FileMeta>,
    /// word -> list of (doc id, times the word appears in that doc)
    postings: HashMap<String, Vec<(u32, u32)>>,
    avg_len: f64,
}

impl Index {
    /// Assemble an index from its files. The word lookup table is rebuilt from the
    /// per-file word counts, so it never needs to be saved.
    pub fn from_parts(root: PathBuf, docs: Vec<Doc>, skipped: Vec<FileMeta>) -> Self {
        let mut postings: HashMap<String, Vec<(u32, u32)>> = HashMap::new();
        for (id, doc) in docs.iter().enumerate() {
            for (term, count) in &doc.terms {
                postings
                    .entry(term.clone())
                    .or_default()
                    .push((id as u32, *count));
            }
        }
        let total: u64 = docs.iter().map(|d| d.len as u64).sum();
        let avg_len = if docs.is_empty() {
            0.0
        } else {
            total as f64 / docs.len() as f64
        };
        Self {
            root,
            docs,
            skipped,
            postings,
            avg_len,
        }
    }

    /// Index every file under `root` from scratch. The app itself always goes through
    /// `update` (starting from an empty index on a rebuild), so only the tests use this.
    #[cfg(test)]
    pub fn build(root: &Path) -> Self {
        Self::default().update(root).0
    }

    /// A new index for `root` that reuses this one wherever files haven't changed.
    ///
    /// A file counts as unchanged when its size and modification time are the same as last
    /// time; only new and changed files are read. The result is always identical to
    /// `Index::build(root)`.
    pub fn update(&self, root: &Path) -> (Index, UpdateStats) {
        let old_docs: HashMap<&Path, &Doc> = self
            .docs
            .iter()
            .map(|d| (d.meta.path.as_path(), d))
            .collect();
        let old_skipped: HashMap<&Path, &FileMeta> = self
            .skipped
            .iter()
            .map(|m| (m.path.as_path(), m))
            .collect();

        let mut stats = UpdateStats::default();
        let mut docs = Vec::new();
        let mut skipped = Vec::new();

        for meta in walk::list_files(root) {
            let old_doc = old_docs.get(meta.path.as_path()).copied();
            let previous = old_doc
                .map(|d| &d.meta)
                .or_else(|| old_skipped.get(meta.path.as_path()).copied());

            match previous {
                Some(prev) if *prev == meta => {
                    stats.unchanged += 1;
                    match old_doc {
                        Some(doc) => docs.push(doc.clone()),
                        None => skipped.push(meta),
                    }
                    continue;
                }
                Some(_) => stats.changed += 1,
                None => stats.added += 1,
            }

            match walk::read_text(&meta.path) {
                Some(text) => docs.push(Doc::from_text(meta, &text)),
                None => skipped.push(meta),
            }
        }

        let before = self.docs.len() + self.skipped.len();
        stats.removed = before - (stats.unchanged + stats.changed);
        (Index::from_parts(root.to_path_buf(), docs, skipped), stats)
    }

    /// Number of distinct words in the index.
    pub fn term_count(&self) -> usize {
        self.postings.len()
    }

    /// How much a word is worth: rare words count more than common ones.
    /// The `+ 1.0` keeps it positive even for words in almost every file.
    fn idf(&self, docs_with_term: usize) -> f64 {
        let n = self.docs.len() as f64;
        let df = docs_with_term as f64;
        ((n - df + 0.5) / (df + 0.5) + 1.0).ln()
    }

    /// The best `limit` files for the query, highest score first.
    /// A file matches if it contains any of the query's words.
    pub fn search(&self, query: &str, limit: usize) -> Vec<Hit> {
        let mut terms: Vec<String> = tokenize(query).collect();
        terms.sort();
        terms.dedup();

        let mut scores: HashMap<u32, f64> = HashMap::new();
        for term in &terms {
            let Some(list) = self.postings.get(term) else {
                continue;
            };
            let idf = self.idf(list.len());
            for &(doc, count) in list {
                let tf = count as f64;
                let length_factor =
                    1.0 - B + B * self.docs[doc as usize].len as f64 / self.avg_len;
                *scores.entry(doc).or_insert(0.0) +=
                    idf * tf * (K1 + 1.0) / (tf + K1 * length_factor);
            }
        }

        let mut hits: Vec<Hit> = scores
            .into_iter()
            .map(|(doc, score)| Hit { doc, score })
            .collect();
        // Highest score first; ties broken by doc id so results are always in the same order.
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.doc.cmp(&b.doc)));
        hits.truncate(limit);
        hits
    }

    /// The first line of a result file that contains a query word, as (line number, text).
    /// Reads the file from disk, since the index doesn't keep file contents.
    pub fn snippet(&self, doc: u32, query: &str) -> Option<(usize, String)> {
        let text = walk::read_text(&self.docs[doc as usize].meta.path)?;
        snippet_in(&text, query)
    }
}

/// The first line of `text` that contains a query word, as (line number, text).
fn snippet_in(text: &str, query: &str) -> Option<(usize, String)> {
    let terms: Vec<String> = tokenize(query).collect();
    text.lines()
        .enumerate()
        .find(|(_, line)| tokenize(line).any(|word| terms.contains(&word)))
        .map(|(i, line)| (i + 1, line.trim().chars().take(120).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn index_of(texts: &[&str]) -> Index {
        let docs = texts
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let meta = FileMeta {
                    path: PathBuf::from(format!("doc{i}.txt")),
                    size: t.len() as u64,
                    modified_ns: 0,
                };
                Doc::from_text(meta, t)
            })
            .collect();
        Index::from_parts(PathBuf::new(), docs, Vec::new())
    }

    fn doc_ids(hits: &[Hit]) -> Vec<u32> {
        hits.iter().map(|h| h.doc).collect()
    }

    fn scores(index: &Index, query: &str) -> Vec<(u32, f64)> {
        index.search(query, 100).iter().map(|h| (h.doc, h.score)).collect()
    }

    /// A fresh, empty folder for one test.
    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("local-search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn more_mentions_rank_higher() {
        let idx = index_of(&["ocean wave", "ocean ocean ocean wave", "wave only"]);
        assert_eq!(doc_ids(&idx.search("ocean", 10)), [1, 0]);
    }

    #[test]
    fn rare_words_count_more_than_common_ones() {
        // "the" is everywhere, "kelvin" is in one file: that file should win
        // even though another file says "the" three times.
        let idx = index_of(&["the the the", "the kelvin", "the"]);
        assert_eq!(idx.search("the kelvin", 10)[0].doc, 1);
    }

    #[test]
    fn bm25_matches_hand_calculation() {
        let idx = index_of(&["rust ocean", "ocean"]);
        // 2 files, "rust" in 1 of them: idf = ln((2 - 1 + 0.5) / (1 + 0.5) + 1) = ln(2)
        // file 0 has 2 words, average is 1.5: length factor = 0.25 + 0.75 * 2 / 1.5 = 1.25
        // score = ln(2) * 1 * 2.2 / (1 + 1.2 * 1.25) = ln(2) * 2.2 / 2.5
        let expected = 2f64.ln() * 2.2 / 2.5;
        let hits = idx.search("rust", 10);
        assert_eq!(hits.len(), 1);
        assert!((hits[0].score - expected).abs() < 1e-12, "got {}", hits[0].score);
    }

    #[test]
    fn finds_every_file_a_brute_force_scan_finds() {
        let texts = ["alpha beta", "beta gamma", "gamma delta", "Beta!", "nothing here"];
        let idx = index_of(&texts);
        let mut found = doc_ids(&idx.search("beta", 100));
        found.sort();
        let expected: Vec<u32> = texts
            .iter()
            .enumerate()
            .filter(|(_, t)| tokenize(t).any(|w| w == "beta"))
            .map(|(i, _)| i as u32)
            .collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn queries_ignore_case_and_repeated_words() {
        let idx = index_of(&["Ocean", "land"]);
        assert_eq!(scores(&idx, "ocean"), scores(&idx, "OCEAN ocean"));
    }

    #[test]
    fn no_matches_gives_no_results() {
        let idx = index_of(&["ocean", "land"]);
        assert!(idx.search("volcano", 10).is_empty());
        assert!(idx.search("", 10).is_empty());
    }

    #[test]
    fn snippet_points_at_first_matching_line() {
        let text = "line one\nthe Kelvin wave\nmore";
        assert_eq!(snippet_in(text, "kelvin"), Some((2, "the Kelvin wave".to_string())));
        assert_eq!(snippet_in(text, "rossby"), None);
    }

    #[test]
    fn update_matches_a_fresh_rebuild() {
        let root = temp_root("update");
        fs::write(root.join("a.txt"), "ocean wave").unwrap();
        fs::write(root.join("b.txt"), "kelvin wave").unwrap();
        fs::write(root.join("c.txt"), "unchanged file").unwrap();
        let before = Index::build(&root);

        // One file changes (and gets longer, so its size changes), one is deleted,
        // one text file and one binary file are added.
        fs::write(root.join("a.txt"), "ocean wave ocean rossby").unwrap();
        fs::remove_file(root.join("b.txt")).unwrap();
        fs::write(root.join("d.txt"), "new rossby file").unwrap();
        fs::write(root.join("e.bin"), [0u8, 1, 2]).unwrap();

        let (updated, stats) = before.update(&root);
        let fresh = Index::build(&root);
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(
            stats,
            UpdateStats {
                added: 2,
                changed: 1,
                removed: 1,
                unchanged: 1
            }
        );
        assert_eq!(updated.docs, fresh.docs);
        assert_eq!(updated.skipped, fresh.skipped);
        assert_eq!(scores(&updated, "rossby ocean"), scores(&fresh, "rossby ocean"));
    }

    #[test]
    fn nothing_changed_means_nothing_is_read_again() {
        let root = temp_root("unchanged");
        fs::write(root.join("a.txt"), "ocean").unwrap();
        fs::write(root.join("b.bin"), [0u8, 1]).unwrap();
        let first = Index::build(&root);
        let (second, stats) = first.update(&root);
        fs::remove_dir_all(&root).unwrap();

        assert!(!stats.any_changes());
        assert_eq!(stats.unchanged, 2);
        assert_eq!(second.docs, first.docs);
        assert_eq!(second.skipped, first.skipped);
    }
}
