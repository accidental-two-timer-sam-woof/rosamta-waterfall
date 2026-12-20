//! `StateStore` on `MemFs`: loading through the bound read, the load rules
//! of SDS §5.10, and commits checked against their base (A20, A23).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use rosamta_core::diag::Diagnostics;
use rosamta_core::layout::Layout;
use rosamta_core::name::Permissions;
use rosamta_core::path::HomePath;
use rosamta_core::ports::{
    EntryKind, FsErrorKind, NoSync, OpKind, PersistentId, Sha256, StagedTemp, StaleWhat, SyncPoint,
    WriteLock,
};
use rosamta_core::state::{
    ComparisonMetadata, LoadedState, ManagedOutputRecord, StateFile, StateLoadResult, StateStore,
};
use rosamta_testkit::{MemFs, SyncScript};

const STATE: &str = ".local/state/rosamta/state.json";

fn p(text: &str) -> HomePath {
    HomePath::parse(text).unwrap()
}

fn layout() -> Layout {
    Layout::new(
        p(".local/share/rosamta"),
        p(".config/rosamta"),
        p(".local/state/rosamta"),
    )
    .unwrap()
}

fn lock(fs: &MemFs, layout: &Layout) -> WriteLock {
    WriteLock::acquire(fs, layout.state(), &mut Diagnostics::new()).unwrap()
}

fn record(target: &str, content: &[u8]) -> ManagedOutputRecord {
    let meta = ComparisonMetadata {
        sha256: Sha256::digest(content),
        mode: Permissions::new(0o600),
    };
    ManagedOutputRecord {
        output: "ssh-config".parse().unwrap(),
        target: p(target),
        parent: PersistentId {
            volume: None,
            file: 7,
        },
        observed: meta,
        desired: meta,
        forget_pending: false,
    }
}

fn loaded(result: StateLoadResult) -> LoadedState {
    match result {
        StateLoadResult::Loaded(state) => state,
        other => panic!("expected Loaded, got {other:?}"),
    }
}

/// A temporary name for the state file. `TempJournal` normally issues it;
/// these tests only exercise the store.
fn temp(lock: &WriteLock, fs: &MemFs, layout: &Layout) -> StagedTemp {
    let bound = lock.bind(fs).unwrap();
    StagedTemp::for_tests(bound.raw_temp_name(&layout.state_file()))
}

#[test]
fn a_missing_state_file_loads_as_empty() {
    let fs = MemFs::new();
    let layout = layout();
    let store = StateStore::new(&fs, &layout, &NoSync);
    let state = loaded(store.load());
    assert_eq!(state.file, StateFile::default());
    assert_eq!(state.observation.at, p(STATE));
    assert_eq!(state.observation.kind(), None);
    assert_eq!(store.path(), p(STATE));
}

#[test]
fn commits_create_then_replace_and_load_back() {
    let fs = MemFs::new();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let script = SyncScript::new();
    let store = StateStore::new(&fs, &layout, &script);

    let base = loaded(store.load());
    let first = StateFile::from_records([record(".ssh/config", b"a")]);
    let after = store
        .commit(&bound, &base, &first, temp(&lock, &fs, &layout))
        .unwrap();
    assert_eq!(fs.read(STATE), Some(first.to_bytes()));
    assert_eq!(fs.mode(STATE), Some(0o600));
    assert_eq!(after.file, first);
    assert_eq!(after.observation.kind(), Some(EntryKind::Regular));

    let second = StateFile::from_records([record(".ssh/config", b"a"), record(".b", b"b")]);
    let again = store
        .commit(&bound, &after, &second, temp(&lock, &fs, &layout))
        .unwrap();
    assert_eq!(fs.read(STATE), Some(second.to_bytes()));

    let reloaded = loaded(store.load());
    assert_eq!(reloaded, again);
    for point in [SyncPoint::BeforeOperation, SyncPoint::AfterOperation] {
        assert!(script.was_reached(point, OpKind::StateCommit), "{point:?}");
    }
    assert!(script.was_reached(SyncPoint::BeforeCapture, OpKind::StateLoad));
}

