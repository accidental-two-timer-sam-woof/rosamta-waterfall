//! Integration tests for `ManifestService` (`add`, `update`, `forget`) on
//! `MemFs` (SDS §4.8, §5.4, §5.13).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use rosamta_core::config::{Ownership, SourceSpec, TemplateRef, parse_manifest};
use rosamta_core::diag::{Diagnostics, Origin, codes};
use rosamta_core::host::{HostContext, Platform};
use rosamta_core::layout::Layout;
use rosamta_core::manage::{AddRequest, ManifestService, OutputPropertyPatch, PatchValue};
use rosamta_core::name::{OutputName, Permissions};
use rosamta_core::path::{HomePath, RawPath, SourceRelPath};
use rosamta_core::ports::{
    ChangeKind, FileChange, NoSync, OpKind, PersistentId, Sha256, SyncPoint, WriteLock,
};
use rosamta_core::state::{
    ComparisonMetadata, ManagedOutputRecord, StateFile, StateLoadResult, StateStore,
};
use rosamta_testkit::{MemFs, SyncScript};

const MANIFEST_PATH: &str = ".local/share/rosamta/manifest.toml";
const STATE_PATH: &str = ".local/state/rosamta/state.json";

fn p(text: &str) -> HomePath {
    HomePath::parse(text).unwrap()
}

fn name(text: &str) -> OutputName {
    text.parse().unwrap()
}

fn raw(text: &str) -> RawPath {
    RawPath::parse(text).unwrap()
}

fn rel(text: &str) -> SourceRelPath {
    SourceRelPath::parse(text).unwrap()
}

fn layout() -> Layout {
    Layout::new(
        p(".local/share/rosamta"),
        p(".config/rosamta"),
        p(".local/state/rosamta"),
    )
    .unwrap()
}

fn linux_host(env: &[(&str, &str)]) -> HostContext {
    HostContext::new(
        Platform::Linux,
        "workstation".into(),
        PathBuf::from("/home/u"),
        env.iter().map(|(k, v)| ((*k).into(), (*v).into())),
    )
}

fn lock(fs: &MemFs, layout: &Layout) -> WriteLock {
    WriteLock::acquire(fs, layout.state(), &mut Diagnostics::new()).unwrap()
}

fn read_text(fs: &MemFs, path: &str) -> String {
    String::from_utf8(fs.read(path).expect("file must exist")).unwrap()
}

fn load_state(fs: &MemFs, layout: &Layout) -> StateFile {
    let store = StateStore::new(fs, layout, &NoSync);
    match store.load() {
        StateLoadResult::Loaded(s) => s.file,
        other => panic!("expected loaded state, got {other:?}"),
    }
}

fn make_record(output: &str, target: &str, forget_pending: bool) -> ManagedOutputRecord {
    let meta = ComparisonMetadata {
        sha256: Sha256::digest(b"hello"),
        mode: Permissions::new(0o644),
    };
    ManagedOutputRecord {
        output: name(output),
        target: p(target),
        parent: PersistentId {
            volume: None,
            file: 42,
        },
        observed: meta,
        desired: meta,
        forget_pending,
    }
}

// ---- add ----

#[test]
fn add_user_output_copies_file_and_preserves_manifest_comments() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial_manifest = "\
# Top-level comment that must stay byte-for-byte
# Another comment

