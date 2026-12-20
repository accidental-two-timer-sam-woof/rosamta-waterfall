//! A `SyncHook` that records every synchronization point and runs
//! registered injections at chosen ones (SDS §8.2).

use std::cell::RefCell;

use rosamta_core::path::HomePath;
use rosamta_core::ports::{OpKind, SyncHook, SyncPoint};

/// One synchronization point as core reached it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reached {
    pub point: SyncPoint,
    pub op: OpKind,
    pub at: Option<HomePath>,
}

struct Injection<'a> {
    point: SyncPoint,
    op: OpKind,
    /// `None` matches any path.
    at: Option<String>,
    /// Which matching arrival fires it, from 1.
    nth: usize,
    seen: usize,
    action: Option<Box<dyn FnOnce() + 'a>>,
}

impl Injection<'_> {
    fn matches(&self, reached: &Reached) -> bool {
        self.point == reached.point
            && self.op == reached.op
            && self.at.as_deref().is_none_or(|at| {
                reached
                    .at
                    .as_ref()
                    .is_some_and(|reached| reached.as_str() == at)
            })
    }
}

/// Runs each registered injection when its synchronization point is
/// reached for the `nth` time, and records every point reached.
///
/// An injection that never ran fails the test when the script is dropped:
/// synchronization points are deterministic, so a missed one means the
/// test is wrong (§8.2).
#[derive(Default)]
pub struct SyncScript<'a> {
    reached: RefCell<Vec<Reached>>,
    injections: RefCell<Vec<Injection<'a>>>,
}

impl<'a> SyncScript<'a> {
    pub fn new() -> Self {
        Self {
            reached: RefCell::new(Vec::new()),
            injections: RefCell::new(Vec::new()),
        }
    }

    /// Runs `action` the `nth` time (from 1) core reaches `point` for `op`
    /// at `at`; `at` `None` matches any path.
    pub fn inject(
        &self,
        point: SyncPoint,
        op: OpKind,
        at: Option<&str>,
        nth: usize,
        action: impl FnOnce() + 'a,
    ) {
        assert!(nth >= 1, "nth counts from 1");
        self.injections.borrow_mut().push(Injection {
            point,
            op,
            at: at.map(str::to_owned),
            nth,
            seen: 0,
            action: Some(Box::new(action)),
        });
    }

    /// [`inject`](Self::inject) at the first arrival.
    pub fn on(&self, point: SyncPoint, op: OpKind, at: Option<&str>, action: impl FnOnce() + 'a) {
        self.inject(point, op, at, 1, action);
    }

    /// Every synchronization point reached so far, in order.
    pub fn reached(&self) -> Vec<Reached> {
        self.reached.borrow().clone()
    }

    /// Whether `point` was reached for `op`.
    pub fn was_reached(&self, point: SyncPoint, op: OpKind) -> bool {
        self.reached
            .borrow()
            .iter()
            .any(|r| r.point == point && r.op == op)
    }
}

impl<'a> SyncHook for SyncScript<'a> {
    fn reach(&self, point: SyncPoint, op: OpKind, at: Option<&HomePath>) {
        let reached = Reached {
            point,
            op,
            at: at.cloned(),
        };
        self.reached.borrow_mut().push(reached.clone());
        // Take the actions out first: an action may change the filesystem
        // but never calls back into this script.
        let due: Vec<Box<dyn FnOnce() + 'a>> = self
            .injections
            .borrow_mut()
            .iter_mut()
            .filter(|injection| injection.matches(&reached))
            .filter_map(|injection| {
                injection.seen += 1;
                if injection.seen == injection.nth {
                    injection.action.take()
                } else {
                    None
                }
            })
            .collect();
        for action in due {
            action();
        }
    }
}

impl Drop for SyncScript<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        let missed: Vec<String> = self
            .injections
            .get_mut()
            .iter()
            .filter(|injection| injection.action.is_some())
            .map(|i| format!("{:?}/{:?} at {:?} #{}", i.point, i.op, i.at, i.nth))
            .collect();
        assert!(
            missed.is_empty(),
            "synchronization points never reached: {missed:?}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn injections_fire_on_the_nth_matching_arrival() {
        let count = Cell::new(0);
        let script = SyncScript::new();
        let at = HomePath::parse(".x").unwrap_or_else(|e| panic!("{e}"));
        script.inject(
            SyncPoint::BeforeOperation,
            OpKind::Create,
            Some(".x"),
            2,
            || count.set(count.get() + 1),
        );
        script.reach(SyncPoint::BeforeOperation, OpKind::Create, Some(&at));
        script.reach(SyncPoint::BeforeOperation, OpKind::Replace, Some(&at));
        assert_eq!(count.get(), 0);
        script.reach(SyncPoint::BeforeOperation, OpKind::Create, Some(&at));
        script.reach(SyncPoint::BeforeOperation, OpKind::Create, Some(&at));
        assert_eq!(count.get(), 1);
        assert_eq!(script.reached().len(), 4);
        assert!(script.was_reached(SyncPoint::BeforeOperation, OpKind::Replace));
    }

    #[test]
    #[should_panic(expected = "never reached")]
    fn a_missed_injection_fails_the_test() {
        let script = SyncScript::new();
        script.on(SyncPoint::BeforeCommit, OpKind::StateCommit, None, || {});
    }
}
