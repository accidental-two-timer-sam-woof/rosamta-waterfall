//! A generic conformance suite for filesystem adapters (SDS §4.10, §6.3).
//!
//! Each check takes a factory that returns a fresh [`Fixture`]: an adapter
//! that implements `FsMutate`, `FsLockAcquire`, and `FsLockProbe`, plus a
//! way to change the tree behind the adapter's back, like another program
//! would. Run [`run_all`] or the single checks from a `#[test]`; a failed
//! check panics.

use rosamta_core::diag::{Diagnostics, codes};
use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    Applied, Content, EntryKind, FsError, FsErrorKind, FsLockAcquire, FsLockProbe, FsMutate,
    FsObserve, FsOp, LockProbe, NewMode, Observation, OpOutcome, PersistentId, Sha256, Source,
    StagedTemp, StaleWhat, WriteLock,
};

use crate::MemFs;

/// The state directory the checks lock.
pub const STATE_DIR: &str = ".local/state/rosamta";

/// An adapter under test and direct access to the same tree.
pub trait Fixture {
    type Fs: FsMutate + FsLockAcquire + FsLockProbe;

    fn fs(&self) -> &Self::Fs;

    /// Creates or overwrites a regular file, creating missing parents.
    fn put_file(&self, path: &str, bytes: &[u8]);

    /// Creates a directory and its missing parents.
    fn put_dir(&self, path: &str);

    /// Creates a symbolic link at `path` pointing to `target`.
    fn put_symlink(&self, path: &str, target: &str);

    /// The bytes of a regular file; `None` when it is missing or not a
    /// regular file.
    fn read(&self, path: &str) -> Option<Vec<u8>>;

    /// The identity of home itself.
    fn home_id(&self) -> PersistentId;

    /// Changes the mode of an existing entry in place, keeping its
    /// identity.
    fn put_mode(&self, path: &str, mode: u32);

    /// The target of a symbolic link; `None` when it is missing or not a
    /// link.
    fn read_link(&self, path: &str) -> Option<String>;

    /// Moves an entry to a new name in place, keeping its identity.
    fn put_rename(&self, from: &str, to: &str);
}

impl Fixture for MemFs {
    type Fs = MemFs;

    fn fs(&self) -> &MemFs {
        self
    }

    fn put_file(&self, path: &str, bytes: &[u8]) {
        self.write_file(path, bytes);
    }

    fn put_dir(&self, path: &str) {
        self.mkdir(path);
    }

    fn put_symlink(&self, path: &str, target: &str) {
        self.symlink(path, target);
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        MemFs::read(self, path)
    }

    fn home_id(&self) -> PersistentId {
        MemFs::home_id(self)
    }

    fn put_mode(&self, path: &str, mode: u32) {
        self.chmod(path, mode);
    }

    fn read_link(&self, path: &str) -> Option<String> {
        MemFs::read_link(self, path)
    }

    fn put_rename(&self, from: &str, to: &str) {
        self.rename(from, to);
    }
}

/// Runs every check.
pub fn run_all<F: Fixture>(make: impl Fn() -> F) {
    create_file_never_overwrites(&make);
    replace_file_checks_the_observation(&make);
    delete_file_checks_the_observation(&make);
    links_in_the_path_are_rejected(&make);
    create_dir_and_remove_only_empty_dirs(&make);
    exclusive_and_shared_locks_exclude_each_other(&make);
    bind_rejects_a_lock_from_another_instance(&make);
    remove_temp_checks_dir_name_and_kind(&make);
    remove_temp_in_the_home_root(&make);
    remove_temp_treats_a_missing_parent_as_done(&make);
    read_checks_the_prepare_observation(&make);
    confirm_checks_content_and_mode(&make);
    symlink_takeover_and_restore(&make);
    capture_checks_the_destination_parent(&make);
}

fn path(text: &str) -> HomePath {
    HomePath::parse(text).unwrap_or_else(|e| panic!("{text:?}: {e}"))
}

