//! The §5.11 decision tables as pure functions. `planner` gathers the
//! facts (observation, record, location confirmation, choices) and these
//! functions decide the action, disposition, drift, and record change.

use super::{Action, Choice, Disposition, DriftChoice, RecordChange, RetainReason};
use crate::config::Ownership;
use crate::name::{OutputName, Permissions};
use crate::ports::{EntryKind, EntryState, Version};
use crate::state::{ComparisonMetadata, ManagedOutputRecord};

/// What one plan item will do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Decision {
    pub action: Action,
    pub disposition: Disposition,
    pub drift: bool,
    pub record: RecordChange,
}

impl Decision {
    fn new(action: Action, disposition: Disposition, drift: bool, record: RecordChange) -> Self {
        Self {
            action,
            disposition,
            drift,
            record,
        }
    }

    /// Row 5: a drift conflict, skipped or resolved by a choice.
    pub fn is_drift_conflict(&self) -> bool {
        matches!(
            self.disposition,
            Disposition::Retain(RetainReason::DriftConflict)
                | Disposition::Resolve(Choice::Overwrite | Choice::Accept)
        )
    }

    /// An old output to clean up that was modified, kept or deleted by a
    /// choice.
    pub fn is_modified_cleanup(&self) -> bool {
        matches!(
            self.disposition,
            Disposition::Retain(RetainReason::Modified) | Disposition::Resolve(Choice::Delete)
        )
    }

    fn is_retained(&self) -> bool {
        matches!(self.disposition, Disposition::Retain(_))
    }
}

/// The facts about an enabled output.
#[derive(Debug, Clone, Copy)]
pub(super) struct EnabledFacts<'a> {
    pub ownership: Ownership,
    pub takeover: bool,
    /// The matched record, only when its location is confirmed.
    pub confirmed: Option<&'a ManagedOutputRecord>,
    pub entry: &'a EntryState,
    /// N
    pub desired: &'a ComparisonMetadata,
}

/// §5.11 for an enabled output. `choice` resolves a drift conflict; the
/// caller passes `None` in strict mode.
pub(super) fn enabled(facts: &EnabledFacts<'_>, choice: Option<DriftChoice>) -> Decision {
    let n = *facts.desired;
    let put_n = RecordChange::Put {
        observed: n,
        desired: n,
    };
    let EntryState::Present { kind, version, .. } = facts.entry else {
        // Row 1, and a missing target with no record or an unconfirmed one.
        return Decision::new(Action::Create, Disposition::Proceed, false, put_n);
    };
    if facts.ownership == Ownership::CreateOnly {
        return Decision::new(
            Action::Unchanged,
            Disposition::Proceed,
            false,
            RecordChange::Keep,
        );
    }
    match (facts.confirmed, kind, version) {
        (Some(record), EntryKind::Regular, Some(version)) => managed(record, version, &n, choice),
        _ => unmanaged(*kind, version.as_ref(), &n, facts.takeover),
    }
}

/// Rows 2–5: a confirmed record and a regular file.
fn managed(
    record: &ManagedOutputRecord,
    version: &Version,
    n: &ComparisonMetadata,
    choice: Option<DriftChoice>,
) -> Decision {
    let put_n = RecordChange::Put {
        observed: *n,
        desired: *n,
    };
    let c = current(version, n);
    let drift = externally_modified(version, &record.observed);
    if c.sha256 == n.sha256 {
        // Row 2.
        if mode_differs(n.mode, version.mode) {
            return Decision::new(Action::Update, Disposition::Proceed, drift, put_n);
        }
        let record_change = if record.observed != c || record.desired != *n {
            put_n
        } else {
            RecordChange::Keep
        };
        return Decision::new(
            Action::Unchanged,
            Disposition::Proceed,
            drift,
            record_change,
        );
    }
    let source_changed = record.desired != *n;
    match (drift, source_changed) {
        // Row 3.
        (false, false) => Decision::new(
            Action::Unchanged,
            Disposition::Proceed,
            false,
            RecordChange::Keep,
        ),
        // Row 4.
        (false, true) => Decision::new(Action::Update, Disposition::Proceed, false, put_n),
        // Row 5.
        (true, _) => match choice {
            None => Decision::new(
                Action::Update,
                Disposition::Retain(RetainReason::DriftConflict),
                true,
                RecordChange::Keep,
            ),
            Some(DriftChoice::Overwrite) => Decision::new(
                Action::Update,
                Disposition::Resolve(Choice::Overwrite),
                true,
                put_n,
            ),
            Some(DriftChoice::Accept) => Decision::new(
                Action::Unchanged,
                Disposition::Resolve(Choice::Accept),
                true,
                RecordChange::Put {
                    observed: c,
                    desired: *n,
                },
            ),
        },
    }
}

