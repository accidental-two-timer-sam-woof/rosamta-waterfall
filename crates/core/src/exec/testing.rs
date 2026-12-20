//! `ApprovedPlan` builder for tests (feature `test-support`).

use super::ApprovedPlan;
use crate::plan::ApplyPlan;

impl ApprovedPlan {
    pub fn for_tests(plan: ApplyPlan) -> Self {
        Self(plan)
    }
}
