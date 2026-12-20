//! A temporary home directory for tests of the platform filesystem adapter.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
use rosamta_core::path::HomePath;
#[cfg(windows)]
use rosamta_core::ports::{Content, FsObserve};
use rosamta_core::ports::{FileId, PersistentId};
use rosamta_platform::DefaultFs;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The umask the fixtures pass to the adapter (ignored on Windows).
pub const UMASK: u32 = 0o022;

/// A fresh private directory under the system temporary directory, removed
/// on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rosamta-platform-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        #[cfg(unix)]
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        #[cfg(windows)]
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An adapter on a temporary home, with direct access to the same tree.
pub struct TempHome {
    pub fs: DefaultFs,
    pub dir: TempDir,
}

impl TempHome {
    pub fn new() -> Self {
        Self::with_umask(UMASK)
    }

    pub fn with_umask(umask: u32) -> Self {
        let dir = TempDir::new();
        let fs = DefaultFs::open(dir.path(), umask).unwrap();
        Self { fs, dir }
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    fn make_parent(&self, rel: &str) {
        if let Some(parent) = self.path(rel).parent() {
            fs::create_dir_all(parent).unwrap();
        }
    }

    #[cfg(unix)]
    pub fn mode(&self, rel: &str) -> u32 {
        fs::symlink_metadata(self.path(rel)).unwrap().mode() & 0o7777
    }

    #[cfg(unix)]
    pub fn id(&self, rel: &str) -> FileId {
        let meta = fs::symlink_metadata(self.path(rel)).unwrap();
        FileId::unix(meta.dev(), meta.ino())
    }

    #[cfg(windows)]
    pub fn id(&self, rel: &str) -> FileId {
        self.fs
            .inspect(&HomePath::parse(rel).unwrap(), Content::Discard)
            .unwrap()
            .observation
            .id()
            .unwrap()
    }
}

impl TempHome {
    /// Writes in place, keeping the identity of an existing file. On Unix, a
    /// new file gets `0644`, whatever the process umask.
    pub fn put_file(&self, path: &str, bytes: &[u8]) {
        self.make_parent(path);
        let full = self.path(path);
        #[cfg(unix)]
        let existed = full.exists();
        fs::write(&full, bytes).unwrap();
        #[cfg(unix)]
        if !existed {
            fs::set_permissions(&full, fs::Permissions::from_mode(0o644)).unwrap();
        }
    }

    pub fn put_dir(&self, path: &str) {
        fs::create_dir_all(self.path(path)).unwrap();
    }

    pub fn put_symlink(&self, path: &str, target: &str) {
        self.make_parent(path);
        let full = self.path(path);
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, &full).unwrap();
        #[cfg(windows)]
        {
            let resolved = full
                .parent()
                .map_or_else(|| PathBuf::from(target), |parent| parent.join(target));
            if resolved.is_dir() {
                std::os::windows::fs::symlink_dir(target, &full).unwrap();
            } else {
                std::os::windows::fs::symlink_file(target, &full).unwrap();
            }
        }
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let full = self.path(path);
        match fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_file() => Some(fs::read(full).unwrap()),
            _ => None,
        }
    }

    #[cfg(unix)]
    pub fn home_id(&self) -> PersistentId {
        let meta = fs::metadata(self.dir.path()).unwrap();
        FileId::unix(meta.dev(), meta.ino()).persistent()
    }

    #[cfg(windows)]
    pub fn home_id(&self) -> PersistentId {
        self.fs.home_id().unwrap().persistent()
    }

    #[cfg(unix)]
    pub fn put_mode(&self, path: &str, mode: u32) {
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(mode)).unwrap();
    }

    #[cfg(windows)]
    pub fn put_mode(&self, _path: &str, _mode: u32) {}

    pub fn read_link(&self, path: &str) -> Option<String> {
        let full = self.path(path);
        match fs::symlink_metadata(&full) {
            Ok(meta) if meta.file_type().is_symlink() => {
                Some(fs::read_link(full).unwrap().to_string_lossy().into_owned())
            }
            _ => None,
        }
    }

    pub fn put_rename(&self, from: &str, to: &str) {
        fs::rename(self.path(from), self.path(to)).unwrap();
    }
}
