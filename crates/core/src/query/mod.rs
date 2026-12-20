//! Read-only queries (SDS §4.9). Holds only `FsObserve`, so it cannot write
//! or lock (FR-QRY-006).

mod hint;
mod service;

use std::path::PathBuf;

use crate::config::{EffectiveConfig, LocalSettings, Ownership, RawValue, SourceSpec};
use crate::diag::{Checked, Diagnostics, Located, SourceLocation};
use crate::host::HostContext;
use crate::layout::Layout;
use crate::name::{FieldRef, ModuleName, OutputName, Permissions};
use crate::path::HomePath;
use crate::ports::FsObserve;
use crate::resolve::{ResolvedValues, ValueSource};
use crate::template::{References, SourceLoader};

pub struct QueryService<'a> {
    fs: &'a dyn FsObserve,
    host: &'a HostContext,
    layout: &'a Layout,
    config: &'a EffectiveConfig,
    local: &'a LocalSettings,
    values: &'a ResolvedValues,
    sources: &'a SourceLoader<'a>,
}

impl<'a> QueryService<'a> {
    #[allow(
        clippy::too_many_arguments,
        reason = "one argument per dependency (§4.9)"
    )]
    pub fn new(
        fs: &'a dyn FsObserve,
        host: &'a HostContext,
        layout: &'a Layout,
        config: &'a EffectiveConfig,
        local: &'a LocalSettings,
        values: &'a ResolvedValues,
        sources: &'a SourceLoader<'a>,
    ) -> Self {
        Self {
            fs,
            host,
            layout,
            config,
            local,
            values,
            sources,
        }
    }

    /// FR-MAN-026
    pub fn list_outputs(&self, diags: &mut Diagnostics) -> Vec<OutputListing> {
        service::list_outputs(self, diags)
    }

    /// FR-QRY-001, FR-QRY-002, FR-QRY-004
    pub fn find_outputs(&self, query: &RefQuery, diags: &mut Diagnostics) -> Checked<FindResult> {
        service::find_outputs(self, query, diags)
    }

    /// FR-QRY-003
    pub fn describe_output(
        &self,
        key: &OutputKey,
        diags: &mut Diagnostics,
    ) -> Checked<Vec<OutputDescription>> {
        service::describe_output(self, key, diags)
    }

    /// FR-PRF-013
    pub fn describe_value(
        &self,
        field: &FieldRef,
        diags: &mut Diagnostics,
    ) -> Checked<ResolvedValueDescription> {
        service::describe_value(self, field, diags)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefQuery {
    Module(ModuleName),
    Field(FieldRef),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputKey {
    Name(OutputName),
    /// An absolute path.
    Path(PathBuf),
}

/// The current platform's target, expanded, or why it is not available.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetDisplay {
    Path(HomePath),
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputSummary {
    pub name: OutputName,
    pub target: TargetDisplay,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListingKind {
    User,
    Builtin,
    BuiltinOverridden,
    BuiltinRemoved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputListing {
    pub summary: OutputSummary,
    pub kind: ListingKind,
    /// `None` for a removed built-in output.
    pub source: Option<SourceSpec>,
    pub ownership: Option<Ownership>,
    pub permissions: Option<Permissions>,
    pub takeover: Option<bool>,
    /// The rules that enable it.
    pub enabled_by: Vec<SourceLocation>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindResult {
    /// Outputs that reference the module or field.
    pub outputs: Vec<OutputSummary>,
    /// Outputs whose template could not be read or compiled.
    pub undetermined: Vec<OutputSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputDescription {
    pub summary: OutputSummary,
    pub source: SourceSpec,
    /// Empty for a verbatim copy.
    pub references: References,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedValueDescription {
    pub field: FieldRef,
    pub declared_at: SourceLocation,
    /// `None` for an optional field with no value in any layer.
    pub value: Option<Located<RawValue>>,
    pub source: Option<ValueSource>,
    pub overridden: Vec<ValueSource>,
}
