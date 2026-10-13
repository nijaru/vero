//! Bounded transition model for core-design sections 2, 3, 5, and 8.
//!
//! This is not a source checker or evaluator. Fixtures supply checked Copy facts,
//! owned record edges, resolved storage identities, and declared capabilities.
//! Alternatives are separate cloned states, never a union of unrelated facts.
//! Descriptor releases and cleanup regions are explicit trace actions, not
//! inferred last use or permission to destroy named owners early.

use std::collections::BTreeMap;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Shared,
    Exclusive,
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
struct Loan {
    target: Place,
    permission: Permission,
    parent: Option<LoanId>,
    holders: usize,
}

#[derive(Clone, Debug)]
struct Reservation {
    target: Place,
    parent: Option<LoanId>,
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
    Conflict,
    EscapingReservation,
    UnknownCall,
}

type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy)]
enum Access {
    Local,
    CallInput(CallId),
    Activation(CallId),
}

#[derive(Clone, Copy)]
pub enum Form {
    Record,
    DropRecord,
    Opaque,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Hook(&'static str),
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

    fn ancestor(&self, ancestor: LoanId, mut child: LoanId) -> bool {
        loop {
            if ancestor == child {
                return true;
            }
            match self.loans[child].parent {
                Some(parent) => child = parent,
                None => return false,
            }
        }
    }

    // A surviving child or pending reborrow retains its lineage even after the
    // parent descriptor's last holder disappears. Reservation is not a holder.
    pub fn live(&self, loan: LoanId) -> bool {
        self.loans
            .iter()
            .enumerate()
            .any(|(id, value)| value.holders > 0 && self.ancestor(loan, id))
            || self
                .calls
                .values()
                .flat_map(|call| &call.operands)
                .any(|operand| {
                    matches!(operand, Operand::Reserved(Reservation { parent: Some(parent), .. })
                if self.ancestor(loan, *parent))
                })
    }

    fn access(
        &self,
        place: &Place,
        parent: Option<LoanId>,
        write: bool,
        context: Access,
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
            let prepared_parent = activating.is_some_and(|call| {
                self.calls[&call].operands.iter().any(|operand| {
                    matches!(operand, Operand::Reserved(reservation) if reservation.parent == Some(parent))
                })
            });
            let available_holder = self.owners.iter().enumerate().any(|(root, owner)| {
                owner.value.capabilities().contains(&parent)
                    && !self.calls.iter().any(|(id, call)| {
                        Some(*id) != authorized && call.operands.iter().any(|operand| {
                            matches!(operand, Operand::Owned(operand_root) if *operand_root == root)
                        })
                    })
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
            if loan.holders == 0 || !loan.target.overlaps(place) {
                continue;
            }
            if parent.is_some_and(|parent| self.ancestor(id, parent)) {
                continue;
            }
            if write || loan.permission == Permission::Exclusive {
                return Err(Error::Conflict);
            }
        }
        if write && self.calls.iter().any(|(id, call)| {
            Some(*id) != activating && call.operands.iter().any(|operand| {
                matches!(operand, Operand::Reserved(reservation) if reservation.target.overlaps(place))
            })
        }) {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    fn writable(&self, place: &Place, parent: Option<LoanId>) -> Result<()> {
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
        self.access(place, parent, false, Access::Local)
    }

    fn new_descriptor(
        &mut self,
        name: &'static str,
        target: Place,
        permission: Permission,
        parent: Option<LoanId>,
    ) -> Root {
        let id = self.loans.len();
        self.loans.push(Loan {
            target,
            permission,
            parent,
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
        )?;
        Ok(self.new_descriptor(name, target, permission, parent))
    }

    fn check_acquisition(&self, place: &Place) -> Result<()> {
        self.require_initialized(place)?;
        let value = self.node(place)?;
        self.access(place, None, !value.copy, Access::Local)?;
        if !value.copy {
            let mut ancestor = Place::root(place.root);
            for &field in &place.fields {
                if self.node(&ancestor)?.conservative() {
                    return Err(Error::DropAncestor);
                }
                ancestor = ancestor.field(field);
            }
        }
        Ok(())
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

    // Ordinary owned invocation and conservative destruction use the complete
    // declared capability envelope, never a private body's narrower effects.
    fn usable_value(&self, value: &Value, context: Access) -> Result<()> {
        for id in value.capabilities() {
            let loan = &self.loans[id];
            self.require_initialized(&loan.target)?;
            self.access(
                &loan.target,
                Some(id),
                loan.permission == Permission::Exclusive,
                context,
            )?;
        }
        Ok(())
    }

    fn check_input(&self, root: Root, context: Access) -> Result<()> {
        self.require_initialized(&Place::root(root))?;
        self.access(&Place::root(root), None, false, context)?;
        self.usable_value(&self.owners[root].value, context)
    }

    pub fn owning_input(&self, root: Root) -> Result<()> {
        self.check_input(root, Access::Local)
    }

    // Work on the actual node, including partial records. Unlike acquisition,
    // destruction visits hidden contents and obtains local writable permission.
    fn destroy_node(&mut self, place: &Place) -> Result<()> {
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
        self.access(place, None, true, Access::Local)?;
        if snapshot.conservative() {
            self.usable_value(&snapshot, Access::Local)?;
            self.events.push(Event::Hook(snapshot.name));
        }
        for field in 0..snapshot.fields.len() {
            self.destroy_node(&place.field(field))?;
        }
        for loan in snapshot.capabilities {
            assert!(self.loans[loan].holders > 0);
            self.loans[loan].holders -= 1;
        }
        self.node_mut(place).present = false;
        self.events.push(Event::Destroy(snapshot.name));
        Ok(())
    }

    pub fn destroy(&mut self, root: Root) -> Result<()> {
        self.destroy_node(&Place::root(root))
    }

    // RHS acquisition precedes this transition. Failure retains that owner and
    // completed effects; only exact subtree installation repairs a missing node.
    pub fn replace(&mut self, target: &Place, rhs: Root) -> Result<()> {
        if target.root == rhs {
            return Err(Error::Conflict);
        }
        self.writable(target, None)?;
        self.node(target)?; // Present ancestors, not necessarily a present leaf.
        self.access(target, None, true, Access::Local)?;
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

    pub fn reserve(&mut self, call: CallId, target: Place, parent: Option<LoanId>) -> Result<()> {
        if !self.calls.contains_key(&call) {
            return Err(Error::UnknownCall);
        }
        self.require_initialized(&target)?;
        self.writable(&target, parent)?;
        // Shared actual loans may exist at formation, but not at activation.
        self.access(&target, parent, false, Access::Local)?;
        if self.calls.values().flat_map(|call| &call.operands).any(|operand| {
            matches!(operand, Operand::Reserved(reservation) if reservation.target.overlaps(&target))
        }) { return Err(Error::Conflict); }
        self.calls
            .get_mut(&call)
            .unwrap()
            .operands
            .push(Operand::Reserved(Reservation { target, parent }));
        Ok(())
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
                    self.access(
                        &reservation.target,
                        reservation.parent,
                        true,
                        Access::Activation(call),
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
