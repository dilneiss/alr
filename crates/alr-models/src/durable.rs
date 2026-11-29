//! Crash-consistent file replacement.
//!
//! A rename is atomic with respect to readers, but it is not durable by itself:
//! without `sync_all` the new content can be lost on power failure, and without a
//! directory sync the rename itself can be lost. [`write_atomic`] performs the
//! sequence `write -> fsync(file) -> rename -> fsync(directory)` and is the only
//! supported way for the runtime to replace a state file.
//!
//! Limits that are documented rather than hidden:
//! * Windows cannot fsync a directory through `std`; the rename is durable on NTFS
//!   only as far as the filesystem journal guarantees, so the directory sync is a
//!   no-op there.
//! * A single writer per path is assumed. Concurrent writers would race on the
//!   temporary name and on the rename; the services serialise mutations with a
//!   lock or a single owning task.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".to_string());
    let tmp = format!(".{}.tmp.{}", name, std::process::id());
    path.with_file_name(tmp)
}

/// Replace `path` with `bytes`, flushing file content and (on Unix) the parent
/// directory entry before returning.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let tmp = temp_path(path);
    {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    if let Err(error) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    sync_directory(parent)?;
    Ok(())
}

/// Append one line and flush it to stable storage.
pub fn append_line(path: &Path, line: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    file.write_all(line.as_bytes())?;
    if !line.ends_with('\n') {
        file.write_all(b"\n")?;
    }
    file.sync_data()
}

#[cfg(unix)]
fn sync_directory(path: &Path) -> io::Result<()> {
    std::fs::File::open(path)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_path: &Path) -> io::Result<()> {
    // `std` cannot open a directory for fsync on Windows. The rename is still
    // atomic; only the directory-entry durability is weaker. Recorded in the
    // V8.8 persistence audit.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_content_and_leaves_no_temp_file() {
        let dir = std::env::temp_dir().join(format!("alr-durable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        write_atomic(&path, b"{\"generation\":1}").unwrap();
        write_atomic(&path, b"{\"generation\":2}").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{\"generation\":2}"
        );
        let temporaries = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp."))
            .count();
        assert_eq!(temporaries, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_line_adds_a_newline_and_preserves_previous_lines() {
        let dir = std::env::temp_dir().join(format!("alr-durable-append-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("audit.jsonl");
        append_line(&path, "{\"a\":1}").unwrap();
        append_line(&path, "{\"a\":2}\n").unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "{\"a\":1}\n{\"a\":2}\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
