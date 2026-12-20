//! Results and diagnostics as text or JSON (SDS §9.4–§9.6).
//!
//! The enum strings below are shared by both formats, so the text output
//! and the JSON use the same words (§9.4).

pub(crate) mod diff;
pub(crate) mod json;
pub(crate) mod text;

use std::io::Write as _;
use std::path::PathBuf;
use std::process::ExitCode;

use rosamta_core::apply::{ApplyOutcome, ApplyReport};
use rosamta_core::config::schema::FileKind;
use rosamta_core::config::{ModuleDecl, Ownership};
use rosamta_core::diag::{Diagnostic, Diagnostics, Origin, SourceLocation, Subject};
use rosamta_core::exec::{ExecErrorKind, ItemStatus};
use rosamta_core::init::InitializationResult;
use rosamta_core::manage::OperationResult;
use rosamta_core::path::{HomePath, SourceRelPath};
use rosamta_core::plan::{Action, ApplyPlan, Choice, Disposition, PlanItem, RetainReason};
use rosamta_core::ports::{ChangeKind, EntryKind, OtherKind, StaleWhat};
use rosamta_core::query::{
    FindResult, ListingKind, OutputDescription, OutputListing, ResolvedValueDescription,
};
use rosamta_core::recovery::{RecoveryFailureKind, StateRecovery};
use rosamta_core::resolve::Layer;

use crate::cli::Format;
use crate::term::Palette;

use self::diff::FileDiff;

