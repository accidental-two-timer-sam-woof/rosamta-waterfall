//! Bound operations of the platform adapter beyond the conformance suite.

#![cfg(any(unix, windows))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use common::TempHome;
use rosamta_core::diag::Diagnostics;
use rosamta_core::path::HomePath;
#[cfg(unix)]
use rosamta_core::ports::{Applied, NewMode, SecurityInfo, Source, StagedTemp, StaleWhat};
use rosamta_core::ports::{Content, FsErrorKind, FsObserve, FsOp, Observation, WorkDir, WriteLock};
use rosamta_platform::DefaultFs;

fn path(rel: &str) -> HomePath {
    HomePath::parse(rel).unwrap()
}

fn observe(fx: &TempHome, rel: &str) -> Observation {
    fx.fs
        .inspect(&path(rel), Content::Discard)
        .unwrap()
        .observation
}

fn lock(fs: &DefaultFs) -> WriteLock {
    WriteLock::acquire(fs, &path(".local/state/rosamta"), &mut Diagnostics::new())
        .unwrap_or_else(|_| panic!("expected the write lock"))
}

#[cfg(unix)]
#[test]
fn new_files_get_0666_minus_the_umask() {
    let fx = TempHome::with_umask(0o027);
    fx.put_dir("d");
    let lock = lock(&fx.fs);
    let bound = lock.bind(&fx.fs).unwrap();
    let cases = [
        ("d/default", NewMode::Default, 0o640),
        ("d/declared", NewMode::Declared(0o600), 0o600),
        (
            "d/restored",
            NewMode::Restore(SecurityInfo::unix_mode(0o604)),
            0o604,
        ),
        ("d/keep", NewMode::KeepExisting, 0o640),
    ];
    for (at, mode, want) in cases {
        let seen = observe(&fx, at);
        let temp = StagedTemp::for_tests(bound.raw_temp_name(&path(at)));
        let outcome = bound
            .prepare(FsOp::CreateFile {
                expect: &seen,
                content: Source::Bytes(b"x"),
                mode,
                temp: &temp,
            })
            .and_then(|p| p.execute())
            .and_then(|d| d.confirm())
            .unwrap();
        assert_eq!(fx.mode(at), want, "{at}");
        assert_eq!(outcome.written.unwrap().mode, Some(want), "{at}");
    }

    // Replacing keeps the permissions of the replaced file.
    fx.put_mode("d/declared", 0o640);
    let seen = observe(&fx, "d/declared");
    let temp = StagedTemp::for_tests(bound.raw_temp_name(&path("d/declared")));
    bound
        .prepare(FsOp::ReplaceFile {
            expect: &seen,
            content: Source::Bytes(b"y"),
            mode: NewMode::KeepExisting,
            temp: &temp,
        })
        .and_then(|p| p.execute())
        .and_then(|d| d.confirm())
        .unwrap();
    assert_eq!(fx.mode("d/declared"), 0o640);
    assert_eq!(fx.read("d/declared").as_deref(), Some(&b"y"[..]));
}

#[cfg(unix)]
#[test]
fn confirm_undoes_a_create_when_the_parent_moved() {
    let fx = TempHome::new();
    fx.put_dir("a/d");
    let lock = lock(&fx.fs);
    let bound = lock.bind(&fx.fs).unwrap();
    let seen = observe(&fx, "a/d/new.conf");
    let temp = StagedTemp::for_tests(bound.raw_temp_name(&path("a/d/new.conf")));
    let executed = bound
        .prepare(FsOp::CreateFile {
            expect: &seen,
            content: Source::Bytes(b"x"),
            mode: NewMode::Default,
            temp: &temp,
        })
        .and_then(|p| p.execute())
        .unwrap();
    fx.put_rename("a", "moved");
    fx.put_dir("a/d");
    let err = executed.confirm().unwrap_err();
    assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::PathMoved));
    assert_eq!(err.applied, Applied::Undone);
    assert!(!fx.path("moved/d/new.conf").exists());
    assert!(!fx.path("a/d/new.conf").exists());
}

#[cfg(unix)]
#[test]
fn confirm_undoes_a_replace_and_a_delete_when_the_parent_moved() {
    for delete in [false, true] {
        let fx = TempHome::new();
        fx.put_file("a/app.conf", b"old");
        let lock = lock(&fx.fs);
        let bound = lock.bind(&fx.fs).unwrap();
        let seen = observe(&fx, "a/app.conf");
        let temp = StagedTemp::for_tests(bound.raw_temp_name(&path("a/app.conf")));
        let op = if delete {
            FsOp::DeleteFile {
                expect: &seen,
                temp: &temp,
            }
        } else {
            FsOp::ReplaceFile {
                expect: &seen,
                content: Source::Bytes(b"new"),
                mode: NewMode::KeepExisting,
                temp: &temp,
            }
        };
        let executed = bound.prepare(op).and_then(|p| p.execute()).unwrap();
        fx.put_rename("a", "moved");
        let err = executed.confirm().unwrap_err();
        assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::PathMoved));
        assert_eq!(err.applied, Applied::Undone);
        assert_eq!(fx.read("moved/app.conf").as_deref(), Some(&b"old"[..]));
        assert_eq!(fs::read_dir(fx.path("moved")).unwrap().count(), 1);
    }
}

