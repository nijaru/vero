//! Reference preparation, reachable capability checks, and descriptor-slot operations.
//! Owned storage, call sequencing, and ordered cleanup remain in State.

use std::collections::BTreeSet;

use super::loans::{self, Loan, Reservation, SlotAccess};
use super::{CallId, Error, Kind, LoanId, Operand, Permission, Place, Result, Root, State, Value};

#[derive(Clone)]
pub(super) struct HolderAccess {
    pub place: Place,
    pub parent: Option<LoanId>,
    pub through: Option<Box<HolderAccess>>,
}

#[derive(Clone, Copy)]
pub(super) enum Access {
    Local,
    CallInput(CallId),
    Activation(CallId),
}

impl State {
    // A surviving child or pending reborrow retains both access lineage and
    // storage validity. Retention does not grant an exercisable descriptor.
    pub fn live(&self, loan: LoanId) -> bool {
        loans::retained_by_holders(&self.loans, loan)
            || self
                .calls
                .values()
                .flat_map(|call| &call.operands)
                .any(|operand| match operand {
                    Operand::Owned(_) => false,
                    Operand::Reserved(reservation) => {
                        reservation
                            .parent
                            .is_some_and(|parent| loans::depends_on(&self.loans, loan, parent))
                            || reservation.slot.as_ref().is_some_and(|slot| {
                                loans::depends_on(&self.loans, loan, slot.outer)
                            })
                    }
                })
    }

    fn holder_places(&self, loan: LoanId) -> Vec<Place> {
        fn collect(value: &Value, place: Place, loan: LoanId, found: &mut Vec<Place>) {
            if !value.present {
                return;
            }
            if value.capabilities.contains(&loan) {
                found.push(place.clone());
            }
            for (field, value) in value.fields.iter().enumerate() {
                collect(value, place.field(field), loan, found);
            }
        }
        let mut found = Vec::new();
        for (root, owner) in self.owners.iter().enumerate() {
            collect(&owner.value, Place::root(root), loan, &mut found);
        }
        found
    }