/// An existing target with no record, an unconfirmed record, or a kind
/// other than a regular file.
fn unmanaged(
    kind: EntryKind,
    version: Option<&Version>,
    n: &ComparisonMetadata,
    takeover: bool,
) -> Decision {
    let put_n = RecordChange::Put {
        observed: *n,
        desired: *n,
    };
    let retain = Decision::new(
        Action::Update,
        Disposition::Retain(RetainReason::Unmanaged(kind)),
        false,
        RecordChange::Keep,
    );
    match (kind, version) {
        (EntryKind::Regular, Some(version)) if matches_desired(version, n) => Decision::new(
            Action::Unchanged,
            Disposition::Proceed,
            false,
            RecordChange::Put {
                observed: current(version, n),
                desired: *n,
            },
        ),
        (EntryKind::Regular | EntryKind::Symlink, _) if takeover => {
            Decision::new(Action::Update, Disposition::Takeover, false, put_n)
        }
        _ => retain,
    }
}

/// The facts about a record that no enabled output matched.
#[derive(Debug, Clone, Copy)]
pub(super) struct CleanupFacts<'a> {
    pub record: &'a ManagedOutputRecord,
    /// `None` when a parent directory on the path is a link.
    pub entry: Option<&'a EntryState>,
    pub reserved: bool,
    /// Another record has the same location key, so neither is confirmed.
    pub shared: bool,
    /// The parent identity equals the record's.
    pub confirmed: bool,
}

/// The §5.11 cleanup table. `delete` is the user's choice to delete a
/// modified old output (FR-DRF-014).
pub(super) fn cleanup(facts: &CleanupFacts<'_>, delete: bool) -> Decision {
    let retain = |reason| {
        Decision::new(
            Action::Delete,
            Disposition::Retain(reason),
            false,
            RecordChange::Keep,
        )
    };
    let Some(entry) = facts.entry else {
        return retain(RetainReason::LocationUnconfirmed);
    };
    if facts.reserved {
        return retain(RetainReason::Reserved);
    }
    if facts.shared {
        return retain(RetainReason::LocationUnconfirmed);
    }
    let EntryState::Present { kind, version, .. } = entry else {
        return Decision::new(
            Action::Unchanged,
            Disposition::Proceed,
            false,
            RecordChange::Remove,
        );
    };
    if !facts.confirmed {
        return retain(RetainReason::LocationUnconfirmed);
    }
    let (EntryKind::Regular, Some(version)) = (kind, version) else {
        return retain(RetainReason::UnsupportedType(*kind));
    };
    if !externally_modified(version, &facts.record.observed) {
        return Decision::new(
            Action::Delete,
            Disposition::Proceed,
            false,
            RecordChange::Remove,
        );
    }
    if delete {
        Decision::new(
            Action::Delete,
            Disposition::Resolve(Choice::Delete),
            true,
            RecordChange::Remove,
        )
    } else {
        Decision::new(
            Action::Delete,
            Disposition::Retain(RetainReason::Modified),
            true,
            RecordChange::Keep,
        )
    }
}

/// §5.13: a record with `forget_pending` keeps its target and record.
pub(super) fn forget_pending(decision: Decision) -> Decision {
    Decision {
        disposition: Disposition::Retain(RetainReason::ForgetPending),
        record: RecordChange::Keep,
        ..decision
    }
}

