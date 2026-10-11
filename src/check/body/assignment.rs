use super::FunctionChecker;
use crate::{
    ast,
    ir::{self, ExprKind, Passing, Ty},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn assignment(
        &mut self,
        target: &ast::Expr,
        value: &ast::Expr,
        span: Span,
    ) -> Result<ir::Stmt> {
        // Context comes from lexical elaboration, not an early storage read.
        // A terminal target supplies no type context for its prepared prefix.
        let ty = self.typing.ty(target.span).clone();
        let expected = self.program.inhabited(&ty).then_some(&ty);
        let value = self.expr(value, expected)?;
        let value = self.own(value)?;
        if !self.program.inhabited(&value.ty) {
            return Ok(ir::Stmt::Expr(value));
        }

        let held = self.active_values.len();
        self.active_values
            .extend(value.borrowing.positions().cloned());
        let target = self.expr_access(target, None, false)?;
        if !self.program.inhabited(&target.ty) {
            self.active_values.truncate(held);
            // Keep the initialized RHS in the abandoned expression's cleanup
            // region. Taking the prefix into its prepared slot is a transfer,
            // not a second evaluation or a replacement of any target.
            return Ok(ir::Stmt::Expr(self.expression(
                Ty::Never,
                ExprKind::Sequence {
                    prefix: vec![value],
                    passes: vec![Passing::Take],
                    terminal: Box::new(target),
                },
                span,
            )));
        }

        let value = self.coerce(value, &target.ty)?;
        let place = target.place.as_ref().ok_or_else(|| {
            Diagnostic::new(target.span, "B004", "assignment needs a storage place")
        })?;
        self.writable_storage(place, target.span)?;
        if place.local().is_none() || !place.fields.is_empty() {
            self.available(place, target.span)?;
        }
        // Reject self-retention at the store boundary before its held DATA
        // also manifests as a conflicting access to the displaced owner.
        self.check_storage_retention(
            place,
            self.retained_loans(value.borrowing.loans()),
            value.span,
        )?;
        self.conflict(place, true, target.span)?;
        if self
            .loans
            .temporary(self.retained_loans(value.borrowing.loans()))
        {
            return Err(Diagnostic::new(
                value.span,
                "B003",
                "view would outlive its owner",
            ));
        }
        self.replace_contents(place, &target.ty, &value.borrowing, value.span, span)?;
        if let Some(local) = place.local()
            && place.fields.is_empty()
        {
            self.states.get_mut(&local).expect("binding").moved = false;
        }
        self.active_values.truncate(held);
        Ok(ir::Stmt::Assign {
            target: Box::new(target),
            value,
        })
    }

    fn replace_contents(
        &mut self,
        place: &ir::Place,
        ty: &Ty,
        value: &ir::borrowing::Borrowing,
        value_span: Span,
        assignment: Span,
    ) -> Result<()> {
        let Some(destinations) = self.replacement_destinations(place) else {
            self.replacement_uses(place, ty, assignment)?;
            return self.store_contents(place, &[], value, false, value_span);
        };
        let before = self.snapshot();
        let mut paths = Vec::with_capacity(destinations.len());
        let ir::PlaceRoot::Through {
            positions,
            access,
            holder,
            ..
        } = &place.root
        else {
            unreachable!("selected reference destination")
        };
        for (destination, loans) in destinations {
            self.restore(before.clone());
            let selected = ir::Place {
                root: ir::PlaceRoot::Through {
                    loans,
                    positions: positions
                        .iter()
                        .map(|source| {
                            self.capabilities
                                .select_address(assignment, source, &destination)
                        })
                        .collect(),
                    access: *access,
                    holder: holder.clone(),
                },
                fields: place.fields.clone(),
            };
            // One chosen address covers destruction, its nested effects, and
            // installation. Splitting individual writes would invent worlds.
            self.replacement_uses(&selected, ty, assignment)?;
            self.store_contents(&selected, &[], value, false, value_span)?;
            self.capabilities.finish_selection(assignment);
            paths.push(self.snapshot());
        }
        self.join(&before, &paths, assignment, &[]);
        Ok(())
    }

    fn replacement_destinations(
        &self,
        place: &ir::Place,
    ) -> Option<std::collections::BTreeMap<ir::Place, Vec<ir::loans::LoanId>>> {
        use ir::{PlaceRoot, borrowing::Component, incoming::Step};
        let PlaceRoot::Through {
            loans, positions, ..
        } = &place.root
        else {
            return None;
        };
        // The current descriptor role owns this choice. Multiple loaded roles
        // need a supplier-to-address correlation, not footprint-set equality.
        if positions.len() != 1
            || !self.loans.exact_address(place)
            || self.physical(place) != self.loans.resolve(place).into_iter().collect()
        {
            return None;
        }
        let mut destinations = std::collections::BTreeMap::<_, Vec<_>>::new();
        for &loan in loans {
            // A loan site may summarize multiple iterations or opaque results.
            // Only already-singleton roots can partition this transaction; no
            // global loan restriction or candidate-set alias equality is used.
            let targets = self.loans.places([loan]);
            let [target] = targets.as_slice() else {
                return None;
            };
            if target
                .fields
                .iter()
                .chain(&place.fields)
                .any(|part| *part == Component::Element)
                || matches!(&target.root, PlaceRoot::Incoming(incoming) if incoming.route.iter().any(|step| matches!(step, Step::Component(Component::Element))))
            {
                return None;
            }
            destinations.entry(target.clone()).or_default().push(loan);
        }
        (destinations.len() > 1).then_some(destinations)
    }
}