/// A command's result, borrowed from what core returned.
pub(crate) enum Payload<'a> {
    /// `diff` (with content differences) and `status`. `strict` is the
    /// requested mode; `ApplyPlan` exposes only `strict_blocked`.
    Plan {
        plan: &'a ApplyPlan,
        strict: bool,
        diff: bool,
    },
    Apply(ApplyView<'a>),
    List(&'a [OutputListing]),
    Refs(&'a FindResult),
    Outputs(&'a [OutputDescription]),
    Value(&'a ResolvedValueDescription),
    Operation(&'a OperationResult),
    Init {
        result: &'a InitializationResult,
        /// `None` when initialization did not apply.
        apply: Option<ApplyView<'a>>,
    },
    Schema(FileKind),
    Builtin(Vec<&'a ModuleDecl>),
}

/// The result of an apply: a report, or the outcome of a rejected apply
/// (§9.6: `apply` always has an `outcome`).
#[derive(Clone, Copy)]
pub(crate) enum ApplyView<'a> {
    /// A report with its `outcome()`, computed once.
    Report(&'a ApplyReport, ApplyOutcome),
    Rejected(ApplyOutcome),
}

impl<'a> ApplyView<'a> {
    pub(crate) fn report(report: &'a ApplyReport) -> Self {
        Self::Report(report, report.outcome())
    }

    pub(crate) fn outcome(self) -> ApplyOutcome {
        match self {
            Self::Report(_, outcome) | Self::Rejected(outcome) => outcome,
        }
    }
}

/// Turns home-relative paths into what the user sees: `~/a/b` in text, an
/// absolute path with the platform separators in JSON.
#[derive(Debug, Clone)]
pub(crate) struct Paths {
    home: PathBuf,
    /// The source directory, when known, for `Origin::Source` and the
    /// `template` and `copy` paths.
    source: Option<HomePath>,
}

impl Paths {
    pub(crate) fn new(home: PathBuf, source: Option<HomePath>) -> Self {
        Self { home, source }
    }

    pub(crate) fn set_source(&mut self, source: HomePath) {
        self.source = Some(source);
    }

    pub(crate) fn has_source(&self) -> bool {
        self.source.is_some()
    }

    /// An absolute path with the platform separators.
    pub(crate) fn absolute(&self, path: &HomePath) -> String {
        self.absolute_path(path).to_string_lossy().into_owned()
    }

    pub(crate) fn absolute_path(&self, path: &HomePath) -> PathBuf {
        let mut out = self.home.clone();
        out.extend(path.components());
        out
    }

    /// A file in the source directory, when the directory is known.
    pub(crate) fn source_file(&self, rel: &SourceRelPath) -> Option<HomePath> {
        self.source.as_ref()?.join(rel.as_str()).ok()
    }

    /// `~/<source>/<rel>`, or `rel` when the source directory is unknown.
    pub(crate) fn source_display(&self, rel: &SourceRelPath) -> String {
        self.source_file(rel)
            .map_or_else(|| rel.to_string(), |p| p.to_string())
    }

    /// The absolute path of a source file, or `rel` when the source
    /// directory is unknown.
    pub(crate) fn source_absolute(&self, rel: &SourceRelPath) -> String {
        self.source_file(rel)
            .map_or_else(|| rel.to_string(), |p| self.absolute(&p))
    }
}

/// Writes the result and the diagnostics of one command.
pub(crate) struct Emitter {
    pub format: Format,
    /// The `command` of the JSON document, such as `"query refs"`.
    pub command: &'static str,
}

impl Emitter {
    /// Writes the result to standard output and the diagnostics, in order,
    /// to standard error (IF-008), then returns `exit_code`.
    pub(crate) fn finish(
        &self,
        payload: Option<Payload<'_>>,
        diags: &Diagnostics,
        paths: &Paths,
        exit_code: u8,
    ) -> ExitCode {
        let stdout = match self.format {
            Format::Text => payload
                .map(|p| text::render(&p, paths, Palette::stdout()))
                .unwrap_or_default(),
            Format::Json => {
                let result = payload.map(|p| json::result(&p, paths));
                json::document(self.command, exit_code, result)
            }
        };
        let mut stderr = String::new();
        let palette = Palette::stderr();
        for d in diags.iter() {
            match self.format {
                Format::Text => stderr.push_str(&text::diagnostic(d, paths, palette)),
                Format::Json => {
                    stderr.push_str(&json::diagnostic(d, paths));
                    stderr.push('\n');
                }
            }
        }
        // A closed pipe is not an error of the command; ignore write errors
        // instead of panicking like `print!`.
        let _ = std::io::stdout().lock().write_all(stdout.as_bytes());
        let _ = std::io::stderr().lock().write_all(stderr.as_bytes());
        ExitCode::from(exit_code)
    }
}

/// `1` when `diags` has errors, otherwise `0` (§9.7).
pub(crate) fn exit_code(diags: &Diagnostics) -> u8 {
    u8::from(diags.has_errors())
}

/// The content difference of a plan item, or `None` when there is none to
/// show: unchanged items, permission-only changes, and items whose current
/// content was not kept.
pub(crate) fn item_diff(item: &PlanItem) -> Option<FileDiff> {
    if item.action == Action::Unchanged {
        return None;
    }
    let old = match item.observation.kind() {
        Some(EntryKind::Regular) => Some(item.current.as_deref()?),
        _ => None,
    };
    let new = match item.action {
        Action::Delete => None,
        _ => Some(item.desired.as_ref()?.bytes()),
    };
    diff::diff(item.target.as_str(), old, new)
}

/// The permission change of a plan item: the current mode of the regular
/// file and the declared one, when they differ.
pub(crate) fn mode_change(item: &PlanItem) -> Option<(String, String)> {
    let to = item.desired.as_ref()?.metadata().mode?;
    let from = item.observation.version()?.mode? & 0o777;
    (from != u32::from(to.bits())).then(|| (format!("{from:04o}"), to.to_string()))
}

pub(crate) const fn action(a: Action) -> &'static str {
    match a {
        Action::Create => "create",
        Action::Update => "update",
        Action::Delete => "delete",
        Action::Unchanged => "unchanged",
    }
}

pub(crate) const fn disposition(d: Disposition) -> &'static str {
    match d {
        Disposition::Proceed => "proceed",
        Disposition::Takeover => "takeover",
        Disposition::Resolve(Choice::Overwrite) => "overwrite",
        Disposition::Resolve(Choice::Accept) => "accept",
        Disposition::Resolve(Choice::Delete) => "delete",
        Disposition::Retain(_) => "retain",
    }
}

pub(crate) const fn retain_reason(r: RetainReason) -> &'static str {
    match r {
        RetainReason::DriftConflict => "drift-conflict",
        RetainReason::Unmanaged(_) => "unmanaged",
        RetainReason::Modified => "modified",
        RetainReason::UnsupportedType(_) => "unsupported-type",
        RetainReason::LocationUnconfirmed => "location-unconfirmed",
        RetainReason::Reserved => "reserved",
        RetainReason::ForgetPending => "forget-pending",
    }
}

/// The entry kind of `unmanaged` and `unsupported-type`.
pub(crate) const fn retained_kind(r: RetainReason) -> Option<EntryKind> {
    match r {
        RetainReason::Unmanaged(kind) | RetainReason::UnsupportedType(kind) => Some(kind),
        _ => None,
    }
}

pub(crate) const fn entry_kind(k: EntryKind) -> &'static str {
    match k {
        EntryKind::Regular => "regular",
        EntryKind::Directory => "directory",
        EntryKind::Symlink => "symlink",
        EntryKind::Other(OtherKind::Fifo) => "fifo",
        EntryKind::Other(OtherKind::Device) => "device",
        EntryKind::Other(OtherKind::Socket) => "socket",
        EntryKind::Other(OtherKind::ReparsePoint) => "reparse-point",
    }
}

/// The retain reason with its entry kind, such as `unmanaged (symlink)`.
pub(crate) fn retain_text(r: RetainReason) -> String {
    match retained_kind(r) {
        Some(kind) => format!("{} ({})", retain_reason(r), entry_kind(kind)),
        None => retain_reason(r).to_owned(),
    }
}

pub(crate) const fn item_status(s: ItemStatus) -> &'static str {
    match s {
        ItemStatus::Done => "done",
        ItemStatus::Retained(_) => "retained",
        ItemStatus::Failed => "failed",
        ItemStatus::Reverted => "reverted",
        ItemStatus::NotReverted => "not-reverted",
        ItemStatus::NotRun => "not-run",
    }
}

pub(crate) const fn state_recovery(s: &StateRecovery) -> &'static str {
    match s {
        StateRecovery::Untouched => "untouched",
        StateRecovery::Restored => "restored",
        StateRecovery::NotRestored(_) => "not-restored",
    }
}

