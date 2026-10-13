//! Access lineage and storage validity are different edges in the loan graph.
//! A storage guard protects a descriptor slot; it grants no first-class capability.

use std::collections::BTreeSet;

use super::{LoanId, Place};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Shared,
    Exclusive,
}

#[derive(Clone, Debug)]
pub(super) struct SlotAccess {
    pub place: Place,
    pub outer: LoanId,
}

#[derive(Clone, Debug)]
pub(super) struct Loan {
    pub target: Place,
    pub permission: Permission,
    pub parent: Option<LoanId>,
    pub storage: Option<LoanId>,
    pub guard: bool,
    pub holders: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Reservation {
    pub target: Place,
    pub parent: Option<LoanId>,
    pub slot: Option<SlotAccess>,
}

impl Reservation {
    pub fn protects(&self, place: &Place) -> bool {
        self.target.overlaps(place)
            || self
                .slot
                .as_ref()
                .is_some_and(|slot| slot.place.overlaps(place))
    }

    pub fn conflicts(&self, other: &Self) -> bool {
        // Slot guards only freeze descriptor storage. Two reads of the same
        // slot can prepare disjoint data borrows without exclusive slot aliases.
        self.target.overlaps(&other.target)
            || self
                .slot
                .as_ref()
                .is_some_and(|slot| slot.place.overlaps(&other.target))
            || other
                .slot
                .as_ref()
                .is_some_and(|slot| slot.place.overlaps(&self.target))
    }
}

pub(super) fn ancestor(loans: &[Loan], ancestor: LoanId, mut child: LoanId) -> bool {
    loop {
        if ancestor == child {
            return true;
        }
        match loans[child].parent {
            Some(parent) => child = parent,
            None => return false,
        }
    }
}

pub(super) fn depends_on(loans: &[Loan], dependency: LoanId, child: LoanId) -> bool {
    let mut pending = vec![child];
    let mut seen = BTreeSet::new();
    while let Some(id) = pending.pop() {
        if id == dependency {
            return true;
        }
        if seen.insert(id) {
            pending.extend(loans[id].parent);
            pending.extend(loans[id].storage);
        }
    }
    false
}

pub(super) fn retained_by_holders(loans: &[Loan], dependency: LoanId) -> bool {
    loans
        .iter()
        .enumerate()
        .any(|(id, loan)| loan.holders > 0 && depends_on(loans, dependency, id))
}
