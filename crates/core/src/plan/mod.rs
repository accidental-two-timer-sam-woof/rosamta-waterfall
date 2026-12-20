//! Plans and the §5.11 decisions (SDS §4.12, C3). Preview, status, and
//! apply share one `Planner`.

mod choices;
mod decide;
mod planner;
#[cfg(any(test, feature = "test-support"))]
mod testing;

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::config::{EffectiveConfig, EnabledOutputs, Ownership};
use crate::diag::{Checked, Diagnostics, Located, SourceLocation};
use crate::host::HostContext;
use crate::layout::{Layout, Reserved};
use crate::name::OutputName;
use crate::path::HomePath;
use crate::ports::{EntryKind, FsError, FsObserve, LocationKey, Observation, Sha256};
use crate::state::{ComparisonMetadata, LoadedState, ManagedOutputRecord};
use crate::template::{LoadedSource, TemplateValues};

#[cfg(any(test, feature = "test-support"))]
pub use testing::PlanItemBuilder;

/// Holds only `FsObserve`, so it cannot write (FR-PLN-004).
pub struct Planner<'a> {
    fs: &'a dyn FsObserve,
    host: &'a HostContext,
    layout: &'a Layout,
}

impl<'a> Planner<'a> {
    pub fn new(fs: &'a dyn FsObserve, host: &'a HostContext, layout: &'a Layout) -> Self {
        Self { fs, host, layout }
    }

    /// The targets, without rendering, for `PreflightChecker::check_targets`.
    pub fn targets(&self, config: &EffectiveConfig, enabled: &EnabledOutputs) -> TargetSet {
        planner::targets(self, config, enabled)
    }

    /// Adds each item to `budget` and stops rendering and reading as soon
    /// as it is exceeded.
    pub fn plan(
        &self,
        input: &PlanInput<'_>,
        budget: &PlanBudget,
        diags: &mut Diagnostics,
    ) -> Checked<ApplyPlan> {
        planner::plan(self, input, budget, diags)
    }
}

/// The bytes a plan may keep in memory: desired contents and the current
/// contents a preview keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanBudget {
    /// 256 MiB by default.
    pub max_total_bytes: u64,
    /// Bytes counted before `plan`, that is, the loaded verbatim sources.
    pub used_bytes: u64,
}

