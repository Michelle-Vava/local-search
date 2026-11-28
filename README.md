# local-search

A fast, offline search engine for your own files, written in Rust.

Point it at a folder and search everything inside it: notes, docs and source code. Results are ranked by relevance, not just listed, and everything stays on your machine.

## Why

I keep losing things across dozens of repos and folders. Tools like `grep` find exact text but don't rank results, and desktop search is slow and vague. I want something that feels like a web search engine, but for my own files, and I want to learn how search engines actually work by building one in Rust.

## Stages

| # | Stage | What it adds | How it's checked |
|---|-------|--------------|------------------|
| 1 | In-memory index and ranking | Walk a folder, build an inverted index, rank with BM25, command-line search | Results match a brute-force scan; scores match a hand-worked BM25 example |
| 2 | Saved index and updates | Save the index to disk; re-index only files that changed | An updated index is identical to a fresh rebuild |
| 3 | Phrase search | Word positions, so `"kelvin wave"` matches the exact phrase | Matches agree with `grep` on test folders |
| 4 | Code-aware search | Split `parseHttpRequest` and `parse_http_request` into words; filter by file type or path | Test cases for each naming style |
| 5 | Typo tolerance | `recharg osillator` still finds "recharge oscillator" | Every word within one or two typos is found, checked against brute force |
| 6 | Speed at scale | Compression and faster lookups on gigabytes of files | Queries under 50 ms on a 1 GB folder |
| 7 | Web interface | Local web page with highlighted snippets, built in TypeScript | Browser tests |
| 8 | More file types | PDFs and Word documents | Extracted text compared with reference tools |

**Status:** stage 1.

## How stage 1 works

1. **Find files.** Walk the folder, skipping hidden files and folders (like `.git` and `.env`), build output (`target`, `node_modules`), files over 2 MB, and binary files.
2. **Split into words.** Lowercase everything and split on anything that isn't a letter or digit, so `parse_HTTP(x)` becomes `parse`, `http`, `x`.
3. **Build an inverted index.** For every word, store which files contain it and how many times. This is the same core idea web search engines use.
4. **Rank with BM25.** The standard relevance formula: a file scores higher when it mentions your words more often, when the words are rare across all files, and when the file isn't padded with lots of other text.

## Running it

You need Rust (https://rustup.rs).

```bash
cargo run --release -- <folder> <search words...>
cargo run --release -- ~/el-nino-sim recharge oscillator
cargo test
```

It prints how long indexing and searching took, then the top 10 files with a score and the first matching line.

## References

- Robertson, S., & Zaragoza, H. (2009). The Probabilistic Relevance Framework: BM25 and Beyond. *Foundations and Trends in Information Retrieval*, 3(4), 333–389.
- Manning, C. D., Raghavan, P., & Schütze, H. (2008). *Introduction to Information Retrieval*. Cambridge University Press.