fn observe<F: Fixture>(fx: &F, at: &str) -> Observation {
    fx.fs()
        .inspect(&path(at), Content::Discard)
        .unwrap_or_else(|e| panic!("inspect {at}: {e}"))
        .observation
}

fn lock<F: Fixture>(fx: &F) -> WriteLock {
    WriteLock::acquire(fx.fs(), &path(STATE_DIR), &mut Diagnostics::new())
        .unwrap_or_else(|_| panic!("expected to take the write lock"))
}

fn run(bound: &rosamta_core::ports::BoundFs<'_>, op: FsOp<'_>) -> Result<OpOutcome, FsError> {
    bound.prepare(op)?.execute()?.confirm()
}

fn temp_for(bound: &rosamta_core::ports::BoundFs<'_>, at: &str) -> StagedTemp {
    StagedTemp::for_tests(bound.raw_temp_name(&path(at)))
}

fn create_op<'a>(expect: &'a Observation, bytes: &'a [u8], temp: &'a StagedTemp) -> FsOp<'a> {
    FsOp::CreateFile {
        expect,
        content: Source::Bytes(bytes),
        mode: NewMode::Default,
        temp,
    }
}

fn replace_op<'a>(expect: &'a Observation, bytes: &'a [u8], temp: &'a StagedTemp) -> FsOp<'a> {
    FsOp::ReplaceFile {
        expect,
        content: Source::Bytes(bytes),
        mode: NewMode::KeepExisting,
        temp,
    }
}

fn is_stale(error: &FsError) -> bool {
    matches!(error.kind, FsErrorKind::Stale(_))
}

/// Create writes a new file and never replaces one that appeared after the
/// observation, whether before `prepare` or between `prepare` and
/// `execute`.
pub fn create_file_never_overwrites<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_dir(".config");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));

    let seen = observe(&fx, ".config/new.conf");
    assert_eq!(seen.kind(), None);
    let temp = temp_for(&bound, ".config/new.conf");
    let outcome =
        run(&bound, create_op(&seen, b"one", &temp)).unwrap_or_else(|e| panic!("create: {e}"));
    assert_eq!(fx.read(".config/new.conf").as_deref(), Some(&b"one"[..]));
    assert_eq!(
        outcome.written.map(|v| v.sha256),
        Some(Sha256::digest(b"one"))
    );
    assert_eq!(outcome.result.kind(), Some(EntryKind::Regular));

    // The file now exists, so the old "missing" observation is stale.
    let err =
        run(&bound, create_op(&seen, b"one", &temp)).expect_err("create over an existing file");
    assert!(
        is_stale(&err) || err.kind == FsErrorKind::AlreadyExists,
        "{err:?}"
    );
    assert_eq!(fx.read(".config/new.conf").as_deref(), Some(&b"one"[..]));

    // Another program creates the file between prepare and execute.
    let seen = observe(&fx, ".config/late.conf");
    let temp = temp_for(&bound, ".config/late.conf");
    let prepared = bound
        .prepare(create_op(&seen, b"mine", &temp))
        .unwrap_or_else(|e| panic!("prepare: {e}"));
    fx.put_file(".config/late.conf", b"theirs");
    let err = prepared
        .execute()
        .and_then(|done| done.confirm())
        .expect_err("create over a file created after prepare");
    assert!(
        is_stale(&err) || err.kind == FsErrorKind::AlreadyExists,
        "{err:?}"
    );
    assert_eq!(
        fx.read(".config/late.conf").as_deref(),
        Some(&b"theirs"[..])
    );
}

