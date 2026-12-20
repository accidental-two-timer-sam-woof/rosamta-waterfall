//! The write lock of the platform adapter (SDS §6.7).

#![cfg(any(unix, windows))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::TempHome;
use rosamta_core::diag::{Diagnostics, codes};
use rosamta_core::path::HomePath;
use rosamta_core::ports::{FsErrorKind, FsLockProbe, LockProbe, WriteLock};
use rosamta_platform::DefaultFs;

fn path(rel: &str) -> HomePath {
    HomePath::parse(rel).unwrap()
}

fn lock(fs: &DefaultFs) -> WriteLock {
    WriteLock::acquire(fs, &path(".local/state/rosamta"), &mut Diagnostics::new())
        .unwrap_or_else(|_| panic!("expected the write lock"))
}

#[test]
fn a_link_as_the_state_directory_is_refused() {
    let fx = TempHome::new();
    fx.put_dir("real");
    fx.put_symlink("link", "real");
    let fs = &fx.fs;
    // A link as the state directory is refused too.
    let err = match WriteLock::acquire(fs, &path("link/state"), &mut Diagnostics::new()) {
        Ok(_) => panic!("locked through a link"),
        Err(_) => fs.probe(&path("link/state")).err().unwrap(),
    };
    assert!(
        matches!(err.kind, FsErrorKind::LinkInPath { ref component, .. } if *component == path("link")),
        "{err:?}"
    );
    assert!(!fx.path("real/state").exists());
}

#[test]
fn the_lock_excludes_another_adapter_on_the_same_home() {
    let fx = TempHome::new();
    let other = DefaultFs::open(fx.dir.path(), common::UMASK).unwrap();
    let state = path(".local/state/rosamta");

    let held = lock(&fx.fs);
    #[cfg(unix)]
    {
        assert_eq!(fx.mode(".local/state/rosamta"), 0o700);
        assert_eq!(fx.mode(".local/state/rosamta/lock"), 0o600);
    }
    let mut diags = Diagnostics::new();
    assert!(WriteLock::acquire(&other, &state, &mut diags).is_err());
    assert!(diags.contains(codes::LOCK_BUSY));
    assert!(matches!(other.probe(&state), Ok(LockProbe::HeldByWriter)));
    drop(held);

    let reader = match other.probe(&state) {
        Ok(LockProbe::Free(guard)) => guard,
        _ => panic!("expected a shared lock"),
    };
    let mut diags = Diagnostics::new();
    assert!(WriteLock::acquire(&fx.fs, &state, &mut diags).is_err());
    assert!(diags.contains(codes::LOCK_BUSY));
    drop(reader);
    drop(lock(&other));
    // The lock file stays (§6.7).
    assert!(fx.path(".local/state/rosamta/lock").is_file());
}

#[test]
fn probe_never_creates_the_state_directory() {
    let fx = TempHome::new();
    assert!(matches!(
        fx.fs.probe(&path(".local/state/rosamta")),
        Ok(LockProbe::Absent)
    ));
    assert!(!fx.path(".local").exists());
    fx.put_dir(".local/state/rosamta");
    assert!(matches!(
        fx.fs.probe(&path(".local/state/rosamta")),
        Ok(LockProbe::Absent)
    ));
    assert!(!fx.path(".local/state/rosamta/lock").exists());
}
