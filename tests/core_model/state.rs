//! Bounded transition model for core-design sections 2, 3, 5, and 8.
//!
//! This is not a source checker or evaluator. Fixtures supply checked Copy facts,
//! owned record edges, resolved storage identities, and declared capabilities.
//! Alternatives are separate cloned states, never a union of unrelated facts.
//! Descriptor releases and cleanup regions are explicit trace actions, not
//! inferred last use or permission to destroy named owners early.

use std::collections::{BTreeMap, BTreeSet};

#[path = "loans.rs"]
mod loans;
pub use loans::Permission;
use loans::{Loan, Reservation};

#[path = "borrowing.rs"]
mod borrowing;
use borrowing::{Access, HolderAccess};

pub type Root = usize;
pub type LoanId = usize;
pub type CallId = usize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub root: Root,
    pub fields: Vec<usize>,
}

impl Place {
    pub fn root(root: Root) -> Self {
        Self {
            root,
            fields: Vec::new(),
        }
    }

    pub fn field(&self, field: usize) -> Self {
        let mut place = self.clone();
        place.fields.push(field);
        place
    }

    fn contains(&self, other: &Self) -> bool {
        self.root == other.root && other.fields.starts_with(&self.fields)
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.contains(other) || other.contains(self)
    }
}

#[derive(Clone, Debug)]
enum Kind {
    Scalar,
    Descriptor,
    Record { custom_drop: bool },
    Opaque,
}

#[derive(Clone, Debug)]
pub struct Value {
    name: &'static str,
    present: bool,
    copy: bool,
    kind: Kind,
    fields: Vec<Value>,
    capabilities: Vec<LoanId>,
}

impl Value {
    pub fn scalar(name: &'static str) -> Self {
        Self {
            name,
            present: true,
            copy: true,
            kind: Kind::Scalar,
            fields: Vec::new(),
            capabilities: Vec::new(),
        }
    }

    pub fn affine(name: &'static str) -> Self {
        Self {
            copy: false,
            ..Self::scalar(name)
        }
    }

    pub fn record(name: &'static str, fields: Vec<Self>) -> Self {
        Self {
            kind: Kind::Record { custom_drop: false },
            fields,
            ..Self::affine(name)
        }
    }

    fn conservative(&self) -> bool {
        matches!(self.kind, Kind::Record { custom_drop: true } | Kind::Opaque)
    }

    fn complete(&self) -> bool {
        self.present && self.fields.iter().all(Self::complete)
    }

    fn capabilities(&self) -> Vec<LoanId> {
        if !self.present {
            return Vec::new();
        }
        self.capabilities
            .iter()
            .copied()
            .chain(self.fields.iter().flat_map(Self::capabilities))
            .collect()
    }
}

#[derive(Clone, Debug)]
struct Owner {
    writable: bool,
    value: Value,
}

#[derive(Clone, Debug)]
enum Operand {
    Owned(Root),
    Reserved(Reservation),
}