/// Replace writes over the observed version only.
pub fn replace_file_checks_the_observation<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_file(".config/app.conf", b"old");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));
    let temp = temp_for(&bound, ".config/app.conf");

    let seen = observe(&fx, ".config/app.conf");
    let outcome =
        run(&bound, replace_op(&seen, b"new", &temp)).unwrap_or_else(|e| panic!("replace: {e}"));
    assert_eq!(fx.read(".config/app.conf").as_deref(), Some(&b"new"[..]));
    assert_eq!(
        outcome.written.map(|v| v.sha256),
        Some(Sha256::digest(b"new"))
    );

    // Edited after the observation: Stale, and the edit stays.
    let seen = observe(&fx, ".config/app.conf");
    fx.put_file(".config/app.conf", b"edited");
    let err = run(&bound, replace_op(&seen, b"new", &temp)).expect_err("replace a changed file");
    assert!(is_stale(&err), "{err:?}");
    assert_eq!(fx.read(".config/app.conf").as_deref(), Some(&b"edited"[..]));

    // Edited between prepare and execute.
    let seen = observe(&fx, ".config/app.conf");
    let prepared = bound
        .prepare(replace_op(&seen, b"new", &temp))
        .unwrap_or_else(|e| panic!("prepare: {e}"));
    fx.put_file(".config/app.conf", b"edited again");
    let err = prepared
        .execute()
        .and_then(|done| done.confirm())
        .expect_err("replace a file changed after prepare");
    assert!(is_stale(&err), "{err:?}");
    assert_eq!(
        fx.read(".config/app.conf").as_deref(),
        Some(&b"edited again"[..])
    );
}

/// Delete removes the observed version only.
pub fn delete_file_checks_the_observation<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_file("old.conf", b"v1");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));
    let temp = temp_for(&bound, "old.conf");

    let seen = observe(&fx, "old.conf");
    fx.put_file("old.conf", b"v2");
    let err = run(
        &bound,
        FsOp::DeleteFile {
            expect: &seen,
            temp: &temp,
        },
    )
    .expect_err("delete a changed file");
    assert!(is_stale(&err), "{err:?}");
    assert_eq!(fx.read("old.conf").as_deref(), Some(&b"v2"[..]));

    let seen = observe(&fx, "old.conf");
    let outcome = run(
        &bound,
        FsOp::DeleteFile {
            expect: &seen,
            temp: &temp,
        },
    )
    .unwrap_or_else(|e| panic!("delete: {e}"));
    assert_eq!(outcome.result.kind(), None);
    assert_eq!(fx.read("old.conf"), None);
    assert_eq!(observe(&fx, "old.conf").kind(), None);
}

/// A link among the parent directories fails with `LinkInPath`; the link
/// itself can be observed.
pub fn links_in_the_path_are_rejected<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_file("real/a.conf", b"x");
    fx.put_symlink("link", "real");
    let fs = fx.fs();
    let through = path("link/a.conf");

    let link_in_path = |err: FsError| {
        assert!(
            matches!(err.kind, FsErrorKind::LinkInPath { ref component, .. } if *component == path("link")),
            "{err:?}"
        );
    };
    link_in_path(
        fs.inspect(&through, Content::Discard)
            .expect_err("inspect through a link"),
    );
    link_in_path(
        fs.read_file(&through, 1024)
            .expect_err("read through a link"),
    );
    assert_eq!(observe(&fx, "link").kind(), Some(EntryKind::Symlink));

    let lock = lock(&fx);
    let bound = lock.bind(fs).unwrap_or_else(|e| panic!("bind: {e}"));
    link_in_path(
        bound
            .append_line(&path("link/journal"), "x")
            .expect_err("append through a link"),
    );
    assert_eq!(fx.read("real/journal"), None);
}