impl Default for PlanBudget {
    fn default() -> Self {
        Self {
            max_total_bytes: 256 * 1024 * 1024,
            used_bytes: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetSet {
    pub entries: Vec<TargetEntry>,
    pub reserved: Vec<(Reserved, LocationKey)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TargetEntry {
    pub output: OutputName,
    pub path: HomePath,
    /// The `target` location (FR-PLN-009).
    pub declared_at: SourceLocation,
    /// An error when the walk failed, such as a linked parent.
    pub key: Result<LocationKey, FsError>,
}

/// The checked inputs of a plan.
pub struct PlanInput<'a> {
    pub config: &'a EffectiveConfig,
    pub enabled: &'a EnabledOutputs,
    pub sources: &'a BTreeMap<OutputName, LoadedSource>,
    pub values: &'a TemplateValues,
    pub state: &'a LoadedState,
    pub targets: &'a TargetSet,
    pub choices: &'a Choices,
    /// Keep current contents for a preview diff (FR-PLN-003).
    pub keep_current: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choices {
    pub strict: bool,
    /// FR-DRF-005, FR-DRF-006
    pub drift: Vec<(Selector, DriftChoice)>,
    /// FR-DRF-014
    pub delete_modified: Vec<Selector>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Selector {
    All,
    Path(Located<HomePath>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriftChoice {
    Overwrite,
    Accept,
}

/// A plan. The state loaded while planning is not public; `Executor` gets
/// it through `ApprovedPlan` (§4.14).
#[derive(Debug, Clone, PartialEq)]
pub struct ApplyPlan {
    items: Vec<PlanItem>,
    state: LoadedState,
    strict: bool,
}

impl ApplyPlan {
    /// In execution order, which is also the preview order.
    pub fn items(&self) -> &[PlanItem] {
        &self.items
    }

    pub fn drift_conflicts(&self) -> impl Iterator<Item = &PlanItem> {
        self.items
            .iter()
            .filter(|item| item.disposition == Disposition::Retain(RetainReason::DriftConflict))
    }

    /// Strict mode with any drift conflict (FR-DRF-009).
    pub fn strict_blocked(&self) -> bool {
        self.strict && self.drift_conflicts().next().is_some()
    }

    /// The bytes counted against `PlanBudget`.
    pub fn total_desired_bytes(&self) -> u64 {
        self.items
            .iter()
            .filter_map(|item| item.desired.as_ref())
            .map(|d| d.bytes().len() as u64)
            .sum()
    }

    /// The state loaded while planning; `ApprovedPlan::state_base` exposes
    /// it to `Executor`.
    pub(crate) fn state(&self) -> &LoadedState {
        &self.state
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanItem {
    pub output: OutputName,
    pub target: HomePath,
    pub origin: ItemOrigin,
    pub action: Action,
    pub disposition: Disposition,
    /// An external change (FR-DRF-001), including accepted or overwritten
    /// ones.
    pub drift: bool,
    /// The planning observation; every operation is checked against it.
    pub observation: Observation,
    /// With `keep_current`, the current content of a regular file.
    pub current: Option<Arc<[u8]>>,
    /// The desired content N of an enabled output; `None` for cleanup.
    pub desired: Option<DesiredContent>,
    pub record_before: Option<ManagedOutputRecord>,
    pub record: RecordChange,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemOrigin {
    Enabled {
        declared_at: SourceLocation,
        ownership: Ownership,
        takeover: bool,
    },
    Cleanup,
}

/// C3 `action`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Create,
    Update,
    Delete,
    Unchanged,
}

/// C3 `disposition`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    /// Follow the rules, including record-only updates.
    Proceed,
    /// Back up an unmanaged target, then write (FR-MAN-019).
    Takeover,
    /// What the user chose.
    Resolve(Choice),
    Retain(RetainReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Overwrite,
    Accept,
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetainReason {
    /// FR-DRF-004; strict mode also blocks the batch.
    DriftConflict,
    /// Unmanaged and no takeover (FR-MAN-020).
    Unmanaged(EntryKind),
    /// An old output to clean up was modified (FR-DRF-013).
    Modified,
    /// An old target to clean up is not a regular file.
    UnsupportedType(EntryKind),
    /// The record's location cannot be confirmed (§5.11, A5).
    LocationUnconfirmed,
    /// The record points into a reserved location (§5.2).
    Reserved,
    /// A `forget` has not finished (§5.13).
    ForgetPending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordChange {
    /// `record_before` stays.
    Keep,
    /// Only rename `record_before` to this item's output.
    Rename,
    /// Delete `record_before`.
    Remove,
    /// Replace `record_before`, or add a record.
    Put {
        observed: ComparisonMetadata,
        desired: ComparisonMetadata,
    },
}

/// The desired content: the bytes rendered or read while planning, never
/// modified afterwards. Only `Planner` builds one (§11.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredContent {
    bytes: Arc<[u8]>,
    metadata: ComparisonMetadata,
}

impl DesiredContent {
    /// Computes the SHA-256 of `bytes`; `mode` is the declared permission
    /// on Linux and macOS.
    #[allow(dead_code, reason = "Planner::plan will call it")]
    pub(crate) fn new(bytes: Arc<[u8]>, mode: Option<crate::name::Permissions>) -> Self {
        let metadata = ComparisonMetadata {
            sha256: Sha256::digest(&bytes),
            mode,
        };
        Self { bytes, metadata }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// N
    pub fn metadata(&self) -> &ComparisonMetadata {
        &self.metadata
    }
}
