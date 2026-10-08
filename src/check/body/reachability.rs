use super::{FunctionChecker, Inference, memory::Snapshot};
use crate::{
    ir,
    ir::origins::Origin,
    source::{Result, Span},
};
use std::collections::BTreeSet;

pub(super) struct Hypothetical {
    memory: Snapshot,
    inference: Inference,
    applications: BTreeSet<(Span, Origin)>,
    outgoing: usize,
    first_local: usize,
}

impl FunctionChecker<'_> {
    pub(super) fn hypothetical(&self) -> Hypothetical {
        Hypothetical {
            memory: self.snapshot(),
            inference: self.inference.clone(),
            applications: self.inferred_applications.clone(),
            outgoing: self.proofs.outgoing.len(),
            first_local: self.locals.len(),
        }
    }

    pub(super) fn finish_hypothetical(
        &mut self,
        scope: Hypothetical,
        body: &mut ir::Block,
        span: Span,
    ) -> Result<()> {
        self.validate_inference(span)?;
        // Validate new applications without prematurely finalizing outer ones.
        self.resolve_applications(Some(&scope.applications))?;
        self.inference
            .finish(&mut self.locals[scope.first_local..], body);
        self.restore(scope.memory);
        self.inference = scope.inference;
        self.inferred_applications = scope.applications;
        self.proofs.outgoing.truncate(scope.outgoing);
        // Lexical IDs and checked access obligations remain: unreachable source
        // must still satisfy ordinary type, ownership, and access rules.
        Ok(())
    }
}
