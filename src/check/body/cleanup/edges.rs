//! Check a cleanup edge without executing it on the other continuing paths.
use super::{FunctionChecker, Owner};
use crate::{
    ir::borrowing::Borrowing,
    source::{Result, Span},
};
use std::collections::BTreeSet;

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn cleanup_edge(
        &mut self,
        boundary: usize,
        span: Span,
        retained: &Borrowing,
        live: &BTreeSet<usize>,
        preparations: (usize, usize),
    ) -> Result<(super::super::memory::Snapshot, Borrowing)> {
        let previous = self.snapshot();
        let inference = self.inference.origin_checkpoint();
        let arguments = self.active_arguments.split_off(preparations.0);
        let values = self.active_values.split_off(preparations.1);
        let previous_live = std::mem::replace(&mut self.live, live.clone());
        let result = (|| {
            // Result bits have already transferred. Keep their DATA independent
            // of source slots which cleanup may overwrite. Abandoned calls no
            // longer reserve addresses; their initialized owned operands remain
            // in the crossed regions until their own cleanup position.
            let retained = self.freeze_exit(retained, span);
            self.active_values.extend(retained.positions().cloned());
            let owners = self
                .cleanup_regions
                .reverse_from(boundary)
                .cloned()
                .collect::<Vec<_>>();
            for owner in owners {
                self.cleanup_owner(&owner, span)?;
                match owner {
                    Owner::Local(id) => {
                        self.states
                            .get_mut(&id)
                            .expect("registered local owner")
                            .alive = false;
                    }
                    Owner::Temporary(source) => {
                        self.temporary_contents.remove(&source);
                    }
                }
            }
            let positions = self.retained_positions(
                self.active_values
                    .iter()
                    .chain(&self.active_arguments)
                    .cloned()
                    .chain(
                        self.incoming_contents
                            .values()
                            .flat_map(Borrowing::positions)
                            .cloned(),
                    )
                    .chain(
                        self.temporary_contents
                            .values()
                            .flat_map(|value| value.borrowing.positions().cloned()),
                    )
                    .chain(
                        self.states
                            .iter()
                            .filter(|(id, state)| {
                                state.alive
                                    && !state.moved
                                    && (live.contains(id)
                                        || self.locals[**id]
                                            .parameter
                                            .is_some_and(crate::ir::Passing::borrowed))
                            })
                            .flat_map(|(_, state)| state.borrowing.positions().cloned()),
                    ),
            );
            // Cleanup may have written a surviving caller slot. Validate its
            // current contents, not only the sources observed before cleanup.
            for position in positions {
                for place in &self.capabilities.value(&position).places {
                    self.available(place, span)?;
                }
            }
            if boundary == 0 {
                // Leaving the function itself: publish only after all ordinary
                // cleanup effects on the original caller destinations.
                self.observe_outgoing(Some(&retained));
            }
            Ok((self.snapshot(), retained))
        })();
        self.restore(previous);
        self.inference.restore_origins(inference);
        self.active_arguments.truncate(preparations.0);
        self.active_arguments.extend(arguments);
        self.active_values.truncate(preparations.1);
        self.active_values.extend(values);
        self.live = previous_live;
        result
    }
}