# Comment for gitconfig
[outputs.gitconfig]
copy = \"files/.gitconfig\" # inline comment
target = \"~/.gitconfig\"
";
    fs.write_file(MANIFEST_PATH, initial_manifest.as_bytes());
    fs.write_file(".config/nvim/init.lua", b"-- neovim config\n");

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);
    let mut diags = Diagnostics::new();

    let res = svc
        .add(
            &lock,
            AddRequest {
                target: PathBuf::from("/home/u/.config/nvim/init.lua"),
                name: None,
            },
            &mut diags,
        )
        .unwrap();

    assert!(diags.is_empty(), "{:?}", diags.iter().collect::<Vec<_>>());
    assert_eq!(res.output, name("init-lua"));
    assert!(!res.unchanged);
    assert_eq!(
        res.changes,
        vec![
            FileChange {
                at: p(".local/share/rosamta/files/.config/nvim/init.lua"),
                kind: ChangeKind::Created,
            },
            FileChange {
                at: p(MANIFEST_PATH),
                kind: ChangeKind::Modified,
            },
        ]
    );

    // Copy has exact contents; target file is untouched.
    assert_eq!(
        fs.read(".local/share/rosamta/files/.config/nvim/init.lua")
            .as_deref(),
        Some(&b"-- neovim config\n"[..])
    );
    assert_eq!(
        fs.read(".config/nvim/init.lua").as_deref(),
        Some(&b"-- neovim config\n"[..])
    );

    // Original manifest prefix with all comments is kept byte-for-byte.
    let updated = read_text(&fs, MANIFEST_PATH);
    assert!(
        updated.starts_with(initial_manifest),
        "original manifest changed:\n{updated}"
    );
    assert!(updated.contains("[outputs.init-lua]"), "{updated}");

    // Updated manifest parses cleanly and declares the new output on Linux only.
    let mut parse_diags = Diagnostics::new();
    let parsed = parse_manifest(&updated, &Origin::Builtin("test"), &mut parse_diags).unwrap();
    let def = parsed.get(&name("init-lua")).unwrap();
    assert_eq!(
        def.source.value,
        SourceSpec::Verbatim(rel("files/.config/nvim/init.lua"))
    );
    assert_eq!(
        def.targets.get(Platform::Linux).unwrap().value.as_str(),
        "~/.config/nvim/init.lua"
    );
    assert!(def.targets.get(Platform::Macos).is_none());
    assert!(def.targets.get(Platform::Windows).is_none());
}

#[test]
fn add_with_existing_name_fails_without_writing() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"

[builtin.alacritty]
removed = true
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());
    fs.write_file(".myrc", b"data");

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);

    // Taken by user output, active built-in, and removed built-in.
    for taken in ["gitconfig", "ghostty", "alacritty"] {
        let mut diags = Diagnostics::new();
        let res = svc.add(
            &lock,
            AddRequest {
                target: PathBuf::from("/home/u/.myrc"),
                name: Some(name(taken)),
            },
            &mut diags,
        );
        assert!(res.is_err(), "{taken}");
        assert!(diags.contains(codes::MANAGE_NAME_TAKEN), "{taken}");
    }
    assert_eq!(read_text(&fs, MANIFEST_PATH), initial);
    assert!(fs.read(".local/share/rosamta/files/.myrc").is_none());
}

#[test]
fn add_derives_suffixed_name_and_copy_location_on_collision() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.init-lua]
copy = \"files/other.lua\"
target = \"~/.other.lua\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());
    fs.write_file(".config/nvim/init.lua", b"v2");
    // Pre-occupy the first copy path.
    fs.write_file(".local/share/rosamta/files/.config/nvim/init.lua", b"old");

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);
    let mut diags = Diagnostics::new();

    let res = svc
        .add(
            &lock,
            AddRequest {
                target: PathBuf::from("/home/u/.config/nvim/init.lua"),
                name: None,
            },
            &mut diags,
        )
        .unwrap();

    assert_eq!(res.output, name("init-lua-2"));
    assert_eq!(
        fs.read(".local/share/rosamta/files/.config/nvim/init.lua")
            .as_deref(),
        Some(&b"old"[..])
    );
    assert_eq!(
        fs.read(".local/share/rosamta/files/.config/nvim/init-2.lua")
            .as_deref(),
        Some(&b"v2"[..])
    );
}

