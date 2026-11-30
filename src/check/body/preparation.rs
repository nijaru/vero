//! Lexical call preparation: actual values and pending address guards are distinct.
use super::FunctionChecker;
use crate::ir::{
    Expr, ExprKind, Place, PlaceRoot, Ty, capabilities::Position, loans::Access, origins::Origin,
};
use crate::source::{Diagnostic, Result, Span};

pub(super) enum Preparation {
    Actual {
        positions: std::collections::BTreeSet<Position>,
        // The evaluated operand is read again at activation. These are liveness
        // roots, not additional acquired authority or current pointee contents.
        evaluated: std::collections::BTreeSet<Position>,
    },
    Reservation(Reservation),
    // A nested receiving call has ended this stage's preparation. Its index
    // remains reserved until the enclosing stage exits.
    Delivered,
}

impl Preparation {
    pub fn positions(&self) -> impl Iterator<Item = &Position> {
        match self {
            Self::Actual { positions, .. } => Some(positions),
            Self::Reservation(_) | Self::Delivered => None,
        }
        .into_iter()
        .flatten()
    }
}

pub(super) struct Reservation {
    pub address: Box<Expr>,
    pub ty: Ty,
    pub span: Span,
    pub adjusted: bool,
}

pub(super) enum CallOperand {
    Value(Box<Expr>),
    Reserved(usize),
}

