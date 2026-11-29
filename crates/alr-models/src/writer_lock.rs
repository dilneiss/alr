//! OS-backed exclusive directory locks for single-writer persistence (ALR V8.9).
//!
//! Guarantees that at most one active writer process (or in-process service handle)
//! can open and mutate a runtime directory (`data_dir`, `artifact_dir`, or
//! `learning_dir`) at a time:
//! - Uses [`std::fs::File::try_lock`] (`LockFileEx` on Windows, `flock` on Unix),
//!   so locks are enforced by the OS kernel and automatically released if a process
//!   is killed or crashes.
//! - Resolves canonical directory identity (`std::fs::canonicalize`) before locking so
//!   relative aliases, `.`/`..` segments, symbolic links, and Windows junctions map
//!   to the same lock target.
//! - Pre-checks all targets before creating directories or touching state files, so a
//!   failing second writer exits cleanly before mutating any state.
//! - Stores advisory diagnostics in a companion `.alr-writer.owner.json` file; stale
//!   PID metadata left after a crash never blocks recovery when the OS lock is free.
//! - Exposes pure read-only lock inspection via [`inspect_directory_lock`] using
//!   read-only [`std::fs::File::try_lock_shared`].
//!
//! Limitation: Semantics are verified on local filesystems (NTFS / local POSIX VFS);
//! network filesystems (NFS/SMB) vary by mount options and are outside claimed support.

use chrono::Utc;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use thiserror::Error;

pub const WRITER_LOCK_FILE: &str = ".alr-writer.lock";
pub const WRITER_OWNER_FILE: &str = ".alr-writer.owner.json";

static IN_PROCESS_LOCKS: OnceLock<Mutex<BTreeSet<PathBuf>>> = OnceLock::new();
static NEXT_INSTANCE_SEQ: AtomicU64 = AtomicU64::new(1);

fn process_locks() -> &'static Mutex<BTreeSet<PathBuf>> {
    IN_PROCESS_LOCKS.get_or_init(|| Mutex::new(BTreeSet::new()))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WriterOwnerInfo {
    pub schema: u32,
    pub pid: u32,
    pub instance_id: String,
    pub canonical_dir: String,
    pub requested_dir: String,
    pub service: String,
    pub roles: Vec<String>,
    pub started_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryLockStatus {
    DirectoryMissing,
    Unlocked,
    LockedByActiveWriter,
    LockedInCurrentProcess,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockInspection {
    pub requested_dir: String,
    pub canonical_dir: String,
    pub exists: bool,
    pub status: DirectoryLockStatus,
    pub active_owner: Option<WriterOwnerInfo>,
    pub stale_owner_metadata: Option<WriterOwnerInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WriterLockConflict {
    pub requested_dir: String,
    pub canonical_dir: String,
    pub roles: Vec<String>,
    pub owner: Option<WriterOwnerInfo>,
    pub detail: String,
}

#[derive(Debug, Error)]
pub enum WriterLockError {
    #[error(
        "single-writer exclusion: directory `{}` (roles: {:?}) is already locked{}",
        .0.canonical_dir,
        .0.roles,
        format_owner_suffix(.0.owner.as_ref(), &.0.detail)
    )]
    AlreadyLocked(Box<WriterLockConflict>),
    #[error("cannot resolve or acquire writer lock for `{path}`: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

fn format_owner_suffix(owner: Option<&WriterOwnerInfo>, detail: &str) -> String {
    match owner {
        Some(info) => format!(
            " by pid={} service={} started_at={} ({detail})",
            info.pid, info.service, info.started_at
        ),
        None => format!(" ({detail})"),
    }
}

/// Resolve canonical directory identity without mutating the filesystem.
///
/// For an existing directory this returns `(fs::canonicalize(dir), true)`, resolving
/// symlinks, junctions, and relative aliases. When `dir` does not exist yet, it
/// canonicalizes the deepest existing ancestor directory and appends normalized
/// remaining path segments cleanly without creating any directory.
pub fn canonicalize_best_effort(dir: &Path) -> io::Result<(PathBuf, bool)> {
    if dir.exists() {
        let meta = std::fs::metadata(dir)?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("path `{}` exists and is not a directory", dir.display()),
            ));
        }
        return Ok((std::fs::canonicalize(dir)?, true));
    }

    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut probe = if dir.is_absolute() {
        dir.to_path_buf()
    } else {
        std::env::current_dir()?.join(dir)
    };

    let mut ancestor_canon = None;
    while !probe.exists() {
        match probe.file_name() {
            Some(name) => {
                tail.push(name.to_os_string());
                match probe.parent() {
                    Some(parent) => probe = parent.to_path_buf(),
                    None => break,
                }
            }
            None => break,
        }
    }
    if probe.exists() {
        let meta = std::fs::metadata(&probe)?;
        if !meta.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "ancestor `{}` exists and is not a directory",
                    probe.display()
                ),
            ));
        }
        ancestor_canon = Some(std::fs::canonicalize(&probe)?);
    }

    let mut base = ancestor_canon.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("no existing ancestor for `{}`", dir.display()),
        )
    })?;

    for seg in tail.into_iter().rev() {
        let comp = Path::new(&seg).components().next();
        match comp {
            Some(Component::CurDir) => {}
            Some(Component::ParentDir) => {
                base.pop();
            }
            Some(Component::Normal(part)) => base.push(part),
            _ => base.push(seg),
        }
    }
    Ok((base, false))
}

