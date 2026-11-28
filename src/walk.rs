//! Finding and reading the files to index.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Files bigger than this are skipped (2 MB).
pub const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Folders that hold build output or downloaded packages, not your own files.
const SKIP_DIRS: &[&str] = &["target", "node_modules"];

/// What we know about a file without opening it. If any of this changes, the file
/// is read again; if none of it changes, the saved index is reused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMeta {
    pub path: PathBuf,
    pub size: u64,
    /// Last modification time, in nanoseconds since 1970.
    pub modified_ns: u128,
}

/// Every candidate file under `root`, sorted by path, without reading any contents.
///
/// Skips hidden files and folders (names starting with `.`, like `.git` or `.env`),
/// build folders, symlinks and files over 2 MB.
pub fn list_files(root: &Path) -> Vec<FileMeta> {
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
                let Ok(meta) = entry.metadata() else { continue };
                if meta.len() > MAX_FILE_BYTES {
                    continue;
                }
                let modified_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                out.push(FileMeta {
                    path,
                    size: meta.len(),
                    modified_ns,
                });
            }
        }
    }

    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The file's contents if it's small, UTF-8 text; `None` for binary or unreadable files.
pub fn read_text(path: &Path) -> Option<String> {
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
    fn skips_hidden_and_build_folders() {
        let root = std::env::temp_dir().join(format!("local-search-walk-{}", std::process::id()));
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

        let files = list_files(&root);
        let names: Vec<String> = files
            .iter()
            .map(|f| {
                f.path
                    .strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        let binary_text = read_text(&root.join("image.bin"));
        let notes_text = read_text(&root.join("notes.md"));
        fs::remove_dir_all(&root).unwrap();

        // The binary file is listed (it might change into text later) but can't be read as text.
        assert_eq!(names, ["image.bin", "notes.md", "src/main.rs"]);
        assert_eq!(files[1].size, 7);
        assert!(binary_text.is_none());
        assert_eq!(notes_text.as_deref(), Some("# notes"));
    }
}