/// Suffixes run up to `-99`; when that is taken too, `add` fails (§4.8, §5.4).
#[test]
fn add_tries_suffixes_up_to_99() {
    let suffixed = |n: u32| match n {
        1 => String::new(),
        n => format!("-{n}"),
    };
    let add = |fs: &MemFs, diags: &mut Diagnostics| {
        let layout = layout();
        let host = linux_host(&[]);
        let store = StateStore::new(fs, &layout, &NoSync);
        let svc = ManifestService::new(fs, &host, &layout, &store, &NoSync);
        let req = AddRequest {
            target: PathBuf::from("/home/u/.vimrc"),
            name: None,
        };
        svc.add(&lock(fs, &layout), req, diags)
    };

    for (taken, free) in [(98, true), (99, false)] {
        // Output names `vimrc`, `vimrc-2`, ... are taken.
        let fs = MemFs::new();
        fs.write_file(".vimrc", b"hi");
        let manifest: String = (1..=taken)
            .map(|n| {
                let s = suffixed(n);
                format!("[outputs.vimrc{s}]\ncopy = \"files/x\"\ntarget = \"~/x{s}\"\n")
            })
            .collect();
        fs.write_file(MANIFEST_PATH, manifest.as_bytes());
        let mut diags = Diagnostics::new();
        let res = add(&fs, &mut diags);
        assert_eq!(res.ok().map(|r| r.output), free.then(|| name("vimrc-99")));
        assert_eq!(diags.contains(codes::MANAGE_NAME_TAKEN), !free);

        // Copy locations `files/.vimrc`, `files/.vimrc-2`, ... are taken.
        let fs = MemFs::new();
        fs.write_file(".vimrc", b"hi");
        fs.write_file(MANIFEST_PATH, b"");
        let copy = |n| format!(".local/share/rosamta/files/.vimrc{}", suffixed(n));
        for n in 1..=taken {
            fs.write_file(&copy(n), b"other");
        }
        let mut diags = Diagnostics::new();
        let res = add(&fs, &mut diags);
        assert_eq!(
            res.ok().map(|r| r.changes[0].at.clone()),
            free.then(|| p(&copy(99)))
        );
        assert_eq!(diags.contains(codes::MANAGE_COPY_LOCATION), !free);
    }
}

#[test]
fn add_retries_next_copy_name_when_occupied_concurrently() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    fs.write_file(MANIFEST_PATH, b"");
    fs.write_file(".gitconfig", b"mine");

    let script = SyncScript::new();
    let first_copy = ".local/share/rosamta/files/.gitconfig";
    script.on(
        SyncPoint::BeforeOperation,
        OpKind::SourceCopy,
        Some(first_copy),
        || fs.write_file(first_copy, b"raced"),
    );

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &script);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &script);
    let mut diags = Diagnostics::new();

    let res = svc
        .add(
            &lock,
            AddRequest {
                target: PathBuf::from("/home/u/.gitconfig"),
                name: None,
            },
            &mut diags,
        )
        .unwrap();

    assert_eq!(res.output, name("gitconfig"));
    assert_eq!(fs.read(first_copy).as_deref(), Some(&b"raced"[..]));
    assert_eq!(
        fs.read(".local/share/rosamta/files/.gitconfig-2")
            .as_deref(),
        Some(&b"mine"[..])
    );
}

#[test]
fn add_rejects_outside_home_reserved_non_regular_and_already_managed() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());
    fs.write_file(".gitconfig", b"existing");
    fs.write_file(".local/share/rosamta/extra.txt", b"in source");
    fs.mkdir(".some_dir");
    fs.symlink(".link_rc", ".gitconfig");

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);

    let cases = [
        ("/etc/passwd", codes::MANAGE_NOT_IN_HOME),
        (
            "/home/u/.local/share/rosamta/extra.txt",
            codes::MANAGE_RESERVED,
        ),
        ("/home/u/.missing", codes::MANAGE_NOT_REGULAR_FILE),
        ("/home/u/.some_dir", codes::MANAGE_NOT_REGULAR_FILE),
        ("/home/u/.link_rc", codes::MANAGE_NOT_REGULAR_FILE),
        ("/home/u/.gitconfig", codes::MANAGE_ALREADY_MANAGED),
    ];

    for (path, expected_code) in cases {
        let mut diags = Diagnostics::new();
        let res = svc.add(
            &lock,
            AddRequest {
                target: PathBuf::from(path),
                name: None,
            },
            &mut diags,
        );
        assert!(res.is_err(), "{path}");
        assert!(
            diags.contains(expected_code),
            "{path}: expected {expected_code}, got {:?}",
            diags.iter().map(|d| d.code).collect::<Vec<_>>()
        );
    }
}

