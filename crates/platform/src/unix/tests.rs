//! Changes made inside `execute`, between the last check and the system
//! call (A18, A19, ASM-07, ASM-17).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rosamta_core::diag::Diagnostics;
use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Applied, Content, FsError, FsErrorKind, FsObserve, FsOp, NewMode, Observation, Source,
    StagedTemp, StaleWhat, WriteLock,
};

use super::UnixFs;
use super::mutate::BEFORE_SWAP;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Home(PathBuf);

impl Home {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("rosamta-platform-unit-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }

    fn join(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn path(rel: &str) -> HomePath {
    HomePath::parse(rel).unwrap()
}

fn observe(fs: &UnixFs, rel: &str) -> Observation {
    fs.inspect(&path(rel), Content::Discard)
        .unwrap()
        .observation
}

/// Sets the hook that runs inside `execute`; cleared on drop.
struct Hook;

impl Hook {
    fn set(hook: impl FnMut() + 'static) -> Self {
        BEFORE_SWAP.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
        Self
    }
}

impl Drop for Hook {
    fn drop(&mut self) {
        BEFORE_SWAP.with(|slot| *slot.borrow_mut() = None);
    }
}

/// Runs a replace or delete of `app.conf` with `change` applied right
/// before the exchange or move-away.
fn run_with(
    home: &Home,
    fs: &UnixFs,
    delete: bool,
    change: impl FnMut() + 'static,
) -> Result<(), FsError> {
    let lock = WriteLock::acquire(fs, &path(".state"), &mut Diagnostics::new())
        .unwrap_or_else(|_| panic!("lock"));
    let bound = lock.bind(fs).unwrap();
    let seen = observe(fs, "app.conf");
    let temp = StagedTemp::for_tests(bound.raw_temp_name(&path("app.conf")));
    let op = if delete {
        FsOp::DeleteFile {
            expect: &seen,
            temp: &temp,
        }
    } else {
        FsOp::ReplaceFile {
            expect: &seen,
            content: Source::Bytes(b"managed"),
            mode: NewMode::KeepExisting,
            temp: &temp,
        }
    };
    let prepared = bound.prepare(op).unwrap();
    let _hook = Hook::set(change);
    let result = prepared.execute().and_then(|done| done.confirm()).map(drop);
    // No temporary file is left behind.
    let left: Vec<_> = fs::read_dir(&home.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".rosamta-tmp."))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    result
}

fn assert_stale(result: Result<(), FsError>, what: StaleWhat) {
    let err = result.expect_err("expected Stale");
    assert_eq!(err.kind, FsErrorKind::Stale(what), "{err:?}");
    assert_eq!(err.applied, Applied::No, "{err:?}");
}

fn setup() -> (Home, UnixFs) {
    let home = Home::new();
    fs::write(home.join("app.conf"), b"seen").unwrap();
    let fs = UnixFs::open(&home.0, 0o022).unwrap();
    (home, fs)
}

fn edit_in_place(file: PathBuf) -> impl FnMut() {
    move || fs::write(&file, b"edited").unwrap()
}

fn swap_in_file(home: &Path) -> impl FnMut() + 'static {
    let (other, target) = (home.join("other"), home.join("app.conf"));
    move || {
        fs::write(&other, b"swapped").unwrap();
        fs::rename(&other, &target).unwrap();
    }
}

fn swap_in_dir(home: &Path) -> impl FnMut() + 'static {
    let target = home.join("app.conf");
    move || {
        fs::remove_file(&target).unwrap();
        fs::create_dir(&target).unwrap();
    }
}

#[test]
fn replace_puts_back_a_file_edited_in_place_before_the_exchange() {
    for delete in [false, true] {
        let (home, fs) = setup();
        let result = run_with(&home, &fs, delete, edit_in_place(home.join("app.conf")));
        assert_stale(result, StaleWhat::Version);
        assert_eq!(fs::read(home.join("app.conf")).unwrap(), b"edited");
    }
}

#[test]
fn replace_puts_back_a_file_swapped_in_before_the_exchange() {
    for delete in [false, true] {
        let (home, fs) = setup();
        let result = run_with(&home, &fs, delete, swap_in_file(&home.0));
        assert_stale(result, StaleWhat::Identity);
        assert_eq!(fs::read(home.join("app.conf")).unwrap(), b"swapped");
    }
}

#[test]
fn replace_puts_back_a_directory_swapped_in_before_the_exchange() {
    for delete in [false, true] {
        let (home, fs) = setup();
        let result = run_with(&home, &fs, delete, swap_in_dir(&home.0));
        assert_stale(result, StaleWhat::Kind);
        assert!(home.join("app.conf").is_dir());
    }
}

#[test]
fn replace_and_delete_succeed_without_interference() {
    let (home, fs) = setup();
    run_with(&home, &fs, false, || {}).unwrap();
    assert_eq!(fs::read(home.join("app.conf")).unwrap(), b"managed");
    run_with(&home, &fs, true, || {}).unwrap();
    assert!(!home.join("app.conf").exists());
}
