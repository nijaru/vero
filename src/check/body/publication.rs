//! The destination boundary for writes made in a custom destructor.
use super::{FunctionChecker, capabilities::Opaque};
use crate::{
    ir::{
        Place, PlaceRoot, PreparedOperand, Ty, borrowing::Leaf, incoming::Incoming, loans::Access,
    },
    source::{Diagnostic, Result, Span},
};
use std::{borrow::Cow, collections::BTreeSet};

impl FunctionChecker<'_> {
    pub(super) fn check_drop_write(&self, place: &Place, ty: &Ty, span: Span) -> Result<()> {
        self.check_drop_write_if(place, ty, span, |ty| self.program.contains_borrow(ty))
    }

    pub(super) fn check_drop_descriptor_write(
        &self,
        place: &Place,
        ty: &Ty,
        span: Span,
    ) -> Result<()> {
        // Assignment migration covers resolved reference/view slots first.
        // Aggregate and opaque assignments still use the legacy rules.
        self.check_drop_write_if(place, ty, span, |ty| ty.borrow().is_some())
    }

    fn check_drop_write_if(
        &self,
        place: &Place,
        ty: &Ty,
        span: Span,
        loan_bearing: impl FnOnce(&Ty) -> bool,
    ) -> Result<()> {
        if !self.in_drop_hook()
            || !loan_bearing(&self.inference.ty(ty))
            || self.destruction_local(place)
        {
            return Ok(());
        }
        Err(Diagnostic::new(
            span,
            "B005",
            "Drop cannot install a loan-bearing value in surviving storage",
        ))
    }

    pub(super) fn check_drop_call(&self, operands: &[PreparedOperand], span: Span) -> Result<()> {
        if !self.in_drop_hook() {
            return Ok(());
        }
        // Inspect the acquired envelope and the slots it can reach, not the
        // actual callee or the call effect planner's narrower transport plan.
        // A dying address does not make the descriptors stored there local.
        let mut seen = BTreeSet::new();
        let mut pending = operands
            .iter()
            .map(|operand| {
                (
                    self.inference.ty(&operand.value.ty),
                    Cow::Borrowed(&operand.value.borrowing),
                )
            })
            .collect::<Vec<_>>();
        let blocked = || {
            Diagnostic::new(
                span,
                "B005",
                "Drop call cannot expose surviving writable storage that may hold loans",
            )
        };
        while let Some((ty, graph)) = pending.pop() {
            for (path, leaf) in self.program.borrow_leaves(&ty) {
                if !graph.may_contain(&path) {
                    continue;
                }
                let referent = match leaf {
                    // Copy bounds exclude exclusive descriptors, not shared
                    // loans. They say nothing about writes into an outer slot.
                    Leaf::Family(parameter) if self.program.copyable(&Ty::Parameter(parameter)) => {
                        continue;
                    }
                    Leaf::Family(_) => return Err(blocked()),
                    Leaf::Descriptor(Ty::Reference {
                        access: Access::Exclusive,
                        referent,
                        ..
                    }) if self.program.contains_borrow(&referent) => referent,
                    // Shared references do not expose writable descendants.
                    _ => continue,
                };
                let positions = graph
                    .positions_at(&path)
                    .filter(|position| !self.capabilities.value(position).supply.is_absent())
                    .cloned()
                    .collect::<Vec<_>>();
                if positions.is_empty() {
                    // An absent current descriptor has no writable reach. A
                    // missing location for a possibly present one is unknown.
                    if graph.positions_at(&path).next().is_none() {
                        return Err(blocked());
                    }
                    continue;
                }
                let place = Place {
                    root: PlaceRoot::Through {
                        storage: vec![],
                        loans: graph.at(&path).to_vec(),
                        positions,
                        access: Access::Exclusive,
                        holder: None,
                    },
                    fields: vec![],
                };
                if !self.destruction_local(&place) || !self.exact_address(&place) {
                    return Err(blocked());
                }
                // Visit all canonical possible addresses, independently of
                // any qualified child view from one observation of the slot.
                for target in self.physical(&place) {
                    if seen.insert((target.clone(), (*referent).clone())) {
                        let contents = self
                            .storage(&target.root)
                            .ok_or_else(blocked)?
                            .subtree(&target.fields);
                        pending.push(((*referent).clone(), Cow::Owned(contents)));
                    }
                }
            }
        }
        Ok(())
    }

    fn in_drop_hook(&self) -> bool {
        let signature = &self.program.signatures[self.function];
        signature.implementation.is_some_and(|implementation| {
            self.program
                .destructor(&self.program.implementations[implementation].ty)
                == Some(self.function)
        })
    }

    fn destruction_local(&self, place: &Place) -> bool {
        // An available candidate address is not by itself proof that every
        // possible address dies here. An opaque or missing address fails closed.
        if let PlaceRoot::Through { positions, .. } = &place.root
            && positions.iter().any(|p| {
                let value = self.capabilities.value(p);
                !value.supply.is_absent()
                    && (value.opaque != Opaque::None || value.places.is_empty())
            })
        {
            return false;
        }
        let targets = self.physical(place);
        !targets.is_empty()
            && targets.iter().all(|target| match &target.root {
                PlaceRoot::Local(_) | PlaceRoot::Temporary(_) => true,
                // The root referent of self is dying. An Incoming route through
                // one of its stored descriptors is a different (surviving) owner.
                PlaceRoot::Incoming(incoming) => *incoming == Incoming::new(0, vec![]),
                _ => false,
            })
    }
}