#[test]
fn add_deletes_created_copy_when_manifest_was_concurrently_edited() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    fs.write_file(MANIFEST_PATH, b"# initial\n");
    fs.write_file(".vimrc", b"set number\n");

    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeOperation,
        OpKind::ManifestWrite,
        Some(MANIFEST_PATH),
        || fs.write_file(MANIFEST_PATH, b"# edited by user\n"),
    );

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &script);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &script);
    let mut diags = Diagnostics::new();

    let res = svc.add(
        &lock,
        AddRequest {
            target: PathBuf::from("/home/u/.vimrc"),
            name: None,
        },
        &mut diags,
    );

    assert!(res.is_err());
    assert!(diags.contains(codes::MANAGE_CONCURRENT_EDIT));
    // User's manifest is kept.
    assert_eq!(read_text(&fs, MANIFEST_PATH), "# edited by user\n");
    // Newly created source copy was cleaned up.
    assert!(fs.read(".local/share/rosamta/files/.vimrc").is_none());
}

// ---- update ----

#[test]
fn update_builtin_writes_builtin_table_and_reset_removes_empty_table() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
# Keep this comment
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);

    // Override built-in `ghostty` with a custom Linux target and permissions.
    let mut diags = Diagnostics::new();
    let res = svc
        .update(
            &lock,
            &name("ghostty"),
            OutputPropertyPatch {
                target: vec![(Some(Platform::Linux), PatchValue::Set(raw("~/.ghostty")))],
                permissions: PatchValue::Set(Permissions::new(0o600).unwrap()),
                ..OutputPropertyPatch::default()
            },
            &mut diags,
        )
        .unwrap();

    assert!(diags.is_empty());
    assert!(!res.unchanged);
    let after_set = read_text(&fs, MANIFEST_PATH);
    assert!(after_set.starts_with(initial), "{after_set}");
    assert!(after_set.contains("[builtin.ghostty]"), "{after_set}");

    let mut parse_diags = Diagnostics::new();
    let parsed = parse_manifest(&after_set, &Origin::Builtin("test"), &mut parse_diags).unwrap();
    let ghostty = parsed.get(&name("ghostty")).unwrap();
    assert_eq!(
        ghostty.targets.get(Platform::Linux).unwrap().value.as_str(),
        "~/.ghostty"
    );
    assert_eq!(
        ghostty.permissions.as_ref().unwrap().value,
        Permissions::new(0o600).unwrap()
    );

    // Resetting all overridden keys removes the empty `[builtin.ghostty]` table.
    let mut diags = Diagnostics::new();
    let res = svc
        .update(
            &lock,
            &name("ghostty"),
            OutputPropertyPatch {
                target: vec![(None, PatchValue::Reset)],
                permissions: PatchValue::Reset,
                ..OutputPropertyPatch::default()
            },
            &mut diags,
        )
        .unwrap();

    assert!(diags.is_empty());
    assert!(!res.unchanged);
    let after_reset = read_text(&fs, MANIFEST_PATH);
    assert!(
        !after_reset.contains("[builtin.ghostty]"),
        "empty builtin table should be removed:\n{after_reset}"
    );
}

#[test]
fn update_removed_builtin_fails_with_builtin_removed() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[builtin.alacritty]
removed = true
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);
    let mut diags = Diagnostics::new();

    let res = svc.update(
        &lock,
        &name("alacritty"),
        OutputPropertyPatch {
            takeover: PatchValue::Set(true),
            ..OutputPropertyPatch::default()
        },
        &mut diags,
    );

    assert!(res.is_err());
    assert!(diags.contains(codes::MANAGE_BUILTIN_REMOVED));
    let d = diags.iter().next().unwrap();
    assert!(
        d.hint
            .as_deref()
            .is_some_and(|h| h.contains("[builtin.alacritty]")),
        "{d:?}"
    );
    assert_eq!(read_text(&fs, MANIFEST_PATH), initial);
}

