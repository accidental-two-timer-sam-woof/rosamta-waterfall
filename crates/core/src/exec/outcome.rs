//! Apply outcomes and their exit codes (SRS B-5).

use crate::diag::{Diagnostics, codes};

/// How an `apply` run ended.
///
/// Five outcomes share exit code 1, but each has its own JSON tag, so a
/// script can tell `rolled-back` from `rollback-failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    Completed,
    Partial,
    AllRetained,
    PreflightFailed,
    StrictBlocked,
    RolledBack,
    RollbackFailed,
}

impl ApplyOutcome {
    /// `Completed` is 0, `Partial` is 2, and every other outcome is 1.
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Completed => 0,
            Self::Partial => 2,
            Self::AllRetained
            | Self::PreflightFailed
            | Self::StrictBlocked
            | Self::RolledBack
            | Self::RollbackFailed => 1,
        }
    }

    pub const fn as_json_tag(&self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Partial => "partial",
            Self::AllRetained => "all-retained",
            Self::PreflightFailed => "preflight-failed",
            Self::StrictBlocked => "strict-blocked",
            Self::RolledBack => "rolled-back",
            Self::RollbackFailed => "rollback-failed",
        }
    }

    /// The outcome of a run without execution errors, from the number of
    /// items done and retained.
    pub const fn from_counts(done: usize, retained: usize) -> Self {
        match (done, retained) {
            // Includes the empty plan (FR-APL-006).
            (_, 0) => Self::Completed,
            // FR-APL-008
            (0, _) => Self::AllRetained,
            // FR-APL-007
            (_, _) => Self::Partial,
        }
    }

    /// The outcome when `apply` returned `Err`: `StrictBlocked` with an
    /// `apply.strict-conflict`, otherwise `PreflightFailed`.
    pub fn rejected(diags: &Diagnostics) -> Self {
        if diags.contains(codes::APPLY_STRICT_CONFLICT) {
            Self::StrictBlocked
        } else {
            Self::PreflightFailed
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_outcome_exit_code_table_matches_srs_b5() {
        // FR-APL-006: all done or an empty plan -> 0
        assert_eq!(ApplyOutcome::from_counts(5, 0).exit_code(), 0);
        assert_eq!(ApplyOutcome::from_counts(0, 0).exit_code(), 0);

        // FR-APL-007: some done and some retained -> 2
        assert_eq!(ApplyOutcome::from_counts(2, 1).exit_code(), 2);

        // FR-APL-008: all five failure outcomes -> 1
        assert_eq!(ApplyOutcome::PreflightFailed.exit_code(), 1);
        assert_eq!(ApplyOutcome::StrictBlocked.exit_code(), 1);
        assert_eq!(ApplyOutcome::RolledBack.exit_code(), 1);
        assert_eq!(ApplyOutcome::RollbackFailed.exit_code(), 1);
        assert_eq!(ApplyOutcome::from_counts(0, 2), ApplyOutcome::AllRetained);
        assert_eq!(ApplyOutcome::AllRetained.exit_code(), 1);

        // Distinct JSON tags (MNT-003)
        assert_ne!(
            ApplyOutcome::RolledBack.as_json_tag(),
            ApplyOutcome::RollbackFailed.as_json_tag()
        );
        assert_eq!(ApplyOutcome::RolledBack.as_json_tag(), "rolled-back");
        assert_eq!(
            ApplyOutcome::RollbackFailed.as_json_tag(),
            "rollback-failed"
        );
    }
}
