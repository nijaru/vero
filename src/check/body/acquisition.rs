use super::{
    FunctionChecker,
    inputs::{Input, Operand},
};
use crate::{
    ir::{Expr, ExprKind, Passing, Place, PlaceRoot, loans::Access},
    source::{Diagnostic, Result},
};

impl FunctionChecker<'_> {
    pub(super) fn acquisition(&mut self, value: Expr, kind: fn(Box<Expr>) -> ExprKind) -> Expr {
        let ty = value.ty.clone();
        let span = value.span;
        let borrowing = self.freeze_value(&value.borrowing, span);
        let mut acquired = self.expression(ty, kind(Box::new(value)), span);
        acquired.borrowing = borrowing;
        acquired
    }

    // Every ownership-receiving context uses the same acquisition rule.
    // Borrowed affine storage and partial places are never transferable values.
    pub(super) fn own(&mut self, value: Expr) -> Result<Expr> {
        if value.ty.known_sized() != Some(true) {
            let signature = &self.program.signatures[self.function];
            crate::check::parameters::prove_requirements(
                self.program,
                &[crate::ir::parameters::TypeRequirement::Sized(
                    value.ty.clone(),
                )],
                &signature.type_requirements,
                &signature.bounds,
                value.span,
            )?;
        }
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        self.require_ready((&value).into(), Passing::Take)?;
        if value.is_value() {
            return Ok(value);
        }
        if let Some(place) = &value.place {
            // Receiver and argument adjustment can expose storage without
            // reading it. Acquisition must validate that original place before
            // freezing its address/roles into an owned value.
            self.available(place, value.span)?;
            if self.program.copyable(&value.ty) {
                self.conflict(place, false, value.span)?;
            }
        }
        if self.program.copyable(&value.ty) {
            return Ok(self.acquisition(value, ExprKind::Copy));
        }
        let place = value.place.as_ref().ok_or_else(|| {
            Diagnostic::new(
                value.span,
                "B001",
                "cannot extract ownership from a borrowed temporary",
            )
        })?;
        if place
            .fields
            .contains(&crate::ir::borrowing::Component::Element)
        {
            return Err(Diagnostic::new(
                value.span,
                "B001",
                "cannot move out of indexed sequence storage; borrow the element instead",
            ));
        }
        if place.local().is_none() {
            return Err(Diagnostic::new(
                value.span,
                "B001",
                "cannot extract ownership from borrowed storage",
            ));
        }
        if !place.fields.is_empty() {
            return Err(Diagnostic::new(
                value.span,
                "B001",
                "owned field extraction is not yet supported; move the whole record instead",
            ));
        }
        self.conflict(place, true, value.span)?;
        let local = place.local().expect("whole owned place");
        let state = self.states.get_mut(&local).expect("binding");
        state.moved_at = Some(value.span);
        self.capabilities.set_initialized(local, false);
        let mut value = self.acquisition(value, ExprKind::Move);
        self.retain_temporary(&mut value);
        Ok(value)
    }

    // Validate actual capabilities without retaining prepared operands. Local
    // acquisition and reference creation must not leave phantom call holders.
    pub(super) fn require_ready(
        &mut self,
        value: Operand<'_>,
        passing: Passing,
    ) -> Result<Vec<Input>> {
        // Completed values with cleanup already occupy an owned temporary.
        // Its identical current roles are holders, not competing extra owners.
        let temporary = Place {
            root: PlaceRoot::Temporary(value.span),
            fields: vec![],
        };
        let value = Operand {
            place: value.place.or_else(|| {
                self.temporary_contents
                    .contains_key(&value.span)
                    .then_some(&temporary)
            }),
            ..value
        };
        if let Some(place) = value.place {
            self.available(place, value.span)?;
        }
        let actual = self.inference.ty(value.ty);
        let inputs = self.preparation_descriptors(passing, &actual, value);
        for input in &inputs {
            self.require_input_data(input, value.span);
        }
        for place in self.retained_places(
            inputs
                .iter()
                .filter(|input| !input.inactive)
                .flat_map(|input| input.positions.iter().cloned()),
        ) {
            self.available(&place, value.span)?;
        }
        let leaves = inputs
            .iter()
            .filter(|input| {
                input.family_graph.is_none() && !input.inactive && !input.roots.is_empty()
            })
            .map(|input| {
                let (_, capability) = input.ty.borrow().expect("acquired descriptor");
                let access = if capability == Access::Exclusive
                    && matches!(input.passing, Passing::Take | Passing::Exclusive)
                {
                    Access::Exclusive
                } else {
                    Access::Shared
                };
                (input, access)
            })
            .collect::<Vec<_>>();
        self.require_ready_envelope(&leaves, value.span)?;
        Ok(inputs)
    }
}