fn read_owner_metadata(dir: &Path) -> Option<WriterOwnerInfo> {
    let raw = std::fs::read(dir.join(WRITER_OWNER_FILE)).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Inspect directory lock status in strict read-only mode without creating files or
/// acquiring an exclusive lock.
pub fn inspect_directory_lock(dir: &Path) -> io::Result<LockInspection> {
    let requested_dir = dir.display().to_string();
    let (canonical_path, exists) = canonicalize_best_effort(dir)?;
    let canonical_dir = canonical_path.display().to_string();

    if process_locks().lock().contains(&canonical_path) {
        return Ok(LockInspection {
            requested_dir,
            canonical_dir,
            exists,
            status: DirectoryLockStatus::LockedInCurrentProcess,
            active_owner: read_owner_metadata(&canonical_path),
            stale_owner_metadata: None,
        });
    }

    if !exists {
        return Ok(LockInspection {
            requested_dir,
            canonical_dir,
            exists: false,
            status: DirectoryLockStatus::DirectoryMissing,
            active_owner: None,
            stale_owner_metadata: None,
        });
    }

    let owner = read_owner_metadata(&canonical_path);
    let lock_path = canonical_path.join(WRITER_LOCK_FILE);
    if !lock_path.exists() {
        return Ok(LockInspection {
            requested_dir,
            canonical_dir,
            exists: true,
            status: DirectoryLockStatus::Unlocked,
            active_owner: None,
            stale_owner_metadata: owner,
        });
    }

    let file = OpenOptions::new().read(true).open(&lock_path)?;
    match file.try_lock_shared() {
        Ok(()) => {
            let _ = file.unlock();
            Ok(LockInspection {
                requested_dir,
                canonical_dir,
                exists: true,
                status: DirectoryLockStatus::Unlocked,
                active_owner: None,
                stale_owner_metadata: owner,
            })
        }
        Err(std::fs::TryLockError::WouldBlock) => Ok(LockInspection {
            requested_dir,
            canonical_dir,
            exists: true,
            status: DirectoryLockStatus::LockedByActiveWriter,
            active_owner: owner,
            stale_owner_metadata: None,
        }),
        Err(std::fs::TryLockError::Error(source)) => Err(source),
    }
}

/// An active exclusive directory writer lock held for the lifetime of this guard.
#[derive(Debug)]
pub struct DirWriterLock {
    canonical_dir: PathBuf,
    owner: WriterOwnerInfo,
    file: Option<File>,
    released: bool,
}

impl DirWriterLock {
    pub fn acquire(dir: &Path, service: &str, role: &str) -> Result<Self, WriterLockError> {
        let mut locks = acquire_writer_locks(&[(role, dir)], service)?;
        Ok(locks.remove(0))
    }

    pub fn canonical_dir(&self) -> &Path {
        &self.canonical_dir
    }

    pub fn owner_info(&self) -> &WriterOwnerInfo {
        &self.owner
    }

    pub fn covers(&self, dir: &Path) -> bool {
        canonicalize_best_effort(dir)
            .map(|(canon, _)| canon == self.canonical_dir)
            .unwrap_or(false)
    }

    fn release_inner(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        if let Some(current) = read_owner_metadata(&self.canonical_dir) {
            if current.instance_id == self.owner.instance_id {
                let _ = std::fs::remove_file(self.canonical_dir.join(WRITER_OWNER_FILE));
            }
        }
        if let Some(file) = self.file.take() {
            let _ = file.unlock();
            drop(file);
        }
        process_locks().lock().remove(&self.canonical_dir);
    }
}

impl Drop for DirWriterLock {
    fn drop(&mut self) {
        self.release_inner();
    }
}

/// Acquire exclusive locks across all target runtime directories in deterministic
/// canonical order. Pre-checks existing directories first and rolls back any partial
/// acquisition so a failing second writer never mutates application state.
pub fn acquire_writer_locks(
    targets: &[(&str, &Path)],
    service: &str,
) -> Result<Vec<DirWriterLock>, WriterLockError> {
    struct TargetGroup {
        requested: PathBuf,
        existed: bool,
        roles: Vec<String>,
    }

    let mut grouped: BTreeMap<PathBuf, TargetGroup> = BTreeMap::new();
    for &(role, path) in targets {
        let (canon, existed) =
            canonicalize_best_effort(path).map_err(|source| WriterLockError::Io {
                path: path.to_path_buf(),
                source,
            })?;
        let entry = grouped.entry(canon).or_insert_with(|| TargetGroup {
            requested: path.to_path_buf(),
            existed,
            roles: Vec::new(),
        });
        if !entry.roles.iter().any(|existing| existing == role) {
            entry.roles.push(role.to_string());
        }
    }

    // Phase 1: Pure read-only pre-check across all canonical targets before any mutation.
    for (canon, group) in &grouped {
        let inspection = inspect_directory_lock(canon).map_err(|source| WriterLockError::Io {
            path: canon.clone(),
            source,
        })?;
        match inspection.status {
            DirectoryLockStatus::LockedByActiveWriter
            | DirectoryLockStatus::LockedInCurrentProcess => {
                let detail = match inspection.status {
                    DirectoryLockStatus::LockedInCurrentProcess => {
                        "another writer handle in this process already owns the directory"
                    }
                    DirectoryLockStatus::LockedByActiveWriter => {
                        "held by an active external OS writer process"
                    }
                    _ => "",
                };
                return Err(WriterLockError::AlreadyLocked(Box::new(
                    WriterLockConflict {
                        requested_dir: group.requested.display().to_string(),
                        canonical_dir: canon.display().to_string(),
                        roles: group.roles.clone(),
                        owner: inspection.active_owner,
                        detail: detail.to_string(),
                    },
                )));
            }
            DirectoryLockStatus::DirectoryMissing | DirectoryLockStatus::Unlocked => {}
        }
    }

    // Phase 2: Acquire in-process + OS locks in sorted canonical path order.
    let mut acquired: Vec<DirWriterLock> = Vec::with_capacity(grouped.len());
    let mut created_dirs: Vec<PathBuf> = Vec::new();
    let mut created_lock_files: Vec<PathBuf> = Vec::new();

    for (canon, group) in grouped {
        if !group.existed {
            let mut missing_chain = Vec::new();
            let mut cursor = canon.clone();
            while !cursor.exists() {
                missing_chain.push(cursor.clone());
                match cursor.parent() {
                    Some(parent) => cursor = parent.to_path_buf(),
                    None => break,
                }
            }
            if let Err(source) = std::fs::create_dir_all(&canon) {
                rollback_partial(acquired, created_lock_files, created_dirs);
                return Err(WriterLockError::Io {
                    path: canon,
                    source,
                });
            }
            for dir in missing_chain {
                created_dirs.push(dir);
            }
        }

        // Canonicalize again in case parent creation or junctions resolved differently.
        let verified_canon = std::fs::canonicalize(&canon).map_err(|source| {
            rollback_partial(
                std::mem::take(&mut acquired),
                std::mem::take(&mut created_lock_files),
                std::mem::take(&mut created_dirs),
            );
            WriterLockError::Io {
                path: canon.clone(),
                source,
            }
        })?;

        // Reserve in-process slot first to serialize same-process threads deterministically.
        {
            let mut proc_guard = process_locks().lock();
            if !proc_guard.insert(verified_canon.clone()) {
                drop(proc_guard);
                let owner = read_owner_metadata(&verified_canon);
                rollback_partial(acquired, created_lock_files, created_dirs);
                return Err(WriterLockError::AlreadyLocked(Box::new(
                    WriterLockConflict {
                        requested_dir: group.requested.display().to_string(),
                        canonical_dir: verified_canon.display().to_string(),
                        roles: group.roles,
                        owner,
                        detail: "concurrent in-process writer race detected".to_string(),
                    },
                )));
            }
        }

        let lock_path = verified_canon.join(WRITER_LOCK_FILE);
        let lock_existed = lock_path.exists();
        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
        {
            Ok(file) => file,
            Err(source) => {
                process_locks().lock().remove(&verified_canon);
                rollback_partial(acquired, created_lock_files, created_dirs);
                return Err(WriterLockError::Io {
                    path: lock_path,
                    source,
                });
            }
        };
        if !lock_existed {
            created_lock_files.push(lock_path.clone());
        }

        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                drop(file);
                process_locks().lock().remove(&verified_canon);
                let owner = read_owner_metadata(&verified_canon);
                rollback_partial(acquired, created_lock_files, created_dirs);
                return Err(WriterLockError::AlreadyLocked(Box::new(
                    WriterLockConflict {
                        requested_dir: group.requested.display().to_string(),
                        canonical_dir: verified_canon.display().to_string(),
                        roles: group.roles,
                        owner,
                        detail: "OS writer lock contention at startup".to_string(),
                    },
                )));
            }
            Err(std::fs::TryLockError::Error(source)) => {
                drop(file);
                process_locks().lock().remove(&verified_canon);
                rollback_partial(acquired, created_lock_files, created_dirs);
                return Err(WriterLockError::Io {
                    path: lock_path,
                    source,
                });
            }
        }

        let seq = NEXT_INSTANCE_SEQ.fetch_add(1, Ordering::Relaxed);
        let owner = WriterOwnerInfo {
            schema: 1,
            pid: std::process::id(),
            instance_id: format!("{}-{seq}", std::process::id()),
            canonical_dir: verified_canon.display().to_string(),
            requested_dir: group.requested.display().to_string(),
            service: service.to_string(),
            roles: group.roles.clone(),
            started_at: Utc::now().to_rfc3339(),
        };

        let owner_bytes = match serde_json::to_vec_pretty(&owner) {
            Ok(bytes) => bytes,
            Err(err) => {
                let _ = file.unlock();
                drop(file);
                process_locks().lock().remove(&verified_canon);
                rollback_partial(acquired, created_lock_files, created_dirs);
                return Err(WriterLockError::Io {
                    path: verified_canon.join(WRITER_OWNER_FILE),
                    source: io::Error::other(err),
                });
            }
        };

        let owner_path = verified_canon.join(WRITER_OWNER_FILE);
        if let Err(source) = write_owner_metadata(&owner_path, &owner_bytes) {
            let _ = file.unlock();
            drop(file);
            process_locks().lock().remove(&verified_canon);
            rollback_partial(acquired, created_lock_files, created_dirs);
            return Err(WriterLockError::Io {
                path: owner_path,
                source,
            });
        }

        acquired.push(DirWriterLock {
            canonical_dir: verified_canon,
            owner,
            file: Some(file),
            released: false,
        });
    }

    Ok(acquired)
}

