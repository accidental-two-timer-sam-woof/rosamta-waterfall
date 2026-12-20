//! Target sets, record matching, and the §5.11 decision table (SDS §4.12).

use std::collections::BTreeMap;
use std::sync::Arc;

use super::choices::Selections;
use super::decide::{self, CleanupFacts, Decision, EnabledFacts};
use super::{
    Action, ApplyPlan, Choice, DesiredContent, Disposition, ItemOrigin, PlanBudget, PlanInput,
    PlanItem, Planner, TargetEntry, TargetSet,
};
use crate::config::{EffectiveConfig, EnabledOutputs, OutputDefinition};
use crate::diag::{Checked, Diagnostic, Diagnostics, Reported, Subject, codes};
use crate::host::Platform;
use crate::name::OutputName;
use crate::path::HomePath;
use crate::ports::{
    Content, EntryState, FileId, FsError, FsErrorKind, LocationKey, Observation, PersistentId,
    Relation,
};
use crate::state::ManagedOutputRecord;
use crate::template::LoadedSource;

/// The part of a file name that marks a temporary file (§5.2).
const TEMP_MARKER: &str = ".rosamta-tmp.";

/// How many outputs `plan.budget-exceeded` lists.
const LARGEST_LISTED: usize = 5;

pub(super) fn targets(
    planner: &Planner<'_>,
    config: &EffectiveConfig,
    enabled: &EnabledOutputs,
) -> TargetSet {
    let platform = planner.host.platform;
    let mut entries = Vec::new();
    for (name, _) in enabled.iter() {
        let targets = match config.manifest.get(name) {
            Some(def) => &def.targets,
            None => match config.manifest.broken_targets().find(|(n, _)| *n == name) {
                Some((_, targets)) => targets,
                None => continue,
            },
        };
        let Some(raw) = targets.get(platform) else {
            continue;
        };
        // `check_inputs` reports targets that cannot be expanded.
        let Ok(path) = raw.value.expand(planner.host) else {
            continue;
        };
        entries.push(TargetEntry {
            output: name.clone(),
            key: planner.fs.location_key(&path),
            path,
            declared_at: raw.at.clone(),
        });
    }
    // A link on the path of a reserved directory fails every command
    // before planning (§6.1), so a failed walk is left out.
    let reserved = planner
        .layout
        .reserved()
        .into_iter()
        .filter_map(|r| {
            let key = planner.fs.location_key(r.path()).ok()?;
            Some((r, key))
        })
        .collect();
    TargetSet { entries, reserved }
}

pub(super) fn plan(
    planner: &Planner<'_>,
    input: &PlanInput<'_>,
    budget: &PlanBudget,
    diags: &mut Diagnostics,
) -> Checked<ApplyPlan> {
    let mut run = Run {
        planner,
        input,
        budget: Tally::new(budget),
        selections: Selections::new(planner.fs, input.choices),
        home: None,
        failed: None,
    };
    let records: Vec<RecordSlot<'_>> = input
        .state
        .file
        .records()
        .map(|record| RecordSlot {
            record,
            key: planner.fs.location_key(&record.target),
        })
        .collect();
    let mut enabled: Vec<(&TargetEntry, &OutputDefinition)> = input
        .targets
        .entries
        .iter()
        .filter(|entry| input.enabled.contains(&entry.output))
        .filter_map(|entry| Some((entry, input.config.manifest.get(&entry.output)?)))
        .collect();
    enabled.sort_by(|a, b| a.0.path.cmp(&b.0.path));

    let entries: Vec<&TargetEntry> = enabled.iter().map(|(entry, _)| *entry).collect();
    let matches = match_records(&records, &entries);
    let mut cleanup = Vec::new();
    for (index, slot) in records.iter().enumerate() {
        if matches.chosen.contains(&Some(index)) {
            continue;
        }
        let shared = matches.shared[index];
        if let Some(item) = run.cleanup_item(slot, shared, diags)? {
            cleanup.push(item);
        }
    }
    let mut items: Vec<Drafted> = Vec::new();
    for (index, (entry, def)) in enabled.iter().enumerate() {
        let matched: Vec<&ManagedOutputRecord> = matches.by_enabled[index]
            .iter()
            .map(|&j| records[j].record)
            .collect();
        let chosen = matches.chosen[index].map(|j| records[j].record);
        if let Some(item) = run.enabled_item(entry, def, &matched, chosen, diags)? {
            items.push(item);
        }
    }
    run.selections.report_unknown(diags, &mut run.failed);
    if let Some(reported) = run.failed {
        return Err(reported);
    }

    for item in &mut items {
        run.free_deleted_ancestor(item, &cleanup);
    }
    cleanup.sort_by(|a, b| a.item.target.cmp(&b.item.target));
    items.sort_by(|a, b| a.item.target.cmp(&b.item.target));
    let items = cleanup
        .into_iter()
        .chain(items)
        .map(|drafted| drafted.item)
        .collect();
    Ok(ApplyPlan {
        items,
        state: input.state.clone(),
        strict: input.choices.strict,
    })
}

