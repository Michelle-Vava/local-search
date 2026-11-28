//! The inverted index and BM25 ranking.

use crate::tokenize::tokenize;
use std::collections::HashMap;
use std::path::PathBuf;

/// BM25 settings: how quickly repeat mentions stop adding score (K1),
/// and how much long files are penalized (B). These are the standard defaults.
const K1: f64 = 1.2;
const B: f64 = 0.75;

/// One indexed file.
pub struct Doc {
    pub path: PathBuf,
    pub text: String,
    /// Number of terms in the file.
    pub len: u32,
}

/// One search result.
#[derive(Debug)]
pub struct Hit {
    pub doc: u32,
    pub score: f64,
}

/// For every term, the files that contain it. This is what makes search fast:
/// a query only looks at the files listed under its words, never at every file.
pub struct Index {
    pub docs: Vec<Doc>,
    /// term -> list of (doc id, times the term appears in that doc)
    postings: HashMap<String, Vec<(u32, u32)>>,
    avg_len: f64,
}

impl Index {
    pub fn build(files: Vec<(PathBuf, String)>) -> Self {
        let mut docs = Vec::with_capacity(files.len());
        let mut postings: HashMap<String, Vec<(u32, u32)>> = HashMap::new();

        for (id, (path, text)) in files.into_iter().enumerate() {
            let id = id as u32;
            let mut counts: HashMap<String, u32> = HashMap::new();
            let mut len = 0;
            for term in tokenize(&text) {
                *counts.entry(term).or_insert(0) += 1;
                len += 1;
            }
            for (term, count) in counts {
                postings.entry(term).or_default().push((id, count));
            }
            docs.push(Doc { path, text, len });
        }

        let total: u64 = docs.iter().map(|d| d.len as u64).sum();
        let avg_len = if docs.is_empty() {
            0.0
        } else {
            total as f64 / docs.len() as f64
        };
        Self {
            docs,
            postings,
            avg_len,
        }
    }

    /// Number of distinct terms in the index.
    pub fn term_count(&self) -> usize {
        self.postings.len()
    }

    /// How much a term is worth: rare terms count more than common ones.
    /// The `+ 1.0` keeps it positive even for terms in almost every file.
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

    /// The first line of a file that contains a query word, as (line number, text).
    pub fn snippet(&self, doc: u32, query: &str) -> Option<(usize, String)> {
        let terms: Vec<String> = tokenize(query).collect();
        self.docs[doc as usize]
            .text
            .lines()
            .enumerate()
            .find(|(_, line)| tokenize(line).any(|word| terms.contains(&word)))
            .map(|(i, line)| (i + 1, line.trim().chars().take(120).collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index_of(texts: &[&str]) -> Index {
        Index::build(
            texts
                .iter()
                .enumerate()
                .map(|(i, t)| (PathBuf::from(format!("doc{i}.txt")), t.to_string()))
                .collect(),
        )
    }

    fn doc_ids(hits: &[Hit]) -> Vec<u32> {
        hits.iter().map(|h| h.doc).collect()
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
        // file 0 has 2 terms, average is 1.5: length factor = 0.25 + 0.75 * 2 / 1.5 = 1.25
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
        let once = idx.search("ocean", 10);
        let repeated = idx.search("OCEAN ocean", 10);
        assert_eq!(once[0].score, repeated[0].score);
    }

    #[test]
    fn no_matches_gives_no_results() {
        let idx = index_of(&["ocean", "land"]);
        assert!(idx.search("volcano", 10).is_empty());
        assert!(idx.search("", 10).is_empty());
    }

    #[test]
    fn snippet_points_at_first_matching_line() {
        let idx = index_of(&["line one\nthe Kelvin wave\nmore"]);
        assert_eq!(idx.snippet(0, "kelvin"), Some((2, "the Kelvin wave".to_string())));
    }
}