/// `CreateDir` creates a directory whose identity can bind children, and
/// `RemoveDir` removes only empty directories.
pub fn create_dir_and_remove_only_empty_dirs<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_dir("parent");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));

    let seen = observe(&fx, "parent/dir");
    let created = run(
        &bound,
        FsOp::CreateDir {
            expect: &seen,
            private: false,
        },
    )
    .unwrap_or_else(|e| panic!("create dir: {e}"));
    assert_eq!(created.result.kind(), Some(EntryKind::Directory));

    // A child observation derived from the new directory's identity.
    let child = Observation::under(&created.result, "file").expect("a directory result");
    let temp = temp_for(&bound, "parent/dir/file");
    run(&bound, create_op(&child, b"x", &temp))
        .unwrap_or_else(|e| panic!("create in the new dir: {e}"));

    let dir = observe(&fx, "parent/dir");
    let err = run(&bound, FsOp::RemoveDir { expect: &dir }).expect_err("remove a non-empty dir");
    assert!(!is_stale(&err), "{err:?}");
    assert_eq!(fx.read("parent/dir/file").as_deref(), Some(&b"x"[..]));

    let file = observe(&fx, "parent/dir/file");
    run(
        &bound,
        FsOp::DeleteFile {
            expect: &file,
            temp: &temp,
        },
    )
    .unwrap_or_else(|e| panic!("delete: {e}"));
    let dir = observe(&fx, "parent/dir");
    run(&bound, FsOp::RemoveDir { expect: &dir }).unwrap_or_else(|e| panic!("remove dir: {e}"));
    assert_eq!(observe(&fx, "parent/dir").kind(), None);
}

/// The exclusive lock excludes a second writer and readers; a shared guard
/// from `probe` excludes writers; dropping either releases it.
pub fn exclusive_and_shared_locks_exclude_each_other<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    let fs = fx.fs();
    let state = path(STATE_DIR);
    let busy = || {
        let mut diags = Diagnostics::new();
        assert!(WriteLock::acquire(fs, &state, &mut diags).is_err());
        assert!(diags.contains(codes::LOCK_BUSY));
    };

    assert!(matches!(fs.probe(&state), Ok(LockProbe::Absent)));
    let first = lock(&fx);
    assert!(matches!(fs.probe(&state), Ok(LockProbe::HeldByWriter)));
    busy();
    drop(first);

    let guard = match fs.probe(&state) {
        Ok(LockProbe::Free(guard)) => guard,
        _ => panic!("expected LockProbe::Free after the writer released"),
    };
    busy();
    drop(guard);
    drop(lock(&fx));
}

/// A lock binds only to the adapter instance that took it.
pub fn bind_rejects_a_lock_from_another_instance<F: Fixture>(make: impl Fn() -> F) {
    let a = make();
    let b = make();
    let lock = lock(&a);
    let err = match lock.bind(b.fs()) {
        Ok(_) => panic!("expected ForeignLock"),
        Err(e) => e,
    };
    assert_eq!(err.kind, FsErrorKind::ForeignLock);
    assert!(lock.bind(a.fs()).is_ok());
}

/// `remove_temp` checks the directory identity, the name format, and the
/// kind, and treats a missing name as done.
pub fn remove_temp_checks_dir_name_and_kind<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_dir("d");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));
    let dir = path("d");
    let dir_id = observe(&fx, "d").id().expect("d exists").persistent();
    let temp = bound.raw_temp_name(&path("d/f"));
    let name = temp.file_name().to_owned();
    fx.put_file(temp.as_str(), b"t");

    let other = PersistentId {
        volume: dir_id.volume,
        file: dir_id.file.wrapping_add(1_000_003),
    };
    let err = bound
        .remove_temp(Some(&dir), &other, &name)
        .expect_err("wrong directory identity");
    assert!(is_stale(&err), "{err:?}");
    assert!(fx.read(temp.as_str()).is_some());

    fx.put_file("d/plain", b"p");
    let err = bound
        .remove_temp(Some(&dir), &dir_id, "plain")
        .expect_err("not a temporary name");
    assert_eq!(err.kind, FsErrorKind::NotTempName);
    assert!(fx.read("d/plain").is_some());

    fx.put_dir("d/.x.rosamta-tmp.1.2");
    let err = bound
        .remove_temp(Some(&dir), &dir_id, ".x.rosamta-tmp.1.2")
        .expect_err("a directory");
    assert_eq!(err.kind, FsErrorKind::NotRegular(EntryKind::Directory));
    fx.put_symlink("d/.y.rosamta-tmp.1", "plain");
    let err = bound
        .remove_temp(Some(&dir), &dir_id, ".y.rosamta-tmp.1")
        .expect_err("a link");
    assert_eq!(err.kind, FsErrorKind::NotRegular(EntryKind::Symlink));
    assert!(fx.read("d/plain").is_some());

    bound
        .remove_temp(Some(&dir), &dir_id, &name)
        .unwrap_or_else(|e| panic!("remove_temp: {e}"));
    assert_eq!(fx.read(temp.as_str()), None);
    bound
        .remove_temp(Some(&dir), &dir_id, &name)
        .unwrap_or_else(|e| panic!("remove_temp again: {e}"));
}