#[test]
fn update_unknown_output_lists_similar_names() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    fs.write_file(MANIFEST_PATH, b"");

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);
    let mut diags = Diagnostics::new();

    let res = svc.update(
        &lock,
        &name("ghotty"),
        OutputPropertyPatch {
            takeover: PatchValue::Set(true),
            ..OutputPropertyPatch::default()
        },
        &mut diags,
    );

    assert!(res.is_err());
    assert!(diags.contains(codes::MANAGE_UNKNOWN_OUTPUT));
    let d = diags.iter().next().unwrap();
    assert!(
        d.hint.as_deref().is_some_and(|h| h.contains("ghostty")),
        "expected similar name 'ghostty' in hint: {d:?}"
    );
}

#[test]
fn update_unchanged_writes_nothing() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"
ownership = \"full\"
takeover = false
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());

    let script = SyncScript::new();
    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &script);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &script);
    let mut diags = Diagnostics::new();

    let res = svc
        .update(
            &lock,
            &name("gitconfig"),
            OutputPropertyPatch {
                ownership: PatchValue::Set(Ownership::Full),
                takeover: PatchValue::Set(false),
                ..OutputPropertyPatch::default()
            },
            &mut diags,
        )
        .unwrap();

    assert!(diags.is_empty());
    assert!(res.unchanged);
    assert!(res.changes.is_empty());
    assert!(!script.was_reached(SyncPoint::BeforeOperation, OpKind::ManifestWrite));
    assert_eq!(read_text(&fs, MANIFEST_PATH), initial);
}

#[test]
fn update_expands_string_target_for_single_platform_and_switches_source() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);
    let mut diags = Diagnostics::new();

    svc.update(
        &lock,
        &name("gitconfig"),
        OutputPropertyPatch {
            source: PatchValue::Set(SourceSpec::Template(TemplateRef::User(rel(
                "templates/gitconfig.j2",
            )))),
            target: vec![(
                Some(Platform::Macos),
                PatchValue::Set(raw("~/.config/git/config")),
            )],
            ..OutputPropertyPatch::default()
        },
        &mut diags,
    )
    .unwrap();

    let text = read_text(&fs, MANIFEST_PATH);
    let mut parse_diags = Diagnostics::new();
    let parsed = parse_manifest(&text, &Origin::Builtin("test"), &mut parse_diags).unwrap();
    let def = parsed.get(&name("gitconfig")).unwrap();
    assert_eq!(
        def.source.value,
        SourceSpec::Template(TemplateRef::User(rel("templates/gitconfig.j2")))
    );
    assert_eq!(
        def.targets.get(Platform::Linux).unwrap().value.as_str(),
        "~/.gitconfig"
    );
    assert_eq!(
        def.targets.get(Platform::Macos).unwrap().value.as_str(),
        "~/.config/git/config"
    );
    assert_eq!(
        def.targets.get(Platform::Windows).unwrap().value.as_str(),
        "~/.gitconfig"
    );
}

#[test]
fn update_rejects_invalid_permissions_and_resetting_required_user_fields() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);

    let bad_patches = [
        OutputPropertyPatch {
            permissions: PatchValue::Set(Permissions::new(0o200).unwrap()),
            ..OutputPropertyPatch::default()
        },
        OutputPropertyPatch {
            source: PatchValue::Reset,
            ..OutputPropertyPatch::default()
        },
        OutputPropertyPatch {
            target: vec![(None, PatchValue::Reset)],
            ..OutputPropertyPatch::default()
        },
    ];

    for patch in bad_patches {
        let mut diags = Diagnostics::new();
        assert!(
            svc.update(&lock, &name("gitconfig"), patch, &mut diags)
                .is_err()
        );
        assert!(diags.contains(codes::MANAGE_INVALID_PATCH));
    }
    assert_eq!(read_text(&fs, MANIFEST_PATH), initial);
}

// ---- forget ----

#[test]
fn forget_user_output_commits_forget_pending_before_manifest_then_deletes_record() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
# Unrelated file comment

