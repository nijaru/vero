use super::{FunctionChecker, memory};
use crate::ir::borrowing::Borrowing;
use crate::ir::loans::{Access, LoanId};
use crate::source::Span;
use std::collections::BTreeSet;

impl FunctionChecker<'_> {
    pub(super) fn join(
        &mut self,
        before: &memory::Snapshot,
        paths: &[memory::Snapshot],
        span: Span,
        values: &[Option<&Borrowing>],
    ) -> Borrowing {
        assert!(
            values.is_empty() || values.len() == paths.len(),
            "synchronized values and storage"
        );
        let mut value = Borrowing::default();
        for borrowing in values.iter().flatten() {
            value.merge(borrowing);
        }
        self.restore(before.clone());
        let Some((first, rest)) = paths.split_first() else {
            return value;
        };
        for (id, state) in &mut self.states {
            *state = first.locals[id].clone();
            for path in rest {
                let after = &path.locals[id];
                state.alive &= after.alive;
                state.moved |= after.moved;
                state.borrowing.merge(&after.borrowing);
            }
        }
        self.incoming_contents.clear();
        self.temporary_contents.clear();
        for path in paths {
            for (address, contents) in &path.incoming {
                self.incoming_contents
                    .entry(address.clone())
                    .or_default()
                    .merge(contents);
            }
            for (owner, contents) in &path.temporaries {
                self.temporary_contents
                    .entry(*owner)
                    .or_default()
                    .merge(contents);
            }
        }
        // A loop site summarizes different dynamic evaluations. It cannot
        // correlate a retained previous result with a newly selected local.
        // Keep the ordinary conservative union there until recurrence facts
        // can establish the relationship without assuming site identity.
        if self.loop_depth != 0 || paths.len() < 2 {
            return value;
        }
        for (&id, state) in &mut self.states {
            if state.moved
                || !state.alive
                || !self.locals[id]
                    .ty
                    .borrow()
                    .is_some_and(|(_, access)| access == Access::Exclusive)
            {
                continue;
            }
            let alternatives = paths
                .iter()
                .map(|path| {
                    path.locals[&id]
                        .borrowing
                        .roots()
                        .iter()
                        .copied()
                        .collect::<BTreeSet<_>>()
                })
                .collect::<Vec<_>>();
            if different(&alternatives) {
                let root = self.loans.issue_join(span, Some(id), alternatives);
                let mut borrowing = Borrowing::default();
                borrowing.insert(vec![], [root]);
                state.borrowing = borrowing;
            }
        }
        let alternatives = values
            .iter()
            .map(|value| {
                value.map_or_else(BTreeSet::new, |value| {
                    value.roots().iter().copied().collect()
                })
            })
            .collect::<Vec<_>>();
        if different(&alternatives)
            && alternatives
                .iter()
                .flatten()
                .all(|&id| self.loans.access(id) == Access::Exclusive)
        {
            let root = self.loans.issue_join(span, None, alternatives);
            let mut borrowing = Borrowing::default();
            borrowing.insert(vec![], [root]);
            value = borrowing;
        }
        value
    }
}

fn different(alternatives: &[BTreeSet<LoanId>]) -> bool {
    alternatives.first().is_some_and(|first| {
        !first.is_empty()
            && alternatives.iter().all(|roots| !roots.is_empty())
            && alternatives.iter().any(|roots| roots != first)
    })
}
