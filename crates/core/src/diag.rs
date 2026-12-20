//! Diagnostics, source locations, and diagnostic codes (SDS §4.1, §9.5).
//!
//! User input problems and I/O failures are reported as diagnostics, not
//! panics. A function that returns [`Checked`] has recorded at least one
//! error when it fails, so callers pass the failure on with `?`.

use crate::name::{FieldRef, ModuleName, OutputName};
use crate::path::{HomePath, SourceRelPath};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Error,
    Warning,
}

/// Where a file or value came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    /// A file in the source directory.
    Source(SourceRelPath),
    /// Another file in the home directory, such as the local settings.
    Home(HomePath),
    /// A built-in resource, such as `"builtin:ghostty"`.
    Builtin(&'static str),
    /// The name of an environment variable.
    Environment(String),
    /// A command-line argument.
    Argument(String),
}

/// A position in a file. Lines and columns count from 1; columns count
/// Unicode characters.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceLocation {
    pub origin: Origin,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

impl SourceLocation {
    /// A location that names only the origin.
    pub fn new(origin: Origin) -> Self {
        Self {
            origin,
            line: None,
            column: None,
        }
    }

    /// A location at `line` and `column` of `origin`.
    pub fn at(origin: Origin, line: u32, column: u32) -> Self {
        Self {
            origin,
            line: Some(line),
            column: Some(column),
        }
    }
}

/// A value and where it was written.
#[derive(Debug, Clone, PartialEq)]
pub struct Located<T> {
    pub value: T,
    pub at: SourceLocation,
}

impl<T> Located<T> {
    pub fn new(value: T, at: SourceLocation) -> Self {
        Self { value, at }
    }
}

/// An output, module, field, or path that a diagnostic is about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Subject {
    Output(OutputName),
    Module(ModuleName),
    Field(FieldRef),
    Path(HomePath),
}

/// A fixed diagnostic code such as `config.unknown-key`.
///
/// The string never changes within a major version (MNT-003). The field is
/// private, so every code is one of the constants in [`codes`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DiagCode(&'static str);