#[test]
fn remove_tree_keeps_entries_outside_the_listing() {
    let fx = TempHome::new();
    fx.put_file("stage/a/b/file", b"1");
    fx.put_file("stage/top", b"2");
    fx.put_symlink("stage/a/link", "b/file");
    let fs = &fx.fs;
    let listing = fs.list_tree(&path("stage")).unwrap();
    let keys: Vec<_> = listing.entries.keys().map(String::as_str).collect();
    assert_eq!(keys, ["a", "a/b", "a/b/file", "a/link", "top"]);
    assert_eq!(listing.entries["top"].size, 1);
    assert_eq!(listing.root.id(), Some(fx.id("stage")));

    // Unchanged listings compare equal; an in-place edit shows up.
    assert!(
        fs.list_tree(&path("stage"))
            .unwrap()
            .differences(&listing)
            .is_empty()
    );

    // After listing: a new file, and a file replaced by another.
    fx.put_file("stage/a/b/late", b"3");
    // Both files exist before the rename, so the new one cannot get the inode
    // number of the old one (ASM-04).
    fx.put_file("stage/new", b"4");
    fx.put_rename("stage/new", "stage/top");

    let lock = lock(fs);
    let bound = lock.bind(fs).unwrap();
    let seen = observe(&fx, "stage");
    let outcome = bound
        .prepare(FsOp::RemoveTree {
            expect: &seen,
            listing: &listing,
        })
        .and_then(|p| p.execute())
        .and_then(|d| d.confirm())
        .unwrap();
    assert_eq!(outcome.kept, ["a", "a/b", "a/b/late", "top"]);
    assert!(!fx.path("stage/a/b/file").exists());
    assert!(fs::symlink_metadata(fx.path("stage/a/link")).is_err());
    assert_eq!(fx.read("stage/top").as_deref(), Some(&b"4"[..]));

    // With nothing else left, the root goes too.
    let listing = fs.list_tree(&path("stage")).unwrap();
    let seen = observe(&fx, "stage");
    let outcome = bound
        .prepare(FsOp::RemoveTree {
            expect: &seen,
            listing: &listing,
        })
        .and_then(|p| p.execute())
        .and_then(|d| d.confirm())
        .unwrap();
    assert!(outcome.kept.is_empty());
    assert_eq!(outcome.result.kind(), None);
    assert!(!fx.path("stage").exists());
}

#[test]
fn move_dir_never_replaces_and_hold_dir_rechecks() {
    let fx = TempHome::new();
    fx.put_file(".local/share/.src.rosamta-tmp.1.1/f", b"x");
    fx.put_dir(".local/share/taken");
    let fs = &fx.fs;
    let lock = lock(fs);
    let bound = lock.bind(fs).unwrap();

    let staging = observe(&fx, ".local/share/.src.rosamta-tmp.1.1");
    let held = bound.hold_dir(&staging).unwrap();
    #[cfg(unix)]
    assert!(matches!(held.work_dir(), WorkDir::Fd(_)));
    #[cfg(windows)]
    assert!(matches!(held.work_dir(), WorkDir::Path(_)));
    held.recheck().unwrap();

    // On Windows, holding a directory without `FILE_SHARE_DELETE` prevents
    // renaming it while held (ASM-08), so drop `held` before `MoveDir`.
    #[cfg(windows)]
    {
        assert!(
            fs::rename(
                fx.path(".local/share/.src.rosamta-tmp.1.1"),
                fx.path(".local/share/blocked")
            )
            .is_err()
        );
        drop(held);
    }

    let taken = observe(&fx, ".local/share/taken");
    let err = bound
        .prepare(FsOp::MoveDir {
            expect: &staging,
            to: &taken,
        })
        .and_then(|p| p.execute())
        .and_then(|d| d.confirm())
        .unwrap_err();
    assert_eq!(err.kind, FsErrorKind::AlreadyExists);
    assert_eq!(fx.fs.list_dir(&path(".local/share/taken")).unwrap(), []);

    let dest = observe(&fx, ".local/share/src");
    let moved = bound
        .prepare(FsOp::MoveDir {
            expect: &staging,
            to: &dest,
        })
        .and_then(|p| p.execute())
        .and_then(|d| d.confirm())
        .unwrap();
    assert_eq!(moved.result.id(), staging.id());
    assert_eq!(fx.read(".local/share/src/f").as_deref(), Some(&b"x"[..]));
    // On Unix, the held directory moved away from its path (ASM-06).
    #[cfg(unix)]
    assert_eq!(
        held.recheck().unwrap_err().kind,
        FsErrorKind::Stale(StaleWhat::PathMoved)
    );
}

#[test]
fn append_line_creates_a_private_journal() {
    let fx = TempHome::new();
    fx.put_dir("txn/1");
    let lock = lock(&fx.fs);
    let bound = lock.bind(&fx.fs).unwrap();
    bound.append_line(&path("txn/1/journal"), "one").unwrap();
    bound.append_line(&path("txn/1/journal"), "two").unwrap();
    assert_eq!(
        fx.read("txn/1/journal").as_deref(),
        Some(&b"one\ntwo\n"[..])
    );
    #[cfg(unix)]
    assert_eq!(fx.mode("txn/1/journal"), 0o600);
    bound.ensure_private_dir(&path("backups/a/b")).unwrap();
    #[cfg(unix)]
    assert_eq!(fx.mode("backups/a/b"), 0o700);
}
