mod index;
mod tokenize;
mod walk;

use std::path::PathBuf;
use std::time::Instant;

const USAGE: &str = "Usage: cargo run --release -- <folder> <search words...>";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let folder = PathBuf::from(&args[0]);
    if !folder.is_dir() {
        eprintln!("Not a folder: {}\n{USAGE}", folder.display());
        std::process::exit(2);
    }
    let query = args[1..].join(" ");

    let start = Instant::now();
    let index = index::Index::build(walk::text_files(&folder));
    let index_time = start.elapsed();

    let start = Instant::now();
    let hits = index.search(&query, 10);
    let search_time = start.elapsed();

    println!(
        "Indexed {} files ({} distinct words) in {:.1?}",
        index.docs.len(),
        index.term_count(),
        index_time
    );
    println!("Searched for \"{query}\" in {search_time:.1?}\n");

    if hits.is_empty() {
        println!("No matches.");
        return;
    }
    for (rank, hit) in hits.iter().enumerate() {
        let doc = &index.docs[hit.doc as usize];
        println!("{:>2}. {}  (score {:.2})", rank + 1, doc.path.display(), hit.score);
        if let Some((line, text)) = index.snippet(hit.doc, &query) {
            println!("      line {line}: {text}");
        }
    }
}
