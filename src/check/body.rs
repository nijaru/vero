mod applications;
mod calls;
mod capabilities;
mod fields;
mod functions;
mod inputs;
mod joins;
mod memory;
mod outgoing;
mod references;

use super::{
    Names, Symbol,
    authority::{self, Proofs},
    flow::Flow,
    inference::Inference,
    result,
    types::{Origins, Position},
};
use crate::ast::{self, Binary};
use crate::ir::borrowing::{Borrowing, Component};
use crate::ir::incoming::Incoming;
use crate::ir::loans::{Access, Loans, Site, Target};
use crate::ir::origins::{Origin, Owner};
use crate::ir::{self, CheckedProgram, Expr, ExprKind, Passing, Place, PlaceRoot, Ty};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq)]
struct State {
    alive: bool,
    moved: bool,
    borrowing: Borrowing,
}

pub(super) struct FunctionChecker<'a> {
    program: &'a CheckedProgram,
    names: &'a Names<'a>,
    module: usize,
    function: usize,
    locals: Vec<ir::Local>,
    depth: usize,
    flow: Flow,
    states: BTreeMap<usize, State>,
    incoming_contents: BTreeMap<Incoming, Borrowing>,
    temporary_contents: BTreeMap<Span, Borrowing>,
    live: BTreeSet<usize>,
    loans: Loans,
    capabilities: capabilities::Frame,
    inference: Inference,
    inferred_applications: BTreeSet<(Span, Origin)>,
    active_arguments: Vec<ir::capabilities::Position>,
    proofs: Proofs,
}

impl<'a> FunctionChecker<'a> {
    pub(super) fn new(
        program: &'a CheckedProgram,
        names: &'a Names<'a>,
        module: usize,
        function: usize,
        syntax: &ast::Function,
    ) -> Result<Self> {
        let mut checker = Self {
            program,
            names,
            module,
            function,
            locals: vec![],
            depth: 0,
            flow: Flow::resolve(syntax)?,
            states: BTreeMap::new(),
            incoming_contents: BTreeMap::new(),
            temporary_contents: BTreeMap::new(),
            live: BTreeSet::new(),
            loans: Loans::default(),
            capabilities: capabilities::Frame::default(),
            inference: Inference::default(),
            inferred_applications: BTreeSet::new(),
            active_arguments: vec![],
            proofs: Proofs::default(),
        };
        for (id, parameter) in program.signatures[function].params.iter().enumerate() {
            checker.bind(
                id,
                &parameter.name,
                if parameter.mutable
                    && !parameter.passing.borrowed()
                    && parameter.ty.borrow().is_some()
                {
                    checker.open_descriptor(&parameter.ty, syntax.params[id].span)
                } else {
                    parameter.ty.clone()
                },
                parameter.mutable,
                Some(parameter.passing),
                Borrowing::default(),
            );
            for (component, leaf) in program.borrow_components(&parameter.ty) {
                let incoming = Incoming::new(id, component.clone());
                let loan = checker.loans.issue(
                    Site::Incoming(incoming.clone()),
                    leaf.borrow().expect("borrow component").1,
                    Some(Target::Incoming(incoming)),
                    [],
                );
                if matches!(leaf, Ty::Reference { .. }) {
                    checker.seed_incoming(&Incoming::new(id, component.clone()));
                }
                let position = ir::capabilities::Position::Local(id, component.clone());
                checker.capabilities.seed(
                    position.clone(),
                    capabilities::Value {
                        access: leaf.borrow().expect("input descriptor").1,
                        places: checker.loans.places([loan]).into_iter().collect(),
                        derived: if leaf.borrow().expect("input descriptor").1 == Access::Exclusive
                            && parameter.passing != Passing::Shared
                        {
                            authority::proof::Proof::yes()
                        } else {
                            authority::proof::Proof::no()
                        },
                    },
                );
                let borrowing = &mut checker.states.get_mut(&id).expect("new binding").borrowing;
                borrowing.insert(component.clone(), [loan]);
                borrowing.locate(&component, [position]);
            }
        }
        Ok(checker)
    }

    pub(super) fn finish(
        mut self,
        mut body: crate::ir::Block,
        span: Span,
    ) -> Result<authority::Draft> {
        if body.ty != Ty::Never {
            self.observe_outgoing(body.tail.as_ref().map(|tail| &tail.borrowing));
        }
        self.validate_inference(span)?;
        self.resolve_applications()?;
        self.inference.finish(&mut self.locals, &mut body);
        Ok(authority::Draft {
            function: crate::ir::Function {
                capabilities: ir::capabilities::Capabilities::default(),
                locals: self.locals,
                loans: self.loans,
                body,
            },
            proofs: self.proofs,
        })
    }

    fn bind(
        &mut self,
        id: usize,
        name: &str,
        ty: Ty,
        mutable: bool,
        parameter: Option<Passing>,
        borrowing: Borrowing,
    ) -> usize {
        assert_eq!(id, self.locals.len(), "resolved binding order");
        // Copied/taken parameter slots are function-local storage. Borrowed
        // slots denote caller storage; they cannot retain body-local views.
        let depth = if parameter.is_some_and(|passing| !passing.borrowed()) {
            1
        } else {
            self.depth
        };
        self.locals.push(ir::Local {
            name: name.into(),
            ty,
            mutable,
            parameter,
            depth,
        });
        let borrowing = self.locate_storage(&PlaceRoot::Local(id), &[], &borrowing, false);
        self.states.insert(
            id,
            State {
                alive: true,
                moved: false,
                borrowing,
            },
        );
        id
    }