/// `remove_temp` treats a missing `parent` or ancestor as done (§4.10),
/// but a different directory at the same path is still `Stale(Parent)`.
pub fn remove_temp_treats_a_missing_parent_as_done<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_dir("a/d");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));
    let dir = path("a/d");
    let dir_id = observe(&fx, "a/d").id().expect("a/d exists").persistent();
    let temp = bound.raw_temp_name(&path("a/d/f"));
    let name = temp.file_name().to_owned();
    fx.put_file(temp.as_str(), b"t");

    fx.put_rename("a/d", "a/moved");
    bound
        .remove_temp(Some(&dir), &dir_id, &name)
        .unwrap_or_else(|e| panic!("remove_temp with a missing parent: {e}"));
    let moved = format!("a/moved/{name}");
    assert!(
        fx.read(&moved).is_some(),
        "a moved directory keeps its files"
    );

    fx.put_rename("a", "a2");
    bound
        .remove_temp(Some(&dir), &dir_id, &name)
        .unwrap_or_else(|e| panic!("remove_temp with a missing ancestor: {e}"));

    fx.put_file("a", b"x");
    let err = bound
        .remove_temp(Some(&dir), &dir_id, &name)
        .expect_err("an ancestor that is a file is not missing");
    assert!(
        matches!(err.kind, FsErrorKind::NotRegular(EntryKind::Regular)),
        "{err:?}"
    );
    fx.put_rename("a", "a3");

    fx.put_dir("a/d");
    let err = bound
        .remove_temp(Some(&dir), &dir_id, &name)
        .expect_err("a different directory at the same path");
    assert!(is_stale(&err), "{err:?}");
}

/// A temporary file directly in home (`parent` is `None`) is checked
/// against the identity of home itself.
pub fn remove_temp_in_the_home_root<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_file(".gitconfig", b"[user]");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));
    let home_id = fx.home_id();
    let reported = fx.fs().home_id().unwrap_or_else(|e| panic!("home_id: {e}"));
    assert_eq!(reported.persistent(), home_id, "FsObserve::home_id");
    let temp = bound.raw_temp_name(&path(".gitconfig"));
    assert_eq!(temp.parent(), None, "{temp}");
    let name = temp.file_name().to_owned();
    fx.put_file(temp.as_str(), b"t");

    let other = PersistentId {
        volume: home_id.volume,
        file: home_id.file.wrapping_add(1_000_003),
    };
    let err = bound
        .remove_temp(None, &other, &name)
        .expect_err("wrong home identity");
    assert!(is_stale(&err), "{err:?}");
    assert!(fx.read(temp.as_str()).is_some());

    let err = bound
        .remove_temp(None, &home_id, ".gitconfig")
        .expect_err("not a temporary name");
    assert_eq!(err.kind, FsErrorKind::NotTempName);
    assert_eq!(fx.read(".gitconfig").as_deref(), Some(&b"[user]"[..]));

    bound
        .remove_temp(None, &home_id, &name)
        .unwrap_or_else(|e| panic!("remove_temp in home: {e}"));
    assert_eq!(fx.read(temp.as_str()), None);
    assert_eq!(fx.read(".gitconfig").as_deref(), Some(&b"[user]"[..]));
    bound
        .remove_temp(None, &home_id, &name)
        .unwrap_or_else(|e| panic!("remove_temp in home again: {e}"));
}

