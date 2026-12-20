//! Matching `Choices` to plan items (SDS §4.12): a path selector names the
//! item at the same location, a path selector wins over `All`, and
//! selectors that name nothing or change nothing are reported.

use super::{Choices, DriftChoice, Selector};
use crate::diag::{Diagnostic, Diagnostics, Located, Reported, Subject, codes};
use crate::path::HomePath;
use crate::ports::{FsObserve, LocationKey, Relation};

/// One `Selector::Path` with its location key.
struct PathSelector<'a, T> {
    at: &'a Located<HomePath>,
    /// `None` when the walk failed; the path is then compared as written.
    key: Option<LocationKey>,
    value: T,
    used: bool,
}

impl<'a, T> PathSelector<'a, T> {
    fn new(fs: &dyn FsObserve, at: &'a Located<HomePath>, value: T) -> Self {
        Self {
            at,
            key: fs.location_key(&at.value).ok(),
            value,
            used: false,
        }
    }

    fn matches(&self, key: Option<&LocationKey>, target: &HomePath) -> bool {
        match (&self.key, key) {
            (Some(mine), Some(theirs)) => mine.relation(theirs) == Relation::Same,
            _ => self.at.value == *target,
        }
    }
}

pub(super) struct Selections<'a> {
    strict: bool,
    drift_all: Vec<DriftChoice>,
    drift_paths: Vec<PathSelector<'a, DriftChoice>>,
    delete_all: bool,
    delete_paths: Vec<PathSelector<'a, ()>>,
}

impl<'a> Selections<'a> {
    /// Turns each path into a location key, the same normalization as
    /// `Planner::targets`.
    pub fn new(fs: &dyn FsObserve, choices: &'a Choices) -> Self {
        let mut selections = Self {
            strict: choices.strict,
            drift_all: Vec::new(),
            drift_paths: Vec::new(),
            delete_all: false,
            delete_paths: Vec::new(),
        };
        for (s, choice) in &choices.drift {
            match s {
                Selector::All => selections.drift_all.push(*choice),
                Selector::Path(at) => selections
                    .drift_paths
                    .push(PathSelector::new(fs, at, *choice)),
            }
        }
        for s in &choices.delete_modified {
            match s {
                Selector::All => selections.delete_all = true,
                Selector::Path(at) => selections.delete_paths.push(PathSelector::new(fs, at, ())),
            }
        }
        selections
    }

    /// The drift choice for an item. Path selectors on an item that is not
    /// a drift conflict are reported as having no effect. An item chosen
    /// for both overwrite and accept is an error, recorded in `failed`.
    /// Strict mode applies no choice (FR-DRF-009).
    pub fn drift_for(
        &mut self,
        key: Option<&LocationKey>,
        target: &HomePath,
        conflict: bool,
        diags: &mut Diagnostics,
        failed: &mut Option<Reported>,
    ) -> Option<DriftChoice> {
        let mut by_path = Vec::new();
        for selector in &mut self.drift_paths {
            if !selector.matches(key, target) {
                continue;
            }
            selector.used = true;
            if conflict {
                by_path.push(selector.value);
            } else {
                no_conflict(diags, drift_option(selector.value), selector.at, target);
            }
        }
        if !conflict {
            return None;
        }
        let chosen = if by_path.is_empty() {
            &self.drift_all
        } else {
            &by_path
        };
        let overwrite = chosen.contains(&DriftChoice::Overwrite);
        let accept = chosen.contains(&DriftChoice::Accept);
        if overwrite && accept {
            let reported = diags.error(
                Diagnostic::new(
                    codes::APPLY_CHOICE_CONFLICT,
                    format!("{target} is chosen to be both overwritten and accepted"),
                )
                .with_subject(Subject::Path(target.clone()))
                .with_hint("choose either overwrite or accept for this target"),
            );
            failed.get_or_insert(reported);
            return None;
        }
        if self.strict {
            return None;
        }
        chosen.first().copied()
    }

    /// Whether a modified old output is chosen for deletion. Path
    /// selectors on any other item are reported as having no effect.
    pub fn delete_for(
        &mut self,
        key: Option<&LocationKey>,
        target: &HomePath,
        modified: bool,
        diags: &mut Diagnostics,
    ) -> bool {
        let mut by_path = false;
        for selector in &mut self.delete_paths {
            if !selector.matches(key, target) {
                continue;
            }
            selector.used = true;
            if modified {
                by_path = true;
            } else {
                no_conflict(diags, "delete-modified", selector.at, target);
            }
        }
        modified && (by_path || self.delete_all)
    }

    /// Reports every path selector that named no item; a mistyped path
    /// must not look as if it took effect.
    pub fn report_unknown(&self, diags: &mut Diagnostics, failed: &mut Option<Reported>) {
        let drift = self
            .drift_paths
            .iter()
            .filter(|s| !s.used)
            .map(|s| (drift_option(s.value), s.at));
        let delete = self
            .delete_paths
            .iter()
            .filter(|s| !s.used)
            .map(|s| ("delete-modified", s.at));
        for (option, at) in drift.chain(delete) {
            let reported = diags.error(
                Diagnostic::new(
                    codes::CHOICES_UNKNOWN_TARGET,
                    format!(
                        "{option} names {}, which is not a target in the plan",
                        at.value
                    ),
                )
                .with_primary(at.at.clone())
                .with_subject(Subject::Path(at.value.clone()))
                .with_hint("check the path, or run `rosamta status` to see the targets"),
            );
            failed.get_or_insert(reported);
        }
    }
}

fn drift_option(choice: DriftChoice) -> &'static str {
    match choice {
        DriftChoice::Overwrite => "overwrite",
        DriftChoice::Accept => "accept",
    }
}

fn no_conflict(diags: &mut Diagnostics, option: &str, at: &Located<HomePath>, target: &HomePath) {
    let what = if option == "delete-modified" {
        "is not a modified old output"
    } else {
        "has no drift conflict"
    };
    diags.warning(
        Diagnostic::new(
            codes::CHOICES_NO_CONFLICT,
            format!("{option} has no effect: {target} {what}"),
        )
        .with_primary(at.at.clone())
        .with_subject(Subject::Path(target.clone())),
    );
}