#[test]
fn corrupt_and_newer_files_are_reported_apart() {
    let fs = MemFs::new();
    let layout = layout();
    let store = StateStore::new(&fs, &layout, &NoSync);

    fs.write_file(STATE, b"{\"format\": 1, \"outputs\": [");
    assert!(matches!(
        store.load(),
        StateLoadResult::Corrupt { line: Some(1), .. }
    ));
    fs.write_file(STATE, br#"{"format": 1, "outputs": [], "extra": true}"#);
    assert!(matches!(
        store.load(),
        StateLoadResult::Corrupt { line: None, .. }
    ));
    fs.write_file(STATE, br#"{"format": 3, "outputs": [{"new": "shape"}]}"#);
    assert_eq!(store.load(), StateLoadResult::Newer { format: 3 });
}

#[test]
fn links_and_other_kinds_are_unreadable() {
    let fs = MemFs::new();
    let layout = layout();
    let store = StateStore::new(&fs, &layout, &NoSync);

    fs.mkdir(".local/state/rosamta");
    fs.symlink(STATE, "/etc/passwd");
    let StateLoadResult::Unreadable(err) = store.load() else {
        panic!("a link is unreadable");
    };
    assert_eq!(err.kind, FsErrorKind::NotRegular(EntryKind::Symlink));

    fs.remove(STATE);
    fs.mkdir(".elsewhere");
    fs.remove(".local/state/rosamta");
    fs.symlink(".local/state/rosamta", ".elsewhere");
    let StateLoadResult::Unreadable(err) = store.load() else {
        panic!("a linked parent is unreadable");
    };
    assert!(
        matches!(err.kind, FsErrorKind::LinkInPath { .. }),
        "{err:?}"
    );
}

/// A20: a state file changed after the last path check and before the
/// read is not loaded.
#[test]
fn a_change_before_the_read_is_not_loaded() {
    let fs = MemFs::new();
    let layout = layout();
    fs.write_file(STATE, &StateFile::default().to_bytes());
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeCapture,
        OpKind::StateLoad,
        Some(STATE),
        || fs.write_file(STATE, b"swapped in"),
    );
    let store = StateStore::new(&fs, &layout, &script);
    let StateLoadResult::Unreadable(err) = store.load() else {
        panic!("expected Unreadable");
    };
    assert!(matches!(err.kind, FsErrorKind::Stale(_)), "{err:?}");
}

/// A23: the replaced file must be the loaded base.
#[test]
fn a_commit_over_a_changed_base_fails_and_keeps_the_file() {
    let fs = MemFs::new();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    fs.write_file(STATE, &StateFile::default().to_bytes());
    let store = StateStore::new(&fs, &layout, &NoSync);
    let base = loaded(store.load());

    let external = StateFile::from_records([record(".x", b"x")]).to_bytes();
    fs.write_file(STATE, &external);
    let new = StateFile::from_records([record(".y", b"y")]);
    let err = store
        .commit(&bound, &base, &new, temp(&lock, &fs, &layout))
        .unwrap_err();
    assert!(matches!(err.kind, FsErrorKind::Stale(_)), "{err:?}");
    assert_eq!(fs.read(STATE), Some(external));
}

/// A20/A23: a change after the last check, before the system call.
#[test]
fn a_change_before_the_operation_is_caught() {
    let fs = MemFs::new();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    fs.write_file(STATE, &StateFile::default().to_bytes());
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeOperation,
        OpKind::StateCommit,
        Some(STATE),
        || fs.write_file(STATE, b"edited"),
    );
    let store = StateStore::new(&fs, &layout, &script);
    let base = loaded(StateStore::new(&fs, &layout, &NoSync).load());
    let new = StateFile::from_records([record(".y", b"y")]);
    let err = store
        .commit(&bound, &base, &new, temp(&lock, &fs, &layout))
        .unwrap_err();
    assert!(
        matches!(
            err.kind,
            FsErrorKind::Stale(StaleWhat::Identity | StaleWhat::Version)
        ),
        "{err:?}"
    );
    assert_eq!(fs.read(STATE).as_deref(), Some(&b"edited"[..]));
}

/// A missing base commits with a create that never overwrites (A15).
#[test]
fn a_create_never_overwrites_a_file_that_appeared() {
    let fs = MemFs::new();
    let layout = layout();
    let lock = lock(&fs, &layout);
    let bound = lock.bind(&fs).unwrap();
    let store = StateStore::new(&fs, &layout, &NoSync);
    let base = loaded(store.load());
    fs.write_file(STATE, b"someone else");
    let new = StateFile::from_records([record(".y", b"y")]);
    let err = store
        .commit(&bound, &base, &new, temp(&lock, &fs, &layout))
        .unwrap_err();
    assert!(
        matches!(err.kind, FsErrorKind::Stale(StaleWhat::Occupied)),
        "{err:?}"
    );
    assert_eq!(fs.read(STATE).as_deref(), Some(&b"someone else"[..]));
}