/// `prepare_read` keeps its observation: a file edited between `prepare`
/// and `execute` fails with `Stale` instead of returning the new content,
/// and one edited between `execute` and `confirm` fails in `confirm`.
pub fn read_checks_the_prepare_observation<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_file(".config/app.conf", b"seen");
    let fs = fx.fs();
    let at = path(".config/app.conf");

    let prepared = fs
        .prepare_read(&at, 1024)
        .unwrap_or_else(|e| panic!("prepare_read: {e}"));
    fx.put_file(".config/app.conf", b"edited");
    let err = prepared
        .execute()
        .err()
        .expect("read a file edited after prepare");
    assert!(is_stale(&err), "{err:?}");

    let prepared = fs
        .prepare_read(&at, 1024)
        .unwrap_or_else(|e| panic!("prepare_read: {e}"));
    fx.put_mode(".config/app.conf", 0o600);
    let err = prepared
        .execute()
        .err()
        .expect("read a file whose mode changed after prepare");
    assert!(is_stale(&err), "{err:?}");

    let executed = fs
        .prepare_read(&at, 1024)
        .and_then(|p| p.execute())
        .unwrap_or_else(|e| panic!("read: {e}"));
    fx.put_file(".config/app.conf", b"edited again");
    let err = executed
        .confirm()
        .expect_err("confirm a read of a file edited after execute");
    assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::UnexpectedResult));

    let (bytes, seen) = fs
        .read_file(&at, 1024)
        .unwrap_or_else(|e| panic!("read_file: {e}"));
    assert_eq!(bytes, b"edited again");
    assert_eq!(
        seen.version().map(|v| v.sha256),
        Some(Sha256::digest(b"edited again"))
    );
}

/// `confirm` checks the identity and, for a regular file, the version: an
/// in-place edit of the content or the mode between `execute` and
/// `confirm` keeps the identity but fails with `UnexpectedResult`, and
/// `confirm` leaves the edit alone.
pub fn confirm_checks_content_and_mode<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_file(".config/app.conf", b"old");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));
    let temp = temp_for(&bound, ".config/app.conf");

    let seen = observe(&fx, ".config/app.conf");
    let executed = bound
        .prepare(replace_op(&seen, b"new", &temp))
        .and_then(|p| p.execute())
        .unwrap_or_else(|e| panic!("replace: {e}"));
    let written = observe(&fx, ".config/app.conf");
    fx.put_file(".config/app.conf", b"edited in place");
    assert_eq!(observe(&fx, ".config/app.conf").id(), written.id());
    let err = executed
        .confirm()
        .expect_err("confirm after an in-place edit");
    assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::UnexpectedResult));
    assert_eq!(err.applied, Applied::Yes);
    assert_eq!(
        fx.read(".config/app.conf").as_deref(),
        Some(&b"edited in place"[..])
    );

    let seen = observe(&fx, ".config/app.conf");
    let executed = bound
        .prepare(replace_op(&seen, b"newer", &temp))
        .and_then(|p| p.execute())
        .unwrap_or_else(|e| panic!("replace: {e}"));
    let written = observe(&fx, ".config/app.conf");
    fx.put_mode(".config/app.conf", 0o600);
    assert_eq!(observe(&fx, ".config/app.conf").id(), written.id());
    let err = executed.confirm().expect_err("confirm after a mode change");
    assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::UnexpectedResult));
    assert_eq!(fx.read(".config/app.conf").as_deref(), Some(&b"newer"[..]));

    let seen = observe(&fx, ".config/app.conf");
    let executed = bound
        .prepare(FsOp::SetMode {
            expect: &seen,
            mode: 0o640,
        })
        .and_then(|p| p.execute())
        .unwrap_or_else(|e| panic!("set mode: {e}"));
    fx.put_mode(".config/app.conf", 0o644);
    let err = executed
        .confirm()
        .expect_err("confirm a mode changed again");
    assert_eq!(err.kind, FsErrorKind::Stale(StaleWhat::UnexpectedResult));
}

