//! Saving the index to disk and loading it back.
//!
//! File layout (all numbers little-endian):
//!
//! ```text
//! "LSIX"  u32 version  str root
//! u32 doc count, then per doc:     meta  u32 word count total  u32 distinct words  (str word, u32 count)...
//! u32 skipped count, then per file: meta
//!
//! meta = str path, u64 size, u128 modified_ns
//! str  = u32 byte length, then UTF-8 bytes
//! ```
//!
//! Only per-file word counts are stored. The word lookup table is rebuilt on load,
//! which keeps the format simple and the file small.

use crate::index::{Doc, Index};
use crate::walk::FileMeta;
use std::env;
use std::fs;
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"LSIX";
const VERSION: u32 = 1;
/// No single string in a valid index is anywhere near this long; a bigger value means corruption.
const MAX_STRING: usize = 1 << 20;

/// Where the saved index for `root` lives: `~/.cache/local-search/<id>.idx`,
/// where `<id>` comes from the folder's full path.
pub fn cache_path(root: &Path) -> PathBuf {
    let base = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .or_else(|| env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .unwrap_or_else(env::temp_dir);
    let id = fnv1a(root.to_string_lossy().as_bytes());
    base.join("local-search").join(format!("{id:016x}.idx"))
}

/// FNV-1a: a tiny, stable hash (unlike Rust's built-in hasher, it never changes between versions).
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Save the index. Writes to a temporary file first, then swaps it in, so a crash
/// partway through never leaves a half-written index behind.
pub fn save(index: &Index, path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut w = BufWriter::new(fs::File::create(&tmp)?);
        w.write_all(MAGIC)?;
        write_u32(&mut w, VERSION)?;
        write_str(&mut w, &index.root.to_string_lossy())?;

        write_u32(&mut w, index.docs.len() as u32)?;
        for doc in &index.docs {
            write_meta(&mut w, &doc.meta)?;
            write_u32(&mut w, doc.len)?;
            write_u32(&mut w, doc.terms.len() as u32)?;
            for (term, count) in &doc.terms {
                write_str(&mut w, term)?;
                write_u32(&mut w, *count)?;
            }
        }

        write_u32(&mut w, index.skipped.len() as u32)?;
        for meta in &index.skipped {
            write_meta(&mut w, meta)?;
        }
        w.flush()?;
    }
    fs::rename(&tmp, path)
}

/// Load a saved index. Any problem (missing, corrupt, older format) is an error,
/// and the caller simply builds a fresh index instead.
pub fn load(path: &Path) -> io::Result<Index> {
    let mut r = BufReader::new(fs::File::open(path)?);

    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(invalid("not a local-search index"));
    }
    if read_u32(&mut r)? != VERSION {
        return Err(invalid("index was saved by a different version"));
    }
    let root = PathBuf::from(read_str(&mut r)?);

    // Counts come from the file, so don't trust them for up-front allocation.
    let doc_count = read_u32(&mut r)?;
    let mut docs = Vec::new();
    for _ in 0..doc_count {
        let meta = read_meta(&mut r)?;
        let len = read_u32(&mut r)?;
        let term_count = read_u32(&mut r)?;
        let mut terms = Vec::new();
        for _ in 0..term_count {
            let term = read_str(&mut r)?;
            let count = read_u32(&mut r)?;
            terms.push((term, count));
        }
        docs.push(Doc { meta, len, terms });
    }

    let skipped_count = read_u32(&mut r)?;
    let mut skipped = Vec::new();
    for _ in 0..skipped_count {
        skipped.push(read_meta(&mut r)?);
    }

    let mut extra = [0u8; 1];
    if r.read(&mut extra)? != 0 {
        return Err(invalid("unexpected data at the end of the index"));
    }
    Ok(Index::from_parts(root, docs, skipped))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn write_u32(w: &mut impl Write, value: u32) -> io::Result<()> {
    w.write_all(&value.to_le_bytes())
}

fn write_u64(w: &mut impl Write, value: u64) -> io::Result<()> {
    w.write_all(&value.to_le_bytes())
}

fn write_u128(w: &mut impl Write, value: u128) -> io::Result<()> {
    w.write_all(&value.to_le_bytes())
}

