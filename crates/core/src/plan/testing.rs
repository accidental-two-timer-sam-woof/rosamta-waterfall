//! `PlanItem` and `ApplyPlan` builders for tests (feature `test-support`).

use std::sync::Arc;

use super::{Action, ApplyPlan, DesiredContent, Disposition, ItemOrigin, PlanItem, RecordChange};
use crate::name::{OutputName, Permissions};
use crate::ports::Observation;
use crate::state::{LoadedState, ManagedOutputRecord};

impl DesiredContent {
    pub fn for_tests(bytes: &[u8], mode: Option<Permissions>) -> Self {
        Self::new(Arc::from(bytes), mode)
    }
}

/// Builds a [`PlanItem`]. The defaults are a cleanup item that is
/// unchanged, proceeds, and keeps its record.
#[derive(Debug)]
pub struct PlanItemBuilder {
    item: PlanItem,
}

impl PlanItemBuilder {
    pub fn origin(mut self, origin: ItemOrigin) -> Self {
        self.item.origin = origin;
        self
    }

    pub fn action(mut self, action: Action) -> Self {
        self.item.action = action;
        self
    }

    pub fn disposition(mut self, disposition: Disposition) -> Self {
        self.item.disposition = disposition;
        self
    }

    pub fn drift(mut self, drift: bool) -> Self {
        self.item.drift = drift;
        self
    }

    pub fn current(mut self, bytes: &[u8]) -> Self {
        self.item.current = Some(Arc::from(bytes));
        self
    }

    pub fn desired(mut self, desired: DesiredContent) -> Self {
        self.item.desired = Some(desired);
        self
    }

    pub fn record_before(mut self, record: ManagedOutputRecord) -> Self {
        self.item.record_before = Some(record);
        self
    }

    pub fn record(mut self, record: RecordChange) -> Self {
        self.item.record = record;
        self
    }

    pub fn build(self) -> PlanItem {
        self.item
    }
}

impl PlanItem {
    pub fn builder(output: OutputName, observation: Observation) -> PlanItemBuilder {
        PlanItemBuilder {
            item: PlanItem {
                output,
                target: observation.at.clone(),
                origin: ItemOrigin::Cleanup,
                action: Action::Unchanged,
                disposition: Disposition::Proceed,
                drift: false,
                observation,
                current: None,
                desired: None,
                record_before: None,
                record: RecordChange::Keep,
            },
        }
    }
}

impl ApplyPlan {
    pub fn for_tests(items: Vec<PlanItem>, state: LoadedState, strict: bool) -> Self {
        Self {
            items,
            state,
            strict,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::path::HomePath;
    use crate::plan::RetainReason;

    #[test]
    fn plan_builders_drive_the_plan_accessors() {
        let at = HomePath::parse(".gitconfig").unwrap();
        let name: OutputName = "gitconfig".parse().unwrap();
        let desired = DesiredContent::for_tests(b"[user]\n", Permissions::new(0o644));
        assert_eq!(desired.bytes(), b"[user]\n");
        let conflict = PlanItem::builder(
            name.clone(),
            Observation::missing_for_tests(at.clone(), vec![]),
        )
        .action(Action::Update)
        .disposition(Disposition::Retain(RetainReason::DriftConflict))
        .drift(true)
        .desired(desired)
        .build();
        let state = LoadedState::empty_for_tests(
            HomePath::parse(".local/state/rosamta/state.json").unwrap(),
        );

        let plan = ApplyPlan::for_tests(vec![conflict.clone()], state.clone(), true);
        assert!(plan.strict_blocked());
        assert_eq!(plan.total_desired_bytes(), 7);
        assert_eq!(plan.drift_conflicts().count(), 1);
        assert_eq!(plan.state(), &state);

        let relaxed = ApplyPlan::for_tests(vec![conflict], state, false);
        assert!(!relaxed.strict_blocked());
    }
}
