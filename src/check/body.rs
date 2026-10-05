mod calls;

use super::{Names, Symbol, result};
use crate::ast::{self, Binary, Mode};
use crate::ir::{self, CheckedProgram, Expr, ExprKind, Place, Ty};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq, Eq)]
struct State {
    moved: bool,
    origins: Vec<Place>,
}

struct Loan {
    place: Place,
    exclusive: bool,
}

pub(super) struct FunctionChecker<'a> {
    program: &'a CheckedProgram,
    names: &'a Names<'a>,
    module: usize,
    function: usize,
    pub(super) locals: Vec<ir::Local>,
    scopes: Vec<BTreeMap<String, usize>>,
    states: BTreeMap<usize, State>,
    live: Vec<BTreeSet<usize>>,
    loans: Vec<Loan>,
}

impl<'a> FunctionChecker<'a> {
    pub(super) fn new(
        program: &'a CheckedProgram,
        names: &'a Names<'a>,
        module: usize,
        function: usize,
    ) -> Self {
        let mut checker = Self {
            program,
            names,
            module,
            function,
            locals: vec![],
            scopes: vec![BTreeMap::new()],
            states: BTreeMap::new(),
            live: vec![],
            loans: vec![],
        };
        for (name, mode, ty) in &program.signatures[function].params {
            let id = checker.bind(name, ty.clone(), *mode == Mode::Mut, Some(*mode), vec![]);
            if *ty == Ty::View {
                checker
                    .states
                    .get_mut(&id)
                    .expect("new binding")
                    .origins
                    .push(Place {
                        local: id,
                        fields: vec![],
                    });
            }
        }
        checker
    }

    fn bind(
        &mut self,
        name: &str,
        ty: Ty,
        mutable: bool,
        parameter: Option<Mode>,
        origins: Vec<Place>,
    ) -> usize {
        let id = self.locals.len();
        self.locals.push(ir::Local {
            name: name.into(),
            ty,
            mutable,
            parameter,
            depth: self.scopes.len() - 1,
        });
        self.states.insert(
            id,
            State {
                moved: false,
                origins,
            },
        );
        if name != "_" {
            self.scopes
                .last_mut()
                .expect("scope")
                .insert(name.into(), id);
        }
        id
    }