impl FunctionChecker<'_> {
    pub(super) fn actual_arguments(&self) -> impl Iterator<Item = &Position> {
        self.active_arguments
            .iter()
            .flat_map(Preparation::positions)
    }

    pub(super) fn pending_places(&self) -> Vec<Place> {
        self.active_arguments
            .iter()
            .flat_map(|entry| match entry {
                Preparation::Actual { .. } | Preparation::Delivered => vec![],
                Preparation::Reservation(pending) => {
                    let place = pending.address.place.as_ref().expect("reserved address");
                    let mut places = self.physical(place).into_iter().collect::<Vec<_>>();
                    places.extend(self.place_validity(place).places());
                    places
                }
            })
            .collect()
    }

    pub(super) fn check_pending_access(&mut self, place: &Place, span: Span) -> Result<()> {
        let others = self
            .active_arguments
            .iter()
            .filter_map(|entry| match entry {
                Preparation::Reservation(pending) => pending.address.place.clone(),
                Preparation::Actual { .. } | Preparation::Delivered => None,
            })
            .collect::<Vec<_>>();
        for other in others {
            self.check_reservation_pair(place, &other, span)?;
        }
        Ok(())
    }

    fn check_reservation_pair(&mut self, place: &Place, other: &Place, span: Span) -> Result<()> {
        use crate::check::authority::{Access as Requirement, Requirement as Kind, proof::Proof};
        let targets = self.physical(place);
        let other_targets = self.physical(other);
        let guards = |place: &Place| self.place_validity(place).guards;
        if guards(other)
            .iter()
            .any(|guard| targets.iter().any(|target| guard.overlaps(target)))
            || guards(place)
                .iter()
                .any(|guard| other_targets.iter().any(|target| guard.overlaps(target)))
        {
            return Err(Diagnostic::new(
                span,
                "B002",
                "pending call protects borrowed descriptor storage",
            ));
        }
        let proof = self.joint_place_access(place, other);
        if proof == Proof::no() {
            return Err(Diagnostic::new(
                span,
                "B002",
                "pending call protects reserved storage",
            ));
        }
        if proof != Proof::yes() {
            self.proofs.accesses.push(Requirement {
                kind: Kind::Authority,
                permission: proof,
                span,
            });
        }
        Ok(())
    }

    pub(super) fn prepare_call_argument(
        &mut self,
        syntax: &crate::ast::Expr,
    ) -> Result<CallOperand> {
        let view = self.typing.view(syntax.span);
        if self.typing.reborrows_at_call(syntax.span) {
            // The lexical pass selected this descriptor place before access
            // checking. Resolve it once and capture the referent, not the slot.
            self.capabilities.forget_expression(syntax.span);
            let raw = self.typing.ty(syntax.span).clone();
            let descriptor = self.raw_expression(syntax, Some(&raw), false, true)?;
            if !self.program.inhabited(&descriptor.ty) {
                return Ok(CallOperand::Value(Box::new(descriptor)));
            }
            let address = self.dereference(descriptor, syntax.span, false)?;
            return self.reserve_call_address(address, syntax.span, true);
        }
        if let crate::ast::ExprKind::Borrow {
            exclusive: true,
            place,
        } = &syntax.kind
            && matches!(view, None | Some(super::typing::View::ExclusiveListSlice))
        {
            let address = self.expr_access(place, None, false)?;
            return self.reserve_call_address(address, syntax.span, false);
        }
        Ok(CallOperand::Value(Box::new(self.expr(syntax, None)?)))
    }

    pub(super) fn prepare_product_field(
        &mut self,
        syntax: &crate::ast::Expr,
        ty: &Ty,
    ) -> Result<CallOperand> {
        if matches!(
            ty,
            Ty::Reference {
                access: Access::Exclusive,
                ..
            }
        ) && let crate::ast::ExprKind::Borrow {
            exclusive: true,
            place,
        } = &syntax.kind
        {
            let address = self.expr_access(place, None, false)?;
            return self.reserve_call_address(address, syntax.span, false);
        }
        let value = self.expr(syntax, Some(ty))?;
        let value = self.own(value)?;
        self.active_values
            .extend(value.borrowing.positions().cloned());
        Ok(CallOperand::Value(Box::new(value)))
    }

    pub(super) fn reserve_call_address(
        &mut self,
        mut address: Expr,
        span: Span,
        adjusted: bool,
    ) -> Result<CallOperand> {
        if !self.program.inhabited(&address.ty) {
            return Ok(CallOperand::Value(Box::new(address)));
        }
        let place = address.place.as_ref().ok_or_else(|| {
            Diagnostic::new(span, "B004", "exclusive reference needs writable storage")
        })?;
        self.available(place, span)?;
        self.writable_storage(place, span)?;
        // Formation allows shared loans. An existing exclusive remains active;
        // a reservation never restores its suspended caller authority.
        self.conflict_reservation(place, span)?;
        self.capture_call_address(&mut address);
        let origin = if adjusted {
            Origin::adjustment(self.function, span)
        } else {
            Origin::inferred(self.function, span, 0)
        };
        self.inference
            .witness_type(self.program, &address.ty, origin);
        let referent = if matches!(
            self.typing.view(span),
            Some(super::typing::View::ExclusiveListSlice)
        ) {
            let Ty::List(item) = &address.ty else {
                unreachable!("selected exclusive List address");
            };
            Ty::Slice(item.clone())
        } else {
            address.ty.clone()
        };
        let ty = Ty::Reference {
            origin,
            access: Access::Exclusive,
            referent: Box::new(referent),
        };
        let index = self.active_arguments.len();
        self.active_arguments
            .push(Preparation::Reservation(Reservation {
                address: Box::new(address),
                ty,
                span,
                adjusted,
            }));
        Ok(CallOperand::Reserved(index))
    }

    pub(super) fn admit_reserved_call_origin(&mut self, index: usize, expected: &Ty) {
        let Preparation::Reservation(reservation) = &self.active_arguments[index] else {
            unreachable!("pending call operand");
        };
        let Some((demanded, _)) = expected.borrow() else {
            return;
        };
        let origin = reservation.ty.borrow().expect("reservation origin").0;
        let place = reservation
            .address
            .place
            .as_ref()
            .expect("reserved address");
        // Type requirements can depend on the address already prepared,
        // including when a later argument exits. This is only prospective
        // validity: it creates no activated loan or supplying payload.
        let validity = self.place_validity(place);
        self.inference.supply(origin, &validity, false);
        self.inference.require(origin, demanded);
    }

    pub(super) fn call_operand_type(&self, operand: &CallOperand) -> (Ty, Span) {
        match operand {
            CallOperand::Value(value) => (value.ty.clone(), value.span),
            CallOperand::Reserved(index) => {
                let Preparation::Reservation(pending) = &self.active_arguments[*index] else {
                    unreachable!("pending call operand")
                };
                (pending.ty.clone(), pending.span)
            }
        }
    }

    // Captured holder identity is valid only while its source is unchanged.
    // Frame replacement/join already retires these address-view relationships.
    fn capture_call_address(&mut self, value: &mut Expr) {
        let Some(Place {
            root: PlaceRoot::Through {
                positions, holder, ..
            },
            ..
        }) = &value.place
        else {
            return;
        };
        let sources = positions.clone();
        let holder = holder.clone();
        self.freeze_address(value);
        if sources.len() == 1
            && matches!(&holder, Some(crate::ir::borrowing::Holder::Exact(roles))
                if roles.contains(self.capabilities.storage_role(&sources[0])))
        {
            self.capabilities
                .capture_address_role(Position::Address(value.span), sources[0].clone());
            let Some(Place {
                root:
                    PlaceRoot::Through {
                        holder: captured, ..
                    },
                ..
            }) = &mut value.place
            else {
                unreachable!()
            };
            *captured = holder;
        }
    }

    pub(super) fn unpack_call_operands(
        &mut self,
        base: usize,
        values: Vec<CallOperand>,
    ) -> Vec<crate::ir::PreparedOperand> {
        let mut pending = std::collections::BTreeMap::new();
        for operand in &values {
            if let CallOperand::Reserved(index) = *operand
                && index < base
            {
                let Preparation::Reservation(reservation) =
                    std::mem::replace(&mut self.active_arguments[index], Preparation::Delivered)
                else {
                    unreachable!("staged address is reserved until its receiving call");
                };
                pending.insert(index, reservation);
            }
        }
        let entries = self.active_arguments.drain(base..).collect::<Vec<_>>();
        for (offset, entry) in entries.into_iter().enumerate() {
            match entry {
                kept @ (Preparation::Actual { .. } | Preparation::Delivered) => {
                    self.active_arguments.push(kept);
                }
                Preparation::Reservation(reservation) => {
                    pending.insert(base + offset, reservation);
                }
            }
        }
        values
            .into_iter()
            .map(|value| match value {
                CallOperand::Value(value) => crate::ir::PreparedOperand {
                    value: *value,
                    storage: crate::ir::OperandStorage::Owned,
                },
                CallOperand::Reserved(index) => {
                    let reservation = pending.remove(&index).expect("call-owned reservation");
                    let mut value = self.expression(
                        reservation.ty,
                        ExprKind::Borrow(reservation.address),
                        reservation.span,
                    );
                    // The source/receiver site determines the eventual actual loan.
                    // It is not created while later operands can still run.
                    value.borrowing = Default::default();
                    crate::ir::PreparedOperand {
                        value,
                        storage: crate::ir::OperandStorage::ReservedReference {
                            adjusted: reservation.adjusted,
                        },
                    }
                }
            })
            .collect()
    }

    pub(super) fn coerce_call_operand(
        &mut self,
        mut operand: crate::ir::PreparedOperand,
        ty: &Ty,
    ) -> Result<crate::ir::PreparedOperand> {
        operand.value = self.coerce(operand.value, ty)?;
        if matches!(
            operand.storage,
            crate::ir::OperandStorage::ReservedReference { .. }
        ) {
            while let ExprKind::Coerce(inner) = operand.value.kind {
                operand.value.kind = inner.kind;
            }
            assert!(
                matches!(operand.value.kind, ExprKind::Borrow(_)),
                "canonical activation recipe"
            );
        }
        Ok(operand)
    }

    fn check_reservation_reach(&mut self, value: &Expr, reserved: &[(&Place, Span)]) -> Result<()> {
        use crate::check::authority::{Access as Requirement, Requirement as Kind, proof::Proof};
        let roots: std::collections::BTreeSet<_> = value.borrowing.positions().cloned().collect();
        let reachable = self.retained_positions(roots.iter().cloned());
        for position in reachable.difference(&roots) {
            let data = self.capabilities.value(position);
            if data.supply.is_absent() {
                continue;
            }
            let reached = Place {
                root: PlaceRoot::Through {
                    positions: vec![position.clone()],
                    loans: data.loans.iter().copied().collect(),
                    storage: vec![],
                    access: Access::Shared,
                    holder: None,
                },
                fields: vec![],
            };
            for &(target, span) in reserved {
                // A borrowed descriptor slot can still expose the target
                // even when the root reference only points at that slot.
                let permission = self.joint_place_access(target, &reached);
                if permission == Proof::no() {
                    return Err(Diagnostic::new(
                        value.span,
                        "B002",
                        "call argument retains access to reserved storage",
                    )
                    .related(span, "exclusive access reserved here"));
                }
                if permission != Proof::yes() {
                    self.proofs.accesses.push(Requirement {
                        kind: Kind::Authority,
                        permission,
                        span: value.span,
                    });
                }
            }
        }
        Ok(())
    }

    pub(super) fn activate_call_operands(
        &mut self,
        values: &mut [crate::ir::PreparedOperand],
    ) -> Result<()> {
        self.activate_operands(values, true)
    }

    pub(super) fn activate_product_operands(
        &mut self,
        values: &mut [crate::ir::PreparedOperand],
    ) -> Result<()> {
        // The completed product checks its whole acquisition envelope and
        // reports its conflicting fields together, before any projection.
        self.activate_operands(values, false)
    }

    fn activate_operands(
        &mut self,
        values: &mut [crate::ir::PreparedOperand],
        call: bool,
    ) -> Result<()> {
        let base = self.active_arguments.len();
        let addresses = values
            .iter()
            .filter_map(|operand| {
                if !matches!(
                    operand.storage,
                    crate::ir::OperandStorage::ReservedReference { .. }
                ) {
                    return None;
                }
                let ExprKind::Borrow(address) = &operand.value.kind else {
                    unreachable!("reserved address recipe")
                };
                Some((
                    address.place.as_ref().expect("reserved address"),
                    operand.value.span,
                ))
            })
            .collect::<Vec<_>>();
        for (index, (address, span)) in addresses.iter().enumerate() {
            for (other, _) in &addresses[..index] {
                self.check_reservation_pair(address, other, *span)?;
            }
        }
        if call && !addresses.is_empty() {
            for operand in values
                .iter()
                .filter(|operand| matches!(operand.storage, crate::ir::OperandStorage::Owned))
            {
                self.check_reservation_reach(&operand.value, &addresses)?;
            }
        }
        // Validate the complete prospective boundary before creating any new
        // exclusive descriptor. Existing nested descriptors remain actual loans.
        for value in values.iter() {
            if let crate::ir::OperandStorage::ReservedReference { .. } = value.storage {
                let ExprKind::Borrow(address) = &value.value.kind else {
                    unreachable!("reserved address plan")
                };
                let mut current = super::inputs::Operand::from(address.as_ref());
                let contents = self.contents(
                    current.place.expect("reserved address"),
                    current.ty,
                    current.span,
                );
                current.borrowing = &contents;
                self.writable(current.place.expect("reserved address"), value.value.span)?;
                self.prepare_operand(
                    current,
                    crate::ir::Passing::Exclusive,
                    &crate::ir::capabilities::CallSite::Source(value.value.span),
                )?;
            }
        }
        for value in values.iter() {
            if matches!(
                value.storage,
                crate::ir::OperandStorage::ReservedReference { .. }
            ) {
                let ExprKind::Borrow(address) = &value.value.kind else {
                    unreachable!("reserved address plan")
                };
                self.writable(
                    address.place.as_ref().expect("reserved address"),
                    value.value.span,
                )?;
            }
        }
        self.active_arguments.truncate(base);
        for value in values.iter_mut() {
            if let crate::ir::OperandStorage::ReservedReference { adjusted } = value.storage {
                let ExprKind::Borrow(address) = &value.value.kind else {
                    unreachable!("reserved address plan")
                };
                let place = address.place.as_ref().expect("reserved address");
                let borrowing = self.borrow_site(
                    place,
                    Access::Exclusive,
                    if adjusted {
                        crate::ir::loans::Site::Adjustment(value.value.span)
                    } else {
                        crate::ir::loans::Site::Borrow(value.value.span)
                    },
                    if adjusted {
                        Position::Adjustment(value.value.span, vec![])
                    } else {
                        Position::Expression(value.value.span, vec![])
                    },
                );
                let origin = value.value.ty.borrow().expect("activated reference").0;
                self.supply_origin(origin, borrowing.positions_at(&[]).cloned());
                value.value.borrowing = borrowing;
            }
        }
        for value in values.iter_mut() {
            if matches!(
                value.storage,
                crate::ir::OperandStorage::ReservedReference { .. }
            ) {
                self.prepare_operand(
                    (&value.value).into(),
                    crate::ir::Passing::Take,
                    &crate::ir::capabilities::CallSite::Source(value.value.span),
                )?;
            }
        }
        Ok(())
    }
}