# Comment directly above gitconfig (should be removed)
[outputs.gitconfig]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"

# Comment for vimrc (must stay)
[outputs.vimrc]
copy = \"files/.vimrc\"
target = \"~/.vimrc\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());
    fs.write_file(".gitconfig", b"target stays untouched");
    let initial_state = StateFile::from_records([
        make_record("gitconfig", ".gitconfig", false),
        make_record("vimrc", ".vimrc", false),
    ]);
    fs.write_file(STATE_PATH, &initial_state.to_bytes());

    // Verify §4.8 / §5.13 order: when ManifestWrite is about to execute,
    // state.json must already have `forget_pending = true` for gitconfig!
    let saw_pending = AtomicBool::new(false);
    let script = SyncScript::new();
    script.on(
        SyncPoint::BeforeOperation,
        OpKind::ManifestWrite,
        Some(MANIFEST_PATH),
        || {
            let mid_state = load_state(&fs, &layout);
            let rec = mid_state
                .get(&p(".gitconfig"))
                .expect("record must still exist before manifest replace");
            assert!(
                rec.forget_pending,
                "record must have forget_pending = true before manifest is replaced"
            );
            assert_eq!(rec.output, name("gitconfig"));
            saw_pending.store(true, Ordering::SeqCst);
        },
    );

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &script);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &script);
    let mut diags = Diagnostics::new();

    let res = svc.forget(&lock, &name("gitconfig"), &mut diags).unwrap();

    assert!(diags.is_empty(), "{:?}", diags.iter().collect::<Vec<_>>());
    assert!(saw_pending.load(Ordering::SeqCst));
    assert_eq!(res.output, name("gitconfig"));
    assert!(!res.unchanged);

    // Target file is never modified or removed.
    assert_eq!(
        fs.read(".gitconfig").as_deref(),
        Some(&b"target stays untouched"[..])
    );

    // Manifest removed [outputs.gitconfig] and its header comment, kept others.
    let after_manifest = read_text(&fs, MANIFEST_PATH);
    assert!(
        !after_manifest.contains("[outputs.gitconfig]"),
        "{after_manifest}"
    );
    assert!(
        !after_manifest.contains("Comment directly above gitconfig"),
        "{after_manifest}"
    );
    assert!(
        after_manifest.contains("# Unrelated file comment"),
        "{after_manifest}"
    );
    assert!(
        after_manifest.contains("# Comment for vimrc (must stay)"),
        "{after_manifest}"
    );
    assert!(
        after_manifest.contains("[outputs.vimrc]"),
        "{after_manifest}"
    );

    // Final state has gitconfig removed and vimrc kept.
    let final_state = load_state(&fs, &layout);
    assert!(final_state.get(&p(".gitconfig")).is_none());
    assert!(final_state.get(&p(".vimrc")).is_some());
}

#[test]
fn forget_builtin_output_writes_removed_true_and_clears_overrides() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[builtin.ghostty]
target.linux = \"~/.ghostty\"
permissions = \"0600\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);
    let mut diags = Diagnostics::new();

    svc.forget(&lock, &name("ghostty"), &mut diags).unwrap();
    assert!(diags.is_empty());

    let after = read_text(&fs, MANIFEST_PATH);
    assert!(after.contains("[builtin.ghostty]"), "{after}");
    assert!(after.contains("removed = true"), "{after}");
    assert!(!after.contains("permissions"), "{after}");
    assert!(!after.contains("target"), "{after}");

    let mut parse_diags = Diagnostics::new();
    let parsed = parse_manifest(&after, &Origin::Builtin("test"), &mut parse_diags).unwrap();
    assert!(parsed.get(&name("ghostty")).is_none());
    assert!(
        parsed
            .removed_builtins()
            .any(|(n, _)| *n == name("ghostty"))
    );
}

