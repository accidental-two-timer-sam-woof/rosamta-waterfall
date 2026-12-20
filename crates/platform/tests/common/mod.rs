//! A temporary home directory for tests of the Unix adapter.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rosamta_core::ports::{FileId, PersistentId};
use rosamta_platform::UnixFs;

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The umask the fixtures pass to the adapter.
pub const UMASK: u32 = 0o022;

/// A fresh `0700` directory under the system temporary directory, removed
/// on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rosamta-platform-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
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
    pub fs: UnixFs,
    pub dir: TempDir,
}

impl TempHome {
    pub fn new() -> Self {
        Self::with_umask(UMASK)
    }

    pub fn with_umask(umask: u32) -> Self {
        let dir = TempDir::new();
        let fs = UnixFs::open(dir.path(), umask).unwrap();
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

    pub fn mode(&self, rel: &str) -> u32 {
        fs::symlink_metadata(self.path(rel)).unwrap().mode() & 0o7777
    }

    pub fn id(&self, rel: &str) -> FileId {
        let meta = fs::symlink_metadata(self.path(rel)).unwrap();
        FileId::unix(meta.dev(), meta.ino())
    }
}

impl TempHome {
    /// Writes in place, keeping the identity of an existing file. A new
    /// file gets `0644`, whatever the process umask.
    pub fn put_file(&self, path: &str, bytes: &[u8]) {
        self.make_parent(path);
        let full = self.path(path);
        let existed = full.exists();
        fs::write(&full, bytes).unwrap();
        if !existed {
            fs::set_permissions(&full, fs::Permissions::from_mode(0o644)).unwrap();
        }
    }

    pub fn put_dir(&self, path: &str) {
        fs::create_dir_all(self.path(path)).unwrap();
    }

    pub fn put_symlink(&self, path: &str, target: &str) {
        self.make_parent(path);
        std::os::unix::fs::symlink(target, self.path(path)).unwrap();
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let full = self.path(path);
        match fs::symlink_metadata(&full) {
            Ok(meta) if meta.is_file() => Some(fs::read(full).unwrap()),
            _ => None,
        }
    }

    pub fn home_id(&self) -> PersistentId {
        let meta = fs::metadata(self.dir.path()).unwrap();
        FileId::unix(meta.dev(), meta.ino()).persistent()
    }

    pub fn put_mode(&self, path: &str, mode: u32) {
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(mode)).unwrap();
    }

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