/// §4.12: a kept record matched under another name is renamed, unless
/// the item is retained.
pub(super) fn rename(
    decision: Decision,
    record_before: Option<&ManagedOutputRecord>,
    output: &OutputName,
) -> Decision {
    let renamed = record_before.is_some_and(|r| r.output != *output);
    if renamed && decision.record == RecordChange::Keep && !decision.is_retained() {
        Decision {
            record: RecordChange::Rename,
            ..decision
        }
    } else {
        decision
    }
}

/// C: the current content, with the permission only when N has one.
fn current(version: &Version, n: &ComparisonMetadata) -> ComparisonMetadata {
    ComparisonMetadata {
        sha256: version.sha256,
        mode: n.mode.and(version.mode.and_then(permissions)),
    }
}

/// C matches N: the same content and, when N has a permission, the same
/// permission.
fn matches_desired(version: &Version, n: &ComparisonMetadata) -> bool {
    version.sha256 == n.sha256 && !mode_differs(n.mode, version.mode)
}

/// C differs from O: another content, or O has a permission and the
/// current one differs.
fn externally_modified(version: &Version, observed: &ComparisonMetadata) -> bool {
    version.sha256 != observed.sha256 || mode_differs(observed.mode, version.mode)
}

/// Whether the actual permission differs from `expected`. With no
/// expected permission there is nothing to compare.
fn mode_differs(expected: Option<Permissions>, actual: Option<u32>) -> bool {
    expected.is_some_and(|want| actual.and_then(permissions) != Some(want))
}

