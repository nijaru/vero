//! Lexical call preparation: actual values and pending address guards are distinct.
use super::FunctionChecker;
use crate::ir::{
    Expr, ExprKind, Place, PlaceRoot, Ty, capabilities::Position, loans::Access, origins::Origin,
};
use crate::source::{Diagnostic, Result, Span};

pub(super) enum Preparation {
    Actual(Position),
    Reservation(Reservation),
}

impl Preparation {
    pub fn position(&self) -> Option<&Position> {
        match self {
            Self::Actual(position) => Some(position),
            Self::Reservation(_) => None,
        }
    }
}

pub(super) struct Reservation {
    pub address: Box<Expr>,
    pub ty: Ty,
    pub span: Span,
    pub adjusted: bool,
}

#[derive(Clone, Copy)]
pub(super) enum CallEntitlement {
    ReferentContents,
    // Initialized exchange transports T without exercising its embedded referents.
    InitializedStorage,
}

pub(super) enum CallOperand {
    Value(Box<Expr>),
    Reserved(usize),
}

impl FunctionChecker<'_> {
    pub(super) fn actual_arguments(&self) -> impl Iterator<Item = &Position> {
        self.active_arguments
            .iter()
            .filter_map(Preparation::position)
    }

    pub(super) fn pending_places(&self) -> Vec<Place> {
        self.active_arguments
            .iter()
            .flat_map(|entry| match entry {
                Preparation::Actual(_) => vec![],
                Preparation::Reservation(pending) => {
                    let place = pending.address.place.as_ref().expect("reserved address");
                    let mut places = self.physical(place).into_iter().collect::<Vec<_>>();
                    if let PlaceRoot::Through { storage, .. } = &place.root {
                        places.extend(self.loans.places(storage.iter().copied()));
                    }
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
                Preparation::Actual(_) => None,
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
        let guards = |place: &Place| match &place.root {
            PlaceRoot::Through { storage, .. } => self.loans.places(storage.iter().copied()),
            _ => vec![],
        };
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
        if !targets
            .iter()
            .any(|target| other_targets.iter().any(|other| target.overlaps(other)))
        {
            return Ok(());
        }
        let positions = |place: &Place| match &place.root {
            PlaceRoot::Through { positions, .. } => positions
                .iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>(),
            _ => Default::default(),
        };
        let left = positions(place);
        let right = positions(other);
        let proof = if left.is_empty() || right.is_empty() {
            Proof::no()
        } else {
            self.capabilities
                .simultaneous(&[(Access::Exclusive, left), (Access::Exclusive, right)])
        };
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
        let ty = Ty::Reference {
            origin,
            access: Access::Exclusive,
            referent: Box::new(address.ty.clone()),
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
            && holder.as_ref().is_some_and(|holder| {
                holder
                    .0
                    .contains(self.capabilities.storage_role(&sources[0]))
            })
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
        let entries = self.active_arguments.drain(base..).collect::<Vec<_>>();
        for (offset, entry) in entries.into_iter().enumerate() {
            match entry {
                Preparation::Actual(position) => {
                    self.active_arguments.push(Preparation::Actual(position))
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

    pub(super) fn activate_call_operands(
        &mut self,
        values: &mut [crate::ir::PreparedOperand],
        formal: &[Ty],
        entitlement: CallEntitlement,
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
        // Validate the complete prospective boundary before creating any new
        // exclusive descriptor. Existing nested descriptors remain actual loans.
        for (value, ty) in values.iter().zip(formal) {
            if let crate::ir::OperandStorage::ReservedReference { .. } = value.storage {
                let ExprKind::Borrow(address) = &value.value.kind else {
                    unreachable!("reserved address plan")
                };
                let referent = if let Ty::Reference { referent, .. } = ty {
                    referent.as_ref()
                } else if let Ty::Reference { referent, .. } = &value.value.ty {
                    referent.as_ref()
                } else {
                    unreachable!("checked reference input")
                };
                let mut current = super::inputs::Operand::from(address.as_ref());
                let contents = self.contents(
                    current.place.expect("reserved address"),
                    current.ty,
                    current.span,
                );
                current.borrowing = &contents;
                self.writable(current.place.expect("reserved address"), value.value.span)?;
                if matches!(entitlement, CallEntitlement::ReferentContents) {
                    self.prepare_descriptors_for(
                        current,
                        crate::ir::Passing::Exclusive,
                        referent,
                        &crate::ir::capabilities::CallSite::Source(value.value.span),
                    )?;
                }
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
                self.inference
                    .supply(origin, borrowing.roots().iter().copied());
                value.value.borrowing = borrowing;
            }
        }
        for (value, ty) in values.iter_mut().zip(formal) {
            if matches!(
                value.storage,
                crate::ir::OperandStorage::ReservedReference { .. }
            ) {
                self.prepare_call_reference(
                    (&value.value).into(),
                    ty,
                    &crate::ir::capabilities::CallSite::Source(value.value.span),
                    entitlement,
                )?;
            }
        }
        Ok(())
    }
}
