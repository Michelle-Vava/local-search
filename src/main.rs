mod index;
mod store;
mod tokenize;
mod walk;

use index::Index;
use std::path::PathBuf;
use std::time::Instant;

const USAGE: &str = "Usage: cargo run --release -- [--rebuild] <folder> <search words...>";

fn main() {
    // `--rebuild` ignores the saved index and reads every file again.
    let mut rebuild = false;
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| {
            let is_flag = arg == "--rebuild";
            rebuild |= is_flag;
            !is_flag
        })
        .collect();
    if args.len() < 2 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }

    // Use the folder's full path, so `.` and `~/project` share the same saved index.
    let root = match PathBuf::from(&args[0]).canonicalize() {
        Ok(path) if path.is_dir() => path,
        _ => {
            eprintln!("Not a folder: {}\n{USAGE}", args[0]);
            std::process::exit(2);
        }
    };
    let query = args[1..].join(" ");
    let cache = store::cache_path(&root);

    let start = Instant::now();
    let previous = if rebuild {
        Index::default()
    } else {
        store::load(&cache)
            .ok()
            .filter(|saved| saved.root == root)
            .unwrap_or_default()
    };
    let (index, stats) = previous.update(&root);
    if stats.any_changes() || rebuild {
        if let Err(e) = store::save(&index, &cache) {
            eprintln!("Warning: couldn't save the index to {}: {e}", cache.display());
        }
    }
    let index_time = start.elapsed();

    let start = Instant::now();
    let hits = index.search(&query, 10);
    let search_time = start.elapsed();

    println!(
        "Index: {} files, {} distinct words ({} new, {} changed, {} removed, {} unchanged) in {:.1?}",
        index.docs.len(),
        index.term_count(),
        stats.added,
        stats.changed,
        stats.removed,
        stats.unchanged,
        index_time
    );
    println!("Searched for \"{query}\" in {search_time:.1?}\n");

    if hits.is_empty() {
        println!("No matches.");
        return;
    }
    for (rank, hit) in hits.iter().enumerate() {
        let doc = &index.docs[hit.doc as usize];
        println!("{:>2}. {}  (score {:.2})", rank + 1, doc.meta.path.display(), hit.score);
        if let Some((line, text)) = index.snippet(hit.doc, &query) {
            println!("      line {line}: {text}");
        }
    }
}