impl DiagCode {
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl std::fmt::Display for DiagCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

macro_rules! diag_codes {
    ($($name:ident = $code:literal;)*) => {
        /// Every diagnostic code in the SDS, grouped by prefix (§9.5).
        pub mod codes {
            use super::DiagCode;

            $(pub const $name: DiagCode = DiagCode($code);)*

            /// All codes, in the order above.
            pub const ALL: &[DiagCode] = &[$($name),*];
        }
    };
}

diag_codes! {
    CONFIG_READ_FAILED = "config.read-failed";
    CONFIG_NOT_UTF8 = "config.not-utf8";
    CONFIG_SYNTAX = "config.syntax";
    CONFIG_DUPLICATE = "config.duplicate";
    CONFIG_UNKNOWN_KEY = "config.unknown-key";
    CONFIG_INVALID_VALUE = "config.invalid-value";
    CONFIG_MISSING_KEY = "config.missing-key";
    CONFIG_SOURCE_CHOICE = "config.source-choice";
    CONFIG_UNKNOWN_BUILTIN = "config.unknown-builtin";
    CONFIG_BUILTIN_NAME = "config.builtin-name";
    CONFIG_REMOVED_WITH_PROPERTIES = "config.removed-with-properties";
    CONFIG_DUPLICATE_MODULE = "config.duplicate-module";
    CONFIG_INVALID_FIELD_DECL = "config.invalid-field-decl";
    CONFIG_MISSING_MANIFEST = "config.missing-manifest";
    CONFIG_MIXED_LINE_ENDINGS = "config.mixed-line-endings";
    PROFILE_DUPLICATE_RULE_ID = "profile.duplicate-rule-id";
    LAYOUT_OVERLAP = "layout.overlap";
    VALUES_DUPLICATE = "values.duplicate";
    TEMPLATE_READ_FAILED = "template.read-failed";
    TEMPLATE_NOT_UTF8 = "template.not-utf8";
    TEMPLATE_META = "template.meta";
    TEMPLATE_SYNTAX = "template.syntax";
    TEMPLATE_RENDER = "template.render";
    TEMPLATE_FUEL_EXHAUSTED = "template.fuel-exhausted";
    TEMPLATE_OUTPUT_TOO_LARGE = "template.output-too-large";
    TEMPLATE_INCLUDE = "template.include";
    TEMPLATE_UNKNOWN_REFERENCE = "template.unknown-reference";
    PREFLIGHT_STATE = "preflight.state";
    PREFLIGHT_MODULE_NAME = "preflight.module-name";
    PREFLIGHT_UNKNOWN_FIELD = "preflight.unknown-field";
    PREFLIGHT_INVALID_VALUE = "preflight.invalid-value";
    PREFLIGHT_MISSING_VALUE = "preflight.missing-value";
    PREFLIGHT_UNKNOWN_OUTPUT = "preflight.unknown-output";
    PREFLIGHT_NO_TARGET = "preflight.no-target";
    PREFLIGHT_TARGET_PATH = "preflight.target-path";
    PREFLIGHT_INCOMPATIBLE_TEMPLATE = "preflight.incompatible-template";
    PREFLIGHT_COLLISION = "preflight.collision";
    PREFLIGHT_RESERVED = "preflight.reserved";
    PREFLIGHT_LINKED_PARENT = "preflight.linked-parent";
    PREFLIGHT_UNSUPPORTED_TYPE = "preflight.unsupported-type";
    PREFLIGHT_BACKUP_DEVICE = "preflight.backup-device";
    TARGET_ANCESTOR_NOT_DIR = "target.ancestor-not-dir";
    PLAN_BUDGET_EXCEEDED = "plan.budget-exceeded";
    PLAN_INSPECT_FAILED = "plan.inspect-failed";
    CHOICES_UNKNOWN_TARGET = "choices.unknown-target";
    CHOICES_NO_CONFLICT = "choices.no-conflict";
    APPLY_STRICT_CONFLICT = "apply.strict-conflict";
    APPLY_CHOICE_CONFLICT = "apply.choice-conflict";
    APPLY_CLEANUP = "apply.cleanup";
    APPLY_STALE_BATCH = "apply.stale-batch";
    EXEC_WRITE_FAILED = "exec.write-failed";
    EXEC_STALE = "exec.stale";
    EXEC_CONTENT_MISMATCH = "exec.content-mismatch";
    EXEC_STATE_CHANGED = "exec.state-changed";
    RECOVERY_CHANGED = "recovery.changed";
    RECOVERY_SNAPSHOT_MISMATCH = "recovery.snapshot-mismatch";
    RECOVERY_OCCUPIED = "recovery.occupied";
    RECOVERY_DIR_NOT_EMPTY = "recovery.dir-not-empty";
    RECOVERY_FAILED = "recovery.failed";
    RECOVERY_JOURNAL_CORRUPT = "recovery.journal-corrupt";
    MANAGE_MANIFEST_INVALID = "manage.manifest-invalid";
    MANAGE_NOT_IN_HOME = "manage.not-in-home";
    MANAGE_RESERVED = "manage.reserved";
    MANAGE_NOT_REGULAR_FILE = "manage.not-regular-file";
    MANAGE_ALREADY_MANAGED = "manage.already-managed";
    MANAGE_NAME_TAKEN = "manage.name-taken";
    MANAGE_COPY_LOCATION = "manage.copy-location";
    MANAGE_UNKNOWN_OUTPUT = "manage.unknown-output";
    MANAGE_TARGET_UNAVAILABLE = "manage.target-unavailable";
    MANAGE_BUILTIN_REMOVED = "manage.builtin-removed";
    MANAGE_INVALID_PATCH = "manage.invalid-patch";
    MANAGE_CONCURRENT_EDIT = "manage.concurrent-edit";
    MANAGE_WRITE_FAILED = "manage.write-failed";
    QUERY_UNKNOWN_MODULE = "query.unknown-module";
    QUERY_UNKNOWN_FIELD = "query.unknown-field";
    QUERY_UNKNOWN_OUTPUT = "query.unknown-output";
    QUERY_NO_MATCH = "query.no-match";
    QUERY_PATH = "query.path";
    INIT_URL_CREDENTIALS = "init.url-credentials";
    INIT_URL_INVALID = "init.url-invalid";
    INIT_SOURCE_EXISTS = "init.source-exists";
    INIT_LAYOUT = "init.layout";
    INIT_STAGING_EXISTS = "init.staging-exists";
    INIT_CLONE_FAILED = "init.clone-failed";
    INIT_GIT_MISSING = "init.git-missing";
    INIT_STALE = "init.stale";
    INIT_WRITE_FAILED = "init.write-failed";
    INIT_ROLLBACK_KEPT = "init.rollback-kept";
    INIT_CONCURRENT_EDIT = "init.concurrent-edit";
    LOCK_BUSY = "lock.busy";
    LOCK_FAILED = "lock.failed";
    LOCK_APPLY_IN_PROGRESS = "lock.apply-in-progress";
    HOST_HOME_INVALID = "host.home-invalid";
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: DiagCode,
    pub message: String,
    pub primary: Option<SourceLocation>,
    /// Other related locations and what they are, such as the other copy of
    /// a duplicate.
    pub related: Vec<(SourceLocation, String)>,
    pub subjects: Vec<Subject>,
    /// How to fix the problem (USE-003).
    pub hint: Option<String>,
}

impl Diagnostic {
    /// An error with only a code and a message. [`Diagnostics::warning`]
    /// turns it into a warning.
    pub fn new(code: DiagCode, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            primary: None,
            related: Vec::new(),
            subjects: Vec::new(),
            hint: None,
        }
    }