fn write_str(w: &mut impl Write, s: &str) -> io::Result<()> {
    write_u32(w, s.len() as u32)?;
    w.write_all(s.as_bytes())
}

fn write_meta(w: &mut impl Write, meta: &FileMeta) -> io::Result<()> {
    write_str(w, &meta.path.to_string_lossy())?;
    write_u64(w, meta.size)?;
    write_u128(w, meta.modified_ns)
}

fn read_u32(r: &mut impl Read) -> io::Result<u32> {
    let mut bytes = [0u8; 4];
    r.read_exact(&mut bytes)?;
    Ok(u32::from_le_bytes(bytes))
}

fn read_u64(r: &mut impl Read) -> io::Result<u64> {
    let mut bytes = [0u8; 8];
    r.read_exact(&mut bytes)?;
    Ok(u64::from_le_bytes(bytes))
}

fn read_u128(r: &mut impl Read) -> io::Result<u128> {
    let mut bytes = [0u8; 16];
    r.read_exact(&mut bytes)?;
    Ok(u128::from_le_bytes(bytes))
}

fn read_str(r: &mut impl Read) -> io::Result<String> {
    let len = read_u32(r)? as usize;
    if len > MAX_STRING {
        return Err(invalid("text in the index is too long"));
    }
    let mut bytes = vec![0u8; len];
    r.read_exact(&mut bytes)?;
    String::from_utf8(bytes).map_err(|_| invalid("text in the index isn't valid UTF-8"))
}

fn read_meta(r: &mut impl Read) -> io::Result<FileMeta> {
    Ok(FileMeta {
        path: PathBuf::from(read_str(r)?),
        size: read_u64(r)?,
        modified_ns: read_u128(r)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = env::temp_dir().join(format!("local-search-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn scores(index: &Index, query: &str) -> Vec<(u32, f64)> {
        index.search(query, 100).iter().map(|h| (h.doc, h.score)).collect()
    }

    #[test]
    fn save_and_load_round_trip() {
        let root = temp_root("store-round-trip");
        let files = root.join("files");
        fs::create_dir_all(files.join("sub")).unwrap();
        fs::write(files.join("a.txt"), "ocean wave El Niño").unwrap();
        fs::write(files.join("sub/b.rs"), "fn kelvin_wave() {}").unwrap();
        fs::write(files.join("c.bin"), [0u8, 9, 9]).unwrap();

        let index = Index::build(&files);
        let saved = root.join("cache/test.idx");
        save(&index, &saved).unwrap();
        let loaded = load(&saved).unwrap();
        fs::remove_dir_all(&root).unwrap();

        assert_eq!(loaded.root, index.root);
        assert_eq!(loaded.docs, index.docs);
        assert_eq!(loaded.skipped, index.skipped);
        assert_eq!(loaded.term_count(), index.term_count());
        assert_eq!(scores(&loaded, "wave niño"), scores(&index, "wave niño"));
    }

    #[test]
    fn rejects_garbage_and_truncated_files() {
        let root = temp_root("store-bad");
        fs::write(root.join("a.txt"), "ocean").unwrap();
        let saved = root.join("good.idx");
        save(&Index::build(&root), &saved).unwrap();
        let good = fs::read(&saved).unwrap();

        let garbage = root.join("garbage.idx");
        fs::write(&garbage, b"hello there").unwrap();
        let truncated = root.join("truncated.idx");
        fs::write(&truncated, &good[..good.len() - 3]).unwrap();
        let padded = root.join("padded.idx");
        fs::write(&padded, [good.as_slice(), b"x"].concat()).unwrap();

        let results = [load(&garbage), load(&truncated), load(&padded), load(&root.join("missing.idx"))];
        fs::remove_dir_all(&root).unwrap();

        assert!(results.iter().all(|r| r.is_err()));
    }

    #[test]
    fn cache_path_is_stable_and_differs_per_folder() {
        let a = cache_path(Path::new("/home/me/project-a"));
        assert_eq!(a, cache_path(Path::new("/home/me/project-a")));
        assert_ne!(a, cache_path(Path::new("/home/me/project-b")));
        assert!(a.to_string_lossy().ends_with(".idx"));
    }
}
