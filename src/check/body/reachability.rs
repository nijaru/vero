use super::{FunctionChecker, memory::Snapshot};
use crate::check::inference::OriginCheckpoint;
use crate::{
    ir,
    ir::origins::Origin,
    source::{Result, Span},
};
use std::collections::BTreeSet;

pub(super) struct Hypothetical {
    memory: Snapshot,
    inference: OriginCheckpoint,
    applications: BTreeSet<(Span, Origin)>,
    outgoing: usize,
    first_local: usize,
    arguments: usize,
    values: usize,
    controls: Vec<super::control::Target>,
}

impl FunctionChecker<'_> {
    pub(super) fn hypothetical(&mut self) -> Hypothetical {
        let controls = self.controls.clone();
        for target in &mut self.controls {
            target.hypothetical = true;
        }
        Hypothetical {
            memory: self.snapshot(),
            inference: self.inference.origin_checkpoint(),
            applications: self.inferred_applications.clone(),
            outgoing: self.proofs.outgoing.len(),
            first_local: self.locals.len(),
            arguments: self.active_arguments.len(),
            values: self.active_values.len(),
            controls,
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
        self.restore_hypothetical(scope);
        Ok(())
    }

    pub(super) fn finish_hypothetical_operands<'a>(
        &mut self,
        scope: Hypothetical,
        values: impl IntoIterator<Item = &'a mut ir::Expr>,
        span: Span,
    ) -> Result<()> {
        self.validate_inference(span)?;
        self.resolve_applications(Some(&scope.applications))?;
        self.inference
            .finish_operands(&mut self.locals[scope.first_local..], values);
        self.restore_hypothetical(scope);
        Ok(())
    }

    fn restore_hypothetical(&mut self, scope: Hypothetical) {
        self.restore(scope.memory);
        self.inference.restore_origins(scope.inference);
        self.inferred_applications = scope.applications;
        self.proofs.outgoing.truncate(scope.outgoing);
        self.active_arguments.truncate(scope.arguments);
        self.active_values.truncate(scope.values);
        self.controls = scope.controls;
        // Lexical IDs and checked access obligations remain: unreachable source
        // must still satisfy ordinary type, ownership, and access rules.
    }
}