/// Taking over a link (§4.14): `Backup` hard-links the link itself,
/// `ReplaceFile` replaces the link with a regular file, and `RestoreLink`
/// puts the same link back. `ReplaceFile` still refuses a directory.
pub fn symlink_takeover_and_restore<F: Fixture>(make: impl Fn() -> F) {
    let fx = make();
    fx.put_file("dotfiles/app.conf", b"theirs");
    fx.put_symlink(".config/app.conf", "../dotfiles/app.conf");
    fx.put_dir(".local/state/rosamta/backup");
    fx.put_dir(".config/dir");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));

    let link = observe(&fx, ".config/app.conf");
    assert_eq!(link.kind(), Some(EntryKind::Symlink));
    let into = path(".local/state/rosamta/backup/app.conf");
    let backup = run(
        &bound,
        FsOp::Backup {
            expect: &link,
            into: &into,
            copy: false,
        },
    )
    .unwrap_or_else(|e| panic!("backup: {e}"))
    .captured
    .expect("Backup reports the copy");
    assert!(backup.linked);
    assert_eq!(backup.copy.kind(), Some(EntryKind::Symlink));
    assert_eq!(backup.copy.id(), link.id());

    let temp = temp_for(&bound, ".config/app.conf");
    let link = observe(&fx, ".config/app.conf");
    let replaced = run(
        &bound,
        FsOp::ReplaceFile {
            expect: &link,
            content: Source::Bytes(b"managed"),
            mode: NewMode::KeepExisting,
            temp: &temp,
        },
    )
    .unwrap_or_else(|e| panic!("replace a link: {e}"));
    assert_eq!(replaced.result.kind(), Some(EntryKind::Regular));
    assert_eq!(
        fx.read(".config/app.conf").as_deref(),
        Some(&b"managed"[..])
    );
    assert_eq!(fx.read_link(".config/app.conf"), None);
    assert_eq!(
        fx.read_link(into.as_str()).as_deref(),
        Some("../dotfiles/app.conf")
    );
    assert_eq!(
        fx.read("dotfiles/app.conf").as_deref(),
        Some(&b"theirs"[..])
    );

    let backup_now = observe(&fx, into.as_str());
    let file = observe(&fx, ".config/app.conf");
    let restored = run(
        &bound,
        FsOp::RestoreLink {
            backup: &backup_now,
            expect: &file,
        },
    )
    .unwrap_or_else(|e| panic!("restore the link: {e}"));
    assert_eq!(restored.result.kind(), Some(EntryKind::Symlink));
    assert_eq!(restored.result.id(), backup.copy.id());
    assert_eq!(
        fx.read_link(".config/app.conf").as_deref(),
        Some("../dotfiles/app.conf")
    );
    assert_eq!(observe(&fx, into.as_str()).kind(), None);
    assert_eq!(
        fx.read("dotfiles/app.conf").as_deref(),
        Some(&b"theirs"[..])
    );

    let dir = observe(&fx, ".config/dir");
    let temp = temp_for(&bound, ".config/dir");
    let err = run(&bound, replace_op(&dir, b"x", &temp)).expect_err("replace a directory");
    assert_eq!(err.kind, FsErrorKind::NotRegular(EntryKind::Directory));
    assert_eq!(
        observe(&fx, ".config/dir").kind(),
        Some(EntryKind::Directory)
    );
}