    fn expression(&self, ty: Ty, kind: ExprKind, span: Span) -> Expr {
        Expr {
            ty: self.inference.ty(&ty),
            kind,
            span,
            place: None,
            borrowing: Borrowing::default(),
        }
    }

    fn mismatch(&self, span: Span, actual: &Ty, expected: &Ty) -> Diagnostic {
        Diagnostic::new(
            span,
            "T001",
            format!(
                "expected {}, found {}",
                self.program.type_name(expected),
                self.program.type_name(actual)
            ),
        )
    }

    fn expect(&self, expression: &Expr, expected: &Ty) -> Result<()> {
        if !self.compatible(expression, expected) && expression.ty != Ty::Never {
            if self.program.contains_borrow(&expression.ty)
                && self.program.contains_borrow(expected)
                && expression.ty.physical() == expected.physical()
            {
                return Err(Diagnostic::new(
                    expression.span,
                    "B003",
                    "borrow does not outlive the required origin",
                ));
            }
            return Err(self.mismatch(expression.span, &expression.ty, expected));
        }
        Ok(())
    }

    fn open_descriptor(&self, ty: &Ty, span: Span) -> Ty {
        let origin = Origin::inferred(self.function, span, 0);
        match ty {
            Ty::View(_) => Ty::View(origin),
            Ty::Reference {
                access, referent, ..
            } => Ty::Reference {
                origin,
                access: *access,
                referent: referent.clone(),
            },
            _ => unreachable!("only standalone descriptors open their origin"),
        }
    }

    fn propagation_context(&self, ok: &Ty, error: &Ty, span: Span) -> Ty {
        // Success is extracted before coercion; error escapes independently.
        // A repeated enclosing origin must not equate the operand's two arms.
        // Preserve correlations within each nested invariant application.
        let mut next = 0;
        let mut infer = |ty: &Ty| {
            let origins = super::types::embedded_origins(ty)
                .into_iter()
                .collect::<BTreeSet<_>>();
            let substitutions = origins
                .into_iter()
                .map(|origin| {
                    let inferred = Origin::inferred(self.function, span, next);
                    next += 1;
                    (origin, inferred)
                })
                .collect::<BTreeMap<_, _>>();
            ty.substitute(&|origin| substitutions[&origin])
        };
        result(infer(ok), infer(error))
    }

    fn acquisition(&mut self, value: Expr, kind: fn(Box<Expr>) -> ExprKind) -> Expr {
        let ty = value.ty.clone();
        let span = value.span;
        let borrowing = self.freeze_value(&value.borrowing, span);
        let mut acquired = self.expression(ty, kind(Box::new(value)), span);
        acquired.borrowing = borrowing;
        acquired
    }

    fn own(&mut self, value: Expr) -> Result<Expr> {
        if value.is_value() {
            Ok(value)
        } else if self.program.copyable(&value.ty) {
            Ok(self.acquisition(value, ExprKind::Copy))
        } else {
            Err(Diagnostic::new(
                value.span,
                "B001",
                "ownership transfer requires move on an existing owner",
            ))
        }
    }

    // Returns, block results, propagation, and consuming matches inherently
    // acquire a value: copy proven-Copy storage, or take a whole affine owner.
    // Borrowed affine storage is never a transferable value.
    fn extract(&mut self, value: Expr) -> Result<Expr> {
        if value.is_value() || self.program.copyable(&value.ty) {
            return self.own(value);
        }
        let place = value.place.as_ref().ok_or_else(|| {
            Diagnostic::new(
                value.span,
                "B001",
                "cannot extract ownership from a borrowed temporary",
            )
        })?;
        if place.local().is_none()
            || !place.fields.is_empty()
            || matches!(
                self.locals[place.local().expect("whole owned place")].parameter,
                Some(Passing::Shared | Passing::Exclusive)
            )
        {
            return Err(Diagnostic::new(
                value.span,
                "B001",
                "cannot extract ownership from borrowed storage or a partial place",
            ));
        }
        self.conflict(place, true, value.span)?;
        self.states
            .get_mut(&place.local().expect("whole owned place"))
            .expect("binding")
            .moved = true;
        Ok(self.acquisition(value, ExprKind::Move))
    }

    fn available(&self, place: &Place, span: Span) -> Result<()> {
        for place in self.loans.resolve(place) {
            if let Some(id) = place.local() {
                let Some(state) = self.states.get(&id) else {
                    return Err(Diagnostic::new(
                        span,
                        "B003",
                        "borrow would outlive its owner",
                    ));
                };
                if !state.alive {
                    return Err(Diagnostic::new(
                        span,
                        "B003",
                        "borrow would outlive its owner",
                    ));
                }
                if state.moved {
                    return Err(Diagnostic::new(
                        span,
                        "B001",
                        format!("{} was moved", self.locals[id].name),
                    ));
                }
            }
        }
        Ok(())
    }

