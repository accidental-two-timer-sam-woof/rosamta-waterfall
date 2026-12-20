//! Observation through the platform adapter: walks, kinds, and location keys.

#![cfg(any(unix, windows))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use common::{TempDir, TempHome};
use rosamta_core::path::HomePath;
use rosamta_core::ports::{Content, EntryKind, FsErrorKind, FsObserve, Observation, Relation};
use rosamta_platform::{DefaultFs, HomeReason};

fn path(rel: &str) -> HomePath {
    HomePath::parse(rel).unwrap()
}

fn observe(fx: &TempHome, rel: &str) -> Observation {
    fx.fs
        .inspect(&path(rel), Content::Discard)
        .unwrap()
        .observation
}

#[test]
fn every_walk_rejects_a_link_in_the_path() {
    let fx = TempHome::new();
    fx.put_file("real/sub/a.conf", b"x");
    fx.put_symlink("link", "real");
    let link_in_path = |kind: FsErrorKind| match kind {
        FsErrorKind::LinkInPath {
            component,
            points_to,
        } => {
            assert_eq!(component, path("link"));
            assert_eq!(points_to.as_deref(), Some("real"));
        }
        other => panic!("expected LinkInPath, got {other:?}"),
    };
    let fs = &fx.fs;
    for at in ["link/a.conf", "link/sub/a.conf", "link/sub/missing"] {
        link_in_path(fs.inspect(&path(at), Content::Discard).unwrap_err().kind);
        link_in_path(fs.location_key(&path(at)).unwrap_err().kind);
    }
    link_in_path(fs.list_dir(&path("link/sub")).unwrap_err().kind);
    link_in_path(fs.list_dir(&path("link")).unwrap_err().kind);
    link_in_path(fs.list_tree(&path("link")).unwrap_err().kind);
    link_in_path(fs.case_sensitive(&path("link")).unwrap_err().kind);
    link_in_path(
        fs.prepare_read(&path("link/sub/a.conf"), 10)
            .err()
            .unwrap()
            .kind,
    );
}

#[test]
fn observations_report_kinds_blockers_and_versions() {
    let fx = TempHome::new();
    fx.put_file("dir/file", b"content");
    fx.put_symlink("dir/link", "file");
    let fs = &fx.fs;

    let file = observe(&fx, "dir/file");
    assert_eq!(file.kind(), Some(EntryKind::Regular));
    assert_eq!(file.parents, vec![fx.id("dir")]);
    assert_eq!(file.id(), Some(fx.id("dir/file")));
    let version = file.version().unwrap();
    #[cfg(unix)]
    assert_eq!(version.mode, Some(0o644));
    #[cfg(windows)]
    assert_eq!(version.mode, None);
    assert_eq!(
        version.sha256,
        rosamta_core::ports::Sha256::digest(b"content")
    );

    // Links are observed, not followed or opened.
    let link = observe(&fx, "dir/link");
    assert_eq!(link.kind(), Some(EntryKind::Symlink));
    assert_eq!(link.version(), None);

    // A regular file among the parents blocks the path.
    let blocked = observe(&fx, "dir/file/below/x");
    assert_eq!(blocked.kind(), None);
    assert_eq!(blocked.parents, vec![fx.id("dir")]);
    assert!(matches!(
        blocked.entry,
        rosamta_core::ports::EntryState::Missing {
            blocker: Some((ref at, EntryKind::Regular))
        } if *at == path("dir/file")
    ));

    // Content::Keep enforces its limit.
    let kept = fs
        .inspect(&path("dir/file"), Content::Keep { max_bytes: 7 })
        .unwrap();
    assert_eq!(kept.content.as_deref(), Some(&b"content"[..]));
    let err = fs
        .inspect(&path("dir/file"), Content::Keep { max_bytes: 6 })
        .unwrap_err();
    assert_eq!(err.kind, FsErrorKind::TooLarge { limit: 6, size: 7 });
    let err = fs.read_file(&path("dir/file"), 3).unwrap_err();
    assert_eq!(err.kind, FsErrorKind::TooLarge { limit: 3, size: 7 });
    let err = fs.read_file(&path("dir/link"), 30).unwrap_err();
    assert_eq!(err.kind, FsErrorKind::NotRegular(EntryKind::Symlink));

    let entries = fs.list_dir(&path("dir")).unwrap();
    let names: Vec<_> = entries.iter().map(|e| (e.name.as_str(), e.kind)).collect();
    assert_eq!(
        names,
        [("file", EntryKind::Regular), ("link", EntryKind::Symlink)]
    );
    assert_eq!(fs.home_id().unwrap().persistent(), fx.home_id(), "home_id");
}

#[cfg(unix)]
#[test]
fn a_fifo_is_observed_without_blocking() {
    let fx = TempHome::new();
    let fifo = fx.path("pipe");
    let status = std::process::Command::new("mkfifo").arg(&fifo).status();
    if !status.is_ok_and(|s| s.success()) {
        eprintln!("mkfifo unavailable; skipping");
        return;
    }
    let seen = observe(&fx, "pipe");
    assert_eq!(
        seen.kind(),
        Some(EntryKind::Other(rosamta_core::ports::OtherKind::Fifo))
    );
    let err = fx.fs.read_file(&path("pipe"), 10).unwrap_err();
    assert!(matches!(err.kind, FsErrorKind::NotRegular(_)), "{err:?}");
}

#[test]
fn location_keys_compare_existing_identities() {
    let fx = TempHome::new();
    fx.put_file(".config/app.conf", b"x");
    let fs = &fx.fs;
    let key = |rel: &str| fs.location_key(&path(rel)).unwrap();
    assert_eq!(
        key(".config/app.conf").relation(&key(".config/app.conf")),
        Relation::Same
    );
    assert_eq!(
        key(".config").relation(&key(".config/new/x")),
        Relation::Ancestor
    );
    assert_eq!(
        key(".config/new/x").relation(&key(".config/new")),
        Relation::Descendant
    );
    // Linux directories are case-sensitive unless they have the casefold
    // attribute.
    if cfg!(target_os = "linux") {
        assert!(fs.case_sensitive(&path(".config")).unwrap());
        assert_eq!(
            key(".config/New").relation(&key(".config/new")),
            Relation::Unrelated
        );
    }
    // Windows directories are case-insensitive by default (§6.8).
    if cfg!(windows) {
        assert!(!fs.case_sensitive(&path(".config")).unwrap());
        assert_eq!(
            key(".config/New").relation(&key(".config/new")),
            Relation::Same
        );
    }
    assert_eq!(
        fs.case_sensitive(&path(".config/app.conf"))
            .unwrap_err()
            .kind,
        FsErrorKind::NotRegular(EntryKind::Regular)
    );
}

#[test]
fn unsafe_homes_are_rejected() {
    let dir = TempDir::new();
    let reason = |home: &std::path::Path| DefaultFs::open(home, 0o022).unwrap_err().reason;

    #[cfg(unix)]
    {
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(
            reason(dir.path()),
            HomeReason::Rejected(rosamta_core::host::HomeError::WorldWritable)
        ));
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    }
    assert!(matches!(
        reason(&dir.path().join("missing")),
        HomeReason::NotFound
    ));
    fs::write(dir.path().join("file"), b"").unwrap();
    assert!(matches!(
        reason(&dir.path().join("file")),
        HomeReason::NotDirectory
    ));
    let root = if cfg!(windows) {
        std::path::Path::new(r"C:\")
    } else {
        std::path::Path::new("/")
    };
    assert!(matches!(reason(root), HomeReason::Rejected(_)));
    assert!(DefaultFs::open(dir.path(), 0o022).is_ok());
}
