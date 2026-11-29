use super::{
    FunctionChecker,
    inputs::{Input, Operand},
};
use crate::{
    ir::{Expr, ExprKind, Passing, Place, PlaceRoot, loans::Access},
    source::{Diagnostic, Result},
};

enum Acquisition {
    Ordinary,
    ForcedMove,
}

impl FunctionChecker<'_> {
    pub(super) fn acquisition(&mut self, value: Expr, kind: fn(Box<Expr>) -> ExprKind) -> Expr {
        let ty = value.ty.clone();
        let span = value.span;
        let borrowing = self.freeze_value(&value.borrowing, span);
        let mut acquired = self.expression(ty, kind(Box::new(value)), span);
        acquired.borrowing = borrowing;
        acquired
    }

    pub(super) fn own(&mut self, value: Expr) -> Result<Expr> {
        self.acquire(value, Acquisition::Ordinary)
    }

    pub(super) fn force_move(&mut self, value: Expr) -> Result<Expr> {
        self.acquire(value, Acquisition::ForcedMove)
    }

    // Both forms validate the same readiness and storage invariants. Only
    // ordinary acquisition may duplicate a place instead of transferring it.
    fn acquire(&mut self, value: Expr, acquisition: Acquisition) -> Result<Expr> {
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
        let copy = matches!(acquisition, Acquisition::Ordinary) && self.program.copyable(&value.ty);
        if let Some(place) = &value.place {
            // Receiver and argument adjustment can expose storage without
            // reading it. Acquisition must validate that original place before
            // freezing its address/roles into an owned value.
            self.available(place, value.span)?;
            if copy {
                self.conflict(place, false, value.span)?;
            }
        }
        if copy {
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
        let order = self
            .storage(&place.root)
            .and_then(|stored| stored.ordered_members(&place.fields))
            .filter(|members| members.len() <= super::list_members::FINITE_MEMBER_INVENTORY)
            .map(<[_]>::to_vec);
        let mut value = self.acquisition(value, ExprKind::Move);
        // Relocate exact ordinal observations before retiring the old owner.
        // This is the same population in a new slot, not additional holders.
        let order = order.map(|members| {
            let base = Place {
                root: PlaceRoot::Temporary(value.span),
                fields: vec![],
            };
            members
                .iter()
                .enumerate()
                .map(|(index, member)| self.freeze_ordered_member(&base, index, member))
                .collect()
        });
        self.retire_owned(&place);
        self.retain_temporary(&mut value);
        if let Some(order) = order {
            let temporary = value
                .temporary
                .expect("a moved List has an owned temporary");
            let stored = &mut self
                .temporary_contents
                .get_mut(&temporary)
                .expect("current List temporary")
                .borrowing;
            stored.set_member_order(vec![], order);
            value.borrowing = stored.clone();
        }
        Ok(value)
    }

    // Validate actual capabilities without retaining prepared operands. Local
    // acquisition and reference creation must not leave phantom call holders.
    pub(super) fn require_ready(
        &mut self,
        value: Operand<'_>,
        passing: Passing,
    ) -> Result<Vec<Input>> {
        // Only actual completed values carry an owned temporary identity.
        // A synthetic hook receiver can share its owner's diagnostic span
        // without acquiring or requiring that owner's whole remaining product.
        let temporary = value.temporary.map(|source| Place {
            root: PlaceRoot::Temporary(source),
            fields: vec![],
        });
        let value = Operand {
            place: value.place.or(temporary.as_ref()),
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
        self.available_retained(
            inputs
                .iter()
                .filter(|input| !input.inactive)
                .flat_map(|input| input.positions.iter().cloned()),
            value.span,
        )?;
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