/// A record and its location key.
struct RecordSlot<'a> {
    record: &'a ManagedOutputRecord,
    key: Result<LocationKey, FsError>,
}

/// A plan item and the location key used for choices and ancestors.
struct Drafted {
    item: PlanItem,
    key: Option<LocationKey>,
}

/// Which records each enabled output matched.
struct Matches {
    /// For each enabled output, the records with the same location key.
    by_enabled: Vec<Vec<usize>>,
    /// For each enabled output, the record that becomes `record_before`.
    chosen: Vec<Option<usize>>,
    /// For each record, whether another record has the same location key.
    shared: Vec<bool>,
}

/// Matches records to enabled outputs by location key, whatever their
/// names (§4.12). When several records share a key, none is confirmed;
/// the one whose target is spelled like the output's becomes
/// `record_before`, so that a new record replaces it.
fn match_records(records: &[RecordSlot<'_>], enabled: &[&TargetEntry]) -> Matches {
    let same = |a: &Result<LocationKey, FsError>, b: &Result<LocationKey, FsError>| match (a, b) {
        (Ok(a), Ok(b)) => a.relation(b) == Relation::Same,
        _ => false,
    };
    let shared = (0..records.len())
        .map(|i| (0..records.len()).any(|j| i != j && same(&records[i].key, &records[j].key)))
        .collect();
    let mut by_enabled = Vec::with_capacity(enabled.len());
    let mut chosen = Vec::with_capacity(enabled.len());
    for entry in enabled {
        let found: Vec<usize> = (0..records.len())
            .filter(|&j| same(&records[j].key, &entry.key))
            .collect();
        let pick = match found.as_slice() {
            [only] => Some(*only),
            _ => found
                .iter()
                .copied()
                .find(|&j| records[j].record.target == entry.path),
        };
        by_enabled.push(found);
        chosen.push(pick);
    }
    Matches {
        by_enabled,
        chosen,
        shared,
    }
}

/// The state of one `plan` call.
struct Run<'p, 'a> {
    planner: &'p Planner<'a>,
    input: &'p PlanInput<'p>,
    budget: Tally,
    selections: Selections<'p>,
    home: Option<FileId>,
    /// The first error that does not stop planning at once.
    failed: Option<Reported>,
}

impl Run<'_, '_> {
    fn cleanup_item(
        &mut self,
        slot: &RecordSlot<'_>,
        shared: bool,
        diags: &mut Diagnostics,
    ) -> Checked<Option<Drafted>> {
        let record = slot.record;
        let key = match &slot.key {
            Ok(key) => Some(key.clone()),
            Err(e) if is_link_in_path(e) => None,
            Err(e) => {
                self.inspect_failed(&record.target, &record.output, e, diags);
                return Ok(None);
            }
        };
        let inspected = match self.inspect(&record.target, &record.output, diags)? {
            Inspected::Done(observation, current) => Some((observation, current)),
            Inspected::LinkInPath(_) => None,
            Inspected::Failed => return Ok(None),
        };
        let confirmed = match &inspected {
            Some((observation, _)) => {
                self.parent_id(observation, &record.output, diags) == Some(record.parent)
            }
            None => false,
        };
        let facts = CleanupFacts {
            record,
            entry: inspected.as_ref().map(|(o, _)| &o.entry),
            reserved: self.is_reserved(record, key.as_ref()),
            shared,
            confirmed,
        };
        let mut decision = decide::cleanup(&facts, false);
        let modified = decision.is_modified_cleanup() && !record.forget_pending;
        if self
            .selections
            .delete_for(key.as_ref(), &record.target, modified, diags)
        {
            decision = decide::cleanup(&facts, true);
        }
        self.selections
            .drift_for(key.as_ref(), &record.target, false, diags, &mut self.failed);
        if record.forget_pending {
            decision = decide::forget_pending(decision);
        }
        let (observation, current) =
            inspected.unwrap_or_else(|| (unobserved(&record.target), None));
        Ok(Some(Drafted {
            item: item(
                record.output.clone(),
                ItemOrigin::Cleanup,
                decision,
                observation,
                current,
                None,
                Some(record.clone()),
            ),
            key,
        }))
    }

    fn enabled_item(
        &mut self,
        entry: &TargetEntry,
        def: &OutputDefinition,
        matched: &[&ManagedOutputRecord],
        chosen: Option<&ManagedOutputRecord>,
        diags: &mut Diagnostics,
    ) -> Checked<Option<Drafted>> {
        let key = match &entry.key {
            Ok(key) => key.clone(),
            // `check_targets` reports a failed walk before planning.
            Err(e) => {
                self.inspect_failed(&entry.path, &def.name, e, diags);
                return Ok(None);
            }
        };
        let Some(desired) = self.desired(def, diags)? else {
            return Ok(None);
        };
        let (observation, current) = match self.inspect(&entry.path, &def.name, diags)? {
            Inspected::Done(observation, current) => (observation, current),
            // `check_targets` reports a link among the parents first.
            Inspected::LinkInPath(e) => {
                self.inspect_failed(&entry.path, &def.name, &e, diags);
                return Ok(None);
            }
            Inspected::Failed => return Ok(None),
        };
        // Several records with the same key are all unconfirmed.
        let confirmed = match (matched, chosen) {
            ([_], Some(record)) => {
                let parent = self.parent_id(&observation, &def.name, diags);
                (parent == Some(record.parent)).then_some(record)
            }
            _ => None,
        };
        let facts = EnabledFacts {
            ownership: def.ownership.value,
            takeover: def.takeover.value,
            confirmed,
            entry: &observation.entry,
            desired: desired.metadata(),
        };
        let forget = matched.iter().any(|r| r.forget_pending);
        let mut decision = decide::enabled(&facts, None);
        let conflict = decision.is_drift_conflict() && !forget;
        if let Some(choice) =
            self.selections
                .drift_for(Some(&key), &entry.path, conflict, diags, &mut self.failed)
        {
            decision = decide::enabled(&facts, Some(choice));
        }
        self.selections
            .delete_for(Some(&key), &entry.path, false, diags);
        if forget {
            decision = decide::forget_pending(decision);
        }
        let decision = decide::rename(decision, chosen, &def.name);
        let origin = ItemOrigin::Enabled {
            declared_at: def.declared_at.clone(),
            ownership: def.ownership.value,
            takeover: def.takeover.value,
        };
        Ok(Some(Drafted {
            item: item(
                def.name.clone(),
                origin,
                decision,
                observation,
                current,
                Some(desired),
                chosen.cloned(),
            ),
            key: Some(key),
        }))
    }

    /// Renders a template or copies the loaded verbatim bytes. `Ok(None)`
    /// when an error that does not stop planning was recorded.
    fn desired(
        &mut self,
        def: &OutputDefinition,
        diags: &mut Diagnostics,
    ) -> Checked<Option<DesiredContent>> {
        let bytes: Arc<[u8]> = match self.input.sources.get(&def.name) {
            Some(LoadedSource::Template(compiled)) => {
                let rendered = match compiled.render(self.input.values, diags) {
                    Ok(rendered) => rendered,
                    Err(reported) => {
                        self.failed.get_or_insert(reported);
                        return Ok(None);
                    }
                };
                self.budget.count(&def.name, rendered.len() as u64, diags)?;
                Arc::from(rendered)
            }
            Some(LoadedSource::Verbatim { bytes, .. }) => {
                // Counted in `used_bytes` when the source was loaded.
                self.budget.note(&def.name, bytes.len() as u64);
                Arc::from(bytes.as_slice())
            }
            None => {
                let reported = diags.error(
                    Diagnostic::new(
                        codes::TEMPLATE_READ_FAILED,
                        format!("the source of {} was not loaded", def.name),
                    )
                    .with_primary(def.source.at.clone())
                    .with_subject(Subject::Output(def.name.clone())),
                );
                self.failed.get_or_insert(reported);
                return Ok(None);
            }
        };
        let unix = matches!(
            self.planner.host.platform,
            Platform::Linux | Platform::Macos
        );
        let mode = def.permissions.as_ref().filter(|_| unix).map(|p| p.value);
        Ok(Some(DesiredContent::new(bytes, mode)))
    }

    /// Observes `at` once, keeping the content of a regular file when the
    /// caller asked for it.
    fn inspect(
        &mut self,
        at: &HomePath,
        output: &OutputName,
        diags: &mut Diagnostics,
    ) -> Checked<Inspected> {
        let content = if self.input.keep_current {
            Content::Keep {
                max_bytes: self.budget.remaining(),
            }
        } else {
            Content::Discard
        };
        match self.planner.fs.inspect(at, content) {
            Ok(inspection) => {
                let current = match inspection.content {
                    Some(bytes) => {
                        self.budget.count(output, bytes.len() as u64, diags)?;
                        Some(Arc::from(bytes))
                    }
                    None => None,
                };
                Ok(Inspected::Done(inspection.observation, current))
            }
            Err(e) => match e.kind {
                // The limit was the remaining budget.
                FsErrorKind::TooLarge { size, .. } => {
                    Err(self.budget.overflow(output, size, diags))
                }
                _ if is_link_in_path(&e) => Ok(Inspected::LinkInPath(e)),
                _ => {
                    self.inspect_failed(at, output, &e, diags);
                    Ok(Inspected::Failed)
                }
            },
        }
    }

    fn inspect_failed(
        &mut self,
        at: &HomePath,
        output: &OutputName,
        e: &FsError,
        diags: &mut Diagnostics,
    ) {
        let reported = diags.error(
            Diagnostic::new(codes::PLAN_INSPECT_FAILED, format!("cannot observe {e}"))
                .with_subject(Subject::Output(output.clone()))
                .with_subject(Subject::Path(at.clone())),
        );
        self.failed.get_or_insert(reported);
    }

    /// The persistent identity of the parent directory of an observed
    /// target, or `None` when the parent is missing.
    fn parent_id(
        &mut self,
        observation: &Observation,
        output: &OutputName,
        diags: &mut Diagnostics,
    ) -> Option<PersistentId> {
        let depth = observation.at.depth();
        if depth == 1 {
            let home = match self.home {
                Some(home) => home,
                None => match self.planner.fs.home_id() {
                    Ok(home) => *self.home.insert(home),
                    Err(e) => {
                        self.inspect_failed(&observation.at, output, &e, diags);
                        return None;
                    }
                },
            };
            return Some(home.persistent());
        }
        if observation.parents.len() == depth - 1 {
            observation.parents.last().map(FileId::persistent)
        } else {
            None
        }
    }

    /// A record inside a reserved directory or on a temporary file (§5.2).
    fn is_reserved(&self, record: &ManagedOutputRecord, key: Option<&LocationKey>) -> bool {
        if record.target.file_name().contains(TEMP_MARKER) {
            return true;
        }
        let layout = self.planner.layout;
        if layout
            .reserved()
            .iter()
            .any(|r| record.target.starts_with(r.path()))
        {
            return true;
        }
        key.is_some_and(|key| {
            self.input.targets.reserved.iter().any(|(_, reserved)| {
                matches!(reserved.relation(key), Relation::Same | Relation::Ancestor)
            })
        })
    }

    /// §4.12: when a parent level of a new target is an old output that
    /// this batch deletes, the target is observed as missing from there.
    fn free_deleted_ancestor(&self, drafted: &mut Drafted, cleanup: &[Drafted]) {
        let observation = &mut drafted.item.observation;
        let EntryState::Missing {
            blocker: Some((blocker, _)),
        } = &observation.entry
        else {
            return;
        };
        let Ok(blocker_key) = self.planner.fs.location_key(blocker) else {
            return;
        };
        let deleted = cleanup.iter().any(|old| {
            old.item.action == Action::Delete
                && matches!(
                    old.item.disposition,
                    Disposition::Proceed | Disposition::Resolve(Choice::Delete)
                )
                && old
                    .key
                    .as_ref()
                    .is_some_and(|k| k.relation(&blocker_key) == Relation::Same)
        });
        if deleted {
            observation.entry = EntryState::Missing { blocker: None };
        }
    }
}

enum Inspected {
    Done(Observation, Option<Arc<[u8]>>),
    LinkInPath(FsError),
    /// Reported as `plan.inspect-failed`.
    Failed,
}

fn is_link_in_path(e: &FsError) -> bool {
    matches!(e.kind, FsErrorKind::LinkInPath { .. })
}

/// The observation of a record whose path has a link among its parents:
/// nothing past home could be observed. The item is retained, so no
/// operation checks it.
fn unobserved(at: &HomePath) -> Observation {
    Observation {
        at: at.clone(),
        parents: Vec::new(),
        entry: EntryState::Missing { blocker: None },
    }
}

fn item(
    output: OutputName,
    origin: ItemOrigin,
    decision: Decision,
    observation: Observation,
    current: Option<Arc<[u8]>>,
    desired: Option<DesiredContent>,
    record_before: Option<ManagedOutputRecord>,
) -> PlanItem {
    PlanItem {
        output,
        target: observation.at.clone(),
        origin,
        action: decision.action,
        disposition: decision.disposition,
        drift: decision.drift,
        observation,
        current,
        desired,
        record_before,
        record: decision.record,
    }
}

/// The bytes a plan keeps in memory (§4.12).
struct Tally {
    max: u64,
    total: u64,
    /// Every output's bytes, including verbatim sources counted before
    /// `plan`, for the `plan.budget-exceeded` message.
    by_output: BTreeMap<OutputName, u64>,
}

impl Tally {
    fn new(budget: &PlanBudget) -> Self {
        Self {
            max: budget.max_total_bytes,
            total: budget.used_bytes,
            by_output: BTreeMap::new(),
        }
    }

    fn remaining(&self) -> u64 {
        self.max.saturating_sub(self.total)
    }

    /// Adds bytes already counted in `used_bytes`.
    fn note(&mut self, output: &OutputName, bytes: u64) {
        *self.by_output.entry(output.clone()).or_default() += bytes;
    }

    /// Adds bytes to the total; fails once the total exceeds the limit.
    fn count(&mut self, output: &OutputName, bytes: u64, diags: &mut Diagnostics) -> Checked<()> {
        self.note(output, bytes);
        self.total = self.total.saturating_add(bytes);
        if self.total > self.max {
            Err(self.exceeded(diags))
        } else {
            Ok(())
        }
    }

    /// Reports a file that was not read because it did not fit.
    fn overflow(&mut self, output: &OutputName, bytes: u64, diags: &mut Diagnostics) -> Reported {
        self.note(output, bytes);
        self.total = self.total.saturating_add(bytes);
        self.exceeded(diags)
    }

    fn exceeded(&self, diags: &mut Diagnostics) -> Reported {
        let mut largest: Vec<(&OutputName, u64)> = self
            .by_output
            .iter()
            .map(|(name, &bytes)| (name, bytes))
            .collect();
        largest.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        largest.truncate(LARGEST_LISTED);
        let list = largest
            .iter()
            .map(|(name, bytes)| format!("{name} ({bytes} bytes)"))
            .collect::<Vec<_>>()
            .join(", ");
        let mut diagnostic = Diagnostic::new(
            codes::PLAN_BUDGET_EXCEEDED,
            format!(
                "the plan needs {} bytes in memory, more than the {} byte limit; largest outputs: {list}",
                self.total, self.max
            ),
        )
        .with_hint("apply fewer outputs at a time, or make the large files smaller");
        for (name, _) in largest {
            diagnostic = diagnostic.with_subject(Subject::Output(name.clone()));
        }
        diags.error(diagnostic)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::diag::{Origin, SourceLocation};
    use crate::ports::Sha256;
    use crate::state::ComparisonMetadata;

    fn key(existing: &[u64], missing: &[&str]) -> LocationKey {
        LocationKey::new(
            existing.iter().map(|n| FileId::unix(1, *n)).collect(),
            missing.iter().map(|s| (*s).to_owned()).collect(),
        )
    }

    fn record(target: &str) -> ManagedOutputRecord {
        let meta = ComparisonMetadata {
            sha256: Sha256::digest(b""),
            mode: None,
        };
        ManagedOutputRecord {
            output: "old".parse().unwrap(),
            target: HomePath::parse(target).unwrap(),
            parent: PersistentId {
                volume: None,
                file: 1,
            },
            observed: meta,
            desired: meta,
            forget_pending: false,
        }
    }

    fn entry(target: &str, key: Result<LocationKey, FsError>) -> TargetEntry {
        TargetEntry {
            output: "new".parse().unwrap(),
            path: HomePath::parse(target).unwrap(),
            declared_at: SourceLocation::new(Origin::Builtin("builtin:test")),
            key,
        }
    }

    fn link_error(at: &str) -> FsError {
        let at = HomePath::parse(at).unwrap();
        FsError::new(
            FsErrorKind::LinkInPath {
                component: at.clone(),
                points_to: None,
            },
            at,
        )
    }

    #[test]
    fn records_match_by_location_key_whatever_their_spelling() {
        let records = [record(".Config/app.conf"), record(".config/other.conf")];
        let slots = [
            RecordSlot {
                record: &records[0],
                key: Ok(key(&[2, 3], &[])),
            },
            RecordSlot {
                record: &records[1],
                key: Ok(key(&[2], &["other.conf"])),
            },
        ];
        let app = entry(".config/app.conf", Ok(key(&[2, 3], &[])));
        let missing = entry(".config/new.conf", Ok(key(&[2], &["new.conf"])));
        let matches = match_records(&slots, &[&app, &missing]);
        assert_eq!(matches.by_enabled, vec![vec![0], vec![]]);
        assert_eq!(matches.chosen, vec![Some(0), None]);
        assert_eq!(matches.shared, vec![false, false]);
    }

    #[test]
    fn records_sharing_a_key_are_all_shared() {
        let records = [
            record(".Config/app.conf"),
            record(".config/app.conf"),
            record(".CONFIG/app.conf"),
        ];
        let slots: Vec<RecordSlot<'_>> = records
            .iter()
            .map(|record| RecordSlot {
                record,
                key: Ok(key(&[2, 3], &[])),
            })
            .collect();
        let spelled = entry(".config/app.conf", Ok(key(&[2, 3], &[])));
        let matches = match_records(&slots, &[&spelled]);
        assert_eq!(matches.by_enabled, vec![vec![0, 1, 2]]);
        // The record spelled like the target becomes `record_before`.
        assert_eq!(matches.chosen, vec![Some(1)]);
        assert_eq!(matches.shared, vec![true, true, true]);

        let unspelled = entry(".conFig/app.conf", Ok(key(&[2, 3], &[])));
        assert_eq!(match_records(&slots, &[&unspelled]).chosen, vec![None]);
    }

    #[test]
    fn failed_walks_never_match() {
        let records = [record("link/app.conf")];
        let slots = [RecordSlot {
            record: &records[0],
            key: Err(link_error("link")),
        }];
        let target = entry("link/app.conf", Err(link_error("link")));
        let matches = match_records(&slots, &[&target]);
        assert_eq!(matches.by_enabled, vec![Vec::<usize>::new()]);
        assert_eq!(matches.chosen, vec![None]);
        assert_eq!(matches.shared, vec![false]);
    }
}