fn write_owner_metadata(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("owner.{}.tmp", std::process::id()));
    {
        let mut handle = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp)?;
        handle.write_all(bytes)?;
        handle.flush()?;
    }
    std::fs::rename(&tmp, path)
}

fn rollback_partial(
    mut acquired: Vec<DirWriterLock>,
    created_lock_files: Vec<PathBuf>,
    mut created_dirs: Vec<PathBuf>,
) {
    for lock in &mut acquired {
        lock.release_inner();
    }
    drop(acquired);
    for lock_file in created_lock_files {
        let _ = std::fs::remove_file(lock_file);
    }
    created_dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
    for dir in created_dirs {
        let _ = std::fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "alr-writer-lock-{name}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn writer_lock_blocks_aliases_allows_readonly_inspection_and_ignores_stale_owner() {
        let root = test_dir("aliases");
        let missing = inspect_directory_lock(&root).unwrap();
        assert_eq!(missing.status, DirectoryLockStatus::DirectoryMissing);
        assert!(!root.exists(), "read-only inspect must not create dir");

        let lock = DirWriterLock::acquire(&root, "test-svc", "data").unwrap();
        assert!(lock.covers(&root.join(".")));
        let inspected =
            inspect_directory_lock(&root.join(".").join("..").join(root.file_name().unwrap()))
                .unwrap();
        assert_eq!(
            inspected.status,
            DirectoryLockStatus::LockedInCurrentProcess
        );
        assert_eq!(
            inspected.active_owner.as_ref().map(|o| o.pid),
            Some(std::process::id())
        );

        let second = DirWriterLock::acquire(&root.join("."), "second-svc", "data");
        assert!(matches!(second, Err(WriterLockError::AlreadyLocked(_))));

        // Simulate stale owner metadata left after a crash while the OS lock is free.
        let owner_path = lock.canonical_dir().join(WRITER_OWNER_FILE);
        let saved_owner = lock.owner_info().clone();
        drop(lock);

        let mut stale = saved_owner;
        stale.pid = 999_999;
        stale.instance_id = "crashed-999999".to_string();
        std::fs::write(&owner_path, serde_json::to_vec(&stale).unwrap()).unwrap();

        let after_crash = inspect_directory_lock(&root).unwrap();
        assert_eq!(after_crash.status, DirectoryLockStatus::Unlocked);
        assert_eq!(
            after_crash.stale_owner_metadata.as_ref().map(|o| o.pid),
            Some(999_999)
        );

        let recovered = DirWriterLock::acquire(&root, "recovered-svc", "data").unwrap();
        assert_eq!(recovered.owner_info().pid, std::process::id());
        drop(recovered);
        let _ = std::fs::remove_dir_all(&root);
    }
}