#[test]
fn forget_matches_renamed_record_by_location_key_and_resumes_pending() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.new-name]
copy = \"files/.gitconfig\"
target = \"~/.gitconfig\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());
    fs.write_file(".gitconfig", b"hello");

    // State record still carries the old output name (not in manifest).
    let state = StateFile::from_records([make_record("old-name", ".gitconfig", false)]);
    fs.write_file(STATE_PATH, &state.to_bytes());

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);
    let mut diags = Diagnostics::new();

    svc.forget(&lock, &name("new-name"), &mut diags).unwrap();
    assert!(diags.is_empty());
    assert!(load_state(&fs, &layout).get(&p(".gitconfig")).is_none());

    // Now test resuming when manifest already removed the output but a
    // `forget_pending = true` record remains.
    let pending_state = StateFile::from_records([make_record("ghost-pending", ".ghost", true)]);
    fs.write_file(STATE_PATH, &pending_state.to_bytes());
    let mut diags = Diagnostics::new();
    let res = svc
        .forget(&lock, &name("ghost-pending"), &mut diags)
        .unwrap();
    assert!(diags.is_empty());
    assert_eq!(
        res.changes,
        vec![FileChange {
            at: p(STATE_PATH),
            kind: ChangeKind::Modified,
        }]
    );
    assert!(load_state(&fs, &layout).get(&p(".ghost")).is_none());
}

#[test]
fn forget_unknown_corrupt_state_and_unavailable_target_fail_cleanly() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    let initial = "\
[outputs.env-out]
copy = \"files/a\"
target = \"${UNSET_VAR}/a\"
";
    fs.write_file(MANIFEST_PATH, initial.as_bytes());

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);

    // Unknown output lists similar names.
    let mut diags = Diagnostics::new();
    assert!(svc.forget(&lock, &name("ghotty"), &mut diags).is_err());
    assert!(diags.contains(codes::MANAGE_UNKNOWN_OUTPUT));
    assert!(
        diags
            .iter()
            .next()
            .unwrap()
            .hint
            .as_deref()
            .is_some_and(|h| h.contains("ghostty"))
    );

    // Unavailable target (undefined env var).
    let mut diags = Diagnostics::new();
    assert!(svc.forget(&lock, &name("env-out"), &mut diags).is_err());
    assert!(diags.contains(codes::MANAGE_TARGET_UNAVAILABLE));

    // Corrupt state file fails with preflight.state without touching manifest.
    fs.write_file(STATE_PATH, b"{ not valid json");
    let mut diags = Diagnostics::new();
    assert!(svc.forget(&lock, &name("ghostty"), &mut diags).is_err());
    assert!(diags.contains(codes::PREFLIGHT_STATE));
    assert_eq!(read_text(&fs, MANIFEST_PATH), initial);
}

#[test]
fn mixed_line_endings_and_invalid_manifest_are_rejected() {
    let fs = MemFs::new();
    let layout = layout();
    let host = linux_host(&[]);
    fs.write_file(".vimrc", b"hi");

    let lock = lock(&fs, &layout);
    let store = StateStore::new(&fs, &layout, &NoSync);
    let svc = ManifestService::new(&fs, &host, &layout, &store, &NoSync);

    // Mixed line endings -> config.mixed-line-endings.
    fs.write_file(
        MANIFEST_PATH,
        b"[outputs.a]\ncopy = \"files/a\"\r\ntarget = \"~/.a\"\n",
    );
    let mut diags = Diagnostics::new();
    assert!(
        svc.add(
            &lock,
            AddRequest {
                target: PathBuf::from("/home/u/.vimrc"),
                name: None,
            },
            &mut diags,
        )
        .is_err()
    );
    assert!(diags.contains(codes::CONFIG_MIXED_LINE_ENDINGS));

    // Invalid manifest -> manage.manifest-invalid.
    fs.write_file(MANIFEST_PATH, b"[outputs.a]\nunknown_key = 1\n");
    let mut diags = Diagnostics::new();
    assert!(
        svc.add(
            &lock,
            AddRequest {
                target: PathBuf::from("/home/u/.vimrc"),
                name: None,
            },
            &mut diags,
        )
        .is_err()
    );
    assert!(diags.contains(codes::MANAGE_MANIFEST_INVALID));
}