    fn conflict(&mut self, place: &Place, exclusive: bool, span: Span) -> Result<()> {
        use authority::proof::Proof;
        let places = self.physical(place);
        let overlaps = |value: &capabilities::Value| {
            value
                .places
                .iter()
                .any(|target| places.iter().any(|place| target.overlaps(place)))
        };
        let active = self.active_arguments.clone();
        let (authorized, holder) = match &place.root {
            PlaceRoot::Through {
                positions, holder, ..
            } => (positions.as_slice(), holder.as_ref()),
            _ => (&[][..], None),
        };
        for position in self.retained_positions(active) {
            let value = self.capabilities.value(&position);
            if !(exclusive || value.access == Access::Exclusive) || !overlaps(value) {
                continue;
            }
            let relevant = authorized
                .iter()
                .filter(|accessed| {
                    self.capabilities
                        .value(accessed)
                        .places
                        .iter()
                        .any(|place| value.places.iter().any(|other| place.overlaps(other)))
                })
                .collect::<Vec<_>>();
            // Reservations cannot use ancestry: both directions must prove
            // peers, even when signature candidate footprints overlap.
            let permission = if relevant.is_empty() {
                Proof::no()
            } else {
                relevant.into_iter().fold(Proof::yes(), |proof, accessed| {
                    proof
                        .and(&self.capabilities.permission(&position, accessed))
                        .and(&self.capabilities.permission(accessed, &position))
                })
            };
            if permission == Proof::yes() {
                continue;
            }
            if permission == Proof::no() {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "overlapping call arguments violate exclusive access",
                ));
            }
            self.proofs
                .accesses
                .push(authority::Access { permission, span });
        }
        if !exclusive
            && !authorized.is_empty()
            && authorized
                .iter()
                .all(|position| self.capabilities.value(position).access == Access::Shared)
        {
            return Ok(());
        }
        let mut retained = self.retained_positions(
            self.incoming_contents
                .values()
                .flat_map(Borrowing::positions)
                .cloned(),
        );
        for (&local, state) in &self.states {
            let caller_slot = self.locals[local].parameter.is_some_and(Passing::borrowed);
            if state.moved || !state.alive || (!self.live.contains(&local) && !caller_slot) {
                continue;
            }
            for (component, _) in state.borrowing.components() {
                let roots = state
                    .borrowing
                    .positions_at(component)
                    .cloned()
                    .collect::<BTreeSet<_>>();
                for position in self.retained_positions(roots.iter().cloned()) {
                    if roots.contains(&position)
                        && holder.is_some_and(|holder| {
                            holder.local == local && holder.component == component
                        })
                    {
                        continue;
                    }
                    retained.insert(position);
                }
            }
        }
        for position in retained {
            let value = self.capabilities.value(&position);
            if !(exclusive || value.access == Access::Exclusive) || !overlaps(value) {
                continue;
            }
            let relevant = authorized
                .iter()
                .filter(|accessed| {
                    self.capabilities
                        .value(accessed)
                        .places
                        .iter()
                        .any(|place| value.places.iter().any(|other| place.overlaps(other)))
                })
                .collect::<Vec<_>>();
            let permission = if relevant.is_empty() {
                Proof::no()
            } else {
                relevant.into_iter().fold(Proof::yes(), |proof, accessed| {
                    proof.and(&self.capabilities.permission(&position, accessed))
                })
            };
            if permission == Proof::yes() {
                continue;
            }
            if permission == Proof::no() {
                return Err(Diagnostic::new(
                    span,
                    "B002",
                    "live loan prevents conflicting storage access",
                ));
            }
            self.proofs
                .accesses
                .push(authority::Access { permission, span });
        }
        Ok(())
    }

    fn writable(&mut self, place: &Place, span: Span) -> Result<()> {
        self.available(place, span)?;
        self.writable_storage(place, span)?;
        self.conflict(place, true, span)
    }

    fn writable_storage(&self, place: &Place, span: Span) -> Result<()> {
        if place.fields.contains(&Component::Element) {
            return Err(Diagnostic::new(
                span,
                "B004",
                "at() lends read-only elements; mutable element access is not supported yet",
            ));
        }
        let writable = match &place.root {
            PlaceRoot::Local(id) => self.locals[*id].mutable,
            PlaceRoot::Through { access, .. } => *access == Access::Exclusive,
            PlaceRoot::Temporary(_) => false,
            PlaceRoot::Incoming(_) => {
                unreachable!("canonical provenance is not a source place")
            }
        };
        if !writable {
            return Err(Diagnostic::new(
                span,
                "B004",
                "modification requires var storage, a mut parameter, or a move mut parameter",
            ));
        }
        Ok(())
    }

    pub(super) fn block(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
    ) -> Result<ir::Block> {
        self.depth += 1;
        let first_local = self.locals.len();
        let mut statements = Vec::new();
        let mut terminated = false;
        for statement in &syntax.statements {
            if terminated {
                return Err(Diagnostic::new(
                    statement.span,
                    "T002",
                    "unreachable statement",
                ));
            }
            let checked = match &statement.kind {
                ast::StmtKind::Let {
                    name,
                    mutable,
                    annotation,
                    value,
                } => {
                    let annotation = annotation
                        .as_ref()
                        .map(|ty| {
                            self.names.type_in(
                                self.program,
                                self.module,
                                ty,
                                &mut Origins::body(
                                    self.function,
                                    &self.program.signatures[self.function].origins,
                                ),
                                Position::Local,
                            )
                        })
                        .transpose()?;
                    if let Some(ty) = &annotation {
                        self.require_type(ty, statement.span)?;
                    }
                    let value = self.expr(value, annotation.as_ref())?;
                    let value = if annotation.is_none() && value.ty.borrow().is_some() {
                        let inferred = self.open_descriptor(&value.ty, statement.span);
                        self.coerce(value, &inferred)?
                    } else {
                        value
                    };
                    let value = self.own(value)?;
                    if self
                        .loans
                        .temporary(self.retained_loans(value.borrowing.loans()))
                    {
                        return Err(Diagnostic::new(
                            value.span,
                            "B003",
                            "a view cannot retain a temporary owner; bind the owner first",
                        ));
                    }
                    // Reserve the resolved ID even when no initializer returns;
                    // sibling branches must not renumber their lexical locals.
                    let local = self.bind(
                        self.flow.bindings[&statement.span],
                        name,
                        value.ty.clone(),
                        *mutable,
                        None,
                        value.borrowing.clone(),
                    );
                    if value.ty == Ty::Never {
                        ir::Stmt::Expr(value)
                    } else {
                        ir::Stmt::Let { local, value }
                    }
                }
                ast::StmtKind::Assign { target, value } => {
                    let target = self.expr_access(target, None, false)?;
                    let place = target.place.as_ref().ok_or_else(|| {
                        Diagnostic::new(target.span, "B004", "assignment needs a storage place")
                    })?;
                    self.writable_storage(place, target.span)?;
                    if matches!(
                        &target.ty,
                        Ty::Reference {
                            access: Access::Exclusive,
                            referent, ..
                        } if self.program.contains_borrow(referent)
                    ) && place
                        .local()
                        .is_some_and(|id| self.locals[id].parameter == Some(Passing::Exclusive))
                    {
                        return Err(Diagnostic::new(
                            target.span,
                            "T010",
                            "replacing exclusive slots with borrow-containing referents requires nested capability tracking; not supported yet",
                        ));
                    }
                    let value = self.expr(value, Some(&target.ty))?;
                    let value = self.own(value)?;
                    if value.ty == Ty::Never {
                        // No replacement occurs after a nonreturning RHS.
                        ir::Stmt::Expr(value)
                    } else {
                        if place.local().is_none() || !place.fields.is_empty() {
                            self.available(place, target.span)?;
                        }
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
                        self.store_contents(place, &[], &value.borrowing, false, value.span)?;
                        if place.local().is_some() && place.fields.is_empty() {
                            self.states
                                .get_mut(&place.local().expect("whole local destination"))
                                .expect("binding")
                                .moved = false;
                        }
                        ir::Stmt::Assign {
                            target: Box::new(target),
                            value,
                        }
                    }
                }
                ast::StmtKind::Return(value) => {
                    let value =
                        self.expr(value, Some(&self.program.signatures[self.function].result))?;
                    let value = self.extract(value)?;
                    self.observe_return(&value);
                    ir::Stmt::Return(value)
                }
                ast::StmtKind::While { condition, body } => self.check_loop(condition, body)?,
                ast::StmtKind::Expr(value) => {
                    let value = self.expr(value, None)?;
                    if matches!(value.ty, Ty::Result(..)) || !self.program.copyable(&value.ty) {
                        return Err(Diagnostic::new(
                            value.span,
                            "T003",
                            "result/resource must be used; bind, propagate, return, or explicitly discard it",
                        ));
                    }
                    ir::Stmt::Expr(value)
                }
            };
            terminated = match &checked {
                ir::Stmt::Return(_) => true,
                ir::Stmt::Expr(value) => value.ty == Ty::Never,
                _ => false,
            };
            statements.push(checked);
        }
        let tail = if let Some(tail) = &syntax.tail {
            if terminated {
                return Err(Diagnostic::new(tail.span, "T002", "unreachable expression"));
            }
            let value = self.expr(tail, expected)?;
            let value = self.extract(value)?;
            if !value.borrowing.is_empty()
                && (self
                    .loans
                    .temporary(self.retained_loans(value.borrowing.loans()))
                    || self
                        .loans
                        .places(self.retained_loans(value.borrowing.loans()))
                        .iter()
                        .any(|p| {
                            p.local()
                                .is_some_and(|id| self.locals[id].depth >= self.depth)
                        }))
            {
                return Err(Diagnostic::new(
                    value.span,
                    "B003",
                    "borrowed value escapes its owner scope",
                ));
            }
            Some(Box::new(value))
        } else {
            None
        };
        let ty = if terminated {
            Ty::Never
        } else {
            tail.as_ref().map_or(Ty::Unit, |value| value.ty.clone())
        };
        if let Some(expected) = expected
            && ty != *expected
            && ty != Ty::Never
            && !tail
                .as_ref()
                .is_some_and(|value| self.compatible(value, expected))
        {
            return Err(self.mismatch(syntax.span, &ty, expected));
        }
        let ended = (first_local..self.locals.len())
            .filter(|&id| self.locals[id].depth == self.depth)
            .collect::<BTreeSet<_>>();
        if ty != Ty::Never {
            for &holder in &self.flow.after[&syntax.span] {
                if let Some(state) = self.states.get(&holder)
                    && !state.moved
                    && state.alive
                    && self
                        .loans
                        .places(self.retained_loans(state.borrowing.loans()))
                        .iter()
                        .any(|place| place.local().is_some_and(|id| ended.contains(&id)))
                {
                    return Err(Diagnostic::new(
                        syntax.span,
                        "B003",
                        "live borrow would outlive its owner at scope exit",
                    ));
                }
            }
        }
        for id in ended {
            if let Some(state) = self.states.get_mut(&id) {
                state.alive = false;
            }
        }
        self.depth -= 1;
        Ok(ir::Block {
            statements,
            tail,
            ty,
        })
    }

    fn check_loop(&mut self, condition: &ast::Expr, body: &ast::Block) -> Result<ir::Stmt> {
        let span = body.span;
        let local_count = self.locals.len();
        let entry = self.snapshot();
        let mut header = entry.clone();
        let accesses = self.proofs.accesses.len();
        let outgoing = self.proofs.outgoing.len();
        loop {
            self.proofs.accesses.truncate(accesses);
            self.proofs.outgoing.truncate(outgoing);
            // Recheck initialization and provenance over the actual entry and
            // backedge predecessors. Only the final pass contributes typed IR.
            let revision = (self.loans.revision(), self.inference.revision());
            self.locals.truncate(local_count);
            self.restore(header.clone());
            let condition = self.expr(condition, Some(&Ty::Bool))?;
            let mut exit = self.snapshot();
            exit.locals.retain(|id, _| header.locals.contains_key(id));
            let body = self.block(body, Some(&Ty::Unit))?;
            if condition.ty == Ty::Never {
                return Ok(ir::Stmt::Expr(condition));
            }
            if body.ty == Ty::Never {
                self.restore(exit);
                return Ok(ir::Stmt::While { condition, body });
            }
            let backedge = self.snapshot();
            self.join(&entry, &[entry.clone(), backedge], span, &[]);
            if self.states == header.locals
                && self.incoming_contents == header.incoming
                && self.temporary_contents == header.temporaries
                && self.capabilities == header.capabilities
                && (self.loans.revision(), self.inference.revision()) == revision
            {
                self.restore(exit);
                return Ok(ir::Stmt::While { condition, body });
            }
            header = self.snapshot();
        }
    }

    fn expr(&mut self, syntax: &ast::Expr, expected: Option<&Ty>) -> Result<Expr> {
        self.expr_access(syntax, expected, true)
    }

    fn expr_access(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        reading: bool,
    ) -> Result<Expr> {
        self.capabilities.forget_expression(syntax.span);
        self.live = self.flow.after[&syntax.span].clone();
        // Keep field-chain recursion outside the large expression dispatcher's
        // debug stack frame, which would otherwise grow with every suffix.
        if let ast::ExprKind::Field(base, name) = &syntax.kind {
            let checked = self.field(syntax, base, name, expected, reading)?;
            return self.finish_expression(checked, expected, reading, syntax.span);
        }
        self.nonfield_expression(syntax, expected, reading)
    }

    fn nonfield_expression(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        reading: bool,
    ) -> Result<Expr> {
        let span = syntax.span;
        let checked = match &syntax.kind {
            ast::ExprKind::Int(value) => self.expression(Ty::I64, ExprKind::Int(*value), span),
            ast::ExprKind::Bool(value) => self.expression(Ty::Bool, ExprKind::Bool(*value), span),
            ast::ExprKind::Bytes(value) => {
                let loan = self.loans.issue(
                    Site::Literal(span),
                    Access::Shared,
                    Some(Target::Static),
                    [],
                );
                let mut value = self.expression(
                    Ty::View(Origin::Static),
                    ExprKind::Bytes(value.clone()),
                    span,
                );
                value.borrowing.insert(vec![], [loan]);
                value
            }
            ast::ExprKind::Unit => self.expression(Ty::Unit, ExprKind::Unit, span),
            ast::ExprKind::Name(name) => {
                let id = self.flow.local(syntax).ok_or_else(|| {
                    Diagnostic::new(span, "N002", format!("unknown value {name}"))
                })?;
                let place = Place {
                    root: PlaceRoot::Local(id),
                    fields: vec![],
                };
                if reading {
                    self.available(&place, span)?;
                }
                if reading && self.program.copyable(&self.locals[id].ty) {
                    self.conflict(&place, false, span)?;
                }
                let mut value =
                    self.expression(self.locals[id].ty.clone(), ExprKind::Local(id), span);
                value.borrowing = self.states[&id].borrowing.clone();
                value.place = Some(place);
                value
            }
            ast::ExprKind::Borrow { exclusive, place } => {
                let value = self.expr_access(place, None, false)?;
                if value.ty == Ty::Never {
                    return Ok(value);
                }
                if let Some(place) = &value.place {
                    self.available(place, span)?;
                    if *exclusive {
                        self.writable(place, span)?;
                    } else {
                        self.conflict(place, false, span)?;
                    }
                } else if *exclusive {
                    return Err(Diagnostic::new(
                        span,
                        "B004",
                        "exclusive reference needs writable storage",
                    ));
                }
                let access = if *exclusive {
                    Access::Exclusive
                } else {
                    Access::Shared
                };
                let parents = value
                    .place
                    .as_ref()
                    .map_or(vec![], |place| match &place.root {
                        PlaceRoot::Through { loans, .. } => loans.clone(),
                        _ => vec![],
                    });
                let temporary = value.place.is_none();
                let place = value.place.clone().unwrap_or_else(|| {
                    let borrowing = self.locate_storage(
                        &PlaceRoot::Temporary(span),
                        &[],
                        &value.borrowing,
                        false,
                    );
                    self.temporary_contents
                        .entry(span)
                        .or_default()
                        .merge(&borrowing);
                    Place {
                        root: PlaceRoot::Temporary(span),
                        fields: vec![],
                    }
                });
                let positions = match &place.root {
                    PlaceRoot::Through { positions, .. } => positions.iter().cloned().collect(),
                    _ => BTreeSet::new(),
                };
                let physical = self.physical(&place);
                let target = Target::Storage(place);
                let id = self
                    .loans
                    .issue(Site::Borrow(span), access, Some(target), parents);
                if temporary {
                    self.loans
                        .issue(Site::Borrow(span), access, Some(Target::Temporary), []);
                }
                let ty = Ty::Reference {
                    origin: Origin::inferred(self.function, span, 0),
                    access,
                    referent: Box::new(value.ty.clone()),
                };
                let mut borrowed = self.expression(ty, ExprKind::Borrow(Box::new(value)), span);
                let position = ir::capabilities::Position::Expression(span, vec![]);
                self.capabilities
                    .borrow(position.clone(), access, physical, &positions);
                borrowed.borrowing.insert(vec![], [id]);
                borrowed.borrowing.locate(&[], [position]);
                borrowed
            }
            ast::ExprKind::Deref(inner) => {
                let value = self.expr(inner, None)?;
                if value.ty == Ty::Never {
                    value
                } else {
                    self.dereference(value, span, reading)?
                }
            }
            ast::ExprKind::Move(inner) => {
                let inner = self.expr(inner, expected)?;
                if self.program.copyable(&inner.ty) {
                    let mut value = self.acquisition(inner, ExprKind::Copy);
                    value.span = span;
                    value
                } else {
                    if inner.place.is_none() {
                        return Err(Diagnostic::new(
                            span,
                            "B001",
                            "fresh values already transfer ownership",
                        ));
                    }
                    let mut value = self.extract(inner)?;
                    value.span = span;
                    value
                }
            }
            ast::ExprKind::Unary(operator, inner) => {
                let wanted = if *operator == ast::Unary::Not {
                    Ty::Bool
                } else {
                    Ty::I64
                };
                let inner = self.expr(inner, Some(&wanted))?;
                if inner.ty == Ty::Never {
                    inner
                } else {
                    self.expression(wanted, ExprKind::Unary(*operator, Box::new(inner)), span)
                }
            }
            ast::ExprKind::Binary(operator, left, right) => {
                let wanted = if matches!(operator, Binary::And | Binary::Or) {
                    Ty::Bool
                } else {
                    Ty::I64
                };
                let left = self.expr(left, Some(&wanted))?;
                let before = self.snapshot();
                let mut right = self.expr(right, Some(&wanted))?;
                if matches!(operator, Binary::And | Binary::Or) {
                    right = self.own(right)?;
                    let after = self.snapshot();
                    let mut paths = vec![before.clone()];
                    if right.ty != Ty::Never {
                        paths.push(after);
                    }
                    self.join(&before, &paths, span, &[]);
                }
                let ty = if matches!(
                    operator,
                    Binary::Add | Binary::Sub | Binary::Mul | Binary::Div | Binary::Rem
                ) {
                    Ty::I64
                } else {
                    Ty::Bool
                };
                if left.ty == Ty::Never {
                    left
                } else if right.ty == Ty::Never && !matches!(operator, Binary::And | Binary::Or) {
                    self.expression(
                        Ty::Never,
                        ExprKind::Sequence {
                            prefix: vec![left],
                            passes: vec![Passing::ReadCopy],
                            terminal: Box::new(right),
                        },
                        span,
                    )
                } else {
                    self.expression(
                        ty,
                        ExprKind::Binary(*operator, Box::new(left), Box::new(right)),
                        span,
                    )
                }
            }
            ast::ExprKind::Field(..) => unreachable!("field access has a separate entry point"),
            ast::ExprKind::Call { callee, args } => self.call(callee, args, span, expected)?,
            ast::ExprKind::Record { path, fields } => {
                let Symbol::Record(id) = self.names.symbol(self.module, path, span)? else {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "record construction needs a record type",
                    ));
                };
                let ty = self.nominal_type(Owner::Record(id), expected, span);
                let base = self.active_arguments.len();
                let mut seen = BTreeSet::new();
                let mut values = Vec::new();
                for (name, syntax) in fields {
                    let field = self.program.records[id]
                        .fields
                        .iter()
                        .position(|(field, _)| field == name)
                        .ok_or_else(|| {
                            Diagnostic::new(syntax.span, "N002", format!("unknown field {name}"))
                        })?;
                    if !seen.insert(field) {
                        return Err(Diagnostic::new(
                            syntax.span,
                            "N001",
                            "duplicate field initializer",
                        ));
                    }
                    let field_ty = self.program.field_type(&ty, field);
                    let value = self.expr(syntax, Some(&field_ty))?;
                    let value = self.own(value)?;
                    self.active_arguments
                        .extend(value.borrowing.positions().cloned());
                    values.push((field, value));
                }
                if seen.len() != self.program.records[id].fields.len() {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "record initializer is missing fields",
                    ));
                }
                self.active_arguments.truncate(base);
                if let Some(index) = values.iter().position(|(_, value)| value.ty == Ty::Never) {
                    values.truncate(index + 1);
                    let terminal = values.pop().expect("diverging initializer").1;
                    let passes = vec![Passing::Take; index];
                    self.expression(
                        Ty::Never,
                        ExprKind::Sequence {
                            prefix: values.into_iter().map(|(_, value)| value).collect(),
                            passes,
                            terminal: Box::new(terminal),
                        },
                        span,
                    )
                } else {
                    let mut borrowing = Borrowing::default();
                    for (field, value) in &values {
                        borrowing.embed(Component::Field(*field), &value.borrowing);
                    }
                    let mut value = self.expression(ty, ExprKind::Record { fields: values }, span);
                    value.borrowing = borrowing;
                    value
                }
            }
            ast::ExprKind::Try(inner) => {
                let expected_inner =
                    expected.map(|ok| match &self.program.signatures[self.function].result {
                        Ty::Result(_, error) => self.propagation_context(ok, error, span),
                        _ => Ty::Unit,
                    });
                let inner = self.expr(inner, expected_inner.as_ref())?;
                if inner.ty == Ty::Never {
                    return Ok(inner);
                }
                let Ty::Result(ok, error) = &inner.ty else {
                    return Err(Diagnostic::new(span, "T001", "? requires a Result value"));
                };
                let Ty::Result(_, target) = &self.program.signatures[self.function].result else {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "? requires an enclosing Result with the same error type",
                    ));
                };
                let error_borrowing = inner.borrowing.project(Component::Variant(1));
                if !self.compatible_contents(error, &error_borrowing, target, false) {
                    if self.program.contains_borrow(error) && error.physical() == target.physical()
                    {
                        return Err(Diagnostic::new(
                            span,
                            "B003",
                            "error borrow does not satisfy the enclosing origin contract",
                        ));
                    }
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "? requires an enclosing Result with the same error type",
                    ));
                }
                self.retain_origin_evidence(error, &error_borrowing, false);
                if !self.inference.applications(
                    error,
                    target,
                    false,
                    &self.program.signatures[self.function].bounds,
                ) {
                    return Err(Diagnostic::new(
                        span,
                        "B003",
                        "error borrow does not satisfy the enclosing origin contract",
                    ));
                }
                self.validate_inference(span)?;
                let ok = *ok.clone();
                let inner = self.extract(inner)?;
                self.observe_error(&inner.borrowing);
                let borrowing = inner.borrowing.project(Component::Variant(0));
                let mut value = self.expression(ok, ExprKind::Try(Box::new(inner)), span);
                value.borrowing = borrowing;
                value
            }
            ast::ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let condition = self.expr(condition, Some(&Ty::Bool))?;
                let before = self.snapshot();
                let then_block = self.block(then_block, expected)?;
                let then_state = self.snapshot();
                self.restore(before.clone());
                let second_expected = expected.or_else(|| {
                    if then_block.ty == Ty::Never {
                        None
                    } else {
                        Some(&then_block.ty)
                    }
                });
                let else_block = else_block
                    .as_ref()
                    .map(|body| self.block(body, second_expected))
                    .transpose()?;
                let else_ty = else_block.as_ref().map_or(Ty::Unit, |body| body.ty.clone());
                let ty = if condition.ty == Ty::Never {
                    Ty::Never
                } else {
                    unify(
                        &self.inference.ty(&then_block.ty),
                        &self.inference.ty(&else_ty),
                    )
                    .ok_or_else(|| self.mismatch(span, &else_ty, &then_block.ty))?
                };
                let mut paths = Vec::new();
                let mut values = Vec::new();
                if then_block.ty != Ty::Never {
                    paths.push(then_state);
                    values.push(then_block.tail.as_ref().map(|tail| &tail.borrowing));
                }
                if else_ty != Ty::Never {
                    paths.push(self.snapshot());
                    values.push(
                        else_block
                            .as_ref()
                            .and_then(|body| body.tail.as_ref())
                            .map(|tail| &tail.borrowing),
                    );
                }
                let borrowing = self.join(&before, &paths, span, &values);
                if condition.ty == Ty::Never {
                    return Ok(condition);
                }
                let mut expression = self.expression(
                    ty,
                    ExprKind::If {
                        condition: Box::new(condition),
                        then_block,
                        else_block,
                    },
                    span,
                );
                expression.borrowing = borrowing;
                expression
            }
            ast::ExprKind::Match { value, arms } => {
                let value = self.expr(value, None)?;
                let value = self.extract(value)?;
                let tags = self.tags(&value.ty, span)?;
                let before = self.snapshot();
                let mut paths = Vec::new();
                let mut checked_arms = Vec::new();
                let mut seen = Vec::new();
                let mut ty = Ty::Never;
                for arm in arms {
                    self.restore(before.clone());
                    let (tag, owner, payload) = self
                        .constructor(&arm.pattern.path, arm.pattern.span, Some(&value.ty))?
                        .ok_or_else(|| {
                            Diagnostic::new(arm.pattern.span, "N002", "unknown match constructor")
                        })?;
                    if owner != value.ty {
                        return Err(self.mismatch(arm.pattern.span, &owner, &value.ty));
                    }
                    if seen.contains(&tag) {
                        return Err(Diagnostic::new(
                            arm.pattern.span,
                            "T004",
                            "duplicate match arm",
                        ));
                    }
                    seen.push(tag);
                    self.depth += 1;
                    let binding = match (payload, &arm.pattern.binding) {
                        (Some(ty), Some(name)) => Some(self.bind(
                            self.flow.bindings[&arm.pattern.span],
                            name,
                            ty,
                            false,
                            None,
                            value.borrowing.project(tag.component()),
                        )),
                        (None, None) => None,
                        _ => {
                            return Err(Diagnostic::new(
                                arm.pattern.span,
                                "T001",
                                "pattern payload does not match the variant",
                            ));
                        }
                    };
                    let inferred = if ty == Ty::Never { None } else { Some(&ty) };
                    let body = self.block(&arm.body, expected.or(inferred))?;
                    ty = unify(&self.inference.ty(&ty), &self.inference.ty(&body.ty))
                        .ok_or_else(|| self.mismatch(arm.pattern.span, &body.ty, &ty))?;
                    if body.ty != Ty::Never {
                        paths.push(self.snapshot());
                    }
                    self.depth -= 1;
                    checked_arms.push(ir::Arm { tag, binding, body });
                }
                if seen.len() != tags.len() || tags.iter().any(|tag| !seen.contains(tag)) {
                    return Err(Diagnostic::new(
                        span,
                        "T004",
                        "match must handle every variant",
                    ));
                }
                let values = checked_arms
                    .iter()
                    .filter(|arm| arm.body.ty != Ty::Never)
                    .map(|arm| arm.body.tail.as_ref().map(|tail| &tail.borrowing))
                    .collect::<Vec<_>>();
                let borrowing = self.join(&before, &paths, span, &values);
                let mut expression = self.expression(
                    ty,
                    ExprKind::Match {
                        value: Box::new(value),
                        arms: checked_arms,
                    },
                    span,
                );
                expression.borrowing = borrowing;
                expression
            }
            ast::ExprKind::Block(body) => {
                let body = self.block(body, expected)?;
                let mut value = self.expression(body.ty.clone(), ExprKind::Block(body), span);
                if let ExprKind::Block(body) = &value.kind
                    && let Some(tail) = &body.tail
                {
                    value.borrowing = tail.borrowing.clone();
                }
                value
            }
        };
        self.finish_expression(checked, expected, reading, span)
    }

    fn finish_expression(
        &mut self,
        mut checked: Expr,
        expected: Option<&Ty>,
        reading: bool,
        span: Span,
    ) -> Result<Expr> {
        self.locate_constants(&mut checked.borrowing, span);
        self.live = self.flow.after[&span].clone();
        if reading
            && !checked.borrowing.is_empty()
            && self
                .loans
                .places(checked.borrowing.loans())
                .iter()
                .any(|place| {
                    place
                        .local()
                        .is_some_and(|id| self.locals[id].depth > self.depth)
                })
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "view escapes the scope of its owner",
            ));
        }
        if reading {
            for place in self
                .loans
                .places(self.retained_loans(checked.borrowing.loans()))
            {
                self.available(&place, span)?;
            }
        }
        self.retain_origin_evidence(&checked.ty, &checked.borrowing, false);
        self.require_type(&checked.ty, span)?;
        self.validate_inference(span)?;
        if let Some(expected) = expected {
            self.coerce(checked, expected)
        } else {
            Ok(checked)
        }
    }
}

fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
    if a == &Ty::Never {
        Some(b.clone())
    } else if b == &Ty::Never || a == b {
        Some(a.clone())
    } else {
        None
    }
}

fn path(expression: &ast::Expr) -> Option<Vec<String>> {
    match &expression.kind {
        ast::ExprKind::Name(name) => Some(vec![name.clone()]),
        ast::ExprKind::Field(base, name) => {
            let mut path = path(base)?;
            path.push(name.clone());
            Some(path)
        }
        _ => None,
    }
}