fn permissions(mode: u32) -> Option<Permissions> {
    Permissions::new((mode & 0o777) as u16)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::path::HomePath;
    use crate::ports::{FileId, OtherKind, PersistentId, Sha256};

    const A: &[u8] = b"A";
    const B: &[u8] = b"B";
    const E: &[u8] = b"E";
    const F: &[u8] = b"F";

    fn meta(content: &[u8], mode: Option<u16>) -> ComparisonMetadata {
        ComparisonMetadata {
            sha256: Sha256::digest(content),
            mode: mode.map(|m| Permissions::new(m).unwrap()),
        }
    }

    fn record(o: ComparisonMetadata, d: ComparisonMetadata) -> ManagedOutputRecord {
        ManagedOutputRecord {
            output: "app".parse().unwrap(),
            target: HomePath::parse(".config/app.conf").unwrap(),
            parent: PersistentId {
                volume: None,
                file: 2,
            },
            observed: o,
            desired: d,
            forget_pending: false,
        }
    }

    fn file(content: &[u8], mode: u32) -> EntryState {
        EntryState::Present {
            kind: EntryKind::Regular,
            id: FileId::unix(1, 9),
            version: Some(Version {
                sha256: Sha256::digest(content),
                mode: Some(mode),
            }),
        }
    }

    fn other(kind: EntryKind) -> EntryState {
        EntryState::Present {
            kind,
            id: FileId::unix(1, 9),
            version: None,
        }
    }

    fn missing() -> EntryState {
        EntryState::Missing { blocker: None }
    }

    fn put(o: ComparisonMetadata, d: ComparisonMetadata) -> RecordChange {
        RecordChange::Put {
            observed: o,
            desired: d,
        }
    }

    fn decision(
        action: Action,
        disposition: Disposition,
        drift: bool,
        record: RecordChange,
    ) -> Decision {
        Decision::new(action, disposition, drift, record)
    }

    /// A full output with a confirmed record.
    fn full(
        r: &ManagedOutputRecord,
        entry: &EntryState,
        n: &ComparisonMetadata,
        choice: Option<DriftChoice>,
    ) -> Decision {
        enabled(
            &EnabledFacts {
                ownership: Ownership::Full,
                takeover: false,
                confirmed: Some(r),
                entry,
                desired: n,
            },
            choice,
        )
    }

    fn unrecorded(
        entry: &EntryState,
        n: &ComparisonMetadata,
        ownership: Ownership,
        takeover: bool,
    ) -> Decision {
        enabled(
            &EnabledFacts {
                ownership,
                takeover,
                confirmed: None,
                entry,
                desired: n,
            },
            None,
        )
    }

    // Rows 1–5 of the full-ownership table.

    #[test]
    fn row_1_creates_a_missing_target() {
        let a = meta(A, None);
        let got = full(&record(a, a), &missing(), &meta(E, None), None);
        let want = decision(
            Action::Create,
            Disposition::Proceed,
            false,
            put(meta(E, None), meta(E, None)),
        );
        assert_eq!(got, want);
    }

    #[test]
    fn row_2_keeps_a_target_that_already_matches_with_its_record() {
        let a = meta(A, None);
        let got = full(&record(a, a), &file(A, 0o644), &a, None);
        assert_eq!(
            got,
            decision(
                Action::Unchanged,
                Disposition::Proceed,
                false,
                RecordChange::Keep
            )
        );
    }

    #[test]
    fn row_3_keeps_an_unmodified_target_whose_source_did_not_change() {
        // A drift accepted earlier: O = B, D = A, the target stays B.
        let got = full(
            &record(meta(B, None), meta(A, None)),
            &file(B, 0o644),
            &meta(A, None),
            None,
        );
        assert_eq!(
            got,
            decision(
                Action::Unchanged,
                Disposition::Proceed,
                false,
                RecordChange::Keep
            )
        );
        assert!(!got.is_drift_conflict());
    }

    #[test]
    fn row_4_updates_an_unmodified_target_whose_source_changed() {
        let a = meta(A, None);
        let e = meta(E, None);
        let got = full(&record(a, a), &file(A, 0o644), &e, None);
        assert_eq!(
            got,
            decision(Action::Update, Disposition::Proceed, false, put(e, e))
        );
    }

    #[test]
    fn row_5_is_a_drift_conflict_resolved_only_by_a_choice() {
        let a = meta(A, None);
        let b = meta(B, None);
        let r = record(a, a);
        let skipped = full(&r, &file(B, 0o644), &a, None);
        assert_eq!(
            skipped,
            decision(
                Action::Update,
                Disposition::Retain(RetainReason::DriftConflict),
                true,
                RecordChange::Keep
            )
        );
        assert!(skipped.is_drift_conflict());

        let overwritten = full(&r, &file(B, 0o644), &a, Some(DriftChoice::Overwrite));
        assert_eq!(
            overwritten,
            decision(
                Action::Update,
                Disposition::Resolve(Choice::Overwrite),
                true,
                put(a, a)
            )
        );
        assert!(overwritten.is_drift_conflict());

        let accepted = full(&r, &file(B, 0o644), &a, Some(DriftChoice::Accept));
        assert_eq!(
            accepted,
            decision(
                Action::Unchanged,
                Disposition::Resolve(Choice::Accept),
                true,
                put(b, a)
            )
        );
        assert!(accepted.is_drift_conflict());
    }

    #[test]
    fn row_5_applies_even_when_the_source_changed() {
        let got = full(
            &record(meta(A, None), meta(A, None)),
            &file(B, 0o644),
            &meta(E, None),
            None,
        );
        assert!(got.is_drift_conflict());
        assert_eq!(got.action, Action::Update);
    }

    #[test]
    fn a_choice_has_no_effect_outside_row_5() {
        let a = meta(A, None);
        let e = meta(E, None);
        for choice in [DriftChoice::Overwrite, DriftChoice::Accept] {
            let got = full(&record(a, a), &file(A, 0o644), &e, Some(choice));
            assert_eq!(got.disposition, Disposition::Proceed);
        }
    }

    // §5.11, the three groups of cases: the target was A with O = D = A and
    // was changed to B outside rosamta.

    #[test]
    fn case_1_accepting_then_running_again_changes_nothing() {
        let (a, b) = (meta(A, None), meta(B, None));
        let accepted = full(
            &record(a, a),
            &file(B, 0o644),
            &a,
            Some(DriftChoice::Accept),
        );
        assert_eq!(accepted.disposition, Disposition::Resolve(Choice::Accept));
        assert_eq!(accepted.action, Action::Unchanged);
        assert_eq!(accepted.record, put(b, a));

        let again = full(&record(b, a), &file(B, 0o644), &a, None);
        assert_eq!(
            again,
            decision(
                Action::Unchanged,
                Disposition::Proceed,
                false,
                RecordChange::Keep
            )
        );
    }

    #[test]
    fn case_2_a_source_change_after_accepting_updates_normally() {
        let (a, b, e) = (meta(A, None), meta(B, None), meta(E, None));
        let r = record(b, a);

        let updated = full(&r, &file(B, 0o644), &e, None);
        assert_eq!(
            updated,
            decision(Action::Update, Disposition::Proceed, false, put(e, e))
        );

        // The new desired content happens to be B: row 2, only D changes.
        let matched = full(&r, &file(B, 0o644), &b, None);
        assert_eq!(
            matched,
            decision(Action::Unchanged, Disposition::Proceed, false, put(b, b))
        );
    }

    #[test]
    fn case_3_another_change_after_accepting_is_detected() {
        let (a, b) = (meta(A, None), meta(B, None));
        let r = record(b, a);

        let conflict = full(&r, &file(F, 0o644), &a, None);
        assert_eq!(
            conflict.disposition,
            Disposition::Retain(RetainReason::DriftConflict)
        );
        assert!(conflict.drift);

        // Changed back to exactly A: row 2, only the record is updated, and
        // the external change is still reported as drift (FR-DRF-002).
        let back = full(&r, &file(A, 0o644), &a, None);
        assert_eq!(
            back,
            decision(Action::Unchanged, Disposition::Proceed, true, put(a, a))
        );
        assert!(!back.is_drift_conflict());
    }

    // §5.11, the two permission examples.

    #[test]
    fn a_permission_changed_outside_is_restored_without_a_conflict() {
        let a600 = meta(A, Some(0o600));
        let got = full(&record(a600, a600), &file(A, 0o644), &a600, None);
        assert_eq!(
            got,
            decision(Action::Update, Disposition::Proceed, true, put(a600, a600))
        );
        assert!(!got.is_drift_conflict());
    }

    #[test]
    fn a_newly_declared_permission_changes_only_the_permission() {
        let a = meta(A, None);
        let a600 = meta(A, Some(0o600));
        let got = full(&record(a, a), &file(A, 0o644), &a600, None);
        assert_eq!(
            got,
            decision(Action::Update, Disposition::Proceed, false, put(a600, a600))
        );
    }

    #[test]
    fn row_2_updates_the_record_when_the_permission_is_no_longer_declared() {
        let a600 = meta(A, Some(0o600));
        let a = meta(A, None);
        let got = full(&record(a600, a600), &file(A, 0o600), &a, None);
        assert_eq!(
            got,
            decision(Action::Unchanged, Disposition::Proceed, false, put(a, a))
        );
    }

    #[test]
    fn a_record_without_a_permission_never_reports_a_permission_drift() {
        let a = meta(A, None);
        let e = meta(E, None);
        let got = full(&record(a, a), &file(A, 0o600), &e, None);
        assert_eq!(got.disposition, Disposition::Proceed);
        assert!(!got.drift);
    }

    #[test]
    fn a_permission_drift_with_another_source_is_a_conflict() {
        let a600 = meta(A, Some(0o600));
        let e600 = meta(E, Some(0o600));
        let got = full(&record(a600, a600), &file(A, 0o644), &e600, None);
        assert!(got.is_drift_conflict());

        let accepted = full(
            &record(a600, a600),
            &file(A, 0o644),
            &e600,
            Some(DriftChoice::Accept),
        );
        assert_eq!(accepted.record, put(meta(A, Some(0o644)), e600));
    }

    #[test]
    fn only_the_permission_bits_of_the_mode_are_compared() {
        let a600 = meta(A, Some(0o600));
        let got = full(&record(a600, a600), &file(A, 0o100_600), &a600, None);
        assert_eq!(got.action, Action::Unchanged);
        assert_eq!(got.record, RecordChange::Keep);
    }

    // The unmanaged rules.

    #[test]
    fn a_missing_target_without_a_record_is_created() {
        for ownership in [Ownership::Full, Ownership::CreateOnly] {
            let e = meta(E, None);
            let got = unrecorded(&missing(), &e, ownership, false);
            assert_eq!(
                got,
                decision(Action::Create, Disposition::Proceed, false, put(e, e))
            );
        }
    }

    #[test]
    fn a_matching_unmanaged_file_is_adopted() {
        let a600 = meta(A, Some(0o600));
        let got = unrecorded(&file(A, 0o600), &a600, Ownership::Full, false);
        assert_eq!(
            got,
            decision(
                Action::Unchanged,
                Disposition::Proceed,
                false,
                put(a600, a600)
            )
        );
    }

    #[test]
    fn adopting_records_the_permission_only_when_declared() {
        let a = meta(A, None);
        let got = unrecorded(&file(A, 0o640), &a, Ownership::Full, false);
        assert_eq!(got.record, put(a, a));
    }

    #[test]
    fn the_same_content_with_another_permission_is_not_a_match() {
        let a600 = meta(A, Some(0o600));
        let kept = unrecorded(&file(A, 0o644), &a600, Ownership::Full, false);
        assert_eq!(
            kept,
            decision(
                Action::Update,
                Disposition::Retain(RetainReason::Unmanaged(EntryKind::Regular)),
                false,
                RecordChange::Keep
            )
        );
        let taken = unrecorded(&file(A, 0o644), &a600, Ownership::Full, true);
        assert_eq!(
            taken,
            decision(
                Action::Update,
                Disposition::Takeover,
                false,
                put(a600, a600)
            )
        );
    }

    #[test]
    fn another_unmanaged_file_needs_takeover() {
        let e = meta(E, None);
        let kept = unrecorded(&file(A, 0o644), &e, Ownership::Full, false);
        assert_eq!(
            kept.disposition,
            Disposition::Retain(RetainReason::Unmanaged(EntryKind::Regular))
        );
        assert_eq!(kept.record, RecordChange::Keep);
        let taken = unrecorded(&file(A, 0o644), &e, Ownership::Full, true);
        assert_eq!(
            taken,
            decision(Action::Update, Disposition::Takeover, false, put(e, e))
        );
    }

    #[test]
    fn a_link_is_taken_over_only_with_takeover() {
        let e = meta(E, None);
        let link = other(EntryKind::Symlink);
        assert_eq!(
            unrecorded(&link, &e, Ownership::Full, false).disposition,
            Disposition::Retain(RetainReason::Unmanaged(EntryKind::Symlink))
        );
        assert_eq!(
            unrecorded(&link, &e, Ownership::Full, true),
            decision(Action::Update, Disposition::Takeover, false, put(e, e))
        );
    }

    #[test]
    fn directories_and_other_kinds_are_retained_even_with_takeover() {
        let e = meta(E, None);
        for kind in [
            EntryKind::Directory,
            EntryKind::Other(OtherKind::Fifo),
            EntryKind::Other(OtherKind::ReparsePoint),
        ] {
            for takeover in [false, true] {
                let got = unrecorded(&other(kind), &e, Ownership::Full, takeover);
                assert_eq!(
                    got,
                    decision(
                        Action::Update,
                        Disposition::Retain(RetainReason::Unmanaged(kind)),
                        false,
                        RecordChange::Keep
                    ),
                    "{kind:?} takeover={takeover}"
                );
            }
        }
    }

    #[test]
    fn a_confirmed_record_on_a_link_follows_the_unmanaged_rules() {
        let a = meta(A, None);
        let got = full(&record(a, a), &other(EntryKind::Symlink), &a, None);
        assert_eq!(
            got.disposition,
            Disposition::Retain(RetainReason::Unmanaged(EntryKind::Symlink))
        );
    }

    // Create-only.

    #[test]
    fn create_only_leaves_any_existing_target_alone() {
        let a = meta(A, None);
        let e = meta(E, None);
        let r = record(a, a);
        let unchanged = decision(
            Action::Unchanged,
            Disposition::Proceed,
            false,
            RecordChange::Keep,
        );
        for entry in [
            file(B, 0o644),
            file(E, 0o600),
            other(EntryKind::Directory),
            other(EntryKind::Symlink),
        ] {
            for confirmed in [None, Some(&r)] {
                for takeover in [false, true] {
                    let got = enabled(
                        &EnabledFacts {
                            ownership: Ownership::CreateOnly,
                            takeover,
                            confirmed,
                            entry: &entry,
                            desired: &e,
                        },
                        Some(DriftChoice::Overwrite),
                    );
                    assert_eq!(got, unchanged, "{entry:?}");
                }
            }
        }
    }

    #[test]
    fn create_only_creates_a_missing_target_even_with_a_record() {
        let a = meta(A, None);
        let got = enabled(
            &EnabledFacts {
                ownership: Ownership::CreateOnly,
                takeover: false,
                confirmed: Some(&record(a, a)),
                entry: &missing(),
                desired: &a,
            },
            None,
        );
        assert_eq!(
            got,
            decision(Action::Create, Disposition::Proceed, false, put(a, a))
        );
    }

    // Cleanup.

    fn clean(
        r: &ManagedOutputRecord,
        entry: Option<&EntryState>,
        reserved: bool,
        confirmed: bool,
        delete: bool,
    ) -> Decision {
        cleanup(
            &CleanupFacts {
                record: r,
                entry,
                reserved,
                shared: false,
                confirmed,
            },
            delete,
        )
    }

    #[test]
    fn cleanup_removes_only_the_record_of_a_missing_target() {
        let a = meta(A, None);
        let got = clean(&record(a, a), Some(&missing()), false, false, false);
        assert_eq!(
            got,
            decision(
                Action::Unchanged,
                Disposition::Proceed,
                false,
                RecordChange::Remove
            )
        );
    }

    #[test]
    fn cleanup_deletes_an_unmodified_target() {
        let a600 = meta(A, Some(0o600));
        let got = clean(
            &record(a600, meta(E, None)),
            Some(&file(A, 0o600)),
            false,
            true,
            false,
        );
        assert_eq!(
            got,
            decision(
                Action::Delete,
                Disposition::Proceed,
                false,
                RecordChange::Remove
            )
        );
    }

    #[test]
    fn cleanup_keeps_a_modified_target_unless_told_to_delete() {
        let a = meta(A, None);
        let r = record(a, a);
        let kept = clean(&r, Some(&file(B, 0o644)), false, true, false);
        assert_eq!(
            kept,
            decision(
                Action::Delete,
                Disposition::Retain(RetainReason::Modified),
                true,
                RecordChange::Keep
            )
        );
        assert!(kept.is_modified_cleanup());
        let deleted = clean(&r, Some(&file(B, 0o644)), false, true, true);
        assert_eq!(
            deleted,
            decision(
                Action::Delete,
                Disposition::Resolve(Choice::Delete),
                true,
                RecordChange::Remove
            )
        );
        assert!(deleted.is_modified_cleanup());
    }

    #[test]
    fn cleanup_counts_a_changed_permission_as_a_modification() {
        let a600 = meta(A, Some(0o600));
        let got = clean(
            &record(a600, a600),
            Some(&file(A, 0o644)),
            false,
            true,
            false,
        );
        assert_eq!(got.disposition, Disposition::Retain(RetainReason::Modified));
    }

    #[test]
    fn a_delete_choice_does_not_affect_an_unmodified_target() {
        let a = meta(A, None);
        let got = clean(&record(a, a), Some(&file(A, 0o644)), false, true, true);
        assert_eq!(got.disposition, Disposition::Proceed);
        assert!(!got.is_modified_cleanup());
    }

    #[test]
    fn cleanup_retains_what_it_cannot_safely_delete() {
        let a = meta(A, None);
        let r = record(a, a);
        let reason = |entry: Option<&EntryState>, reserved, confirmed| {
            clean(&r, entry, reserved, confirmed, true).disposition
        };
        let retain = |why| Disposition::Retain(why);
        // A link among the parents.
        assert_eq!(
            reason(None, false, true),
            retain(RetainReason::LocationUnconfirmed)
        );
        // Reserved, even when missing or unmodified.
        assert_eq!(
            reason(Some(&file(A, 0o644)), true, true),
            retain(RetainReason::Reserved)
        );
        assert_eq!(
            reason(Some(&missing()), true, true),
            retain(RetainReason::Reserved)
        );
        // The parent identity differs.
        assert_eq!(
            reason(Some(&file(A, 0o644)), false, false),
            retain(RetainReason::LocationUnconfirmed)
        );
        // Not a regular file.
        for kind in [
            EntryKind::Directory,
            EntryKind::Symlink,
            EntryKind::Other(OtherKind::Socket),
        ] {
            assert_eq!(
                reason(Some(&other(kind)), false, true),
                retain(RetainReason::UnsupportedType(kind))
            );
        }
        for entry in [None, Some(&file(B, 0o644))] {
            let got = clean(&r, entry, true, false, true);
            assert_eq!(got.record, RecordChange::Keep);
            assert_eq!(got.action, Action::Delete);
        }
    }

    #[test]
    fn cleanup_retains_records_that_share_a_location_even_when_missing() {
        let a = meta(A, None);
        let r = record(a, a);
        for entry in [missing(), file(A, 0o644)] {
            let got = cleanup(
                &CleanupFacts {
                    record: &r,
                    entry: Some(&entry),
                    reserved: false,
                    shared: true,
                    confirmed: true,
                },
                true,
            );
            assert_eq!(
                got,
                decision(
                    Action::Delete,
                    Disposition::Retain(RetainReason::LocationUnconfirmed),
                    false,
                    RecordChange::Keep
                )
            );
        }
    }

    // Overrides.

    #[test]
    fn forget_pending_retains_the_item_and_keeps_the_record() {
        let a = meta(A, None);
        let e = meta(E, None);
        let base = full(&record(a, a), &file(A, 0o644), &e, None);
        assert_eq!(
            forget_pending(base),
            decision(
                Action::Update,
                Disposition::Retain(RetainReason::ForgetPending),
                false,
                RecordChange::Keep
            )
        );
        let gone = clean(&record(a, a), Some(&missing()), false, true, false);
        assert_eq!(
            forget_pending(gone).disposition,
            Disposition::Retain(RetainReason::ForgetPending)
        );
        assert_eq!(forget_pending(gone).record, RecordChange::Keep);
    }

    #[test]
    fn a_kept_record_of_another_name_is_renamed_unless_retained() {
        let a = meta(A, None);
        let old = record(a, a);
        let new: OutputName = "renamed".parse().unwrap();
        let same: OutputName = "app".parse().unwrap();

        let row3 = full(&old, &file(A, 0o644), &a, None);
        assert_eq!(rename(row3, Some(&old), &new).record, RecordChange::Rename);
        assert_eq!(rename(row3, Some(&old), &same).record, RecordChange::Keep);
        assert_eq!(rename(row3, None, &new).record, RecordChange::Keep);

        // Put already writes the new name.
        let row4 = full(&old, &file(A, 0o644), &meta(E, None), None);
        assert_eq!(rename(row4, Some(&old), &new), row4);

        // Retained items keep the old name (FR-APL-009).
        let conflict = full(&old, &file(B, 0o644), &a, None);
        assert_eq!(rename(conflict, Some(&old), &new), conflict);

        // Create-only with an existing target.
        let create_only = enabled(
            &EnabledFacts {
                ownership: Ownership::CreateOnly,
                takeover: false,
                confirmed: Some(&old),
                entry: &file(B, 0o644),
                desired: &a,
            },
            None,
        );
        assert_eq!(
            rename(create_only, Some(&old), &new).record,
            RecordChange::Rename
        );
    }
}
