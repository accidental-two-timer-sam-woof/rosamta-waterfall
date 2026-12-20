//! Sample core results for the formatter tests, built through the core
//! `test-support` builders. They mirror the examples in SDS §9.4–§9.6.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use rosamta_core::config::{BuiltinTemplate, Ownership, RawValue, SourceSpec, TemplateRef};
use rosamta_core::diag::{Diagnostic, Located, Origin, SourceLocation, Subject, codes};
use rosamta_core::exec::{ApplyReport, ExecError, ExecErrorKind, ItemResult, ItemStatus};
use rosamta_core::init::InitializationResult;
use rosamta_core::layout::BatchId;
use rosamta_core::manage::OperationResult;
use rosamta_core::name::{OutputName, Permissions};
use rosamta_core::path::{HomePath, SourceRelPath};
use rosamta_core::plan::{
    Action, ApplyPlan, DesiredContent, Disposition, ItemOrigin, PlanItem, RetainReason,
};
use rosamta_core::ports::{
    Applied, ChangeKind, EntryKind, FileChange, FileId, FsError, FsErrorKind, Observation,
    OsErrorInfo,
};
use rosamta_core::query::{
    FindResult, ListingKind, OutputDescription, OutputListing, OutputSummary,
    ResolvedValueDescription, TargetDisplay,
};
use rosamta_core::recovery::{RecoveryFailure, RecoveryFailureKind, RecoveryReport, StateRecovery};
use rosamta_core::resolve::{Layer, RuleId, ValueSource};
use rosamta_core::state::LoadedState;
use rosamta_core::template::References;

use super::Paths;

/// The home used in fixtures, in the platform's form.
pub(crate) fn home() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\home\u")
    } else {
        PathBuf::from("/home/u")
    }
}

pub(crate) fn paths() -> Paths {
    Paths::new(home(), Some(hp(".local/share/rosamta")))
}

pub(crate) fn hp(p: &str) -> HomePath {
    HomePath::parse(p).unwrap()
}

pub(crate) fn name(n: &str) -> OutputName {
    n.parse().unwrap()
}

fn src(p: &str) -> SourceRelPath {
    SourceRelPath::parse(p).unwrap()
}

fn regular(at: &str, content: &[u8], mode: u32) -> Observation {
    Observation::regular_for_tests(hp(at), vec![], FileId::unix(1, 2), content, Some(mode))
}

fn enabled(line: u32) -> ItemOrigin {
    ItemOrigin::Enabled {
        declared_at: SourceLocation::at(Origin::Source(src("manifest.toml")), line, 1),
        ownership: Ownership::Full,
        takeover: false,
    }
}

/// The §9.4 `diff` example, plus an unmanaged link.
pub(crate) fn plan(strict: bool) -> ApplyPlan {
    let mode = Permissions::new(0o600);
    let items = vec![
        PlanItem::builder(name("old-rc"), regular(".config/old/rc", b"old\n", 0o644))
            .action(Action::Delete)
            .current(b"old\n")
            .build(),
        PlanItem::builder(
            name("ghostty"),
            Observation::missing_for_tests(hp(".config/ghostty/config"), vec![]),
        )
        .origin(enabled(3))
        .action(Action::Create)
        .desired(DesiredContent::for_tests(
            b"background = #1a1b26\nforeground = #c0caf5\n",
            None,
        ))
        .build(),
        PlanItem::builder(name("gitconfig"), regular(".gitconfig", b"[user]\n", 0o644))
            .origin(enabled(8))
            .action(Action::Update)
            .disposition(Disposition::Retain(RetainReason::DriftConflict))
            .drift(true)
            .current(b"[user]\n")
            .desired(DesiredContent::for_tests(b"[user]\nname = u\n", None))
            .build(),
        PlanItem::builder(
            name("nvim"),
            regular(".config/nvim/init.lua", b"set nu\n", 0o644),
        )
        .origin(enabled(12))
        .desired(DesiredContent::for_tests(b"set nu\n", None))
        .current(b"set nu\n")
        .build(),
        PlanItem::builder(
            name("ssh-config"),
            regular(".ssh/config", b"Host *\n", 0o644),
        )
        .origin(enabled(16))
        .action(Action::Update)
        .current(b"Host *\n")
        .desired(DesiredContent::for_tests(b"Host *\n", mode))
        .build(),
        PlanItem::builder(
            name("zshrc"),
            Observation::present_for_tests(
                hp(".zshrc"),
                vec![],
                FileId::unix(1, 3),
                EntryKind::Symlink,
            ),
        )
        .origin(enabled(20))
        .action(Action::Update)
        .disposition(Disposition::Retain(RetainReason::Unmanaged(
            EntryKind::Symlink,
        )))
        .desired(DesiredContent::for_tests(b"export A=1\n", None))
        .build(),
    ];
    let state = LoadedState::empty_for_tests(hp(".local/state/rosamta/state.json"));
    ApplyPlan::for_tests(items, state, strict)
}