    pub(super) fn access(
        &self,
        place: &Place,
        parent: Option<LoanId>,
        write: bool,
        context: Access,
        source: Option<&HolderAccess>,
    ) -> Result<()> {
        let authorized = match context {
            Access::Local => None,
            Access::CallInput(call) | Access::Activation(call) => Some(call),
        };
        let activating = match context {
            Access::Activation(call) => Some(call),
            Access::Local | Access::CallInput(_) => None,
        };
        if self.calls.iter().any(|(id, call)| {
            Some(*id) != authorized
                && call
                    .operands
                    .iter()
                    .any(|operand| matches!(operand, Operand::Owned(root) if *root == place.root))
        }) {
            return Err(Error::Conflict);
        }
        if let Some(parent) = parent {
            let loan = &self.loans[parent];
            let prepared_parent = authorized.is_some_and(|call| {
                self.calls[&call].operands.iter().any(|operand| {
                    matches!(operand, Operand::Reserved(reservation)
                        if reservation.parent == Some(parent)
                            || reservation.slot.as_ref().is_some_and(|slot| slot.outer == parent))
                })
            });
            let available_holder = self.holder_places(parent).iter().any(|holder| {
                let route = source.filter(|source| source.place == *holder);
                self.access(
                    holder,
                    route.and_then(|route| route.parent),
                    false,
                    context,
                    route.and_then(|route| route.through.as_deref()),
                )
                .is_ok()
            });
            if (!available_holder && !prepared_parent) || !loan.target.contains(place) {
                return Err(Error::Uninitialized);
            }
            if write && loan.permission != Permission::Exclusive {
                return Err(Error::ReadOnly);
            }
        }
        for (id, loan) in self.loans.iter().enumerate() {
            // Retaining a lineage is not an independently exercisable descriptor.
            // Its live descendants and reservations protect the actual referent.
            if !(loan.holders > 0 || (loan.guard && self.live(id))) || !loan.target.overlaps(place)
            {
                continue;
            }
            if parent.is_some_and(|parent| loans::ancestor(&self.loans, id, parent)) {
                continue;
            }
            if write || loan.permission == Permission::Exclusive {
                return Err(Error::Conflict);
            }
        }
        if write
            && self.calls.iter().any(|(id, call)| {
                Some(*id) != activating && call.operands.iter().any(|operand| {
                matches!(operand, Operand::Reserved(reservation) if reservation.protects(place))
            })
            })
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    pub(super) fn writable(&self, place: &Place, parent: Option<LoanId>) -> Result<()> {
        if parent.map_or(self.owners[place.root].writable, |id| {
            self.loans[id].permission == Permission::Exclusive
        }) {
            Ok(())
        } else {
            Err(Error::ReadOnly)
        }
    }

    pub fn read(&self, place: &Place, parent: Option<LoanId>) -> Result<()> {
        self.require_initialized(place)?;
        self.access(place, parent, false, Access::Local, None)
    }

    pub(super) fn new_descriptor(
        &mut self,
        name: &'static str,
        target: Place,
        permission: Permission,
        parent: Option<LoanId>,
        slot: Option<SlotAccess>,
    ) -> Root {
        let storage = slot.map(|slot| {
            let id = self.loans.len();
            self.loans.push(Loan {
                target: slot.place,
                permission: Permission::Shared,
                parent: Some(slot.outer),
                storage: None,
                guard: true,
                holders: 0,
            });
            id
        });
        let id = self.loans.len();
        self.loans.push(Loan {
            target,
            permission,
            parent,
            storage,
            guard: false,
            holders: 1,
        });
        self.bind(
            Value {
                name,
                present: true,
                copy: permission == Permission::Shared,
                kind: Kind::Descriptor,
                fields: Vec::new(),
                capabilities: vec![id],
            },
            false,
        )
    }

    pub fn descriptor(&self, root: Root) -> LoanId {
        let value = &self.owners[root].value;
        assert!(value.complete() && matches!(value.kind, Kind::Descriptor));
        value.capabilities[0]
    }

    pub fn target(&self, loan: LoanId) -> &Place {
        &self.loans[loan].target
    }

    pub fn borrow(
        &mut self,
        name: &'static str,
        target: Place,
        permission: Permission,
        parent: Option<LoanId>,
    ) -> Result<Root> {
        self.require_initialized(&target)?;
        if permission == Permission::Exclusive {
            self.writable(&target, parent)?;
        }
        self.access(
            &target,
            parent,
            permission == Permission::Exclusive,
            Access::Local,
            None,
        )?;
        Ok(self.new_descriptor(name, target, permission, parent, None))
    }

    fn slot_descriptor(&self, outer: LoanId, slot: &Place) -> Result<LoanId> {
        self.require_initialized(slot)?;
        self.access(slot, Some(outer), false, Access::Local, None)?;
        let value = self.node(slot)?;
        if !matches!(value.kind, Kind::Descriptor) {
            return Err(Error::NotDescriptorSlot);
        }
        Ok(value.capabilities[0])
    }

    fn lending_route(&self, outer: LoanId, slot: Place) -> Result<(LoanId, SlotAccess)> {
        let inner = self.slot_descriptor(outer, &slot)?;
        if self.loans[outer].permission == Permission::Shared
            && self.loans[inner].permission == Permission::Exclusive
        {
            return Err(Error::ReadOnly);
        }
        Ok((inner, SlotAccess { place: slot, outer }))
    }

    pub fn lend_from_slot(
        &mut self,
        name: &'static str,
        outer: LoanId,
        slot: Place,
        target: Place,
        permission: Permission,
    ) -> Result<Root> {
        let (inner, route) = self.lending_route(outer, slot)?;
        self.require_initialized(&target)?;
        if permission == Permission::Exclusive {
            self.writable(&target, Some(inner))?;
        }
        let source = HolderAccess {
            place: route.place.clone(),
            parent: Some(outer),
            through: None,
        };
        self.access(
            &target,
            Some(inner),
            permission == Permission::Exclusive,
            Access::Local,
            Some(&source),
        )?;
        Ok(self.new_descriptor(name, target, permission, Some(inner), Some(route)))
    }

    pub fn copy_from_slot(&mut self, outer: LoanId, slot: &Place) -> Result<Root> {
        self.slot_descriptor(outer, slot)?;
        let value = self.node(slot)?.clone();
        if !value.copy {
            return Err(Error::BorrowedMove);
        }
        // Copy retains the existing data origin, including any dependencies
        // already attached to it. The current storage loan is not added.
        for id in value.capabilities() {
            self.loans[id].holders += 1;
        }
        Ok(self.bind(value, false))
    }

    pub fn reserve_from_slot(
        &mut self,
        call: CallId,
        outer: LoanId,
        slot: Place,
        target: Place,
    ) -> Result<()> {
        if !self.calls.contains_key(&call) {
            return Err(Error::UnknownCall);
        }
        let (inner, route) = self.lending_route(outer, slot)?;
        self.prepare_reservation(
            call,
            Reservation {
                target,
                parent: Some(inner),
                slot: Some(route),
            },
        )
    }

    pub fn exchange_slot(&mut self, outer: LoanId, slot: &Place, rhs: Root) -> Result<Root> {
        if slot.root == rhs {
            return Err(Error::Conflict);
        }
        let displaced = self.slot_descriptor(outer, slot)?;
        self.writable(slot, Some(outer))?;
        self.access(slot, Some(outer), true, Access::Local, None)?;
        let route = HolderAccess {
            place: slot.clone(),
            parent: Some(outer),
            through: None,
        };
        // Both the displaced descriptor and the incoming value are acquired
        // ready. Check the narrow slot through its real exclusive access route.
        self.usable_capability(displaced, Some(&route), Access::Local, &mut BTreeSet::new())?;
        self.check_acquisition(&Place::root(rhs))?;
        let incoming = self.acquired_value(&Place::root(rhs))?;
        let displaced = self.node(slot)?.clone();
        *self.node_mut(slot) = incoming;
        Ok(self.bind(displaced, false))
    }

    // Ordinary owned invocation and conservative destruction use the complete
    // declared capability envelope, never a private body's narrower effects.
    fn usable_capability(
        &self,
        id: LoanId,
        source: Option<&HolderAccess>,
        context: Access,
        seen: &mut BTreeSet<LoanId>,
    ) -> Result<()> {
        let loan = &self.loans[id];
        self.require_initialized(&loan.target)?;
        self.access(
            &loan.target,
            Some(id),
            loan.permission == Permission::Exclusive,
            context,
            source,
        )?;
        if seen.insert(id) {
            let route = HolderAccess {
                place: loan.target.clone(),
                parent: Some(id),
                through: source.cloned().map(Box::new),
            };
            self.exposed_value(
                self.node(&loan.target)?,
                &route,
                loan.permission,
                context,
                seen,
            )?;
        }
        Ok(())
    }

    pub(super) fn exposed_value(
        &self,
        value: &Value,
        route: &HolderAccess,
        permission: Permission,
        context: Access,
        seen: &mut BTreeSet<LoanId>,
    ) -> Result<()> {
        for &id in &value.capabilities {
            // Shared exposure cannot exercise an embedded exclusive descriptor,
            // even after an exclusive edge earlier in the access path.
            if permission == Permission::Exclusive
                || self.loans[id].permission == Permission::Shared
            {
                self.usable_capability(id, Some(route), context, seen)?;
            }
        }
        for (field, value) in value.fields.iter().enumerate() {
            let field_route = HolderAccess {
                place: route.place.field(field),
                parent: route.parent,
                through: route.through.clone(),
            };
            self.exposed_value(value, &field_route, permission, context, seen)?;
        }
        Ok(())
    }

    pub(super) fn usable_value(&self, value: &Value, context: Access) -> Result<()> {
        let mut seen = BTreeSet::new();
        for id in value.capabilities() {
            self.usable_capability(id, None, context, &mut seen)?;
        }
        Ok(())
    }

    pub(super) fn check_input(&self, root: Root, context: Access) -> Result<()> {
        self.require_initialized(&Place::root(root))?;
        self.access(&Place::root(root), None, false, context, None)?;
        self.usable_value(&self.owners[root].value, context)
    }

    pub fn owning_input(&self, root: Root) -> Result<()> {
        self.check_input(root, Access::Local)
    }
}
