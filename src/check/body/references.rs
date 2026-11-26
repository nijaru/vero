#[cfg(test)]
mod tests;

use super::FunctionChecker;
use crate::check::validity::Validity;
use crate::ir::{
    Expr, ExprKind, Place, PlaceRoot, Ty,
    loans::{Access, LoanId, Target},
    origins::Origin,
};
use crate::source::{Diagnostic, Result, Span};

pub(super) struct StorageGuard {
    pub loan: LoanId,
    pub validity: Validity,
}

#[derive(Clone, Copy)]
enum BorrowSite {
    Source,
    Argument { slice: bool },
}

impl FunctionChecker<'_> {
    pub(super) fn borrow_value(
        &mut self,
        value: Expr,
        exclusive: bool,
        span: Span,
    ) -> Result<Expr> {
        self.borrow_value_at(value, exclusive, span, BorrowSite::Source)
    }

    pub(super) fn borrow_argument(
        &mut self,
        value: Expr,
        exclusive: bool,
        span: Span,
    ) -> Result<Expr> {
        self.borrow_value_at(
            value,
            exclusive,
            span,
            BorrowSite::Argument { slice: false },
        )
    }

    pub(super) fn borrow_target(&mut self, value: Expr, slice: bool, span: Span) -> Result<Expr> {
        self.borrow_value_at(value, true, span, BorrowSite::Argument { slice })
    }

    fn borrow_value_at(
        &mut self,
        mut value: Expr,
        exclusive: bool,
        span: Span,
        site: BorrowSite,
    ) -> Result<Expr> {
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        if let Some(place) = &value.place {
            self.available(place, span)?;
            if exclusive {
                self.writable(place, span)?;
            } else {
                self.conflict(place, false, span)?;
            }
        } else if exclusive {
            return Err(Diagnostic::new(
                span,
                "B004",
                "exclusive reference needs writable storage",
            ));
        }
        self.require_ready(
            (&value).into(),
            if exclusive {
                crate::ir::Passing::Exclusive
            } else {
                crate::ir::Passing::Shared
            },
        )?;
        let access = if exclusive {
            Access::Exclusive
        } else {
            Access::Shared
        };
        let place = value
            .place
            .clone()
            .unwrap_or_else(|| self.materialize_temporary(&mut value));
        let borrowing = self.borrow_place_at(&place, access, span, site);
        let ty = Ty::Reference {
            origin: match site {
                BorrowSite::Source => Origin::inferred(self.function, span, 0),
                BorrowSite::Argument { .. } => Origin::adjustment(self.function, span),
            },
            access,
            referent: Box::new(
                if exclusive
                    && (matches!(site, BorrowSite::Argument { slice: true })
                        || matches!(site, BorrowSite::Source)
                            && matches!(
                                self.typing.view(span),
                                Some(crate::check::typing::View::ExclusiveListSlice)
                            ))
                {
                    let Ty::List(item) = &value.ty else {
                        unreachable!("selected exclusive List address");
                    };
                    Ty::Slice(item.clone())
                } else {
                    value.ty.clone()
                },
            ),
        };
        let origin = ty.borrow().expect("new reference").0;
        self.inference.witness_type(self.program, &value.ty, origin);
        self.supply_origin(origin, borrowing.positions_at(&[]).cloned());
        let mut borrowed = self.expression(ty, ExprKind::Borrow(Box::new(value)), span);
        borrowed.borrowing = borrowing;
        Ok(borrowed)
    }

    fn borrow_place_at(
        &mut self,
        place: &Place,
        access: Access,
        span: Span,
        site: BorrowSite,
    ) -> crate::ir::borrowing::Borrowing {
        self.borrow_site(
            place,
            access,
            match site {
                BorrowSite::Source => crate::ir::loans::Site::Borrow(span),
                BorrowSite::Argument { .. } => crate::ir::loans::Site::Adjustment(span),
            },
            match site {
                BorrowSite::Source => crate::ir::capabilities::Position::Expression(span, vec![]),
                BorrowSite::Argument { .. } => {
                    crate::ir::capabilities::Position::Adjustment(span, vec![])
                }
            },
        )
    }

    pub(super) fn retain_origin_evidence(
        &mut self,
        ty: &Ty,
        borrowing: &crate::ir::borrowing::Borrowing,
        invariant: bool,
    ) {
        // A standalone descriptor can open/shorten without committing its slot
        // or earlier copies. Stored application arguments cannot reopen.
        if !invariant && ty.borrow().is_some() {
            return;
        }
        for (path, leaf) in self.program.borrow_components(ty) {
            if !borrowing.may_contain(&path) {
                continue;
            }
            self.supply_origin(
                leaf.borrow().expect("borrow component").0,
                borrowing.positions_at(&path).cloned(),
            );
        }
    }

    pub(super) fn supply_origin(
        &mut self,
        origin: Origin,
        positions: impl IntoIterator<Item = crate::ir::capabilities::Position>,
    ) {
        let positions = positions.into_iter().collect();
        let validity = self.capabilities.validity(&positions);
        let possible = positions
            .iter()
            .any(|position| self.capabilities.value(position).supply.possible);
        self.inference.supply(origin, &validity, possible);
    }

    pub(super) fn validate_inference(&mut self, span: Span) -> Result<()> {
        let header = &self.program.signatures[self.function].bounds;
        if !self.inference.validate_relations(header) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "inferred outlives obligations require a declared origin bound",
            ));
        }
        for (required, validity) in self.inference.demands(header) {
            if !self.valid_origin(validity, required) {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "inferred application origin does not satisfy all supplying borrows",
                ));
            }
        }
        self.inference.validate_types(
            self.program,
            &self.program.signatures[self.function],
            None,
            false,
        )
    }

    pub(super) fn valid_origin(&self, validity: &Validity, required: Origin) -> bool {
        let required = self.inference.resolve(required);
        validity.complete()
            && validity.targets().all(|target| match target {
                Target::Static => true,
                Target::Lifetime(supplied) => self.program.signatures[self.function]
                    .bounds
                    .outlives(self.inference.resolve(*supplied), required),
                Target::Incoming(incoming) => self.incoming_origin(incoming, required),
                Target::Storage(place) | Target::Enclosing(place) => match place.root {
                    PlaceRoot::Incoming(ref incoming) => self.incoming_origin(incoming, required),
                    PlaceRoot::Local(_) | PlaceRoot::Temporary(_) | PlaceRoot::Member(_) => false,
                    PlaceRoot::Through { .. } => unreachable!("frozen canonical validity"),
                },
            })
    }

    fn incoming_origin(&self, incoming: &crate::ir::incoming::Incoming, required: Origin) -> bool {
        let ty = self
            .program
            .incoming_type(&self.program.signatures[self.function], incoming);
        self.program.signatures[self.function]
            .bounds
            .outlives(ty.borrow().expect("incoming descriptor").0, required)
    }

    pub(super) fn compatible(&self, expression: &Expr, expected: &Ty) -> bool {
        if !self.program.inhabited(&expression.ty) {
            return true;
        }
        if expected.borrow().is_some() && !expression.borrowing.has_capabilities() {
            return false;
        }
        self.compatible_contents(&expression.ty, &expression.borrowing, expected, false)
    }

    pub(super) fn compatible_contents(
        &self,
        actual: &Ty,
        borrowing: &crate::ir::borrowing::Borrowing,
        expected: &Ty,
        invariant: bool,
    ) -> bool {
        let actual = self.inference.ty(actual);
        let expected = self.inference.ty(expected);
        let (actual, expected) = (&actual, &expected);
        if let (Ty::List(a), Ty::List(b)) | (Ty::Slice(a), Ty::Slice(b)) = (actual, expected) {
            return self.compatible_contents(
                a,
                &borrowing.project(crate::ir::borrowing::Component::Element),
                b,
                true,
            );
        }
        if let (Ty::Tuple(a), Ty::Tuple(b)) = (actual, expected) {
            return a.len() == b.len()
                && a.iter().zip(b).enumerate().all(|(index, (a, b))| {
                    self.compatible_contents(
                        a,
                        &borrowing.project(crate::ir::borrowing::Component::Field(index)),
                        b,
                        invariant,
                    )
                });
        }
        if let (Ty::Result(a, b), Ty::Result(c, d)) = (actual, expected) {
            return self.compatible_contents(
                a,
                &borrowing.project(crate::ir::borrowing::Component::Variant(0)),
                c,
                true,
            ) && self.compatible_contents(
                b,
                &borrowing.project(crate::ir::borrowing::Component::Variant(1)),
                d,
                true,
            );
        }
        let shape = match (actual, expected) {
            (
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
            ) => {
                return self.inference.numeric_compatible(actual, expected);
            }
            (Ty::ByteView(_), Ty::ByteView(_)) | (Ty::TextView(_), Ty::TextView(_)) => true,
            (
                Ty::Reference {
                    access: a,
                    referent: t,
                    ..
                },
                Ty::Reference {
                    access: b,
                    referent: u,
                    ..
                },
            ) => {
                a == b
                    && self.compatible_contents(
                        t,
                        &crate::ir::borrowing::Borrowing::default(),
                        u,
                        true,
                    )
            }
            (Ty::FunctionPointer(a), Ty::FunctionPointer(b)) => {
                return self.inference.pointer_adapts(self.program, a, b)
                    && (!invariant || self.inference.pointer_adapts(self.program, b, a));
            }
            (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
                return a == b
                    && x.len() == y.len()
                    && x.iter().zip(y).all(|(x, y)| match (x, y) {
                        (
                            crate::ir::parameters::Argument::Origin(x),
                            crate::ir::parameters::Argument::Origin(y),
                        ) => self.inference.compatible(
                            *x,
                            *y,
                            &self.program.signatures[self.function].bounds,
                        ),
                        (
                            crate::ir::parameters::Argument::Type(x),
                            crate::ir::parameters::Argument::Type(y),
                        ) => self.compatible_contents(x, &Default::default(), y, true),
                        _ => false,
                    });
            }
            _ => return actual == expected,
        };
        shape
            && expected.borrow().is_some_and(|(required, _)| {
                let supplied = actual.borrow().expect("matching borrow shape").0;
                (!invariant
                    || self.inference.compatible(
                        supplied,
                        required,
                        &self.program.signatures[self.function].bounds,
                    ))
                    && (matches!(required, Origin::Inferred { .. })
                        || !borrowing.has_capabilities()
                        || self.valid_origin(
                            &self
                                .capabilities
                                .validity(&borrowing.positions_at(&[]).cloned().collect()),
                            required,
                        ))
            })
    }

    pub(super) fn relate_reference_validity(&mut self, source: &Ty, expected: &Ty) {
        if let Ty::Reference {
            origin: supplied,
            referent,
            ..
        } = source
            && referent.has_parameters()
            && let Some((required, _)) = expected.borrow()
            && !self.inference.type_outlives(
                self.program,
                referent,
                required,
                &self.program.signatures[self.function],
            )
        {
            // Relate the source's checked opaque-type validity region only
            // when that witness is needed. Concrete descriptor contents may
            // have stronger lifetimes than their old standalone type spelling.
            self.inference.require(*supplied, required);
        }
    }

    // Coercion and pattern installation must validate the same actual stored
    // contract. Shape-only lexical inference supplies no origin equality.
    pub(super) fn validate_value_contract(
        &mut self,
        actual: &Ty,
        borrowing: &crate::ir::borrowing::Borrowing,
        expected: &Ty,
        span: Span,
    ) -> Result<()> {
        if !self.program.inhabited(actual) {
            self.require_type(actual, span)?;
            self.require_type(expected, span)?;
            return Ok(());
        }
        self.retain_origin_evidence(actual, borrowing, false);
        self.require_type(actual, span)?;
        self.require_type(expected, span)?;
        if !self.inference.numeric_compatible(actual, expected) {
            return Err(self.mismatch(
                span,
                &self.inference.ty(actual),
                &self.inference.ty(expected),
            ));
        }
        self.expect_contents(actual, borrowing, expected, span)?;
        self.relate_reference_validity(actual, expected);
        // Retain the destination's raw variables before later constraints can
        // resolve them. This does not equate a standalone source descriptor.
        self.retain_origin_evidence(expected, borrowing, true);
        if !self.inference.applications(
            self.program,
            actual,
            expected,
            false,
            &self.program.signatures[self.function].bounds,
        ) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "borrow-containing applications require invariant origins",
            ));
        }
        self.validate_inference(span)?;
        Ok(())
    }

    pub(super) fn coerce(&mut self, value: Expr, expected: &Ty) -> Result<Expr> {
        self.validate_value_contract(&value.ty, &value.borrowing, expected, value.span)?;
        if !self.program.inhabited(&value.ty) {
            return Ok(value);
        }
        let resolved = self.inference.ty(expected);
        if value.ty == resolved {
            return Ok(value);
        }
        // Type adaptation is not ownership acquisition. A place must keep its
        // current descriptor identities until Copy/Move validates and freezes it.
        let place = value.place.clone();
        let temporary = value.temporary;
        let borrowing = value.borrowing.clone();
        let span = value.span;
        let mut coerced = self.expression(resolved, ExprKind::Coerce(Box::new(value)), span);
        coerced.borrowing = borrowing;
        coerced.place = place;
        coerced.temporary = temporary;
        Ok(coerced)
    }

    pub(super) fn check_storage_retention(
        &self,
        destination: &Place,
        sources: impl IntoIterator<Item = Place>,
        span: Span,
    ) -> Result<()> {
        let destinations = self.physical(destination);
        if sources.into_iter().any(|source| {
            destinations
                .iter()
                .any(|destination| source.root == destination.root)
        }) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "a value cannot retain a borrow of its own destination storage",
            ));
        }
        Ok(())
    }

    fn require_descriptor_data(
        &mut self,
        access: Access,
        positions: impl IntoIterator<Item = crate::ir::capabilities::Position>,
        span: Span,
    ) {
        if access != Access::Exclusive {
            return;
        }
        let supply = super::capabilities::Supply::alternatives(
            positions
                .into_iter()
                .map(|position| &self.capabilities.value(&position).supply),
        );
        // A completed standalone reference is initialized whenever this
        // expression executes; projection does not create possible DATA.
        self.require_supply(supply, span)
    }

    fn require_supply(&mut self, supply: super::capabilities::Supply, span: Span) {
        // A payload is exercised only if its guard holds. For a standalone
        // initialized reference, execution itself discharges that guard. This
        // checks validity without inventing possible DATA or physical roots.
        self.proofs.accesses.push(crate::check::authority::Access {
            kind: crate::check::authority::Requirement::Data,
            permission: supply.when_present().clone(),
            span,
        });
    }

    fn shared_storage(&self, storage: Option<&Place>) -> bool {
        storage.is_some_and(|place| {
            self.is_guard_slot(place)
                || match &place.root {
                    PlaceRoot::Through { access, .. } => *access == Access::Shared,
                    PlaceRoot::Local(_)
                    | PlaceRoot::Incoming(_)
                    | PlaceRoot::Temporary(_)
                    | PlaceRoot::Member(_) => false,
                }
        })
    }

    pub(super) fn referent_place(&self, value: &Expr) -> Place {
        let (_, mut access) = value.ty.borrow().expect("checked reference operand");
        if self.shared_storage(value.place.as_ref())
            || value
                .borrowing
                .positions_at(&[])
                .any(|position| self.capabilities.is_readonly(position))
        {
            access = Access::Shared;
        }
        Place {
            root: PlaceRoot::Through {
                storage: self
                    .loans
                    .storage_guards(value.borrowing.roots().iter().copied())
                    .into_iter()
                    .collect(),
                loans: value.borrowing.roots().to_vec(),
                positions: value.borrowing.positions_at(&[]).cloned().collect(),
                access,
                holder: self.descriptor_holder(value, &[]),
            },
            fields: vec![],
        }
    }

    pub(super) fn dereference(
        &mut self,
        mut value: Expr,
        span: Span,
        reading: bool,
    ) -> Result<Expr> {
        let Ty::Reference {
            access, referent, ..
        } = &value.ty
        else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "dereference requires a reference",
            ));
        };
        if !self.program.inhabited(&value.ty) {
            return Ok(self.expression(*referent.clone(), ExprKind::Deref(Box::new(value)), span));
        }
        let ty = *referent.clone();
        let place = self.dereference_storage(
            *access,
            &mut value.borrowing,
            value.place.as_ref(),
            span,
            reading,
        )?;
        let mut reference = self.expression(ty, ExprKind::Deref(Box::new(value)), span);
        reference.borrowing = self.contents(&place, &reference.ty, span);
        reference.place = Some(place);
        Ok(reference)
    }

    // Expression and pattern projections use the same descriptor access,
    // slot-retention, and physical-place checks.
    pub(super) fn dereference_storage(
        &mut self,
        descriptor_access: Access,
        borrowing: &mut crate::ir::borrowing::Borrowing,
        slot: Option<&Place>,
        span: Span,
        reading: bool,
    ) -> Result<Place> {
        if let Some(storage) = slot {
            // Loading descriptor bits is a storage read even when subsequent
            // referent access is checked independently or only resolved.
            self.available(storage, span)?;
            self.conflict(storage, false, span)?;
        }
        self.require_descriptor_data(
            descriptor_access,
            borrowing.positions_at(&[]).cloned(),
            span,
        );
        let provisional = slot.is_some_and(|slot| self.is_guard_slot(slot));
        let holder = slot.filter(|_| !provisional).and_then(|slot| {
            self.storage_holder(slot, &borrowing.positions_at(&[]).cloned().collect())
        });
        let access = if descriptor_access == Access::Exclusive
            && (self.shared_storage(slot)
                || borrowing
                    .positions_at(&[])
                    .any(|position| self.capabilities.is_readonly(position)))
        {
            Access::Shared
        } else {
            descriptor_access
        };
        let mut storage = self.loans.storage_guards(borrowing.roots().iter().copied());
        // An exclusive descriptor cannot be copied out of continuing borrowed
        // storage. Its child retains that slot independently of referent access.
        // A shared descriptor copy adds no dependency on its current slot.
        if descriptor_access == Access::Exclusive
            && !provisional
            && let Some(slot) = slot
            && let Some(guard) = self.descriptor_storage(slot, span)
        {
            storage.insert(guard.loan);
            let sources = borrowing.positions_at(&[]).cloned().collect::<Vec<_>>();
            let mut located = Vec::new();
            for source in sources {
                let current = self.capabilities.storage_role(&source).clone();
                let guarded = crate::ir::capabilities::Position::Loaded(span, current.into());
                self.capabilities.project(guarded.clone(), &[source].into());
                self.capabilities.guard_region(&guarded, slot);
                located.push(guarded);
            }
            borrowing.locate(&[], located);
        }
        let place = Place {
            root: PlaceRoot::Through {
                storage: storage.into_iter().collect(),
                loans: borrowing.roots().to_vec(),
                positions: borrowing.positions_at(&[]).cloned().collect(),
                access,
                holder,
            },
            fields: vec![],
        };
        self.available(&place, span)?;
        if reading {
            self.conflict(&place, false, span)?;
        }
        Ok(place)
    }

    pub(super) fn require_input_data(&mut self, input: &super::inputs::Input, span: Span) {
        if input.family_graph.is_some()
            || input
                .ty
                .borrow()
                .is_some_and(|(_, access)| access == Access::Exclusive)
        {
            self.require_supply(input.supply.clone(), span);
        }
    }

    pub(super) fn exercise_input(
        &mut self,
        input: &super::inputs::Input,
        access: Access,
        span: Span,
    ) -> Result<()> {
        let storage = input
            .storage
            .as_ref()
            .map(super::inputs::InputStorage::descriptor);
        let holder = storage
            .as_ref()
            .and_then(|storage| self.storage_holder(storage, &input.positions))
            .or_else(|| self.population_holder(input));
        if access == Access::Exclusive
            && (self.shared_storage(storage.as_ref())
                || input
                    .positions
                    .iter()
                    .any(|position| self.capabilities.is_readonly(position)))
        {
            return Err(Diagnostic::new(
                span,
                "B004",
                "shared descriptor access cannot exercise exclusive referent authority",
            ));
        }
        let place = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: input.roots.clone(),
                positions: input.positions.iter().cloned().collect(),
                access,
                holder,
            },
            fields: vec![],
        };
        self.available(&place, span)?;
        self.conflict(&place, access == Access::Exclusive, span)
    }

    pub(super) fn exercise_shared_position(
        &mut self,
        position: &crate::ir::capabilities::Position,
        span: Span,
    ) -> Result<()> {
        let value = self.capabilities.value(position);
        let place = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: value.loans.iter().copied().collect(),
                positions: vec![position.clone()],
                access: Access::Shared,
                holder: None,
            },
            fields: vec![],
        };
        self.available(&place, span)?;
        self.conflict(&place, false, span)
    }

    pub(super) fn place_validity(&self, place: &Place) -> Validity {
        match &place.root {
            PlaceRoot::Through { positions, .. } => self
                .capabilities
                .validity(&positions.iter().cloned().collect()),
            _ => Validity::target(Target::Storage(place.clone())),
        }
    }

    pub(super) fn descriptor_storage(&mut self, slot: &Place, span: Span) -> Option<StorageGuard> {
        let PlaceRoot::Through { loans, storage, .. } = &slot.root else {
            return None;
        };
        let captured = slot.selected_target().unwrap_or_else(|| slot.clone());
        let guard = self.loans.issue(
            crate::ir::loans::Site::Storage(span, captured),
            Access::Shared,
            Some(Target::Storage(slot.clone())),
            loans.iter().copied(),
        );
        self.loans.retain_storage(guard, storage.iter().copied());
        let mut validity = self.place_validity(slot);
        validity.retain_storage(self.physical(slot));
        Some(StorageGuard {
            loan: guard,
            validity,
        })
    }

    pub(super) fn borrow_site(
        &mut self,
        place: &Place,
        access: Access,
        site: crate::ir::loans::Site,
        position: crate::ir::capabilities::Position,
    ) -> crate::ir::borrowing::Borrowing {
        let (parents, positions) = match &place.root {
            PlaceRoot::Through {
                loans, positions, ..
            } => (loans.clone(), positions.iter().cloned().collect()),
            _ => (vec![], std::collections::BTreeSet::new()),
        };
        let storage = match &place.root {
            PlaceRoot::Through { storage, .. } => storage.clone(),
            _ => vec![],
        };
        let id = self
            .loans
            .issue(site, access, Some(Target::Storage(place.clone())), parents);
        self.loans.retain_storage(id, storage);
        self.capabilities
            .borrow(position.clone(), [id].into(), access, place);
        self.capabilities
            .lend_referent(&position, &positions, &place.fields);
        let mut borrowing = crate::ir::borrowing::Borrowing::default();
        borrowing.insert(vec![], [id]);
        borrowing.locate(&[], [position]);
        borrowing
    }
}