fn item(output: &str, target: &str, action: Action, status: ItemStatus) -> ItemResult {
    ItemResult {
        output: name(output),
        target: hp(target),
        action,
        status,
        backup: None,
    }
}

fn batch() -> BatchId {
    BatchId::from_start(UNIX_EPOCH + Duration::from_secs(1_794_276_184), 1)
}

/// The §9.4 `apply` example.
pub(crate) fn partial_report() -> ApplyReport {
    let mut taken_over = item("zshrc", ".zshrc", Action::Update, ItemStatus::Done);
    taken_over.backup = Some(hp(".local/state/rosamta/backups/20261110T020304Z/.zshrc"));
    ApplyReport {
        batch: Some(batch()),
        items: vec![
            item("old-rc", ".config/old/rc", Action::Delete, ItemStatus::Done),
            item(
                "ghostty",
                ".config/ghostty/config",
                Action::Create,
                ItemStatus::Done,
            ),
            item(
                "gitconfig",
                ".gitconfig",
                Action::Update,
                ItemStatus::Retained(RetainReason::DriftConflict),
            ),
            taken_over,
        ],
        failure: None,
        recovery: None,
    }
}

/// A write that failed and a rollback that could not restore one target.
pub(crate) fn failed_report(restored: bool) -> ApplyReport {
    let error = FsError::new(FsErrorKind::PermissionDenied, hp(".ssh/config"))
        .with_os(OsErrorInfo {
            code: 13,
            message: "Permission denied".into(),
        })
        .with_applied(Applied::No);
    let failures = if restored {
        vec![]
    } else {
        vec![RecoveryFailure {
            at: hp(".zshrc"),
            reason: RecoveryFailureKind::Changed,
            backup: Some(hp(".local/state/rosamta/backups/20261110T020304Z/.zshrc")),
        }]
    };
    ApplyReport {
        batch: Some(batch()),
        items: vec![
            item(
                "zshrc",
                ".zshrc",
                Action::Update,
                if restored {
                    ItemStatus::Reverted
                } else {
                    ItemStatus::NotReverted
                },
            ),
            item(
                "ssh-config",
                ".ssh/config",
                Action::Update,
                ItemStatus::Failed,
            ),
            item(
                "nvim",
                ".config/nvim/init.lua",
                Action::Create,
                ItemStatus::NotRun,
            ),
        ],
        failure: Some(ExecError {
            item: Some(1),
            at: hp(".ssh/config"),
            kind: ExecErrorKind::Fs(error),
        }),
        recovery: Some(RecoveryReport {
            failures,
            state: StateRecovery::Untouched,
        }),
    }
}

fn summary(n: &str, target: TargetDisplay, enabled: bool) -> OutputSummary {
    OutputSummary {
        name: name(n),
        target,
        enabled,
    }
}

pub(crate) fn listings() -> Vec<OutputListing> {
    vec![
        OutputListing {
            summary: summary(
                "ghostty",
                TargetDisplay::Path(hp(".config/ghostty/config")),
                true,
            ),
            kind: ListingKind::BuiltinOverridden,
            source: Some(SourceSpec::Template(TemplateRef::Builtin(
                BuiltinTemplate::Ghostty,
            ))),
            ownership: Some(Ownership::Full),
            permissions: None,
            takeover: Some(false),
            enabled_by: vec![SourceLocation::at(
                Origin::Source(src("profile.toml")),
                3,
                1,
            )],
        },
        OutputListing {
            summary: summary(
                "nvim",
                TargetDisplay::Unavailable("no target for windows".into()),
                false,
            ),
            kind: ListingKind::User,
            source: Some(SourceSpec::Verbatim(src("files/init.lua"))),
            ownership: Some(Ownership::CreateOnly),
            permissions: Permissions::new(0o600),
            takeover: Some(true),
            enabled_by: vec![],
        },
        OutputListing {
            summary: summary(
                "alacritty",
                TargetDisplay::Path(hp(".config/alacritty/alacritty.toml")),
                false,
            ),
            kind: ListingKind::BuiltinRemoved,
            source: None,
            ownership: None,
            permissions: None,
            takeover: None,
            enabled_by: vec![],
        },
    ]
}

