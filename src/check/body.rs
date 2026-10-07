mod calls;

use super::{Names, Symbol, flow::Flow, result};
use crate::ast::{self, Binary};
use crate::ir::loans::{Access, LoanId, Loans, Site, Target};
use crate::ir::{self, CheckedProgram, Expr, ExprKind, Passing, Place, Ty};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq)]
struct State {
    moved: bool,
    borrow_ids: Vec<LoanId>,
}

pub(super) struct FunctionChecker<'a> {
    program: &'a CheckedProgram,
    names: &'a Names<'a>,
    module: usize,
    function: usize,
    pub(super) locals: Vec<ir::Local>,
    depth: usize,
    flow: Flow,
    states: BTreeMap<usize, State>,
    live: BTreeSet<usize>,
    pub(super) loans: Loans,
    active_arguments: Vec<LoanId>,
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
            live: BTreeSet::new(),
            loans: Loans::default(),
            active_arguments: vec![],
        };
        for (id, parameter) in program.signatures[function].params.iter().enumerate() {
            checker.bind(
                id,
                &parameter.name,
                parameter.ty.clone(),
                parameter.mutable,
                Some(parameter.passing),
                vec![],
            );
            if parameter.ty == Ty::View {
                let loan = checker.loans.issue(
                    Site::Incoming(syntax.params[id].span),
                    Access::Shared,
                    Some(Target::Incoming(id)),
                    [],
                );
                checker
                    .states
                    .get_mut(&id)
                    .expect("new binding")
                    .borrow_ids
                    .push(loan);
            }
        }
        Ok(checker)
    }

    fn bind(
        &mut self,
        id: usize,
        name: &str,
        ty: Ty,
        mutable: bool,
        parameter: Option<Passing>,
        borrow_ids: Vec<LoanId>,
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
        self.states.insert(
            id,
            State {
                moved: false,
                borrow_ids,
            },
        );
        id
    }

    fn expression(&self, ty: Ty, kind: ExprKind, span: Span) -> Expr {
        Expr {
            ty,
            kind,
            span,
            place: None,
            borrow_ids: vec![],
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
        if expression.ty != *expected && expression.ty != Ty::Never {
            return Err(self.mismatch(expression.span, &expression.ty, expected));
        }
        Ok(())
    }

    fn acquisition(&self, value: Expr, kind: fn(Box<Expr>) -> ExprKind) -> Expr {
        let ty = value.ty.clone();
        let span = value.span;
        let borrow_ids = value.borrow_ids.clone();
        let mut acquired = self.expression(ty, kind(Box::new(value)), span);
        acquired.borrow_ids = borrow_ids;
        acquired
    }

    fn own(&self, value: Expr) -> Result<Expr> {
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
        if !place.fields.is_empty()
            || matches!(
                self.locals[place.local].parameter,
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
        self.states.get_mut(&place.local).expect("binding").moved = true;
        Ok(self.acquisition(value, ExprKind::Move))
    }

    fn available(&self, place: &Place, span: Span) -> Result<()> {
        if self.states[&place.local].moved {
            return Err(Diagnostic::new(
                span,
                "B001",
                format!("{} was moved", self.locals[place.local].name),
            ));
        }
        Ok(())
    }

    fn conflict(&self, place: &Place, exclusive: bool, span: Span) -> Result<()> {
        if self.active_arguments.iter().any(|&id| {
            (exclusive || self.loans.access(id) == Access::Exclusive)
                && self
                    .loans
                    .places(&[id])
                    .iter()
                    .any(|target| target.overlaps(place))
        }) {
            return Err(Diagnostic::new(
                span,
                "B002",
                "overlapping call arguments violate exclusive access",
            ));
        }
        if exclusive
            && self.live.iter().any(|id| {
                self.states.get(id).is_some_and(|state| {
                    !state.moved
                        && self
                            .loans
                            .places(&state.borrow_ids)
                            .iter()
                            .any(|target| target.overlaps(place))
                })
            })
        {
            return Err(Diagnostic::new(
                span,
                "B002",
                "cannot mutate or move storage while a live view borrows it",
            ));
        }
        Ok(())
    }

    fn writable(&self, place: &Place, span: Span) -> Result<()> {
        self.available(place, span)?;
        self.writable_storage(place, span)?;
        self.conflict(place, true, span)
    }

    fn writable_storage(&self, place: &Place, span: Span) -> Result<()> {
        if place.fields.contains(&usize::MAX) {
            return Err(Diagnostic::new(
                span,
                "B004",
                "at() lends read-only elements; mutable element access is not supported yet",
            ));
        }
        if !self.locals[place.local].mutable {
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
                        .map(|ty| self.names.ty(self.module, ty))
                        .transpose()?;
                    let value = self.expr(value, annotation.as_ref())?;
                    let value = self.own(value)?;
                    if self.loans.temporary(&value.borrow_ids) {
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
                        value.borrow_ids.clone(),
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
                    let value = self.expr(value, Some(&target.ty))?;
                    let value = self.own(value)?;
                    if value.ty == Ty::Never {
                        // No replacement occurs after a nonreturning RHS.
                        ir::Stmt::Expr(value)
                    } else {
                        if !place.fields.is_empty() {
                            self.available(place, target.span)?;
                        }
                        self.conflict(place, true, target.span)?;
                        if target.ty == Ty::View {
                            if !place.fields.is_empty()
                                || self.loans.temporary(&value.borrow_ids)
                                || self.loans.places(&value.borrow_ids).iter().any(|p| {
                                    self.locals[p.local].depth > self.locals[place.local].depth
                                })
                            {
                                return Err(Diagnostic::new(
                                    value.span,
                                    "B003",
                                    "view would outlive its owner",
                                ));
                            }
                            self.states
                                .get_mut(&place.local)
                                .expect("binding")
                                .borrow_ids = value.borrow_ids.clone();
                        }
                        if place.fields.is_empty() {
                            self.states.get_mut(&place.local).expect("binding").moved = false;
                        }
                        ir::Stmt::Assign { target, value }
                    }
                }
                ast::StmtKind::Return(value) => {
                    let value =
                        self.expr(value, Some(&self.program.signatures[self.function].result))?;
                    let value = self.extract(value)?;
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
            if value.ty == Ty::View
                && (self.loans.temporary(&value.borrow_ids)
                    || self
                        .loans
                        .places(&value.borrow_ids)
                        .iter()
                        .any(|p| self.locals[p.local].depth >= self.depth))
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
        {
            return Err(self.mismatch(syntax.span, &ty, expected));
        }
        self.depth -= 1;
        Ok(ir::Block {
            statements,
            tail,
            ty,
        })
    }

    fn check_loop(&mut self, condition: &ast::Expr, body: &ast::Block) -> Result<ir::Stmt> {
        let local_count = self.locals.len();
        let entry = self.states.clone();
        let mut header = entry.clone();
        loop {
            // Recheck initialization and provenance over the actual entry and
            // backedge predecessors. Only the final pass contributes typed IR.
            let revision = self.loans.revision();
            self.locals.truncate(local_count);
            self.states = header.clone();
            let condition = self.expr(condition, Some(&Ty::Bool))?;
            let mut exit = self.states.clone();
            exit.retain(|id, _| header.contains_key(id));
            let body = self.block(body, Some(&Ty::Unit))?;
            if condition.ty == Ty::Never {
                return Ok(ir::Stmt::Expr(condition));
            }
            if body.ty == Ty::Never {
                self.states = exit;
                return Ok(ir::Stmt::While { condition, body });
            }
            let backedge = self.states.clone();
            self.join(&entry, &[entry.clone(), backedge]);
            if self.states == header && self.loans.revision() == revision {
                self.states = exit;
                return Ok(ir::Stmt::While { condition, body });
            }
            header = self.states.clone();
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
        let span = syntax.span;
        self.live = self.flow.after[&span].clone();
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
                let mut value = self.expression(Ty::View, ExprKind::Bytes(value.clone()), span);
                value.borrow_ids.push(loan);
                value
            }
            ast::ExprKind::Unit => self.expression(Ty::Unit, ExprKind::Unit, span),
            ast::ExprKind::Name(name) => {
                let id = self.flow.local(syntax).ok_or_else(|| {
                    Diagnostic::new(span, "N002", format!("unknown value {name}"))
                })?;
                let place = Place {
                    local: id,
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
                value.borrow_ids = self.states[&id].borrow_ids.clone();
                value.place = Some(place);
                value
            }
            ast::ExprKind::Move(inner) => {
                let inner = self.expr(inner, expected)?;
                if self.program.copyable(&inner.ty) {
                    let mut value = self.acquisition(inner, ExprKind::Copy);
                    value.span = span;
                    value
                } else {
                    let place = inner.place.as_ref().ok_or_else(|| {
                        Diagnostic::new(span, "B001", "fresh values already transfer ownership")
                    })?;
                    if !place.fields.is_empty() {
                        return Err(Diagnostic::new(
                            span,
                            "B001",
                            "partial moves are not supported yet",
                        ));
                    }
                    if matches!(
                        self.locals[place.local].parameter,
                        Some(Passing::Shared | Passing::Exclusive)
                    ) {
                        return Err(Diagnostic::new(
                            span,
                            "B001",
                            "cannot move borrowed parameter storage",
                        ));
                    }
                    self.conflict(place, true, span)?;
                    self.states.get_mut(&place.local).expect("binding").moved = true;
                    let mut value = self.acquisition(inner, ExprKind::Move);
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
                let before = self.states.clone();
                let mut right = self.expr(right, Some(&wanted))?;
                if matches!(operator, Binary::And | Binary::Or) {
                    right = self.own(right)?;
                    let after = self.states.clone();
                    let mut paths = vec![before.clone()];
                    if right.ty != Ty::Never {
                        paths.push(after);
                    }
                    self.join(&before, &paths);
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
            ast::ExprKind::Field(base, name) => {
                if let Some(path) = path(syntax)
                    && self.flow.local(syntax).is_none()
                    && let Some((tag, ty, payload)) = self.constructor(&path, span, expected)?
                {
                    if payload.is_some() {
                        return Err(Diagnostic::new(span, "T001", "variant needs a payload"));
                    }
                    let value =
                        self.expression(ty, ExprKind::Construct { tag, payload: None }, span);
                    if let Some(expected) = expected {
                        self.expect(&value, expected)?;
                    }
                    return Ok(value);
                }
                let base = self.expr_access(base, None, false)?;
                if let Some(place) = &base.place {
                    self.available(place, span)?;
                }
                let Ty::Record(id) = base.ty else {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "field access requires a record",
                    ));
                };
                let field = self.program.records[id]
                    .fields
                    .iter()
                    .position(|(field, _)| field == name)
                    .ok_or_else(|| {
                        Diagnostic::new(span, "N002", format!("unknown field {name}"))
                    })?;
                let ty = self.program.records[id].fields[field].1.clone();
                let place = base.place.as_ref().map(|p| {
                    let mut p = p.clone();
                    p.fields.push(field);
                    p
                });
                if reading
                    && self.program.copyable(&ty)
                    && let Some(place) = &place
                {
                    self.conflict(place, false, span)?;
                }
                let mut value = self.expression(ty, ExprKind::Field(Box::new(base), field), span);
                value.place = place;
                value
            }
            ast::ExprKind::Call { callee, args } => self.call(callee, args, span, expected)?,
            ast::ExprKind::Record { path, fields } => {
                let Symbol::Record(id) = self.names.symbol(self.module, path, span)? else {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "record construction needs a record type",
                    ));
                };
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
                    let value =
                        self.expr(syntax, Some(&self.program.records[id].fields[field].1))?;
                    let value = self.own(value)?;
                    values.push((field, value));
                }
                if seen.len() != self.program.records[id].fields.len() {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "record initializer is missing fields",
                    ));
                }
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
                    self.expression(
                        Ty::Record(id),
                        ExprKind::Record { id, fields: values },
                        span,
                    )
                }
            }
            ast::ExprKind::Try(inner) => {
                let expected_inner =
                    expected.map(|ok| match &self.program.signatures[self.function].result {
                        Ty::Result(_, error) => result(ok.clone(), *error.clone()),
                        _ => Ty::Unit,
                    });
                let inner = self.expr(inner, expected_inner.as_ref())?;
                if inner.ty == Ty::Never {
                    return Ok(inner);
                }
                let Ty::Result(ok, error) = &inner.ty else {
                    return Err(Diagnostic::new(span, "T001", "? requires a Result value"));
                };
                match &self.program.signatures[self.function].result {
                    Ty::Result(_, target) if target == error => {}
                    _ => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "? requires an enclosing Result with the same error type",
                        ));
                    }
                }
                let ok = *ok.clone();
                let inner = self.extract(inner)?;
                self.expression(ok, ExprKind::Try(Box::new(inner)), span)
            }
            ast::ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let condition = self.expr(condition, Some(&Ty::Bool))?;
                let before = self.states.clone();
                let then_block = self.block(then_block, expected)?;
                let then_state = self.states.clone();
                self.states = before.clone();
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
                    unify(&then_block.ty, &else_ty)
                        .ok_or_else(|| self.mismatch(span, &else_ty, &then_block.ty))?
                };
                let mut paths = Vec::new();
                if then_block.ty != Ty::Never {
                    paths.push(then_state);
                }
                if else_ty != Ty::Never {
                    paths.push(self.states.clone());
                }
                self.join(&before, &paths);
                let mut borrow_ids = Vec::new();
                for body in std::iter::once(&then_block).chain(else_block.iter()) {
                    if let Some(tail) = &body.tail {
                        borrow_ids.extend(tail.borrow_ids.clone());
                    }
                }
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
                expression.borrow_ids = borrow_ids;
                expression
            }
            ast::ExprKind::Match { value, arms } => {
                let value = self.expr(value, None)?;
                let value = self.extract(value)?;
                let tags = self.tags(&value.ty, span)?;
                let before = self.states.clone();
                let mut paths = Vec::new();
                let mut checked_arms = Vec::new();
                let mut seen = Vec::new();
                let mut ty = Ty::Never;
                for arm in arms {
                    self.states = before.clone();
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
                            vec![],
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
                    ty = unify(&ty, &body.ty)
                        .ok_or_else(|| self.mismatch(arm.pattern.span, &body.ty, &ty))?;
                    if body.ty != Ty::Never {
                        paths.push(self.states.clone());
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
                self.join(&before, &paths);
                let mut borrow_ids = Vec::new();
                for arm in &checked_arms {
                    if let Some(tail) = &arm.body.tail {
                        borrow_ids.extend(tail.borrow_ids.clone());
                    }
                }
                let mut expression = self.expression(
                    ty,
                    ExprKind::Match {
                        value: Box::new(value),
                        arms: checked_arms,
                    },
                    span,
                );
                expression.borrow_ids = borrow_ids;
                expression
            }
            ast::ExprKind::Block(body) => {
                let body = self.block(body, expected)?;
                let mut value = self.expression(body.ty.clone(), ExprKind::Block(body), span);
                if let ExprKind::Block(body) = &value.kind
                    && let Some(tail) = &body.tail
                {
                    value.borrow_ids = tail.borrow_ids.clone();
                }
                value
            }
        };
        self.live = self.flow.after[&span].clone();
        if checked.ty == Ty::View
            && self
                .loans
                .places(&checked.borrow_ids)
                .iter()
                .any(|place| self.locals[place.local].depth > self.depth)
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "view escapes the scope of its owner",
            ));
        }
        if let Some(expected) = expected {
            self.expect(&checked, expected)?;
        }
        Ok(checked)
    }

    fn join(&mut self, before: &BTreeMap<usize, State>, paths: &[BTreeMap<usize, State>]) {
        self.states = before.clone();
        let Some((first, rest)) = paths.split_first() else {
            return;
        };
        for (id, state) in &mut self.states {
            *state = first[id].clone();
            for path in rest {
                let after = &path[id];
                state.moved |= after.moved;
                for &loan in &after.borrow_ids {
                    if !state.borrow_ids.contains(&loan) {
                        state.borrow_ids.push(loan);
                    }
                }
            }
            state.borrow_ids.sort();
            state.borrow_ids.dedup();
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