    pub fn with_primary(mut self, at: SourceLocation) -> Self {
        self.primary = Some(at);
        self
    }

    pub fn with_related(mut self, at: SourceLocation, note: impl Into<String>) -> Self {
        self.related.push((at, note.into()));
        self
    }

    pub fn with_subject(mut self, subject: Subject) -> Self {
        self.subjects.push(subject);
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// Proof that an error has been recorded. Only [`Diagnostics::error`]
/// creates one.
#[derive(Debug, PartialEq, Eq)]
pub struct Reported(());

pub type Checked<T> = Result<T, Reported>;

/// Diagnostics in the order they were added.
#[derive(Debug, Clone, Default)]
pub struct Diagnostics {
    items: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `d` as an error.
    pub fn error(&mut self, mut d: Diagnostic) -> Reported {
        d.severity = Severity::Error;
        self.items.push(d);
        Reported(())
    }

    /// Records `d` as a warning.
    pub fn warning(&mut self, mut d: Diagnostic) {
        d.severity = Severity::Warning;
        self.items.push(d);
    }

    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }

    /// Proof that an error has already been recorded in `self`.
    pub(crate) fn reported(&self) -> Option<Reported> {
        self.has_errors().then_some(Reported(()))
    }

    /// Whether any diagnostic has `code`.
    pub fn contains(&self, code: DiagCode) -> bool {
        self.items.iter().any(|d| d.code == code)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Diagnostic> {
        self.items.iter()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn diagnostics_keep_order_and_track_errors() {
        let mut diags = Diagnostics::new();
        diags.warning(Diagnostic::new(codes::CHOICES_NO_CONFLICT, "no effect"));
        assert!(!diags.has_errors());

        let checked: Checked<()> = Err(diags.error(
            Diagnostic::new(codes::LAYOUT_OVERLAP, "overlap")
                .with_primary(SourceLocation::new(Origin::Builtin("builtin:test")))
                .with_hint("separate the directories"),
        ));
        assert!(checked.is_err());
        assert!(diags.has_errors());
        assert!(diags.contains(codes::LAYOUT_OVERLAP));
        let severities: Vec<_> = diags.iter().map(|d| d.severity).collect();
        assert_eq!(severities, [Severity::Warning, Severity::Error]);
    }

    #[test]
    fn diagnostic_codes_are_unique_and_well_formed() {
        let mut seen = BTreeSet::new();
        for code in codes::ALL {
            let text = code.as_str();
            assert!(seen.insert(text), "duplicate code {text}");
            let (prefix, rest) = text.split_once('.').unwrap_or(("", ""));
            assert!(
                [
                    "config",
                    "profile",
                    "layout",
                    "values",
                    "template",
                    "preflight",
                    "target",
                    "plan",
                    "apply",
                    "choices",
                    "exec",
                    "recovery",
                    "manage",
                    "query",
                    "init",
                    "lock",
                    "host",
                ]
                .contains(&prefix),
                "unknown prefix in {text}"
            );
            assert!(
                !rest.is_empty()
                    && rest
                        .chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                "malformed code {text}"
            );
        }
    }
}