/// At `BeforeCapture`, the directory a snapshot or backup goes into is
/// moved away and an empty one takes its place. `Capture` and `Backup`
/// (a copy, or a hard link to a link) report `Stale(Parent)` without
/// writing into either directory.
pub fn capture_checks_the_destination_parent<F: Fixture>(make: impl Fn() -> F) {
    // (the directory to swap, the destination under it)
    let swaps = [
        ("snap", "snap/app.conf"),
        ("snap", "snap/a/app.conf"),
        ("snap/a", "snap/a/app.conf"),
    ];
    for (swap, dest) in swaps {
        for kind in ["capture", "backup-copy", "backup-link"] {
            let fx = make();
            fx.put_file(".config/app.conf", b"ours");
            fx.put_file("dotfiles/app.conf", b"theirs");
            fx.put_symlink(".config/link.conf", "../dotfiles/app.conf");
            fx.put_dir(dest.rsplit_once('/').map_or("", |(dir, _)| dir));
            let lock = lock(&fx);
            let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));

            let source = if kind == "backup-link" {
                ".config/link.conf"
            } else {
                ".config/app.conf"
            };
            let seen = observe(&fx, source);
            let into = path(dest);
            let op = match kind {
                "capture" => FsOp::Capture {
                    expect: &seen,
                    into: &into,
                },
                _ => FsOp::Backup {
                    expect: &seen,
                    into: &into,
                    copy: kind == "backup-copy",
                },
            };
            let prepared = bound
                .prepare(op)
                .unwrap_or_else(|e| panic!("{kind} into {dest}: prepare: {e}"));
            let moved = format!("{swap}-moved");
            fx.put_rename(swap, &moved);
            fx.put_dir(dest.rsplit_once('/').map_or("", |(dir, _)| dir));
            let err = match prepared.execute() {
                Ok(_) => panic!("{kind} into {dest} after moving {swap}: expected Stale"),
                Err(err) => err,
            };
            assert!(
                matches!(err.kind, FsErrorKind::Stale(StaleWhat::Parent { .. })),
                "{kind} into {dest} after moving {swap}: {err}"
            );
            assert_eq!(err.applied, Applied::No, "{kind} into {dest}");
            let old_dest = format!("{moved}{}", &dest[swap.len()..]);
            for left in [dest, old_dest.as_str()] {
                assert_eq!(
                    observe(&fx, left).kind(),
                    None,
                    "{kind} into {dest}: {left} was written"
                );
            }
            assert_eq!(fx.read(".config/app.conf").as_deref(), Some(&b"ours"[..]));
            assert_eq!(
                fx.read_link(".config/link.conf").as_deref(),
                Some("../dotfiles/app.conf")
            );
        }
    }

    // The destination is checked in `prepare` too.
    let fx = make();
    fx.put_file(".config/app.conf", b"ours");
    fx.put_file("snap/app.conf", b"old");
    fx.put_symlink("link", "snap");
    let lock = lock(&fx);
    let bound = lock.bind(fx.fs()).unwrap_or_else(|e| panic!("bind: {e}"));
    let seen = observe(&fx, ".config/app.conf");
    let prepare_err = |into: &str| {
        let into = path(into);
        match bound.prepare(FsOp::Capture {
            expect: &seen,
            into: &into,
        }) {
            Ok(_) => panic!("capture into {into}: expected an error from prepare"),
            Err(err) => err,
        }
    };
    assert_eq!(
        prepare_err("snap/app.conf").kind,
        FsErrorKind::AlreadyExists
    );
    assert!(matches!(
        prepare_err("none/app.conf").kind,
        FsErrorKind::Stale(StaleWhat::Parent { depth: 0 })
    ));
    assert!(matches!(
        prepare_err("link/new.conf").kind,
        FsErrorKind::LinkInPath { .. }
    ));
    assert_eq!(fx.read("snap/app.conf").as_deref(), Some(&b"old"[..]));
}