pub(crate) const fn change_kind(k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Created => "created",
        ChangeKind::Modified => "modified",
        ChangeKind::Removed => "removed",
    }
}

pub(crate) const fn listing_kind(k: ListingKind) -> &'static str {
    match k {
        ListingKind::User => "user",
        ListingKind::Builtin => "builtin",
        ListingKind::BuiltinOverridden => "builtin-overridden",
        ListingKind::BuiltinRemoved => "builtin-removed",
    }
}

pub(crate) const fn layer(l: Layer) -> &'static str {
    match l {
        Layer::BuiltinDefault => "builtin-default",
        Layer::UserModule => "user-module",
        Layer::Profile => "profile",
        Layer::Local => "local",
    }
}

pub(crate) const fn ownership(o: Ownership) -> &'static str {
    match o {
        Ownership::Full => "full",
        Ownership::CreateOnly => "create-only",
    }
}

pub(crate) const fn file_kind(k: FileKind) -> &'static str {
    match k {
        FileKind::Manifest => "manifest",
        FileKind::Module => "module",
        FileKind::Profile => "profile",
        FileKind::Local => "local",
    }
}

/// Turns the execution error and the rollback of `report` into diagnostics
/// (§9.5 "執行錯誤與回復"); `Executor` does not report them itself.
pub(crate) fn report_diagnostics(report: &ApplyReport, diags: &mut Diagnostics) {
    if let Some(failure) = &report.failure {
        let item = failure.item.and_then(|i| report.items.get(i));
        let what = match item {
            Some(item) => format!(
                "cannot {} {} for output \"{}\"",
                action(item.action),
                item.target,
                item.output
            ),
            None => format!("cannot write the state file {}", failure.at),
        };
        let cause = match &failure.kind {
            ExecErrorKind::Fs(error) => error.to_string(),
            ExecErrorKind::Stale(stale) => format!(
                "{} changed after it was planned ({})",
                failure.at,
                stale_text(*stale)
            ),
            ExecErrorKind::ContentMismatch => {
                format!(
                    "{} does not have the planned content after writing",
                    failure.at
                )
            }
            ExecErrorKind::StateChanged => format!(
                "{} was changed by another program while applying",
                failure.at
            ),
        };
        let mut d = Diagnostic::new(failure.kind.code(), format!("{what}: {cause}"))
            .with_primary(SourceLocation::new(Origin::Home(failure.at.clone())))
            .with_subject(Subject::Path(failure.at.clone()));
        if let Some(item) = item {
            d = d.with_subject(Subject::Output(item.output.clone()));
        }
        if let Some(recovery) = &report.recovery
            && recovery.failures.is_empty()
            && !matches!(recovery.state, StateRecovery::NotRestored(_))
        {
            d = d.with_related(
                SourceLocation::new(Origin::Home(failure.at.clone())),
                "every output and the state file were restored to how they were before apply",
            );
        }
        diags.error(d);
    }
    let Some(recovery) = &report.recovery else {
        return;
    };
    for f in &recovery.failures {
        let mut message = format!("cannot restore {}: {}", f.at, recovery_text(&f.reason));
        if let Some(backup) = &f.backup {
            message.push_str(&format!("; the original is backed up at {backup}"));
        }
        let mut d = Diagnostic::new(f.reason.code(), message)
            .with_primary(SourceLocation::new(Origin::Home(f.at.clone())))
            .with_subject(Subject::Path(f.at.clone()));
        if matches!(f.reason, RecoveryFailureKind::DirNotEmpty) {
            d = d.with_hint("check those entries, then deal with the directory yourself");
        }
        diags.error(d);
    }
    if let StateRecovery::NotRestored(reason) = &recovery.state {
        diags.error(Diagnostic::new(
            reason.code(),
            format!("cannot restore the state file: {}", recovery_text(reason)),
        ));
    }
}

fn stale_text(what: StaleWhat) -> &'static str {
    match what {
        StaleWhat::Parent { .. } => "a parent directory was replaced or removed",
        StaleWhat::Kind => "it is a different kind of entry",
        StaleWhat::Identity => "it was replaced by another file",
        StaleWhat::Version => "its content or permissions changed",
        StaleWhat::Occupied => "something now exists there",
        StaleWhat::PathMoved => "the path no longer leads to the same directory",
        StaleWhat::UnexpectedResult => "the result is not what was written",
    }
}

fn recovery_text(reason: &RecoveryFailureKind) -> String {
    match reason {
        RecoveryFailureKind::Changed => "it was changed after apply wrote it".to_owned(),
        RecoveryFailureKind::SnapshotMismatch => {
            "the rollback snapshot no longer matches the original".to_owned()
        }
        RecoveryFailureKind::Occupied => "something else now exists there".to_owned(),
        RecoveryFailureKind::DirNotEmpty => {
            "another program put entries into the directory apply created".to_owned()
        }
        RecoveryFailureKind::Fs(error) => error.to_string(),
    }
}

#[cfg(test)]
pub(crate) mod fixtures;