pub(crate) fn find_result() -> FindResult {
    FindResult {
        outputs: vec![summary(
            "gitconfig",
            TargetDisplay::Path(hp(".gitconfig")),
            true,
        )],
        undetermined: vec![summary(
            "nvim",
            TargetDisplay::Path(hp(".config/nvim/init.lua")),
            false,
        )],
    }
}

pub(crate) fn descriptions() -> Vec<OutputDescription> {
    let mut references = References::default();
    references.fields.insert("git.email".parse().unwrap());
    references.whole_modules.insert("theme".parse().unwrap());
    vec![OutputDescription {
        summary: summary("gitconfig", TargetDisplay::Path(hp(".gitconfig")), true),
        source: SourceSpec::Template(TemplateRef::User(src("templates/gitconfig.j2"))),
        references,
    }]
}

pub(crate) fn value() -> ResolvedValueDescription {
    let local = SourceLocation::at(Origin::Home(hp(".config/rosamta/local.toml")), 4, 9);
    let profile = SourceLocation::at(Origin::Source(src("profile.toml")), 7, 9);
    let rule_at = SourceLocation::at(Origin::Source(src("profile.toml")), 5, 1);
    let mut table = BTreeMap::new();
    table.insert(
        "work".to_owned(),
        Located::new(RawValue::String("me@work.example".into()), local.clone()),
    );
    ResolvedValueDescription {
        field: "git.email".parse().unwrap(),
        declared_at: SourceLocation::at(Origin::Source(src("modules/git.toml")), 2, 1),
        value: Some(Located::new(
            RawValue::Array(vec![
                Located::new(RawValue::String("me@example.com".into()), local.clone()),
                Located::new(RawValue::Table(table), local.clone()),
            ]),
            local.clone(),
        )),
        source: Some(ValueSource {
            layer: Layer::Local,
            at: local,
            rule: None,
        }),
        overridden: vec![ValueSource {
            layer: Layer::Profile,
            at: profile,
            rule: Some(RuleId {
                id: Some("work".into()),
                declared_at: rule_at,
            }),
        }],
    }
}

pub(crate) fn operation() -> OperationResult {
    OperationResult {
        output: name("gitconfig"),
        changes: vec![
            FileChange {
                at: hp(".local/share/rosamta/files/gitconfig"),
                kind: ChangeKind::Created,
            },
            FileChange {
                at: hp(".local/share/rosamta/manifest.toml"),
                kind: ChangeKind::Modified,
            },
        ],
        unchanged: false,
    }
}

pub(crate) fn init_result() -> InitializationResult {
    InitializationResult {
        source: hp(".local/share/rosamta"),
        source_created: true,
        changes: vec![FileChange {
            at: hp(".config/rosamta/local.toml"),
            kind: ChangeKind::Created,
        }],
        apply: Some(partial_report()),
    }
}

/// The §9.5 example diagnostic.
pub(crate) fn collision() -> Diagnostic {
    Diagnostic::new(
        codes::PREFLIGHT_COLLISION,
        "outputs \"nvim\" and \"nvim-work\" have the same target ~/.config/nvim/init.lua",
    )
    .with_primary(SourceLocation::at(
        Origin::Source(src("manifest.toml")),
        12,
        1,
    ))
    .with_related(
        SourceLocation::at(Origin::Source(src("manifest.toml")), 20, 1),
        "target of \"nvim-work\"",
    )
    .with_subject(Subject::Output(name("nvim")))
    .with_subject(Subject::Path(hp(".config/nvim/init.lua")))
    .with_hint("change the target of one output, or enable only one of them on this host")
}
