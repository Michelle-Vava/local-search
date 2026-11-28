//! Finding the files to index.

use std::fs;
use std::path::{Path, PathBuf};

/// Files bigger than this are skipped (2 MB).
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Folders that hold build output or downloaded packages, not your own files.
const SKIP_DIRS: &[&str] = &["target", "node_modules"];

/// All readable text files under `root`, as (path, contents), sorted by path.
///
/// Skips hidden files and folders (names starting with `.`, like `.git` or `.env`),
/// build folders, symlinks, files over 2 MB, and anything that isn't UTF-8 text.
pub fn text_files(root: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let mut folders = vec![root.to_path_buf()];

    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue; // unreadable folder: skip it rather than fail the whole search
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let Ok(kind) = entry.file_type() else { continue };
            let path = entry.path();
            if kind.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    folders.push(path);
                }
            } else if kind.is_file() {
                if let Some(text) = read_text(&path) {
                    out.push((path, text));
                }
            }
        }
    }

    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The file's contents if it's small, UTF-8 text; `None` otherwise.
fn read_text(path: &Path) -> Option<String> {
    if fs::metadata(path).ok()?.len() > MAX_FILE_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    // A zero byte near the start almost always means a binary file.
    if bytes.iter().take(8192).any(|&b| b == 0) {
        return None;
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_hidden_build_and_binary_files() {
        let root = std::env::temp_dir().join(format!("local-search-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("target")).unwrap();

        fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        fs::write(root.join("notes.md"), "# notes").unwrap();
        fs::write(root.join(".env"), "SECRET=1").unwrap();
        fs::write(root.join(".git/config"), "x").unwrap();
        fs::write(root.join("target/out.txt"), "x").unwrap();
        fs::write(root.join("image.bin"), [0u8, 1, 2, 3]).unwrap();

        let found: Vec<String> = text_files(&root)
            .iter()
            .map(|(path, _)| {
                path.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(found, ["notes.md", "src/main.rs"]);
    }
}
