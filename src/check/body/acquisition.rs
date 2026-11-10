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
    // Borrowed affine storage and incomplete subtrees are not transferable values.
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
        self.transferable_field(place, value.span)?;
        self.conflict(place, true, value.span)?;
        let place = place.clone();
        if let Some(local) = place.local() {
            self.states
                .get_mut(&local)
                .expect("binding")
                .moved_at
                .insert(place.fields.clone(), value.span);
        }
        // Freeze actual DATA, lineage and slot guards before retiring this
        // occurrence. Remaining sibling roles still belong to the named owner.
        let mut value = self.acquisition(value, ExprKind::Move);
        self.retire_owned(&place);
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
