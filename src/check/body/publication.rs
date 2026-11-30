//! The destination boundary for writes made in a custom destructor.
use super::{FunctionChecker, capabilities::Opaque};
use crate::{
    ir::{Place, PlaceRoot, Ty, incoming::Incoming},
    source::{Diagnostic, Result, Span},
};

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
        let signature = &self.program.signatures[self.function];
        let Some(implementation) = signature.implementation else {
            return Ok(());
        };
        if self
            .program
            .destructor(&self.program.implementations[implementation].ty)
            != Some(self.function)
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
