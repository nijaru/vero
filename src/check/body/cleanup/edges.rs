//! Check a cleanup edge without executing it on the other continuing paths.
use super::FunctionChecker;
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
        // Crossed indexing prefixes have no future address use. Outer indices
        // surrounding an inner loop still retain their containing storage.
        let index_boundary = self
            .index_storage
            .iter()
            .position(|capture| capture.region >= boundary)
            .unwrap_or(self.index_storage.len());
        let indices = self.index_storage.split_off(index_boundary);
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
            self.cleanup_owners(owners, span, true)?;
            self.validate_cleanup_retention(span)?;
            if boundary == 0 {
                // Leaving the function itself: publish only after all ordinary
                // cleanup effects on the original caller destinations.
                self.observe_outgoing(Some(&retained), span)?;
            }
            Ok((self.snapshot(), retained))
        })();
        self.restore(previous);
        self.inference.restore_origins(inference);
        self.active_arguments.truncate(preparations.0);
        self.active_arguments.extend(arguments);
        self.active_values.truncate(preparations.1);
        self.active_values.extend(values);
        self.index_storage.extend(indices);
        self.live = previous_live;
        result
    }
}