#[derive(Clone, Debug, Default)]
struct Call {
    operands: Vec<Operand>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Uninitialized,
    NotOwnedField,
    DropAncestor,
    ReadOnly,
    BorrowedMove,
    NotDescriptorSlot,
    Conflict,
    EscapingReservation,
    UnknownCall,
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy)]
pub enum Form {
    Record,
    DropRecord,
    Opaque,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Hook(&'static str),
    Publish(&'static str),
    Destroy(&'static str),
    Activate(CallId),
    Cancel(CallId),
}

#[derive(Clone, Debug)]
pub struct State {
    owners: Vec<Owner>,
    loans: Vec<Loan>,
    calls: BTreeMap<CallId, Call>,
    next_call: CallId,
    regions: Vec<Vec<Root>>,
    pub events: Vec<Event>,
}

impl State {
    pub fn new() -> Self {
        Self {
            owners: Vec::new(),
            loans: Vec::new(),
            calls: BTreeMap::new(),
            next_call: 0,
            regions: vec![Vec::new()],
            events: Vec::new(),
        }
    }

    pub fn bind(&mut self, value: Value, writable: bool) -> Root {
        let root = self.owners.len();
        self.owners.push(Owner { writable, value });
        self.regions.last_mut().expect("active region").push(root);
        root
    }

    pub fn enter_region(&mut self) {
        self.regions.push(Vec::new());
    }

    // Lookup traverses only fixture-specified owned record edges. Cleanup itself
    // visits hidden conservative contents without granting source projection.
    fn node(&self, place: &Place) -> Result<&Value> {
        let mut value = &self.owners[place.root].value;
        for &field in &place.fields {
            if !value.present {
                return Err(Error::Uninitialized);
            }
            if !matches!(value.kind, Kind::Record { .. }) {
                return Err(Error::NotOwnedField);
            }
            value = &value.fields[field];
        }
        Ok(value)
    }

    fn node_mut(&mut self, place: &Place) -> &mut Value {
        let mut value = &mut self.owners[place.root].value;
        for &field in &place.fields {
            value = &mut value.fields[field];
        }
        value
    }

    pub fn initialized(&self, place: &Place) -> bool {
        self.node(place).is_ok_and(Value::complete)
    }

    fn require_initialized(&self, place: &Place) -> Result<()> {
        self.node(place)?
            .complete()
            .then_some(())
            .ok_or(Error::Uninitialized)
    }

    fn check_acquisition(&self, place: &Place) -> Result<()> {
        self.require_initialized(place)?;
        let value = self.node(place)?;
        self.access(place, None, !value.copy, Access::Local, None)?;
        if !value.copy {
            let mut ancestor = Place::root(place.root);
            for &field in &place.fields {
                if self.node(&ancestor)?.conservative() {
                    return Err(Error::DropAncestor);
                }
                ancestor = ancestor.field(field);
            }
        }
        self.usable_value(value, Access::Local)
    }

    fn acquired_value(&mut self, place: &Place) -> Result<Value> {
        self.check_acquisition(place)?;
        let value = self.node(place)?.clone();
        if value.copy {
            for loan in value.capabilities() {
                self.loans[loan].holders += 1;
            }
        } else {
            self.node_mut(place).present = false;
        }
        Ok(value)
    }

    pub fn acquire(&mut self, place: &Place) -> Result<Root> {
        let value = self.acquired_value(place)?;
        Ok(self.bind(value, false))
    }

    pub fn var(&mut self, place: &Place) -> Result<Root> {
        let value = self.acquired_value(place)?;
        Ok(self.bind(value, true))
    }

    pub fn hold_result(&mut self, place: &Place) -> Result<Root> {
        let root = self.acquire(place)?;
        assert_eq!(self.regions.last_mut().unwrap().pop(), Some(root));
        Ok(root)
    }

    pub fn wrap(&mut self, name: &'static str, inputs: &[Root], form: Form) -> Result<Root> {
        let acquired = inputs
            .iter()
            .map(|&root| self.acquire(&Place::root(root)))
            .collect::<Result<Vec<_>>>()?;
        // Preparation can fail after earlier transfers. Keep those owners in
        // their cleanup region instead of losing detached values on Err.
        let fields = acquired
            .into_iter()
            .map(|root| {
                let value = self.owners[root].value.clone();
                self.owners[root].value.present = false;
                value
            })
            .collect();
        let mut value = Value::record(name, fields);
        value.kind = match form {
            Form::Record => Kind::Record { custom_drop: false },
            Form::DropRecord => Kind::Record { custom_drop: true },
            Form::Opaque => Kind::Opaque,
        };
        Ok(self.bind(value, false))
    }

    // Work on the actual node, including partial records. Unlike acquisition,
    // destruction visits hidden contents and obtains local writable permission.
    fn destroy_node(&mut self, place: &Place) -> Result<()> {
        self.destroy_node_with(place, None)
    }

    fn destroy_node_with(
        &mut self,
        place: &Place,
        publication: Option<(&Place, &Place)>,
    ) -> Result<()> {
        let snapshot = {
            let mut node = &self.owners[place.root].value;
            for &field in &place.fields {
                node = &node.fields[field];
            }
            node.clone()
        };
        if !snapshot.present {
            return Ok(());
        }
        self.access(place, None, true, Access::Local, None)?;
        if snapshot.conservative() {
            self.usable_value(&snapshot, Access::Local)?;
            if let Some((source, destination)) = publication {
                self.publish_in_hook(place, source, destination)?;
            }
            self.events.push(Event::Hook(snapshot.name));
        } else if publication.is_some() {
            // Only a custom Drop hook may publish a borrowed resource.
            return Err(Error::Conflict);
        }
        // Cleanup observes post-hook contents. A published source field is now
        // absent, while the destination retains its descriptor and backing loan.
        let post = self.node_mut(place).clone();
        for field in 0..post.fields.len() {
            self.destroy_node(&place.field(field))?;
        }
        for loan in post.capabilities {
            assert!(self.loans[loan].holders > 0);
            self.loans[loan].holders -= 1;
        }
        self.node_mut(place).present = false;
        self.events.push(Event::Destroy(snapshot.name));
        Ok(())
    }

    // Model the bounded Pool/Lease hook: transfer a ready descriptor from a
    // custom-Drop owner into an empty continuing slot reached through one of the
    // owner's exclusive references. The descriptor is moved, not copied, so its
    // backing loan stays live in the destination.
    fn publish_in_hook(
        &mut self,
        owner: &Place,
        source: &Place,
        destination: &Place,
    ) -> Result<()> {
        if source.fields.is_empty()
            || !owner.contains(source)
            || owner.contains(destination)
            || destination.contains(owner)
            || source.overlaps(destination)
        {
            return Err(Error::Conflict);
        }
        let value = self.node(source)?.clone();
        if !value.present || !value.complete() || !matches!(value.kind, Kind::Descriptor) {
            return Err(Error::Uninitialized);
        }
        let destination_value = self.node(destination)?.clone();
        let empty_slot = matches!(destination_value.kind, Kind::Record { custom_drop: false })
            && destination_value.fields.is_empty()
            && destination_value.capabilities.is_empty();
        if destination_value.present && !empty_slot {
            // A present empty record represents an empty Option/None slot.
            // Replacing an occupied slot needs the same route-aware
            // destruction, not a bypass of the destination's cleanup.
            return Err(Error::Conflict);
        }
        let (loan, holder) = self.publication_route(owner, source, destination)?;
        let route = HolderAccess {
            place: holder,
            parent: None,
            through: None,
        };
        self.access(destination, Some(loan), true, Access::Local, Some(&route))?;
        self.node_mut(source).present = false;
        *self.node_mut(destination) = value.clone();
        self.events.push(Event::Publish(value.name));
        Ok(())
    }

    fn publication_route(
        &self,
        owner: &Place,
        source: &Place,
        destination: &Place,
    ) -> Result<(LoanId, Place)> {
        fn collect(
            state: &State,
            value: &Value,
            place: &Place,
            source: &Place,
            destination: &Place,
            found: &mut Option<(LoanId, Place)>,
        ) {
            if !value.present {
                return;
            }
            if !place.overlaps(source)
                && matches!(value.kind, Kind::Descriptor)
                && let Some(&loan) = value.capabilities.first()
                && state.loans[loan].permission == Permission::Exclusive
                && state.loans[loan].target.contains(destination)
            {
                *found = Some((loan, place.clone()));
            }
            for (field, value) in value.fields.iter().enumerate() {
                collect(
                    state,
                    value,
                    &place.field(field),
                    source,
                    destination,
                    found,
                );
            }
        }
        let mut found = None;
        collect(
            self,
            &self.owners[owner.root].value,
            owner,
            source,
            destination,
            &mut found,
        );
        found.ok_or(Error::Uninitialized)
    }

    pub fn destroy(&mut self, root: Root) -> Result<()> {
        self.destroy_node(&Place::root(root))
    }

    pub fn destroy_publishing(
        &mut self,
        owner: Root,
        source: &Place,
        destination: &Place,
    ) -> Result<()> {
        self.destroy_node_with(&Place::root(owner), Some((source, destination)))
    }

    pub fn descriptor_at(&self, place: &Place) -> Result<LoanId> {
        let value = self.node(place)?;
        if value.present
            && value.complete()
            && matches!(value.kind, Kind::Descriptor)
            && value.capabilities.len() == 1
        {
            Ok(value.capabilities[0])
        } else {
            Err(Error::NotDescriptorSlot)
        }
    }

    // RHS acquisition precedes this transition. Failure retains that owner and
    // completed effects; only exact subtree installation repairs a missing node.
    pub fn replace(&mut self, target: &Place, rhs: Root) -> Result<()> {
        if target.root == rhs {
            return Err(Error::Conflict);
        }
        self.writable(target, None)?;
        self.node(target)?; // Present ancestors, not necessarily a present leaf.
        self.access(target, None, true, Access::Local, None)?;
        self.check_acquisition(&Place::root(rhs))?;
        self.destroy_node(target)?;
        let value = self.acquired_value(&Place::root(rhs))?;
        *self.node_mut(target) = value;
        Ok(())
    }

    pub fn begin_call(&mut self) -> CallId {
        let id = self.next_call;
        self.next_call += 1;
        self.calls.insert(id, Call::default());
        id
    }

    pub fn prepare_owned(&mut self, call: CallId, place: &Place) -> Result<()> {
        if !self.calls.contains_key(&call) {
            return Err(Error::UnknownCall);
        }
        let root = self.acquire(place)?;
        self.calls
            .get_mut(&call)
            .unwrap()
            .operands
            .push(Operand::Owned(root));
        Ok(())
    }

    fn prepare_reservation(&mut self, call: CallId, reservation: Reservation) -> Result<()> {
        if !self.calls.contains_key(&call) {
            return Err(Error::UnknownCall);
        }
        self.require_initialized(&reservation.target)?;
        self.writable(&reservation.target, reservation.parent)?;
        let source = reservation.slot.as_ref().map(|slot| HolderAccess {
            place: slot.place.clone(),
            parent: Some(slot.outer),
            through: None,
        });
        // Shared actual loans may exist at formation, but not at activation.
        self.access(
            &reservation.target,
            reservation.parent,
            false,
            Access::Local,
            source.as_ref(),
        )?;
        if self.calls.values().flat_map(|call| &call.operands).any(
            |operand| matches!(operand, Operand::Reserved(other) if reservation.conflicts(other)),
        ) {
            return Err(Error::Conflict);
        }
        self.calls
            .get_mut(&call)
            .unwrap()
            .operands
            .push(Operand::Reserved(reservation));
        Ok(())
    }

    pub fn reserve(&mut self, call: CallId, target: Place, parent: Option<LoanId>) -> Result<()> {
        self.prepare_reservation(
            call,
            Reservation {
                target,
                parent,
                slot: None,
            },
        )
    }

    pub fn materialize_operand(&self, call: CallId, operand: usize) -> Result<Root> {
        match &self.calls.get(&call).ok_or(Error::UnknownCall)?.operands[operand] {
            Operand::Owned(root) => Ok(*root),
            Operand::Reserved(_) => Err(Error::EscapingReservation),
        }
    }

    pub fn activate(&mut self, call: CallId) -> Result<Vec<Root>> {
        let operands = &self.calls.get(&call).ok_or(Error::UnknownCall)?.operands;
        // Validate the entire boundary before creating even one descriptor.
        for operand in operands {
            match operand {
                Operand::Owned(root) => self.check_input(*root, Access::CallInput(call))?,
                Operand::Reserved(reservation) => {
                    self.require_initialized(&reservation.target)?;
                    let source = reservation.slot.as_ref().map(|slot| HolderAccess {
                        place: slot.place.clone(),
                        parent: Some(slot.outer),
                        through: None,
                    });
                    self.access(
                        &reservation.target,
                        reservation.parent,
                        true,
                        Access::Activation(call),
                        source.as_ref(),
                    )?;
                    // Prospective reference inputs carry their complete typed
                    // envelope. Do not create a descriptor to validate it, or
                    // ignore sibling reservations while checking nested access.
                    let route = HolderAccess {
                        place: reservation.target.clone(),
                        parent: reservation.parent,
                        through: source.map(Box::new),
                    };
                    self.exposed_value(
                        self.node(&reservation.target)?,
                        &route,
                        Permission::Exclusive,
                        Access::CallInput(call),
                        &mut BTreeSet::new(),
                    )?;
                }
            }
        }
        let call_state = self.calls.remove(&call).unwrap();
        let values = call_state
            .operands
            .into_iter()
            .map(|operand| match operand {
                Operand::Owned(root) => root,
                Operand::Reserved(reservation) => self.new_descriptor(
                    "activated",
                    reservation.target,
                    Permission::Exclusive,
                    reservation.parent,
                    reservation.slot,
                ),
            })
            .collect();
        self.events.push(Event::Activate(call));
        Ok(values)
    }

    pub fn loan_count(&self) -> usize {
        self.loans.len()
    }

    // The checked control edge supplies the abandoned set. Cancellation removes
    // only reservations, not operands/loans/owners in crossed cleanup regions.
    pub fn unwind_to(&mut self, depth: usize, abandoned: &[CallId]) -> Result<()> {
        for &id in abandoned {
            self.calls.remove(&id).ok_or(Error::UnknownCall)?;
            self.events.push(Event::Cancel(id));
        }
        while self.regions.len() > depth {
            let owners = self.regions.last().unwrap().clone();
            for root in owners.into_iter().rev() {
                self.destroy(root)?;
            }
            self.regions.pop();
        }
        Ok(())
    }
}