    fn lookup(&self, name: &str) -> Option<usize> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    fn expression(&self, ty: Ty, kind: ExprKind, span: Span) -> Expr {
        Expr {
            ty,
            kind,
            span,
            place: None,
            fresh: true,
            origins: vec![],
            temporary_view: false,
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

    fn own(&self, expression: &Expr) -> Result<()> {
        if !self.program.copyable(&expression.ty) && !expression.fresh {
            return Err(Diagnostic::new(
                expression.span,
                "B001",
                "ownership transfer requires move on an existing owner",
            ));
        }
        Ok(())
    }

    // Returns, block results, propagation, and consuming matches already make
    // extraction visible. Elaborate their transfers to the same explicit IR move
    // used by source move expressions; never copy or take borrowed storage.
    fn extract(&mut self, value: Expr) -> Result<Expr> {
        if self.program.copyable(&value.ty) || value.fresh {
            return Ok(value);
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
                Some(Mode::Read | Mode::Mut)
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
        let span = value.span;
        Ok(self.expression(value.ty.clone(), ExprKind::Move(Box::new(value)), span))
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
        if self
            .loans
            .iter()
            .any(|loan| (exclusive || loan.exclusive) && loan.place.overlaps(place))
        {
            return Err(Diagnostic::new(
                span,
                "B002",
                "overlapping call arguments violate exclusive access",
            ));
        }
        if exclusive
            && self.live.iter().flat_map(|ids| ids.iter()).any(|id| {
                self.states.get(id).is_some_and(|state| {
                    !state.moved && state.origins.iter().any(|origin| origin.overlaps(place))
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
                "modification requires var storage or a mut parameter",
            ));
        }
        self.conflict(place, true, span)
    }

    pub(super) fn block(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
    ) -> Result<ir::Block> {
        self.scopes.push(BTreeMap::new());
        self.live.push(BTreeSet::new());
        let mut statements = Vec::new();
        let mut terminated = false;
        for (index, statement) in syntax.statements.iter().enumerate() {
            if terminated {
                return Err(Diagnostic::new(
                    statement.span,
                    "T002",
                    "unreachable statement",
                ));
            }
            let mut names = BTreeSet::new();
            for future in &syntax.statements[index..] {
                statement_names(future, &mut names);
            }
            if let Some(tail) = &syntax.tail {
                expression_names(tail, &mut names);
            }
            self.set_live(names);
            let checked = match &statement.kind {
                ast::StmtKind::Let {
                    name,
                    mutable,
                    annotation,
                    value,
                } => {
                    if name != "_" && self.scopes.last().expect("scope").contains_key(name) {
                        return Err(Diagnostic::new(
                            statement.span,
                            "N001",
                            "duplicate binding in this scope",
                        ));
                    }
                    let annotation = annotation
                        .as_ref()
                        .map(|ty| self.names.ty(self.program, self.module, ty))
                        .transpose()?;
                    let value = self.expr(value, annotation.as_ref())?;
                    self.own(&value)?;
                    if value.temporary_view {
                        return Err(Diagnostic::new(
                            value.span,
                            "B003",
                            "a view cannot retain a temporary owner; bind the owner first",
                        ));
                    }
                    if value.ty == Ty::Never {
                        terminated = true;
                        ir::Stmt::Expr(value)
                    } else {
                        let local = self.bind(
                            name,
                            value.ty.clone(),
                            *mutable,
                            None,
                            value.origins.clone(),
                        );
                        ir::Stmt::Let { local, value }
                    }
                }
                ast::StmtKind::Assign { target, value } => {
                    let target = self.expr_access(target, None, false)?;
                    let place = target.place.as_ref().ok_or_else(|| {
                        Diagnostic::new(target.span, "B004", "assignment needs a storage place")
                    })?;
                    self.writable(place, target.span)?;
                    let value = self.expr(value, Some(&target.ty))?;
                    self.own(&value)?;
                    if target.ty == Ty::View {
                        if !place.fields.is_empty()
                            || value.temporary_view
                            || value.origins.iter().any(|p| {
                                self.locals[p.local].depth > self.locals[place.local].depth
                            })
                        {
                            return Err(Diagnostic::new(
                                value.span,
                                "B003",
                                "view would outlive its owner",
                            ));
                        }
                        self.states.get_mut(&place.local).expect("binding").origins =
                            value.origins.clone();
                    }
                    if value.ty == Ty::Never {
                        terminated = true;
                        ir::Stmt::Expr(value)
                    } else {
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
                    terminated = true;
                    ir::Stmt::Return(value)
                }
                ast::StmtKind::While { condition, body } => {
                    self.check_loop(condition, body, statement.span)?
                }
                ast::StmtKind::Expr(value) => {
                    let value = self.expr(value, None)?;
                    if matches!(value.ty, Ty::Result(..)) || !self.program.copyable(&value.ty) {
                        return Err(Diagnostic::new(
                            value.span,
                            "T003",
                            "result/resource must be used; bind, propagate, return, or explicitly discard it",
                        ));
                    }
                    terminated = value.ty == Ty::Never;
                    ir::Stmt::Expr(value)
                }
            };
            statements.push(checked);
        }
        let tail = if let Some(tail) = &syntax.tail {
            if terminated {
                return Err(Diagnostic::new(tail.span, "T002", "unreachable expression"));
            }
            let mut names = BTreeSet::new();
            expression_names(tail, &mut names);
            self.set_live(names);
            let value = self.expr(tail, expected)?;
            let value = self.extract(value)?;
            if value.ty == Ty::View
                && (value.temporary_view
                    || value
                        .origins
                        .iter()
                        .any(|p| self.locals[p.local].depth >= self.scopes.len() - 1))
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
        self.scopes.pop();
        self.live.pop();
        Ok(ir::Block {
            statements,
            tail,
            ty,
        })
    }

    fn check_loop(
        &mut self,
        condition: &ast::Expr,
        body: &ast::Block,
        span: Span,
    ) -> Result<ir::Stmt> {
        let local_count = self.locals.len();
        let mut header = self.states.clone();
        loop {
            // Recheck with every possible backedge origin, using the same
            // checker and stable local IDs. Only the final pass contributes IR.
            self.locals.truncate(local_count);
            self.states = header.clone();
            let condition = self.expr(condition, Some(&Ty::Bool))?;
            if header
                .iter()
                .any(|(id, state)| self.states[id].moved != state.moved)
            {
                return Err(Diagnostic::new(
                    span,
                    "B001",
                    "loop condition may consume an owner more than once",
                ));
            }
            let mut exit = self.states.clone();
            exit.retain(|id, _| header.contains_key(id));
            let body = self.block(body, Some(&Ty::Unit))?;
            if body.ty == Ty::Never {
                // Even without a backedge, a false condition can update views.
                self.states = exit;
                return Ok(ir::Stmt::While { condition, body });
            }
            if header
                .iter()
                .any(|(id, state)| self.states[id].moved != state.moved)
            {
                return Err(Diagnostic::new(
                    span,
                    "B001",
                    "loop may consume an owner more than once",
                ));
            }
            let backedge = self.states.clone();
            self.join(&header, &[backedge]);
            if self.states == header {
                self.states = exit;
                return Ok(ir::Stmt::While { condition, body });
            }
            // Origins grow monotonically over pre-existing places. Escaping
            // iteration-local owners is rejected, so this domain is finite.
            header = self.states.clone();
        }
    }

    fn set_live(&mut self, names: BTreeSet<String>) {
        let ids = names.iter().filter_map(|name| self.lookup(name)).collect();
        *self.live.last_mut().expect("block") = ids;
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
        let checked = match &syntax.kind {
            ast::ExprKind::Int(value) => self.expression(Ty::I64, ExprKind::Int(*value), span),
            ast::ExprKind::Bool(value) => self.expression(Ty::Bool, ExprKind::Bool(*value), span),
            ast::ExprKind::Bytes(value) => {
                self.expression(Ty::View, ExprKind::Bytes(value.clone()), span)
            }
            ast::ExprKind::Unit => self.expression(Ty::Unit, ExprKind::Unit, span),
            ast::ExprKind::Name(name) => {
                let id = self.lookup(name).ok_or_else(|| {
                    Diagnostic::new(span, "N002", format!("unknown value {name}"))
                })?;
                let place = Place {
                    local: id,
                    fields: vec![],
                };
                self.available(&place, span)?;
                if reading && self.program.copyable(&self.locals[id].ty) {
                    self.conflict(&place, false, span)?;
                }
                let mut value =
                    self.expression(self.locals[id].ty.clone(), ExprKind::Local(id), span);
                value.fresh = false;
                value.origins = self.states[&id].origins.clone();
                value.place = Some(place);
                value
            }
            ast::ExprKind::Move(inner) => {
                let inner = self.expr(inner, expected)?;
                if !self.program.copyable(&inner.ty) {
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
                        Some(Mode::Read | Mode::Mut)
                    ) {
                        return Err(Diagnostic::new(
                            span,
                            "B001",
                            "cannot move borrowed parameter storage",
                        ));
                    }
                    self.conflict(place, true, span)?;
                    self.states.get_mut(&place.local).expect("binding").moved = true;
                }
                let mut value =
                    self.expression(inner.ty.clone(), ExprKind::Move(Box::new(inner)), span);
                if let ExprKind::Move(inner) = &value.kind {
                    value.origins = inner.origins.clone();
                    value.temporary_view = inner.temporary_view;
                }
                value
            }
            ast::ExprKind::Unary(operator, inner) => {
                let wanted = if *operator == ast::Unary::Not {
                    Ty::Bool
                } else {
                    Ty::I64
                };
                let inner = self.expr(inner, Some(&wanted))?;
                self.expression(wanted, ExprKind::Unary(*operator, Box::new(inner)), span)
            }
            ast::ExprKind::Binary(operator, left, right) => {
                let wanted = if matches!(operator, Binary::And | Binary::Or) {
                    Ty::Bool
                } else {
                    Ty::I64
                };
                let left = self.expr(left, Some(&wanted))?;
                let before = self.states.clone();
                let right = self.expr(right, Some(&wanted))?;
                if matches!(operator, Binary::And | Binary::Or) {
                    let after = self.states.clone();
                    self.join(&before, &[after, before.clone()]);
                }
                let ty = if matches!(
                    operator,
                    Binary::Add | Binary::Sub | Binary::Mul | Binary::Div | Binary::Rem
                ) {
                    Ty::I64
                } else {
                    Ty::Bool
                };
                self.expression(
                    ty,
                    ExprKind::Binary(*operator, Box::new(left), Box::new(right)),
                    span,
                )
            }
            ast::ExprKind::Field(base, name) => {
                if let Some(path) = path(syntax)
                    && self.lookup(&path[0]).is_none()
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
                value.fresh = false;
                value
            }
            ast::ExprKind::Call { callee, args } => self.call(callee, args, span, expected)?,
            ast::ExprKind::Record { path, fields } => {
                let Symbol::Record(id) =
                    self.names.symbol(self.program, self.module, path, span)?
                else {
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
                    self.own(&value)?;
                    values.push((field, value));
                }
                if seen.len() != self.program.records[id].fields.len() {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "record initializer is missing fields",
                    ));
                }
                self.expression(
                    Ty::Record(id),
                    ExprKind::Record { id, fields: values },
                    span,
                )
            }
            ast::ExprKind::Try(inner) => {
                let expected_inner =
                    expected.map(|ok| match &self.program.signatures[self.function].result {
                        Ty::Result(_, error) => result(ok.clone(), *error.clone()),
                        _ => Ty::Unit,
                    });
                let inner = self.expr(inner, expected_inner.as_ref())?;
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
                let ty = unify(&then_block.ty, &else_ty)
                    .ok_or_else(|| self.mismatch(span, &else_ty, &then_block.ty))?;
                let mut paths = Vec::new();
                if then_block.ty != Ty::Never {
                    paths.push(then_state);
                }
                if else_ty != Ty::Never {
                    paths.push(self.states.clone());
                }
                self.join(&before, &paths);
                let mut origins = Vec::new();
                let mut temporary_view = false;
                for body in std::iter::once(&then_block).chain(else_block.iter()) {
                    if let Some(tail) = &body.tail {
                        origins.extend(tail.origins.clone());
                        temporary_view |= tail.temporary_view;
                    }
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
                expression.origins = origins;
                expression.temporary_view = temporary_view;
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
                    self.scopes.push(BTreeMap::new());
                    let binding = match (payload, &arm.pattern.binding) {
                        (Some(ty), Some(name)) => Some(self.bind(name, ty, false, None, vec![])),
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
                    self.scopes.pop();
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
                let mut origins = Vec::new();
                let mut temporary_view = false;
                for arm in &checked_arms {
                    if let Some(tail) = &arm.body.tail {
                        origins.extend(tail.origins.clone());
                        temporary_view |= tail.temporary_view;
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
                expression.origins = origins;
                expression.temporary_view = temporary_view;
                expression
            }
            ast::ExprKind::Block(body) => {
                let body = self.block(body, expected)?;
                let mut value = self.expression(body.ty.clone(), ExprKind::Block(body), span);
                if let ExprKind::Block(body) = &value.kind
                    && let Some(tail) = &body.tail
                {
                    value.origins = tail.origins.clone();
                    value.temporary_view = tail.temporary_view;
                }
                value
            }
        };
        if checked.ty == Ty::View
            && checked
                .origins
                .iter()
                .any(|place| self.locals[place.local].depth >= self.scopes.len())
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
        for (id, state) in &mut self.states {
            for path in paths {
                let after = &path[id];
                state.moved |= after.moved;
                for origin in &after.origins {
                    if !state.origins.contains(origin) {
                        state.origins.push(origin.clone());
                    }
                }
            }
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

fn statement_names(statement: &ast::Stmt, names: &mut BTreeSet<String>) {
    match &statement.kind {
        ast::StmtKind::Let { value, .. }
        | ast::StmtKind::Return(value)
        | ast::StmtKind::Expr(value) => expression_names(value, names),
        ast::StmtKind::Assign { target, value } => {
            expression_names(target, names);
            expression_names(value, names);
        }
        ast::StmtKind::While { condition, body } => {
            expression_names(condition, names);
            block_names(body, names);
        }
    }
}

fn block_names(block: &ast::Block, names: &mut BTreeSet<String>) {
    for statement in &block.statements {
        statement_names(statement, names);
    }
    if let Some(tail) = &block.tail {
        expression_names(tail, names);
    }
}

fn expression_names(expression: &ast::Expr, names: &mut BTreeSet<String>) {
    match &expression.kind {
        ast::ExprKind::Name(name) => {
            names.insert(name.clone());
        }
        ast::ExprKind::Move(inner)
        | ast::ExprKind::Unary(_, inner)
        | ast::ExprKind::Field(inner, _)
        | ast::ExprKind::Try(inner) => expression_names(inner, names),
        ast::ExprKind::Binary(_, left, right) => {
            expression_names(left, names);
            expression_names(right, names);
        }
        ast::ExprKind::Call { callee, args } => {
            expression_names(callee, names);
            for arg in args {
                expression_names(arg, names);
            }
        }
        ast::ExprKind::Record { fields, .. } => {
            for (_, value) in fields {
                expression_names(value, names);
            }
        }
        ast::ExprKind::If {
            condition,
            then_block,
            else_block,
        } => {
            expression_names(condition, names);
            block_names(then_block, names);
            if let Some(body) = else_block {
                block_names(body, names);
            }
        }
        ast::ExprKind::Match { value, arms } => {
            expression_names(value, names);
            for arm in arms {
                block_names(&arm.body, names);
            }
        }
        ast::ExprKind::Block(body) => block_names(body, names),
        _ => {}
    }
}
