#[path = "check/erasure.rs"]
pub(super) mod erasure;
#[path = "check/ffi/body.rs"]
mod ffi;
#[path = "check/scope.rs"]
pub(super) mod scope;
#[path = "body/table.rs"]
mod table;
#[path = "body/text.rs"]
mod text;
#[path = "body/traversal.rs"]
mod traversal;
use erasure::erased_box;

use super::types::{collect_bound_traits, stable_traversal, unify_pattern};
use super::*;
use CheckedExprKind as C;
use CheckedPatternKind as Pat;
use ast::{Condition, ExprKind as E, LoopHead, PatternKind as P, StmtKind};

#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    checker: &mut Checker<'_>,
    generics: GenericParams,
    self_ty: Option<Type>,
    impl_trait: Option<(TraitId, Vec<(String, Type)>)>,
    params: &[CheckedParam],
    from: &[usize],
    ret: Type,
    err: Option<Type>,
    accessor: Option<(FnId, CheckedAccessor)>,
    in_unsafe: bool,
    source: &ast::Block,
) -> Result<(Vec<CheckedLocal>, CheckedBlock)> {
    let mut body = Body {
        checker,
        env: TypeEnv {
            generics,
            self_ty,
            impl_trait,
            allow_some: false,
        },
        ret: ret.clone(),
        defining_opaque: match ret {
            Type::Opaque(id, _) => Some(id),
            _ => None,
        },
        err,
        locals: Vec::new(),
        scopes: vec![BTreeMap::new()],
        loops: Vec::new(),
        next_loop: 0,
        next_defer: 0,
        in_defer: false,
        in_unsafe,
        accessor,
        yield_sites: BTreeMap::new(),
        receiver_projections: BTreeSet::new(),
        guard_bindings: BTreeSet::new(),
        outer_count: None,
        visit: None,
        visit_places: BTreeMap::new(),
    };
    for p in params {
        body.local(&p.name, p.ty.clone(), p.intent != ParamIntent::Read, p.span);
    }
    let hint = body.return_hint(&ret);
    let mut block = body.block(source, hint.as_ref(), true)?;
    let return_span = block.tail.as_ref().map_or(source.span, |tail| tail.span);
    body.infer_hidden(&ret, &block.ty, return_span)?;
    if let Type::Opaque(id, _) = &ret
        && body.program().opaques[id.0].hidden.is_none()
    {
        return Err(invalid(
            source.span,
            "no concrete return type for opaque result",
        ));
    }
    if body.accessor.is_some() {
        YieldShape {
            unvisited: body.yield_sites,
        }
        .check(&block)?;
    }
    let exit = if body.err.is_some() {
        Exit::ReturnOk
    } else {
        Exit::Return
    };
    ownership::check(
        &mut body.checker.checked,
        &body.env.generics,
        params,
        &body.locals,
        from,
        &mut block,
        exit,
        &BTreeMap::new(),
        &[],
        None,
    )?;
    Ok((body.locals, block))
}

// A marker denotes a path that can fall through having yielded. A return
// kills that path; a loop back edge must never be reached with a marker.
// Yields in value operands (and other unhandled shapes) are not continuations.
struct YieldShape {
    unvisited: BTreeMap<ExprId, Span>,
}

impl YieldShape {
    fn check(mut self, block: &CheckedBlock) -> Result<()> {
        self.block(block, None)?;
        if let Some((_, &span)) = self.unvisited.first_key_value() {
            return Err(unsupported(
                span,
                "yield outside a structured accessor block",
            ));
        }
        Ok(())
    }

    fn post_yield(span: Span, first: Span) -> Diagnostic {
        let mut error = unsupported(
            span,
            "accessor resumption other than cleanup (only defer or return after yield)",
        );
        error.related.push((first, "accessor suspends here".into()));
        error
    }

    fn expr(&mut self, expr: &CheckedExpr, prior: Option<Span>) -> Result<Option<Span>> {
        if matches!(
            expr.kind,
            C::Transfer {
                exit: Exit::Return,
                value: None,
                ..
            }
        ) {
            return Ok(None);
        }
        let site = match &expr.kind {
            C::Block(block) => self.block(block, prior)?,
            C::If(_, body, otherwise, _)
            | C::WithProjection {
                body, otherwise, ..
            } => {
                let yes = self.block(body, prior)?;
                let no = otherwise
                    .as_ref()
                    .map(|e| self.expr(e, prior))
                    .transpose()?
                    .flatten();
                yes.or(no)
            }
            C::Loop(_, head, body, _) if !matches!(head.as_ref(), CheckedLoopHead::Loop) => {
                if let Some(first) = self.block(body, prior)? {
                    return Err(invalid(
                        first,
                        "accessor can yield a second time on a loop back edge",
                    ));
                }
                None
            }
            _ => None,
        };
        if let Some(first) = prior {
            return Err(Self::post_yield(expr.span, first));
        }
        Ok(site)
    }

    fn block(&mut self, block: &CheckedBlock, mut site: Option<Span>) -> Result<Option<Span>> {
        for stmt in &block.statements {
            match stmt {
                CheckedStmt::Yield(value) | CheckedStmt::YieldIfPresent(value) => {
                    self.unvisited.remove(&value.id);
                    if let Some(first) = site {
                        let mut error =
                            invalid(value.span, "accessor can yield a second time on this path");
                        error.related.push((first, "first yield is here".into()));
                        return Err(error);
                    }
                    site = Some(value.span);
                }
                CheckedStmt::Defer(..) => {}
                CheckedStmt::Expression(expr) => site = self.expr(expr, site)?,
                CheckedStmt::Bind { value, .. } | CheckedStmt::Assign { value, .. } => {
                    if let Some(first) = site {
                        return Err(Self::post_yield(value.span, first));
                    }
                }
            }
        }
        if let Some(tail) = &block.tail {
            site = self.expr(tail, site)?;
        }
        Ok(if block.ty == Type::Never { None } else { site })
    }
}

#[derive(Clone)]
struct LoopContext {
    id: LoopId,
    label: Option<String>,
    breaks: bool,
    result: Option<Type>,
}

struct Visit {
    id: LoopId,
    outer_loops: usize,
    pending: Vec<PendingExit>,
}

struct PendingExit {
    slot: LocalId,
    exit: Exit,
    payload: Type,
    span: Span,
}

struct ProjectionUse<'a> {
    pattern: &'a ast::Pattern,
    body: &'a ast::Block,
    otherwise: Option<&'a ast::Expr>,
}

struct Body<'a, 'h> {
    checker: &'a mut Checker<'h>,
    env: TypeEnv,
    ret: Type,
    defining_opaque: Option<OpaqueId>,
    err: Option<Type>,
    locals: Vec<CheckedLocal>,
    scopes: Vec<BTreeMap<String, LocalId>>,
    loops: Vec<LoopContext>,
    next_loop: usize,
    next_defer: usize,
    in_defer: bool,
    in_unsafe: bool,
    accessor: Option<(FnId, CheckedAccessor)>,
    yield_sites: BTreeMap<ExprId, Span>,
    receiver_projections: BTreeSet<LocalId>,
    guard_bindings: BTreeSet<LocalId>,
    outer_count: Option<usize>,
    visit: Option<Visit>,
    visit_places: BTreeMap<LocalId, CheckedPlace>,
}

impl Body<'_, '_> {
    fn program(&self) -> &CheckedProgram {
        &self.checker.checked
    }

    fn is_copy(&self, ty: &Type) -> bool {
        ty.is_copy_in(self.program(), &self.env.generics)
    }

    fn return_hint(&self, ty: &Type) -> Option<Type> {
        if matches!(ty, Type::Opaque(id, _) if Some(*id) == self.defining_opaque) {
            self.callable_signature(ty)
                .map(|sig| Type::Callable(Box::new(sig)))
        } else {
            Some(ty.clone())
        }
    }

    fn infer_hidden(&mut self, published: &Type, actual: &Type, span: Span) -> Result<()> {
        let Type::Opaque(id, _) = published else {
            return Ok(());
        };
        if Some(*id) != self.defining_opaque {
            return Ok(());
        }
        let hidden = self.normalize(actual);
        if hidden == Type::Never {
            return Ok(());
        }
        let opaque = &self.program().opaques[id.0];
        if let Some(existing) = &opaque.hidden
            && *existing != hidden
        {
            return Err(invalid(
                span,
                "return paths have different concrete types for opaque result",
            ));
        }
        if let Some(sig) = &opaque.callable
            && !self
                .callable_signature(&hidden)
                .is_some_and(|actual| sig.map_types(|ty| self.normalize(ty)).accepts(&actual))
        {
            return Err(invalid(
                span,
                "hidden type must match the opaque owned callable signature",
            ));
        }
        for bound in &opaque.bounds {
            if !hidden.implements_trait(self.program(), &self.env.generics, bound) {
                return Err(invalid(
                    span,
                    format!(
                        "hidden type does not implement {}",
                        bound.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
        }
        if !opaque.dependent && hidden.is_view_in(self.program(), &self.env.generics) {
            return Err(invalid(
                span,
                "opaque view result requires a `from` dependency",
            ));
        }
        self.checker.checked.opaques[id.0].hidden = Some(hidden);
        Ok(())
    }

    fn callable_signature(&self, ty: &Type) -> Option<CallableSignature> {
        match ty {
            Type::Opaque(id, args) => self.program().opaques[id.0].callable.as_ref().map(|sig| {
                sig.map_types(|t| {
                    t.substitute_and_normalize(self.program(), &self.env.generics, args)
                })
            }),
            _ => callable_signature(ty).cloned(),
        }
    }

    fn expect(&self, span: Span, actual: &Type, expected: Option<&Type>) -> Result<()> {
        if let Some(Type::Callable(want)) = expected
            && let Some(got) = self.callable_signature(actual)
            && want
                .map_types(|t| self.normalize(t))
                .accepts(&got.map_types(|t| self.normalize(t)))
        {
            return Ok(());
        }
        expect_in(self.program(), &self.env.generics, span, actual, expected)
    }

    fn normalize(&self, ty: &Type) -> Type {
        ty.normalize(self.program(), &self.env.generics)
    }

    fn ty(&mut self, ty: &ast::Type) -> Result<Type> {
        self.checker.ty_in(ty, &mut self.env)
    }

    fn local(&mut self, name: &str, ty: Type, mutable: bool, span: Span) -> LocalId {
        let id = LocalId(self.locals.len());
        self.locals.push(CheckedLocal {
            name: name.into(),
            ty,
            mutable,
            borrowed: false,
            span,
        });
        self.scopes.last_mut().unwrap().insert(name.into(), id);
        id
    }

    fn find_local(&self, name: &str) -> Option<LocalId> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name).copied())
    }

    fn lookup(&self, expr: &ast::Expr) -> Result<Option<Binding>> {
        let parts = path(expr);
        if parts
            .first()
            .is_some_and(|name| self.find_local(name).is_some())
        {
            return Ok(None);
        }
        self.checker.lookup(expr.span, parts.into_iter())
    }

    fn lookup_decl(&self, expr: &ast::Expr) -> Result<Option<Declaration>> {
        let parts = path(expr);
        if parts.is_empty()
            || parts
                .first()
                .is_some_and(|name| self.find_local(name).is_some())
        {
            return Ok(None);
        }
        self.checker.lookup_decl(expr.span, &parts)
    }

    fn node(&mut self, span: Span, ty: Type, kind: C) -> CheckedExpr {
        let id = ExprId(self.checker.next_expr);
        self.checker.next_expr += 1;
        CheckedExpr {
            id,
            span,
            ty,
            kind,
            acquisition: None,
            origins: OriginSet::new(),
            loans: Vec::new(),
        }
    }

    fn own(&self, mut expr: CheckedExpr) -> Result<CheckedExpr> {
        if matches!(expr.ty, Type::Dyn(_)) {
            return Err(invalid(
                expr.span,
                "a bare dyn place cannot be taken or stored",
            ));
        }
        if expr.ty == Type::Scope {
            return Err(invalid(expr.span, "a Scope registrar may only be borrowed"));
        }
        if is_scoped_callable(&expr.ty) {
            return Err(Diagnostic::invalid(
                "V1005",
                "scoped callable cannot escape into a stored value or return",
            )
            .at(expr.span));
        }
        if let Some(access) = Self::column_acquisition(&expr) {
            expr.acquisition = Some(access);
        } else if expr.place().is_some() && expr.acquisition.is_none() {
            expr.acquisition = Some(if self.is_copy(&expr.ty) {
                Acquisition::Copy
            } else {
                Acquisition::Move
            });
        } else if !self.is_copy(&expr.ty) && projects_through_span(&expr) {
            return Err(Diagnostic::invalid(
                "V1002",
                "cannot move non-Copy element out of an indexed span",
            )
            .at(expr.span));
        }
        if !self.is_copy(&expr.ty)
            && expr.place().is_some_and(|p| {
                p.projections
                    .iter()
                    .any(|part| matches!(part, Projection::BoxPayload))
            })
        {
            return Err(invalid(
                expr.span,
                "cannot move a payload or field out of a Box",
            ));
        }
        if matches!(expr.kind, C::Project(..)) && !self.is_copy(&expr.ty) {
            self.check_project_move(&expr)?;
            expr.acquisition = Some(Acquisition::Move);
        }
        if expr.acquisition == Some(Acquisition::Move)
            && let Some(place) = expr.place()
            && self.guard_bindings.contains(&place.root)
        {
            return Err(Diagnostic::invalid(
                "V1002",
                "a match guard may only read its pattern bindings",
            )
            .at(expr.span));
        }
        Ok(expr)
    }

    fn check_project_move(&self, expr: &CheckedExpr) -> Result<()> {
        let mut ancestor = expr;
        if expr.projects_through_pool_view() {
            return Err(
                Diagnostic::invalid("V1002", "cannot move out of a read-only PoolView")
                    .at(expr.span),
            );
        }
        while let C::Project(base, _) = &ancestor.kind {
            if matches!(base.ty, Type::ArenaVal(_) | Type::Box(_))
                || ownership::may_have_custom_drop(self.program(), &self.env.generics, &base.ty)
            {
                return Err(ownership::partial_drop_move(expr.span));
            }
            ancestor = base;
        }
        Ok(())
    }

    fn writable_expr(&self, expr: &CheckedExpr) -> Result<()> {
        super::pool::reject_pool_view_write(expr)?;
        match &expr.kind {
            C::Place(place) => self.writable(place),
            C::Project(base, Projection::Index(_)) => {
                if matches!(base.ty, Type::MutSpan(_)) {
                    Ok(())
                } else {
                    Err(Diagnostic::invalid(
                        "V1003",
                        "cannot mutate through a read-only span or temporary",
                    )
                    .at(expr.span))
                }
            }
            C::Project(base, Projection::Field(_) | Projection::BoxPayload) => {
                self.writable_expr(base)
            }
            _ => Err(
                Diagnostic::invalid("V1003", "mutable access requires a writable place")
                    .at(expr.span),
            ),
        }
    }

    fn value(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        let expr = self.expr(expr, expected)?;
        self.own(expr)
    }

    fn pattern_value(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
        destructure: bool,
    ) -> Result<CheckedExpr> {
        let value = self.expr(expr, expected)?;
        self.acquire_pattern_value(value, destructure)
    }

    fn acquire_pattern_value(
        &self,
        mut value: CheckedExpr,
        destructure: bool,
    ) -> Result<CheckedExpr> {
        if matches!(value.ty, Type::Dyn(_)) {
            return Err(invalid(
                value.span,
                "a bare dyn place cannot be used as a pattern value",
            ));
        }
        if destructure
            && !is_scoped_callable(&value.ty)
            && value.place().is_some()
            && value.acquisition.is_none()
            && !self.is_copy(&value.ty)
        {
            value.acquisition = Some(Acquisition::MatchRead);
            Ok(value)
        } else {
            self.own(value)
        }
    }

    fn sum_value(&mut self, source: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        let value = self.expr(source, expected)?;
        if value.place().is_some() && value.acquisition.is_none() && !self.is_copy(&value.ty) {
            return Err(Diagnostic::invalid(
                "V1002",
                "extracting an affine payload from a named wrapper requires take",
            )
            .at(value.span));
        }
        self.own(value)
    }

    fn pattern_for_value(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        value: &CheckedExpr,
        mutable: bool,
    ) -> Result<CheckedPattern> {
        let start = self.locals.len();
        let pattern = self.pattern(pattern, ty, mutable)?;
        if value.acquisition == Some(Acquisition::MatchRead) {
            for index in start..self.locals.len() {
                let borrowed = !self.is_copy(&self.locals[index].ty.clone());
                self.locals[index].borrowed = borrowed;
                self.locals[index].mutable &= !borrowed;
            }
        } else {
            self.check_drop_pattern(&pattern)?;
        }
        Ok(pattern)
    }

    fn check_drop_pattern(&self, pattern: &CheckedPattern) -> Result<bool> {
        let mut moves_field = false;
        match &pattern.kind {
            CheckedPatternKind::Bind(_) => return Ok(!self.is_copy(&pattern.ty)),
            CheckedPatternKind::Tuple(fields) => {
                for field in fields {
                    moves_field |= self.check_drop_pattern(field)?;
                }
            }
            CheckedPatternKind::Record(_, fields) | CheckedPatternKind::Variant(_, fields) => {
                for (_, field) in fields {
                    moves_field |= self.check_drop_pattern(field)?;
                }
            }
            _ => {}
        }
        if moves_field
            && ownership::may_have_custom_drop(self.program(), &self.env.generics, &pattern.ty)
        {
            return Err(ownership::partial_drop_move(pattern.span));
        }
        Ok(moves_field)
    }

    fn block(
        &mut self,
        source: &ast::Block,
        expected: Option<&Type>,
        owning_tail: bool,
    ) -> Result<CheckedBlock> {
        self.scopes.push(BTreeMap::new());
        let mut block = empty_block(source.span);
        for stmt in &source.statements {
            let checked = match &stmt.kind {
                StmtKind::Binding {
                    mutable,
                    pattern,
                    ty,
                    value,
                    otherwise,
                } => {
                    let ty = ty.as_ref().map(|ty| self.ty(ty)).transpose()?;
                    let destructure = !matches!(&pattern.kind, P::Path { contextual: false, names } if names.len() == 1 && names[0] != "None");
                    let value = self.pattern_value(value, ty.as_ref(), destructure)?;
                    if matches!(&pattern.kind, P::Wildcard) {
                        scope::check_discard(&value)?;
                        if is_fallible_traversal(&value) {
                            return Err(invalid(
                                value.span,
                                "fallible traversal result must be used",
                            ));
                        }
                    }
                    let otherwise = otherwise
                        .as_ref()
                        .map(|b| self.block(b, None, true))
                        .transpose()?;
                    if let Some(otherwise) = &otherwise
                        && otherwise.ty != Type::Never
                    {
                        return Err(invalid(otherwise.span, "let else block must diverge"));
                    }
                    let pattern = self.pattern_for_value(
                        pattern,
                        ty.as_ref().unwrap_or(&value.ty),
                        &value,
                        *mutable,
                    )?;
                    if otherwise.is_none() && !self.irrefutable(&pattern) {
                        return Err(invalid(pattern.span, "refutable binding requires let else"));
                    }
                    if value.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Bind {
                        pattern,
                        value,
                        otherwise,
                    }
                }
                StmtKind::Assign { op, place, value } => {
                    let mut destination = self.expr_with_access(place, None, true)?;
                    super::pool::reject_pool_view_write(&destination)?;
                    if Self::column_acquisition(&destination).is_some() {
                        return Err(invalid(
                            place.span,
                            "cannot replace a table column descriptor",
                        ));
                    }
                    let C::Place(place) =
                        std::mem::replace(&mut destination.kind, C::Tuple(Vec::new()))
                    else {
                        return Err(invalid(place.span, "assignment requires a place"));
                    };
                    if matches!(place.ty, Type::Dyn(_)) {
                        return Err(invalid(place.span, "cannot assign to a bare dyn place"));
                    }
                    self.writable(&place)?;
                    let value = self.value(value, Some(&place.ty))?;
                    let op = (*op != "=")
                        .then(|| binary_op(op.trim_end_matches('='), stmt.span))
                        .transpose()?;
                    if let Some(op) = op {
                        self.binary_types(op, &place.ty, &value.ty, stmt.span)?;
                    }
                    if value.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Assign { place, op, value }
                }
                StmtKind::Expression(expr) => {
                    let expr = self.value(expr, None)?;
                    scope::check_discard(&expr)?;
                    if is_fallible_traversal(&expr) {
                        return Err(invalid(expr.span, "fallible traversal result must be used"));
                    }
                    if expr.ty == Type::Never {
                        block.ty = Type::Never;
                    }
                    CheckedStmt::Expression(expr)
                }
                StmtKind::Yield(expr) => self.yield_place(expr, stmt.span)?,
                StmtKind::Defer(expr) => {
                    let was_deferred = std::mem::replace(&mut self.in_defer, true);
                    let expr = self.expr(expr, Some(&Type::Void))?;
                    self.in_defer = was_deferred;
                    let id = DeferId(self.next_defer);
                    self.next_defer += 1;
                    CheckedStmt::Defer(id, expr)
                }
                _ => return Err(unsupported(stmt.span, "statement")),
            };
            block.statements.push(checked);
        }
        if let Some(tail) = &source.tail {
            let expr = self.expr(
                tail,
                if block.ty == Type::Never {
                    None
                } else {
                    expected
                },
            )?;
            if block.ty != Type::Never {
                block.ty = expr.ty.clone();
            }
            block.tail = Some(Box::new(if owning_tail { self.own(expr)? } else { expr }));
        }
        self.scopes.pop();
        self.expect(source.span, &block.ty, expected)?;
        Ok(block)
    }

    fn expr(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        self.expr_with_access(expr, expected, false)
    }

    fn expr_inner(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
        exclusive: bool,
    ) -> Result<CheckedExpr> {
        let span = expr.span;
        let (ty, kind) = match &expr.kind {
            E::Scope {
                name,
                options,
                body,
            } => self.scope_block(name.as_deref(), options, body, expected, span)?,
            E::Literal(lit) => {
                let (ty, constant) = literal(lit, expected, false, span)?;
                (ty, C::Literal(constant))
            }
            E::Interpolated(parts) => self.interpolate(parts, span)?,
            E::Group(inner) => {
                let mut resolved = self.expr_with_access(inner, expected, exclusive)?;
                resolved.span = span;
                return Ok(resolved);
            }
            E::Name(name) if self.find_local(name).is_some() => {
                let id = self.find_local(name).unwrap();
                let mut place =
                    self.visit_places
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| CheckedPlace {
                            root: id,
                            projections: Vec::new(),
                            ty: self.locals[id.0].ty.clone(),
                            span,
                        });
                place.span = span;
                (place.ty.clone(), C::Place(place))
            }
            E::Name(_) | E::Case(_) => return self.named(expr, expected),
            E::Closure {
                mode,
                parameters,
                result,
                body,
            } => {
                return self.closure(
                    span,
                    *mode,
                    parameters,
                    result.as_ref(),
                    body,
                    expected,
                    None,
                    None,
                );
            }
            E::Field(base, field) => {
                if let E::Name(name) = &base.kind
                    && self.find_local(name).is_none()
                    && self.lookup(base)?.is_none()
                    && let Some(ty) = scalar(name)
                    && let Some((min, max)) = ty.integer_bounds()
                    && matches!(field.as_str(), "min" | "max")
                {
                    self.expect(span, &ty, expected)?;
                    return Ok(self.node(
                        span,
                        ty,
                        C::Literal(Constant::Integer(if field == "min" { min } else { max })),
                    ));
                }
                if field == "drop"
                    && matches!(self.type_head_expr(base)?, Some((Declaration::Trait(id), _)) if id == self.program().builtins.drop_trait)
                {
                    return Err(Diagnostic::invalid(
                        "V1011",
                        "Drop.drop cannot be used as a function value; use drop(take x)",
                    )
                    .at(span));
                }
                match self.lookup(expr)? {
                    Some(Binding::Declaration(id))
                        if matches!(
                            self.checker.declarations[&id],
                            Declaration::Const(_) | Declaration::Function(_)
                        ) =>
                    {
                        return self.named(expr, expected);
                    }
                    _ => {}
                }
                if self.enum_head_expr(base)?.is_some() {
                    return self.construct_variant(expr, Vec::new(), expected);
                }
                let base = self.expr_with_access(base, None, exclusive)?;
                let base = self.box_payload(base)?;
                if matches!(base.ty, Type::Table(..)) {
                    return self.table_column(base, field, span, expected, exclusive);
                }
                let (field, ty) = match self.field(&base.ty, field, span) {
                    Err(_)
                        if field == "drop"
                            && ownership::may_have_custom_drop(
                                self.program(),
                                &self.env.generics,
                                &base.ty,
                            ) =>
                    {
                        return Err(Diagnostic::invalid(
                            "V1011",
                            "Drop.drop cannot be used as a function value; use drop(take x)",
                        )
                        .at(span));
                    }
                    result => result?,
                };
                return self.project(base, Projection::Field(field), ty, span, expected);
            }
            E::Index(base, args) => {
                let base = self.expr_with_access(base, None, exclusive)?;
                let [arg] = args.as_slice() else {
                    return Err(invalid(span, "indexing requires one index"));
                };
                let ty = base
                    .ty
                    .element()
                    .cloned()
                    .ok_or_else(|| invalid(span, "type does not support indexing"))?;
                let index = self.expr(arg, Some(&Type::Int))?;
                return self.project(base, Projection::Index(Box::new(index)), ty, span, expected);
            }
            E::Tuple(items) => {
                if items.is_empty() {
                    (Type::Void, C::Tuple(Vec::new()))
                } else {
                    let hints = match expected {
                        Some(Type::Tuple(hints)) if hints.len() == items.len() => Some(hints),
                        _ => None,
                    };
                    let items = items
                        .iter()
                        .enumerate()
                        .map(|(i, item)| self.value(item, hints.map(|hints| &hints[i])))
                        .collect::<Result<Vec<_>>>()?;
                    (
                        Type::Tuple(items.iter().map(|item| item.ty.clone()).collect()),
                        C::Tuple(items),
                    )
                }
            }
            E::Array(items) => {
                let element = self.array_hint(expected, items.len() as u64, span)?;
                let elem = match element {
                    Some(elem) => elem.clone(),
                    None => {
                        let hint = items
                            .iter()
                            .find(|item| !untyped_number(item))
                            .or_else(|| items.first())
                            .ok_or_else(|| {
                                invalid(span, "empty array requires a contextual element type")
                            })?;
                        // Keep the checked inference operand for reuse below.
                        let probe = self.value(hint, None)?;
                        let elem = probe.ty.clone();
                        let mut saved = Some(probe);
                        let items = items
                            .iter()
                            .map(|item| {
                                if std::ptr::eq(item, hint) {
                                    Ok(saved.take().unwrap())
                                } else {
                                    self.value(item, Some(&elem))
                                }
                            })
                            .collect::<Result<Vec<_>>>()?;
                        return Ok(self.node(
                            span,
                            Type::Array {
                                elem: Box::new(elem),
                                len: items.len() as u64,
                            },
                            C::Array(items),
                        ));
                    }
                };
                let items = items
                    .iter()
                    .map(|item| self.value(item, Some(&elem)))
                    .collect::<Result<Vec<_>>>()?;
                (
                    Type::Array {
                        elem: Box::new(elem),
                        len: items.len() as u64,
                    },
                    C::Array(items),
                )
            }
            E::Repeat(value, len) => {
                let len = self.checker.length(len)?;
                let value = self.value(value, self.array_hint(expected, len, span)?)?;
                if len > 1 && !self.is_copy(&value.ty) {
                    return Err(invalid(value.span, "repetition requires a Copy element"));
                }
                (
                    Type::Array {
                        elem: Box::new(value.ty.clone()),
                        len,
                    },
                    C::Repeat(Box::new(value), len),
                )
            }
            E::Record {
                constructor,
                fields,
            } => return self.record(constructor, fields, expected, span),
            E::Call(callee, args) => return self.call(callee, args, expected, span, None),
            E::Unary("-", inner)
                if matches!(
                    inner.kind,
                    E::Literal(Literal::Integer { .. } | Literal::Float { .. })
                ) =>
            {
                let E::Literal(lit) = &inner.kind else {
                    unreachable!()
                };
                let (ty, constant) = literal(lit, expected, true, span)?;
                (ty, C::Literal(constant))
            }
            E::Unary("mut", inner) => return self.exclusive_column(inner, expected, span),
            E::Unary("take", inner) => {
                let e = self.expr(inner, expected)?;
                let mut e = self.own(e)?;
                e.span = span;
                return Ok(e);
            }
            E::Unary(op, inner) => {
                let inner = self.expr(inner, expected)?;
                let unary = match *op {
                    "-" if is_number(&inner.ty)
                        && inner.ty.integer_bounds().is_none_or(|(lo, _)| lo < 0) =>
                    {
                        UnaryOp::Negate
                    }
                    "~" if inner.ty.integer_bounds().is_some() => UnaryOp::BitNot,
                    "not" if inner.ty == Type::Bool => UnaryOp::Not,
                    _ => return Err(invalid(span, format!("invalid operand for {op}"))),
                };
                (inner.ty.clone(), C::Unary(unary, Box::new(inner)))
            }
            E::Binary("??", left, right) => {
                let hint = expected.cloned().map(|ty| Type::Option(Box::new(ty)));
                let left = self.sum_value(left, hint.as_ref())?;
                let Type::Option(elem) = &left.ty else {
                    return Err(invalid(left.span, "?? requires Option"));
                };
                let right = self.value(right, Some(elem))?;
                (*elem.clone(), C::Coalesce(Box::new(left), Box::new(right)))
            }
            E::Binary(op, left, right) => {
                let op = binary_op(op, span)?;
                let hint = if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    Some(&Type::Bool)
                } else {
                    expected.filter(|_| !comparison(op))
                };
                let (left, right) =
                    if hint.is_none() && untyped_number(left) && !untyped_number(right) {
                        let right = self.expr(right, None)?;
                        (self.expr(left, Some(&right.ty))?, right)
                    } else {
                        let left = self.expr(left, hint)?;
                        let right = self.expr(right, Some(&left.ty))?;
                        (left, right)
                    };
                let expr = self.build_binary(op, left, right, span)?;
                self.expect(span, &expr.ty, expected)?;
                return Ok(expr);
            }
            E::Range {
                inclusive,
                start,
                end,
            } => {
                let start = start
                    .as_ref()
                    .map(|expr| self.expr(expr, Some(&Type::Int)))
                    .transpose()?
                    .map(Box::new);
                let end = end
                    .as_ref()
                    .map(|expr| self.expr(expr, Some(&Type::Int)))
                    .transpose()?
                    .map(Box::new);
                (
                    Type::Range(Box::new(Type::Int)),
                    C::Range {
                        inclusive: *inclusive,
                        start,
                        end,
                    },
                )
            }
            E::Propagate(inner) => {
                self.ensure_transfer(span)?;
                let value = self.sum_value(inner, None)?;
                let norm_ret = self.normalize(&self.ret);
                let norm_err = self.err.as_ref().map(|e| self.normalize(e));
                let (ty, failure) = match self.normalize(&value.ty) {
                    Type::Result { ok, err } if *err == Type::Never => (*ok, None),
                    Type::Result { ok, err } if norm_err.as_ref() == Some(&*err) => {
                        (*ok, Some(Exit::Fail))
                    }
                    Type::Result { ok, err }
                        if self.err.is_none()
                            && matches!(&norm_ret, Type::Result { err: target, .. } if *target == err) =>
                    {
                        (*ok, Some(Exit::ReturnErr))
                    }
                    Type::Option(elem)
                        if self.err.is_none() && matches!(norm_ret, Type::Option(_)) =>
                    {
                        (*elem, Some(Exit::ReturnNone))
                    }
                    _ => {
                        return Err(invalid(
                            span,
                            "? requires an enclosing compatible Result or Option return",
                        ));
                    }
                };
                if let Some(exit) = failure
                    && self.visit.is_some()
                {
                    let result = self.visit_propagation(span, ty, value, exit)?;
                    self.expect(span, &result.ty, expected)?;
                    return Ok(result);
                }
                (
                    ty,
                    C::Propagate {
                        value: Box::new(value),
                        failure,
                        cleanup: Vec::new(),
                    },
                )
            }
            E::Catch { value, handler } => {
                let value = self.pattern_value(value, None, true)?;
                let Type::Result { ok, err } = self.normalize(&value.ty) else {
                    return Err(invalid(value.span, "catch requires Result"));
                };
                if value.acquisition == Some(Acquisition::MatchRead) && !self.is_copy(&ok) {
                    return Err(Diagnostic::invalid(
                        "V1002",
                        "extracting an affine success payload from a named Result requires take",
                    )
                    .at(value.span));
                }
                let handler = self.arm(handler, &err, Some(&ok), Some(&value))?;
                if !self.irrefutable(&handler.pattern) {
                    return Err(invalid(
                        handler.pattern.span,
                        "catch pattern must cover every error",
                    ));
                }
                (*ok, C::Catch(Box::new(value), Box::new(handler)))
            }
            E::Unsafe(b) => self.unsafe_block(b, expected)?,
            E::Block(b) => {
                let b = self.block(b, expected, true)?;
                (b.ty.clone(), C::Block(b))
            }
            E::If {
                condition,
                body,
                otherwise,
            } => {
                self.scopes.push(BTreeMap::new());
                let condition = if let Condition::Let(pattern, source) = condition.as_ref() {
                    let mut source = source;
                    while let E::Group(inner) = &source.kind {
                        source = inner;
                    }
                    if let E::Call(callee, args) = &source.kind {
                        let projection = ProjectionUse {
                            pattern,
                            body,
                            otherwise: otherwise.as_deref(),
                        };
                        let value = self.call(callee, args, None, source.span, Some(projection))?;
                        if matches!(value.kind, C::WithProjection { .. }) {
                            self.scopes.pop();
                            self.expect(span, &Type::Void, expected)?;
                            return Ok(value);
                        }
                        let value = self.acquire_pattern_value(value, true)?;
                        CheckedCondition::Let(
                            self.pattern_for_value(pattern, &value.ty, &value, false)?,
                            value,
                        )
                    } else {
                        self.condition(condition)?
                    }
                } else {
                    self.condition(condition)?
                };
                let body = self.block(
                    body,
                    if otherwise.is_some() {
                        expected
                    } else {
                        Some(&Type::Void)
                    },
                    true,
                )?;
                self.scopes.pop();
                let fallback = expected.or_else(|| (body.ty != Type::Never).then_some(&body.ty));
                let otherwise = otherwise
                    .as_ref()
                    .map(|expr| self.value(expr, fallback))
                    .transpose()?
                    .map(Box::new);
                let ty = self.join(
                    &body.ty,
                    otherwise.as_ref().map_or(&Type::Void, |e| &e.ty),
                    span,
                )?;
                (ty, C::If(Box::new(condition), body, otherwise, Vec::new()))
            }
            E::Match { scrutinee, arms } => {
                let scrutinee = self.pattern_value(scrutinee, None, true)?;
                let mut ty = Type::Never;
                let mut checked = Vec::new();
                for arm in arms {
                    let arm = self.arm(
                        arm,
                        &scrutinee.ty,
                        expected.or_else(|| (ty != Type::Never).then_some(&ty)),
                        Some(&scrutinee),
                    )?;
                    ty = self.join(&ty, &arm.body.ty, arm.body.span)?;
                    checked.push(arm);
                }
                self.exhaustive(&scrutinee.ty, &checked, span)?;
                (ty, C::Match(Box::new(scrutinee), checked))
            }
            E::Loop { label, head, body } => {
                let id = LoopId(self.next_loop);
                self.next_loop += 1;
                let range = if let LoopHead::For(pattern, source) = head.as_ref() {
                    let (source, written) = argument_intent(source);
                    let (pattern, mutable) = match &pattern.kind {
                        P::Access(ast::Intent::Mut, inner) => (inner.as_ref(), true),
                        P::Access(..) => {
                            return Err(invalid(pattern.span, "invalid for binding intent"));
                        }
                        _ => (pattern, false),
                    };
                    let source = self.expr(source, None)?;
                    if source.ty == Type::Never {
                        return Ok(source);
                    }
                    if !matches!(source.ty, Type::Range(_)) || mutable || written.is_some() {
                        let value = self
                            .traversal(id, label, pattern, mutable, written, source, body, span)?;
                        if expected == Some(&Type::Void) && is_fallible_traversal(&value) {
                            return Err(invalid(span, "fallible traversal result must be used"));
                        }
                        self.expect(span, &value.ty, expected)?;
                        return Ok(value);
                    }
                    Some(source)
                } else {
                    None
                };
                let result = match head.as_ref() {
                    LoopHead::Loop => expected.cloned(),
                    _ => Some(Type::Void),
                };
                self.loops.push(LoopContext {
                    id,
                    label: label.clone(),
                    breaks: false,
                    result,
                });
                self.scopes.push(BTreeMap::new());
                let head = match head.as_ref() {
                    LoopHead::Loop => CheckedLoopHead::Loop,
                    LoopHead::While(condition) => {
                        CheckedLoopHead::While(self.condition(condition)?)
                    }
                    LoopHead::For(pattern, _) => {
                        let range = range.unwrap();
                        let Type::Range(elem) = &range.ty else {
                            return Err(invalid(range.span, "for requires an integer range"));
                        };
                        if matches!(range.kind, C::Range { start: None, .. }) {
                            return Err(invalid(range.span, "for range requires a start"));
                        }
                        let pattern = self.pattern(pattern, elem, false)?;
                        if !self.irrefutable(&pattern) {
                            return Err(invalid(pattern.span, "for pattern must be irrefutable"));
                        }
                        CheckedLoopHead::For(pattern, range)
                    }
                };
                let body = self.block(body, Some(&Type::Void), true)?;
                self.scopes.pop();
                let context = self.loops.pop().unwrap();
                let ty = if matches!(head, CheckedLoopHead::Loop) && !context.breaks {
                    Type::Never
                } else {
                    context.result.unwrap_or(Type::Void)
                };
                (ty, C::Loop(id, Box::new(head), body, Vec::new()))
            }
            E::Transfer { kind, label, value } => {
                return self.transfer(kind, label.as_deref(), value.as_deref(), span);
            }
            _ => return Err(unsupported(span, "expression")),
        };
        self.expect(span, &ty, expected)?;
        Ok(self.node(span, ty, kind))
    }

    fn build_binary(
        &mut self,
        op: BinaryOp,
        left: CheckedExpr,
        right: CheckedExpr,
        span: Span,
    ) -> Result<CheckedExpr> {
        use BinaryOp::*;
        self.expect(span, &right.ty, Some(&left.ty))?;
        let lhs_ty = self.normalize(&left.ty);
        if lhs_ty == Type::Never || right.ty == Type::Never {
            let ty = if matches!(op, And | Or) && lhs_ty != Type::Never {
                Type::Bool
            } else {
                Type::Never
            };
            return Ok(self.node(span, ty, C::Binary(op, Box::new(left), Box::new(right))));
        }
        // Primitive comparisons and operators stay as direct BinaryOp.
        let primitive_cmp = is_number(&lhs_ty) || matches!(lhs_ty, Type::Bool | Type::Str);
        if matches!(op, Eq | Ne) && !primitive_cmp {
            if !lhs_ty.is_equal_in(self.program(), &self.env.generics) {
                return Err(invalid(
                    span,
                    format!(
                        "type {} does not implement Equal",
                        lhs_ty.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
            let eq_call = self.node(
                span,
                Type::Bool,
                C::Call(
                    CallTarget::TraitMethod {
                        trait_id: self.program().builtins.equal_trait,
                        method_index: 0,
                        receiver_ty: lhs_ty,
                        trait_args: Vec::new(),
                        fn_args: Vec::new(),
                    },
                    vec![
                        CheckedArgument {
                            parameter: 0,
                            acquisition: Acquisition::Read,
                            value: left,
                        },
                        CheckedArgument {
                            parameter: 1,
                            acquisition: Acquisition::Read,
                            value: right,
                        },
                    ],
                ),
            );
            return Ok(if op == Ne {
                self.node(span, Type::Bool, C::Unary(UnaryOp::Not, Box::new(eq_call)))
            } else {
                eq_call
            });
        }
        if matches!(op, Lt | Le | Gt | Ge) && !primitive_cmp {
            if !lhs_ty.is_order_in(self.program(), &self.env.generics) {
                return Err(invalid(
                    span,
                    format!(
                        "type {} does not implement Order",
                        lhs_ty.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
            let ordering_enum = self.program().builtins.ordering_enum;
            let ordering_ty = Type::Enum(ordering_enum, Vec::new());
            let cmp_call = self.node(
                span,
                ordering_ty.clone(),
                C::Call(
                    CallTarget::TraitMethod {
                        trait_id: self.program().builtins.order_trait,
                        method_index: 0,
                        receiver_ty: lhs_ty,
                        trait_args: Vec::new(),
                        fn_args: Vec::new(),
                    },
                    vec![
                        CheckedArgument {
                            parameter: 0,
                            acquisition: Acquisition::Read,
                            value: left,
                        },
                        CheckedArgument {
                            parameter: 1,
                            acquisition: Acquisition::Read,
                            value: right,
                        },
                    ],
                ),
            );
            let (less_val, eq_val, greater_val) = match op {
                Lt => (true, false, false),
                Le => (true, true, false),
                Gt => (false, false, true),
                Ge => (false, true, true),
                _ => unreachable!(),
            };
            let arm = |this: &mut Self, idx: usize, val: bool| CheckedArm {
                pattern: CheckedPattern {
                    ty: ordering_ty.clone(),
                    span,
                    kind: Pat::Variant(VariantId::Enum(ordering_enum, idx), Vec::new()),
                },
                guard: None,
                body: this.node(span, Type::Bool, C::Literal(Constant::Bool(val))),
                cleanup: Vec::new(),
            };
            let arms = vec![
                arm(self, 0, less_val),
                arm(self, 1, eq_val),
                arm(self, 2, greater_val),
            ];
            return Ok(self.node(span, Type::Bool, C::Match(Box::new(cmp_call), arms)));
        }

        let ty = self.binary_types(op, &left.ty, &right.ty, span)?;
        Ok(self.node(span, ty, C::Binary(op, Box::new(left), Box::new(right))))
    }

    fn array_hint<'t>(
        &self,
        expected: Option<&'t Type>,
        len: u64,
        span: Span,
    ) -> Result<Option<&'t Type>> {
        match expected {
            Some(Type::Array { len: want, .. }) if *want != len => Err(invalid(
                span,
                format!("expected {want} array elements, found {len}"),
            )),
            Some(Type::Array { elem, .. }) => Ok(Some(elem)),
            _ => Ok(None),
        }
    }

    fn join(&self, left: &Type, right: &Type, span: Span) -> Result<Type> {
        if *left == Type::Never {
            return Ok(right.clone());
        }
        self.expect(span, right, Some(left))?;
        Ok(left.clone())
    }

    fn binary_types(&self, op: BinaryOp, left: &Type, right: &Type, span: Span) -> Result<Type> {
        use BinaryOp::*;
        self.expect(span, right, Some(left))?;
        if *left == Type::Never || *right == Type::Never {
            return Ok(if matches!(op, And | Or) && *left != Type::Never {
                Type::Bool
            } else {
                Type::Never
            });
        }
        let valid = match op {
            Eq | Ne | Lt | Le | Gt | Ge => {
                is_number(left) || matches!(left, Type::Bool | Type::Str)
            }
            Add | Sub | Mul | Div => is_number(left),
            Rem | Shl | Shr | BitAnd | BitOr | BitXor => left.integer_bounds().is_some(),
            And | Or => *left == Type::Bool,
        };
        if !valid {
            return Err(invalid(
                span,
                "operator is not available for this operand type",
            ));
        }
        Ok(if comparison(op) {
            Type::Bool
        } else {
            left.clone()
        })
    }

    fn ensure_transfer(&self, span: Span) -> Result<()> {
        if self.in_defer {
            return Err(invalid(span, "defer cannot transfer control"));
        }
        Ok(())
    }

    fn transfer(
        &mut self,
        kind: &str,
        label: Option<&str>,
        value: Option<&ast::Expr>,
        span: Span,
    ) -> Result<CheckedExpr> {
        self.ensure_transfer(span)?;
        if matches!(kind, "break" | "continue") {
            let index = self
                .loops
                .iter()
                .rposition(|context| label.is_none() || context.label.as_deref() == label)
                .ok_or_else(|| invalid(span, "loop transfer has no matching loop"))?;
            let id = self.loops[index].id;
            if kind == "continue" {
                return Ok(self.route_exit(span, Exit::Continue(id), None));
            }
            let hint = self.loops[index].result.clone();
            let value = value
                .map(|value| self.value(value, hint.as_ref()))
                .transpose()?
                .map(Box::new);
            let ty = value.as_ref().map_or(&Type::Void, |value| &value.ty);
            self.expect(span, ty, hint.as_ref())?;
            if *ty != Type::Never {
                self.loops[index].breaks = true;
                self.loops[index].result = Some(ty.clone());
            }
            return Ok(self.route_exit(span, Exit::Break(id), value));
        }
        let (exit, ty) = match kind {
            "return" => (
                if self.err.is_some() {
                    Exit::ReturnOk
                } else {
                    Exit::Return
                },
                self.ret.clone(),
            ),
            "fail" => (
                Exit::Fail,
                self.err
                    .clone()
                    .ok_or_else(|| invalid(span, "fail requires a written fallible header"))?,
            ),
            _ => unreachable!(),
        };
        if value.is_none() && ty != Type::Void {
            return Err(invalid(span, "transfer requires a value"));
        }
        let hint = self.return_hint(&ty);
        let value = value
            .map(|value| {
                let value = self.value(value, hint.as_ref())?;
                self.infer_hidden(&ty, &value.ty, value.span)?;
                Ok(Box::new(value))
            })
            .transpose()?;
        Ok(self.route_exit(span, exit, value))
    }

    fn yield_place(&mut self, source: &ast::Expr, span: Span) -> Result<CheckedStmt> {
        self.ensure_transfer(span)?;
        let (_, contract) = self
            .accessor
            .clone()
            .ok_or_else(|| invalid(span, "yield requires an accessor"))?;
        let (source, intent) = argument_intent(source);
        if (contract.intent == ProjectionIntent::Mut && intent != Some(ParamIntent::Mut))
            || (contract.intent == ProjectionIntent::Read && intent.is_some())
        {
            return Err(invalid(
                span,
                "yield intent does not match the accessor result",
            ));
        }
        let mut value = self.expr(source, Some(&contract.ty))?;
        let place = value
            .place()
            .filter(|p| p.root == LocalId(0) || self.receiver_projections.contains(&p.root))
            .ok_or_else(|| {
                invalid(
                    value.span,
                    "yield must lend a direct place in the receiver footprint",
                )
            })?;
        if contract.intent == ProjectionIntent::Mut {
            self.writable(place)?;
        }
        value.acquisition = Some(match contract.intent {
            ProjectionIntent::Read => Acquisition::Read,
            ProjectionIntent::Mut => Acquisition::Mut,
        });
        self.yield_sites.insert(value.id, value.span);
        Ok(CheckedStmt::Yield(value))
    }

    fn projection_if(
        &mut self,
        accessor: FnId,
        type_args: Vec<Type>,
        args: Vec<CheckedArgument>,
        span: Span,
        projection: ProjectionUse<'_>,
    ) -> Result<C> {
        let ProjectionUse {
            pattern,
            body,
            otherwise,
        } = projection;
        let contract = self.program().functions[accessor.0]
            .accessor
            .as_ref()
            .unwrap();
        if self.in_defer {
            return Err(unsupported(span, "accessor projections in defer"));
        }
        let receiver = &args[0].value;
        let Some(place) = receiver.place() else {
            return Err(unsupported(
                receiver.span,
                "accessor receivers other than direct places",
            ));
        };
        if self.locals[place.root.0].borrowed
            || place
                .projections
                .iter()
                .any(|p| !matches!(p, Projection::Field(_)))
        {
            return Err(unsupported(
                receiver.span,
                "accessor receivers through aliases or indices",
            ));
        }
        let forwards_receiver = self.accessor.is_some() && place.root == LocalId(0);
        let ty =
            contract
                .ty
                .substitute_and_normalize(self.program(), &self.env.generics, &type_args);
        self.checker.check_view_storage(&ty, &self.env, span)?;
        for arg in &args {
            self.checker
                .check_view_storage(&arg.value.ty, &self.env, arg.value.span)?;
        }
        // A guard lends the storage-eligible payload it protects; its
        // dependency keeps the mutex alive but is not a payload alias.
        if ty.is_view_in(self.program(), &self.env.generics)
            || (receiver.ty.is_view_in(self.program(), &self.env.generics)
                && !matches!(receiver.ty, Type::Sync(SyncKind::MutexGuard, _)))
        {
            return Err(unsupported(
                span,
                "accessors with view-bearing receivers or yielded types",
            ));
        }
        let (pattern, mutable) = match &pattern.kind {
            P::Access(ast::Intent::Mut, inner) => (inner.as_ref(), true),
            _ => (pattern, false),
        };
        let P::Path {
            contextual: false,
            names,
        } = &pattern.kind
        else {
            return Err(unsupported(
                pattern.span,
                "accessor projection patterns other than a single binding",
            ));
        };
        let [name] = names.as_slice() else {
            return Err(unsupported(
                pattern.span,
                "accessor projection patterns other than a single binding",
            ));
        };
        if mutable != (contract.intent == ProjectionIntent::Mut) {
            return Err(invalid(
                pattern.span,
                "projection binding intent does not match the accessor result",
            ));
        }
        if let Some((caller, _)) = self.accessor {
            self.checker
                .accessor_calls
                .entry(caller)
                .or_default()
                .push((accessor, span));
        }
        self.scopes.push(BTreeMap::new());
        let binding = self.local(name, ty, mutable, pattern.span);
        self.locals[binding.0].borrowed = true;
        if forwards_receiver {
            self.receiver_projections.insert(binding);
        }
        let body = self.block(body, Some(&Type::Void), true)?;
        self.receiver_projections.remove(&binding);
        self.scopes.pop();
        let otherwise = otherwise
            .map(|e| self.value(e, Some(&Type::Void)))
            .transpose()?
            .map(Box::new);
        Ok(C::WithProjection {
            accessor,
            type_args,
            args,
            binding,
            body,
            otherwise,
        })
    }

    fn condition(&mut self, condition: &ast::Condition) -> Result<CheckedCondition> {
        Ok(match condition {
            Condition::Value(expr) => CheckedCondition::Value(self.expr(expr, Some(&Type::Bool))?),
            Condition::Let(pattern, expr) => {
                let value = self.pattern_value(expr, None, true)?;
                CheckedCondition::Let(
                    self.pattern_for_value(pattern, &value.ty, &value, false)?,
                    value,
                )
            }
        })
    }

    fn arm(
        &mut self,
        arm: &ast::Arm,
        ty: &Type,
        expected: Option<&Type>,
        source: Option<&CheckedExpr>,
    ) -> Result<CheckedArm> {
        self.scopes.push(BTreeMap::new());
        let start = self.locals.len();
        let pattern = match source {
            Some(source) => self.pattern_for_value(&arm.pattern, ty, source, false)?,
            None => {
                let pattern = self.pattern(&arm.pattern, ty, false)?;
                self.check_drop_pattern(&pattern)?;
                pattern
            }
        };
        let guard_bindings: Vec<_> = (start..self.locals.len())
            .map(LocalId)
            .filter(|id| !self.is_copy(&self.locals[id.0].ty.clone()))
            .collect();
        self.guard_bindings.extend(guard_bindings.iter().copied());
        let guard = arm
            .guard
            .as_ref()
            .map(|expr| self.expr(expr, Some(&Type::Bool)))
            .transpose()?;
        for id in guard_bindings {
            self.guard_bindings.remove(&id);
        }
        let body = self.value(&arm.body, expected)?;
        self.scopes.pop();
        Ok(CheckedArm {
            pattern,
            guard,
            body,
            cleanup: Vec::new(),
        })
    }

    fn project(
        &mut self,
        base: CheckedExpr,
        projection: Projection,
        ty: Type,
        span: Span,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        self.expect(span, &ty, expected)?;
        // A PoolView field is reached through the view's pointer, not a
        // subplace of its local descriptor.
        let indirect = matches!(base.ty, Type::Pool(PoolKind::PoolView, _));
        let kind = match base {
            CheckedExpr {
                kind: C::Place(mut place),
                acquisition: None,
                ..
            } if !indirect => {
                place.span = span;
                place.ty = ty.clone();
                place.projections.push(projection);
                C::Place(place)
            }
            base => C::Project(Box::new(base), projection),
        };
        Ok(self.node(span, ty, kind))
    }

    fn writable(&self, place: &CheckedPlace) -> Result<()> {
        let local = &self.locals[place.root.0];
        let mut ty = local.ty.clone();
        let mut writable = local.mutable;
        for part in &place.projections {
            ty = match (part, self.normalize(&ty)) {
                (Projection::BoxPayload, Type::Box(elem)) => *elem,
                (Projection::Index(_), Type::Span(elem)) => {
                    writable = false;
                    *elem
                }
                (
                    Projection::Index(_),
                    Type::MutSpan(elem) | Type::Array { elem, .. } | Type::List(elem),
                ) => *elem,
                (Projection::Field(i), ty) => {
                    ty.project_field(self.program(), &self.env.generics, *i)
                }
                (Projection::Column(_, ty), Type::Table(..)) => {
                    writable &= matches!(ty, Type::MutSpan(_));
                    ty.clone()
                }
                _ => unreachable!("checked projection"),
            };
        }
        if writable {
            return Ok(());
        }
        let mut error =
            Diagnostic::invalid("V1003", "cannot mutate an immutable place").at(place.span);
        error
            .related
            .push((local.span, "binding declared here".into()));
        Err(error)
    }
}

fn untyped_number(expr: &ast::Expr) -> bool {
    match &expr.kind {
        E::Group(expr) | E::Unary("-", expr) => untyped_number(expr),
        E::Literal(Literal::Integer { suffix: None, .. } | Literal::Float { suffix: None, .. }) => {
            true
        }
        _ => false,
    }
}

/// Convert an expression parsed inside brackets `f[T, U]` into an `ast::Type`.
fn expr_to_ast_type(expr: &ast::Expr) -> Result<ast::Type> {
    let span = expr.span;
    let kind = match &expr.kind {
        E::Group(inner) => return expr_to_ast_type(inner),
        E::Name(name) if name == "void" => TypeKind::Void,
        E::Name(name) if name == "never" => TypeKind::Never,
        E::Name(name) => TypeKind::Path(vec![ast::TypeSegment {
            name: name.clone(),
            arguments: Vec::new(),
        }]),
        E::Field(base, name) => {
            let mut segs = match expr_to_ast_type(base)?.kind {
                TypeKind::Path(segs) => segs,
                _ => return Err(invalid(span, "expected a type path")),
            };
            segs.push(ast::TypeSegment {
                name: name.clone(),
                arguments: Vec::new(),
            });
            TypeKind::Path(segs)
        }
        E::Index(base, args) => {
            let mut segs = match expr_to_ast_type(base)?.kind {
                TypeKind::Path(segs) => segs,
                _ => return Err(invalid(span, "expected a type name")),
            };
            let converted = args
                .iter()
                .map(|a| {
                    if matches!(a.kind, E::Literal(_)) {
                        Ok(TypeArgument::Constant(a.clone()))
                    } else {
                        Ok(TypeArgument::Type(expr_to_ast_type(a)?))
                    }
                })
                .collect::<Result<Vec<_>>>()?;
            segs.last_mut().unwrap().arguments = converted;
            TypeKind::Path(segs)
        }
        E::Specialize(base, args) => {
            let mut segs = match expr_to_ast_type(base)?.kind {
                TypeKind::Path(segs) => segs,
                _ => return Err(invalid(span, "expected a type name")),
            };
            segs.last_mut().unwrap().arguments = args.clone();
            TypeKind::Path(segs)
        }
        E::Tuple(items) => {
            if items.is_empty() {
                TypeKind::Void
            } else {
                TypeKind::Tuple(
                    items
                        .iter()
                        .map(expr_to_ast_type)
                        .collect::<Result<Vec<_>>>()?,
                )
            }
        }
        E::Propagate(inner) => TypeKind::Option(Box::new(expr_to_ast_type(inner)?)),
        _ => return Err(invalid(span, "expected a type argument")),
    };
    Ok(ast::Type { span, kind })
}

impl Body<'_, '_> {
    fn resolve_explicit_type_args(
        &mut self,
        args: &[ast::TypeArgument],
        pointee: bool,
    ) -> Result<Vec<Type>> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            match arg {
                ast::TypeArgument::Type(ty) if pointee => {
                    out.push(self.checker.raw_pointee(ty, &mut self.env)?)
                }
                ast::TypeArgument::Type(ty) => out.push(self.ty(ty)?),
                _ => {
                    return Err(invalid(
                        Span {
                            file: FileId(0),
                            start: 0,
                            end: 0,
                        },
                        "expected a type argument",
                    ));
                }
            }
        }
        Ok(out)
    }

    fn resolve_expr_type_args(&mut self, args: &[ast::Expr], pointee: bool) -> Result<Vec<Type>> {
        let mut out = Vec::with_capacity(args.len());
        for arg in args {
            let ast_ty = expr_to_ast_type(arg)?;
            out.push(if pointee {
                self.checker.raw_pointee(&ast_ty, &mut self.env)?
            } else {
                self.ty(&ast_ty)?
            });
        }
        Ok(out)
    }

    /// Parse a nominal head expression such as `Foo`, `Foo[int]`, `Self`, or `mod.Foo[int]`.
    /// Returns the declaration and written type arguments for a type or trait head.
    fn type_head_expr(
        &mut self,
        expr: &ast::Expr,
    ) -> Result<Option<(Declaration, Option<Vec<Type>>)>> {
        if let E::Name(name) = &expr.kind
            && name == "Self"
            && self.find_local("Self").is_none()
            && let Some(self_ty) = &self.env.self_ty
        {
            return Ok(match self_ty.clone() {
                Type::Struct(id, args) => Some((Declaration::Struct(id), Some(args))),
                Type::Enum(id, args) => Some((Declaration::Enum(id), Some(args))),
                _ => None,
            });
        }
        let is_type_head = |decl| {
            matches!(
                decl,
                Declaration::Struct(_)
                    | Declaration::Enum(_)
                    | Declaration::Trait(_)
                    | Declaration::Map
                    | Declaration::List
                    | Declaration::Box
                    | Declaration::Arena
                    | Declaration::ArenaVal
                    | Declaration::File
                    | Declaration::Text(_)
                    | Declaration::Table(_)
                    | Declaration::Pool(_)
                    | Declaration::Sync(_)
                    | Declaration::RawPtr(_)
                    | Declaration::RawSpan(_)
                    | Declaration::CInteger(_)
            )
        };
        match &expr.kind {
            E::Specialize(inner, raw_args) => {
                if let Some(decl) = self.lookup_decl(inner)?.filter(|&decl| is_type_head(decl)) {
                    let args = self.resolve_explicit_type_args(
                        raw_args,
                        matches!(decl, Declaration::RawPtr(_)),
                    )?;
                    return Ok(Some((decl, Some(args))));
                }
            }
            E::Index(inner, raw_args) => {
                if let Some(decl) = self.lookup_decl(inner)?.filter(|&decl| is_type_head(decl)) {
                    let args = self
                        .resolve_expr_type_args(raw_args, matches!(decl, Declaration::RawPtr(_)))?;
                    return Ok(Some((decl, Some(args))));
                }
            }
            _ => {
                if let Some(decl) = self.lookup_decl(expr)?.filter(|&decl| is_type_head(decl)) {
                    return Ok(Some((decl, None)));
                }
            }
        }
        Ok(None)
    }

    fn enum_head_expr(&mut self, expr: &ast::Expr) -> Result<Option<(EnumId, Option<Vec<Type>>)>> {
        Ok(match self.type_head_expr(expr)? {
            Some((Declaration::Enum(id), args)) => Some((id, args)),
            _ => None,
        })
    }

    fn nominal_expr(&mut self, expr: &ast::Expr) -> Result<Option<Type>> {
        match self.type_head_expr(expr)? {
            Some((Declaration::Struct(id), explicit)) => {
                let arity = self.program().structs[id.0].generics.params.len();
                let args = match explicit {
                    Some(args) => {
                        if args.len() != arity {
                            return Err(invalid(expr.span, "incorrect number of type arguments"));
                        }
                        self.checker
                            .check_nominal_struct_instantiation(id, &args, &self.env, expr.span)?;
                        args
                    }
                    None if arity == 0 => Vec::new(),
                    None => return Ok(None),
                };
                Ok(Some(Type::Struct(id, args)))
            }
            Some((Declaration::Enum(id), explicit)) => {
                let arity = self.program().enums[id.0].generics.params.len();
                let args = match explicit {
                    Some(args) => {
                        if args.len() != arity {
                            return Err(invalid(expr.span, "incorrect number of type arguments"));
                        }
                        self.checker
                            .check_nominal_enum_instantiation(id, &args, &self.env, expr.span)?;
                        args
                    }
                    None if arity == 0 => Vec::new(),
                    None => return Ok(None),
                };
                Ok(Some(Type::Enum(id, args)))
            }
            _ => Ok(None),
        }
    }

    fn named(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<CheckedExpr> {
        if let Some(Binding::Declaration(id)) = self.lookup(expr)?
            && let Declaration::Const(id) = self.checker.declarations[&id]
        {
            let ty = self.program().consts[id.0].ty.clone();
            self.expect(expr.span, &ty, expected)?;
            return Ok(self.node(expr.span, ty, C::Const(id)));
        }
        if let Some(Declaration::Function(id)) = self.lookup_decl(expr)? {
            let f = &self.program().functions[id.0];
            if !f.generics.is_empty()
                || f.is_builtin
                || f.params.iter().any(|p| matches!(p.ty, Type::Callable(_)))
            {
                return Err(unsupported(
                    expr.span,
                    "generic, builtin or callback-taking function values",
                ));
            }
            if !f.from_params.is_empty() {
                return Err(invalid(
                    expr.span,
                    "function value would erase a return backing dependency",
                ));
            }
            let signature = super::ffi::function_signature(f);
            let (ty, kind) = if matches!(expected, Some(Type::Callable(_))) {
                (
                    Type::Closure(Box::new(ClosureShape {
                        function: id,
                        type_args: vec![],
                        signature,
                        fields: vec![],
                    })),
                    C::Closure(vec![]),
                )
            } else {
                (
                    Type::FnPointer(Box::new(signature)),
                    C::FunctionAddress(id, vec![]),
                )
            };
            self.expect(expr.span, &ty, expected)?;
            return Ok(self.node(expr.span, ty, kind));
        }
        if matches!(&expr.kind, E::Case(_) | E::Name(_)) {
            return self.construct_variant(expr, Vec::new(), expected);
        }
        Err(invalid(expr.span, "expected a value"))
    }

    fn field(&self, ty: &Type, name: &str, span: Span) -> Result<(usize, Type)> {
        match self.normalize(ty) {
            Type::ArenaVal(elem) | Type::Pool(PoolKind::PoolView, elem) => {
                self.field(&elem, name, span)
            }
            Type::Struct(id, args) => {
                let s = &self.program().structs[id.0];
                let (index, field) = self.visible_field(&s.fields, s.span, name, span)?;
                let field_ty =
                    field
                        .ty
                        .substitute_and_normalize(self.program(), &self.env.generics, &args);
                Ok((index, field_ty))
            }
            Type::Tuple(types) => {
                let index = name
                    .parse::<usize>()
                    .ok()
                    .filter(|i| *i < types.len())
                    .ok_or_else(|| invalid(span, "unknown tuple field"))?;
                Ok((index, types[index].clone()))
            }
            _ => Err(invalid(span, "type has no fields")),
        }
    }

    fn visible_field<'t>(
        &self,
        fields: &'t [CheckedField],
        owner: Span,
        name: &str,
        span: Span,
    ) -> Result<(usize, &'t CheckedField)> {
        let (index, field) = fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name == name)
            .ok_or_else(|| invalid(span, format!("unknown field {name}")))?;
        if !field.is_pub && self.checker.module(owner.file) != self.checker.module(span.file) {
            return Err(invalid(span, format!("field {name} is private")));
        }
        Ok((index, field))
    }

    fn record(
        &mut self,
        constructor: &ast::Expr,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        if let Some((Declaration::Struct(id), explicit)) = self.type_head_expr(constructor)? {
            let s = self.program().structs[id.0].clone();
            let arity = s.generics.params.len();
            let mut solved: Vec<Option<Type>> = vec![None; arity];
            if let Some(explicit_args) = explicit {
                if explicit_args.len() != arity {
                    return Err(invalid(
                        constructor.span,
                        format!("{} expects {arity} type arguments", s.name),
                    ));
                }
                for (slot, ty) in solved.iter_mut().zip(explicit_args) {
                    *slot = Some(ty);
                }
            } else if let Some(Type::Struct(eid, eargs)) = expected.map(|t| self.normalize(t))
                && eid == id
                && eargs.len() == arity
            {
                for (slot, ty) in solved.iter_mut().zip(eargs) {
                    *slot = Some(ty);
                }
            }
            let values = self.record_values_inferred(&s.fields, s.span, args, &mut solved, span)?;
            let final_args: Vec<Type> = solved
                .into_iter()
                .enumerate()
                .map(|(i, opt)| {
                    opt.ok_or_else(|| {
                        invalid(
                            span,
                            format!(
                                "cannot infer type argument for {} in {}",
                                s.generics.params[i].name, s.name
                            ),
                        )
                    })
                })
                .collect::<Result<_>>()?;
            self.checker
                .check_nominal_struct_instantiation(id, &final_args, &self.env, span)?;
            for (index, val) in &values {
                let want = s.fields[*index].ty.substitute_and_normalize(
                    self.program(),
                    &self.env.generics,
                    &final_args,
                );
                self.expect(val.span, &val.ty, Some(&want))?;
            }
            let ty = Type::Struct(id, final_args);
            self.expect(span, &ty, expected)?;
            return Ok(self.node(span, ty, C::Record(id, values)));
        }
        let (ty, id, payload, owner) = self.variant_expr(constructor, expected)?;
        let VariantPayload::Record(fields) = payload else {
            return Err(invalid(span, "constructor does not have record fields"));
        };
        let mut none_solved = Vec::new();
        let values = self.record_values_inferred(&fields, owner, args, &mut none_solved, span)?;
        self.expect(span, &ty, expected)?;
        Ok(self.node(span, ty, C::Variant(id, values)))
    }

    fn record_values_inferred(
        &mut self,
        fields: &[CheckedField],
        owner: Span,
        args: &[ast::Argument],
        solved: &mut [Option<Type>],
        span: Span,
    ) -> Result<Vec<(usize, CheckedExpr)>> {
        let mut seen = BTreeSet::new();
        let mut values = Vec::new();
        for arg in args {
            let name = arg.name.as_deref().unwrap();
            let (index, field) = self.visible_field(fields, owner, name, arg.value.span)?;
            if !seen.insert(index) {
                return Err(invalid(arg.value.span, format!("duplicate field {name}")));
            }
            let hint = partial_subst(&field.ty, solved);
            let value = self.value(&arg.value, hint.as_ref())?;
            let norm_val = self.normalize(&value.ty);
            if !solved.is_empty() && !unify_pattern(&field.ty, &norm_val, solved) {
                // Error will be reported by final field expectation check.
            }
            values.push((index, value));
        }
        if fields.len() != values.len() {
            return Err(invalid(span, "record literal must initialize every field"));
        }
        Ok(values)
    }

    fn variant_expr(
        &mut self,
        expr: &ast::Expr,
        expected: Option<&Type>,
    ) -> Result<(Type, VariantId, VariantPayload, Span)> {
        match &expr.kind {
            E::Case(name) => self.variant(expected, name, expr.span),
            E::Name(name) if self.lookup(expr)?.is_none() => {
                self.variant(expected, name, expr.span)
            }
            E::Field(base, name) => {
                if let Some((enum_id, explicit)) = self.enum_head_expr(base)? {
                    let e = self.program().enums[enum_id.0].clone();
                    let arity = e.generics.params.len();
                    let args = if let Some(explicit) = explicit {
                        if explicit.len() != arity {
                            return Err(invalid(base.span, "incorrect number of type arguments"));
                        }
                        self.checker.check_nominal_enum_instantiation(
                            enum_id, &explicit, &self.env, base.span,
                        )?;
                        explicit
                    } else if arity == 0 {
                        Vec::new()
                    } else if let Some(Type::Enum(eid, eargs)) = expected.map(|t| self.normalize(t))
                        && eid == enum_id
                        && eargs.len() == arity
                    {
                        eargs
                    } else {
                        return Err(invalid(
                            expr.span,
                            format!("{} requires explicit or contextual type arguments", e.name),
                        ));
                    };
                    let ty = Type::Enum(enum_id, args);
                    return self.variant(Some(&ty), name, expr.span);
                }
                let ty = self.nominal_expr(base)?;
                self.variant(ty.as_ref(), name, expr.span)
            }
            _ => Err(invalid(expr.span, "expected a variant constructor")),
        }
    }

    fn variant(
        &self,
        ty: Option<&Type>,
        name: &str,
        span: Span,
    ) -> Result<(Type, VariantId, VariantPayload, Span)> {
        let ty = ty.map(|t| self.normalize(t)).ok_or_else(|| {
            invalid(
                span,
                format!("{name} requires a contextual enum or wrapper type"),
            )
        })?;
        let tuple = |ty: &Type| VariantPayload::Tuple(vec![ty.clone()]);
        let (id, payload, owner) = match (&ty, name) {
            (Type::Enum(id, args), _) => {
                let e = &self.program().enums[id.0];
                let (index, variant) = e
                    .variants
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v.name == name)
                    .ok_or_else(|| invalid(span, format!("unknown enum variant {name}")))?;
                let payload =
                    substitute_payload(self.program(), &self.env.generics, &variant.payload, args);
                (VariantId::Enum(*id, index), payload, e.span)
            }
            (Type::Option(_), "None") => (VariantId::None, VariantPayload::Unit, span),
            (Type::Option(elem), "Some") => (VariantId::Some, tuple(elem), span),
            (Type::Result { ok, .. }, "Ok") => (VariantId::Ok, tuple(ok), span),
            (Type::Result { err, .. }, "Err") => (VariantId::Err, tuple(err), span),
            _ => {
                return Err(invalid(
                    span,
                    format!(
                        "invalid variant {name} for {}",
                        ty.display_in(self.program(), &self.env.generics)
                    ),
                ));
            }
        };
        Ok((ty, id, payload, owner))
    }

    fn construct_variant(
        &mut self,
        constructor: &ast::Expr,
        args: Vec<&ast::Expr>,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let span = constructor
            .span
            .join(args.last().map_or(constructor.span, |arg| arg.span));
        // Some carries enough information to infer its wrapper without context.
        if expected.is_none()
            && matches!(&constructor.kind, E::Name(name) | E::Case(name) if name == "Some")
            && let [source] = args.as_slice()
        {
            let value = self.value(source, None)?;
            return Ok(self.node(
                span,
                Type::Option(Box::new(value.ty.clone())),
                C::Variant(VariantId::Some, vec![(0, value)]),
            ));
        }
        // Generic enum variant constructor with inference from payload args: e.g. `DeliveryError.Sink(err)`
        if let E::Field(base, name) = &constructor.kind
            && let Some((enum_id, None)) = self.enum_head_expr(base)?
            && !self.program().enums[enum_id.0].generics.params.is_empty()
            && !matches!(expected.map(|t| self.normalize(t)), Some(Type::Enum(eid, _)) if eid == enum_id)
        {
            let e = self.program().enums[enum_id.0].clone();
            let (vidx, variant) = e
                .variants
                .iter()
                .enumerate()
                .find(|(_, v)| v.name == *name)
                .ok_or_else(|| invalid(constructor.span, format!("unknown enum variant {name}")))?;
            let VariantPayload::Tuple(raw_types) = &variant.payload else {
                return Err(invalid(
                    span,
                    "variant requires explicit type arguments or record fields",
                ));
            };
            if args.len() != raw_types.len() {
                return Err(invalid(span, "incorrect variant arity"));
            }
            let mut solved = vec![None; e.generics.params.len()];
            let mut values = Vec::with_capacity(args.len());
            for (i, (arg, raw_ty)) in args.iter().zip(raw_types).enumerate() {
                let hint = partial_subst(raw_ty, &solved);
                let val = self.value(arg, hint.as_ref())?;
                let norm = self.normalize(&val.ty);
                unify_pattern(raw_ty, &norm, &mut solved);
                values.push((i, val));
            }
            let final_args: Vec<Type> = solved
                .into_iter()
                .enumerate()
                .map(|(i, opt)| {
                    opt.ok_or_else(|| {
                        invalid(
                            span,
                            format!(
                                "cannot infer type argument for {} in {}",
                                e.generics.params[i].name, e.name
                            ),
                        )
                    })
                })
                .collect::<Result<_>>()?;
            self.checker
                .check_nominal_enum_instantiation(enum_id, &final_args, &self.env, span)?;
            for ((_, val), raw_ty) in values.iter().zip(raw_types) {
                let want = raw_ty.substitute_and_normalize(
                    self.program(),
                    &self.env.generics,
                    &final_args,
                );
                self.expect(val.span, &val.ty, Some(&want))?;
            }
            let ty = Type::Enum(enum_id, final_args);
            self.expect(span, &ty, expected)?;
            return Ok(self.node(span, ty, C::Variant(VariantId::Enum(enum_id, vidx), values)));
        }
        let (ty, id, payload, _) = self.variant_expr(constructor, expected)?;
        self.expect(span, &ty, expected)?;
        let types = match payload {
            VariantPayload::Unit => Vec::new(),
            VariantPayload::Tuple(types) => types,
            VariantPayload::Record(_) => {
                return Err(invalid(span, "variant requires named fields"));
            }
        };
        if args.len() != types.len() {
            return Err(invalid(span, "incorrect variant arity"));
        }
        let values = args
            .into_iter()
            .zip(&types)
            .enumerate()
            .map(|(i, (arg, ty))| Ok((i, self.value(arg, Some(ty))?)))
            .collect::<Result<_>>()?;
        Ok(self.node(span, ty, C::Variant(id, values)))
    }

    fn check_callable_access(&self, value: &CheckedExpr, acquisition: Acquisition) -> Result<()> {
        match acquisition {
            Acquisition::Move => {
                if projects_through_span(value)
                    || value
                        .place()
                        .is_some_and(|p| self.guard_bindings.contains(&p.root))
                {
                    return Err(Diagnostic::invalid("V1002", "cannot consume a callable through an indexed span or a guarded pattern binding").at(value.span));
                }
                self.check_project_move(value)?;
            }
            Acquisition::Mut => {
                let place = value.place().ok_or_else(|| {
                    invalid(
                        value.span,
                        "mutable owned invocation requires writable callable storage",
                    )
                })?;
                self.writable(place)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn invoke(
        &mut self,
        callee: CheckedExpr,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let signature = self
            .callable_signature(&callee.ty)
            .ok_or_else(|| invalid(callee.span, "value is not callable"))?;
        self.require_callable_unsafe(signature.abi, span)?;
        if args.len() != signature.params.len() {
            return Err(invalid(span, "incorrect number of callable arguments"));
        }
        let acquisition = match &callee.ty {
            Type::FnPointer(_) => Acquisition::Copy,
            _ if signature.mode == CallableMode::Once => Acquisition::Move,
            _ if signature.owned && signature.mode == CallableMode::Mut => Acquisition::Mut,
            _ => Acquisition::Read,
        };
        self.check_callable_access(&callee, acquisition)?;
        let args = args
            .iter()
            .zip(&signature.params)
            .enumerate()
            .map(|(index, (arg, (intent, ty)))| {
                if arg.name.is_some() {
                    return Err(invalid(arg.value.span, "callable arguments are positional"));
                }
                self.argument(&arg.value, index, *intent, Some(ty))
            })
            .collect::<Result<_>>()?;
        self.expect(span, &signature.result, expected)?;
        Ok(self.node(
            span,
            signature.result.clone(),
            C::Call(
                CallTarget::Callable {
                    callee: Box::new(callee),
                    acquisition,
                    signature,
                    direct: None,
                },
                args,
            ),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn closure(
        &mut self,
        span: Span,
        mode: Option<&str>,
        parameters: &[ast::ClosureParam],
        result: Option<&ast::Type>,
        source: &ast::Expr,
        expected: Option<&Type>,
        parameter_hint: Option<&[(ParamIntent, Type)]>,
        task_registrar: Option<LocalId>,
    ) -> Result<CheckedExpr> {
        let hint = expected.and_then(callable_signature);
        let parameter_hint = hint.map(|sig| sig.params.as_slice()).or(parameter_hint);
        let owned = matches!(mode, Some("own" | "own mut" | "own once"));
        let mode = if task_registrar.is_some() {
            CallableMode::Once
        } else {
            match mode {
                Some("once" | "own once") => CallableMode::Once,
                Some("mut" | "own mut") => CallableMode::Mut,
                None | Some("own") => CallableMode::Serial,
                _ => return Err(unsupported(span, "closure mode")),
            }
        };
        if parameter_hint.is_some_and(|params| params.len() != parameters.len()) {
            return Err(invalid(
                span,
                "closure parameter count does not match its context",
            ));
        }
        let (ret_hint, err) = if result.is_some() {
            let (ret, err) = self.checker.result_in(result, &mut self.env)?;
            (Some(ret), err)
        } else {
            (hint.map(|h| h.result.clone()), None)
        };
        let outer_count = self.locals.len();
        let mut child = Body {
            checker: self.checker,
            env: self.env.clone(),
            ret: ret_hint.clone().unwrap_or(Type::Void),
            defining_opaque: None,
            err: err.clone(),
            locals: self.locals.clone(),
            scopes: self.scopes.clone(),
            loops: Vec::new(),
            next_loop: 0,
            next_defer: 0,
            in_defer: false,
            in_unsafe: self.in_unsafe,
            accessor: None,
            yield_sites: BTreeMap::new(),
            receiver_projections: BTreeSet::new(),
            guard_bindings: self.guard_bindings.clone(),
            outer_count: Some(outer_count),
            visit: None,
            visit_places: self.visit_places.clone(),
        };
        if owned {
            // A copied or moved capture occupies new storage. Whether that
            // storage may be updated depends on the invocation mode.
            for local in &mut child.locals {
                local.mutable = true;
            }
        }
        child.scopes.push(BTreeMap::new());
        let mut explicit = Vec::new();
        for (i, p) in parameters.iter().enumerate() {
            if child.scopes.last().unwrap().contains_key(&p.name) {
                return Err(invalid(span, "duplicate closure parameter"));
            }
            let contextual = parameter_hint.map(|params| &params[i]);
            let intent = p.intent.map_or_else(
                || contextual.map_or(ParamIntent::Read, |(intent, _)| *intent),
                |intent| param_intent(Some(intent)),
            );
            let ty = match &p.ty {
                Some(ty) => child.ty(ty)?,
                None => contextual.map(|(_, ty)| ty.clone()).ok_or_else(|| {
                    invalid(
                        span,
                        "closure parameter needs a type or a contextual signature",
                    )
                })?,
            };
            let local = child.local(&p.name, ty.clone(), intent != ParamIntent::Read, span);
            explicit.push(CheckedParam {
                local,
                name: p.name.clone(),
                intent,
                regions: Vec::new(),
                ty,
                span,
            });
        }
        let body = if let E::Block(block) = &source.kind {
            child.block(block, ret_hint.as_ref(), true)?
        } else {
            let value = child.value(source, ret_hint.as_ref())?;
            let mut body = empty_block(source.span);
            body.ty = value.ty.clone();
            body.tail = Some(Box::new(value));
            body
        };
        let ret = ret_hint.unwrap_or_else(|| body.ty.clone());
        child.finish_closure(
            span,
            source.span,
            expected,
            explicit,
            body,
            ret,
            err,
            mode,
            owned,
            task_registrar,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_closure(
        &mut self,
        span: Span,
        body_span: Span,
        expected: Option<&Type>,
        explicit: Vec<CheckedParam>,
        mut body: CheckedBlock,
        ret: Type,
        err: Option<Type>,
        mode: CallableMode,
        owned: bool,
        task_registrar: Option<LocalId>,
    ) -> Result<CheckedExpr> {
        let task = task_registrar.is_some();
        let child = self;
        let outer_count = child.outer_count.unwrap();
        let pending: BTreeSet<_> = child
            .visit
            .iter()
            .flat_map(|v| v.pending.iter().map(|p| p.slot))
            .collect();
        if !task && (ret.has_generic() || err.as_ref().is_some_and(Type::has_generic)) {
            return Err(unsupported(
                span,
                "closure result with unresolved view dependencies",
            ));
        }
        let signature = CallableSignature {
            abi: CallableAbi::Native,
            owned,
            mode,
            params: explicit.iter().map(|p| (p.intent, p.ty.clone())).collect(),
            result: err
                .as_ref()
                .map_or_else(|| ret.clone(), |err| Type::result(ret.clone(), err.clone())),
        };
        let mut params = Vec::new();
        let mut sources = Vec::new();
        let mut once_captures = Vec::new();
        let mut return_captures = Vec::new();
        let mut task_inputs = task.then(|| ownership::TaskInputs {
            registrar: None,
            borrowed: BTreeSet::new(),
        });
        let mut bindings = BTreeMap::new();
        for (capture, profile) in ownership::captures(
            child.program(),
            &child.env.generics,
            &child.locals,
            &body,
            |local| local.0 < outer_count || pending.contains(&local),
        ) {
            let (intent, site, accesses) = profile.finish(&capture);
            let root = capture.root;
            let original = child.locals[root.0].clone();
            let ty = capture.fields.iter().fold(original.ty, |ty, index| {
                ty.project_field(child.program(), &child.env.generics, *index)
            });
            if matches!(expected, Some(Type::FnPointer(_))) {
                return Err(invalid(
                    site,
                    "a native function pointer requires a capture-free closure",
                ));
            }
            if is_scoped_callable(&ty) {
                if task {
                    return Err(invalid(
                        site,
                        "scoped callable cannot outlive the call that accepts it in a spawned task",
                    ));
                }
                if owned {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "owned closure cannot capture a scoped callable",
                    )
                    .at(site));
                }
                if intent == ParamIntent::Take {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "cannot consume a scoped callable captured from an outer scope",
                    )
                    .at(site));
                }
            }
            if intent == ParamIntent::Take && mode != CallableMode::Once {
                return Err(Diagnostic::invalid(
                    "V1002",
                    "moving a capture requires a once closure",
                )
                .at(site));
            }
            if owned && mode == CallableMode::Serial && intent == ParamIntent::Mut {
                return Err(invalid(
                    site,
                    "mutating an owned capture requires an own mut or own once closure",
                ));
            }
            if !task
                && ty.has_generic()
                && (owned || (child.visit.is_none() && intent != ParamIntent::Read))
            {
                return Err(unsupported(
                    site,
                    "capture with unresolved view dependencies",
                ));
            }
            let formation = if owned || intent == ParamIntent::Take {
                if child.is_copy(&ty) {
                    Acquisition::Copy
                } else {
                    Acquisition::Move
                }
            } else if intent == ParamIntent::Mut {
                Acquisition::Mut
            } else {
                Acquisition::Read
            };
            if task {
                child.check_task_capture(
                    &ty,
                    formation,
                    if owned { &[] } else { &accesses },
                    site,
                )?;
                if ty != Type::Scope
                    && (matches!(formation, Acquisition::Read | Acquisition::Mut)
                        || ty.may_carry_view(child.program(), &child.env.generics))
                {
                    return_captures.push(params.len());
                }
            }
            if child.guard_bindings.contains(&root)
                && matches!(formation, Acquisition::Move | Acquisition::Mut)
            {
                return Err(invalid(
                    site,
                    "match guard cannot move or mutate a captured pattern binding",
                ));
            }
            let local = LocalId(child.locals.len());
            if let Some(inputs) = &mut task_inputs
                && matches!(formation, Acquisition::Read | Acquisition::Mut)
            {
                inputs.borrowed.insert(local);
                if Some(root) == task_registrar && ty == Type::Scope {
                    inputs.registrar = Some(local);
                }
            }
            if mode == CallableMode::Once && formation == Acquisition::Move {
                once_captures.push(local);
            }
            child.locals.push(CheckedLocal {
                name: original.name.clone(),
                ty: ty.clone(),
                mutable: intent != ParamIntent::Read,
                borrowed: false,
                span: site,
            });
            params.push(CheckedParam {
                local,
                name: original.name.clone(),
                intent,
                regions: Vec::new(),
                ty: ty.clone(),
                span: site,
            });
            sources.push((
                original.name,
                intent,
                formation,
                if owned { Vec::new() } else { accesses },
                CheckedPlace {
                    root,
                    projections: capture
                        .fields
                        .iter()
                        .map(|i| Projection::Field(*i))
                        .collect(),
                    ty,
                    span: site,
                },
            ));
            bindings.insert(capture, local);
        }
        params.extend(explicit);
        let exit = if err.is_some() {
            Exit::ReturnOk
        } else {
            Exit::Return
        };
        let returned = ownership::check(
            &mut child.checker.checked,
            &child.env.generics,
            &params,
            &child.locals,
            &return_captures,
            &mut body,
            exit,
            &bindings,
            &once_captures,
            task_inputs,
        )?;
        // Keep resolved LocalIds stable. Outer storage is represented only by
        // the capture parameters, never by an implicit copy of the old locals.
        for (i, local) in child.locals.iter_mut().enumerate() {
            if i < outer_count || pending.contains(&LocalId(i)) {
                local.ty = Type::Void;
                local.borrowed = false;
            }
        }
        let fun = FnId(child.checker.checked.functions.len());
        let generics = child.env.generics.clone();
        let type_args = (0..generics.params.len())
            .map(Type::Param)
            .collect::<Vec<_>>();
        child.checker.checked.functions.push(CheckedFunction {
            name: format!("closure@{}", span.start),
            inherent_on: None,
            accessor: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: false,
            generics,
            params,
            return_ty: ret,
            result_header_err: err,
            from_params: returned.into_iter().collect(),
            locals: std::mem::take(&mut child.locals),
            body,
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures,
            span: body_span,
        });
        if matches!(expected, Some(Type::FnPointer(_))) {
            let ty = Type::FnPointer(Box::new(CallableSignature {
                owned: false,
                mode: CallableMode::Serial,
                ..signature
            }));
            child.expect(span, &ty, expected)?;
            return Ok(child.node(span, ty, C::FunctionAddress(fun, type_args)));
        }
        let captures: Vec<_> = sources
            .into_iter()
            .map(|(name, intent, formation, accesses, place)| {
                let value = child.node(place.span, place.ty.clone(), C::Place(place));
                Capture {
                    name,
                    intent,
                    formation,
                    value,
                    accesses,
                }
            })
            .collect();
        let fields = captures
            .iter()
            .map(|c| (c.formation, c.value.ty.clone()))
            .collect();
        let ty = Type::Closure(Box::new(ClosureShape {
            function: fun,
            type_args,
            signature,
            fields,
        }));
        child.expect(span, &ty, expected)?;
        Ok(child.node(span, ty, C::Closure(captures)))
    }

    fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
        projection: Option<ProjectionUse<'_>>,
    ) -> Result<CheckedExpr> {
        if matches!(&callee.kind, E::Name(name) if self.find_local(name).is_some())
            || matches!(
                callee.kind,
                E::Group(_) | E::Closure { .. } | E::Call(..) | E::Block(_) | E::Unsafe(_)
            )
        {
            let callee = self.expr(callee, None)?;
            return self.invoke(callee, args, expected, span);
        }
        // Peel off optional explicit specialization on the callee: `f[int](x)` or `x.m[int](y)`
        let (inner_callee, explicit_fn_args) = match &callee.kind {
            E::Specialize(inner, raw_args) => {
                let types = self.resolve_explicit_type_args(raw_args, ffi::is_cast(inner))?;
                (inner.as_ref(), Some(types))
            }
            E::Index(inner, raw_args) => {
                // Distinguish `f[int](x)` / `x.m[int](y)` from indexing (indexing result isn't callable in Slice 2.1).
                let is_type_spec = match &inner.kind {
                    E::Field(_, _) => true,
                    _ => self.lookup_decl(inner)?.is_some(),
                };
                if is_type_spec {
                    let types = self.resolve_expr_type_args(raw_args, ffi::is_cast(inner))?;
                    (inner.as_ref(), Some(types))
                } else {
                    (callee, None)
                }
            }
            _ => (callee, None),
        };

        let binding = self.lookup(inner_callee)?;
        let declaration = match &binding {
            Some(Binding::Declaration(id)) => Some(self.checker.declarations[id]),
            Some(Binding::Standard(path)) => self
                .checker
                .resolve_standard(path)
                .filter(|decl| matches!(decl, Declaration::Function(_))),
            _ => None,
        };
        let (ty, kind) = match declaration {
            Some(decl) => {
                ffi::reject_void_argument(explicit_fn_args.as_deref(), span)?;
                let Declaration::Function(id) = decl else {
                    return Err(invalid(callee.span, "declaration is not a function"));
                };
                self.function_call(id, None, explicit_fn_args.as_deref(), args, expected, span)?
            }
            _ => {
                let positional = || {
                    args.iter()
                        .map(|arg| {
                            if arg.name.is_some() {
                                Err(invalid(arg.value.span, "expected a positional argument"))
                            } else {
                                Ok(&arg.value)
                            }
                        })
                        .collect::<Result<Vec<_>>>()
                };
                match &inner_callee.kind {
                    E::Field(base, name) => {
                        if let Some((decl, head_type_args)) = self.type_head_expr(base)? {
                            ffi::reject_void_argument(explicit_fn_args.as_deref(), span)?;
                            match decl {
                                Declaration::Trait(trait_id) => {
                                    // Qualified trait method call: `Trait.method(x, ...)`
                                    self.qualified_trait_call(
                                        trait_id,
                                        head_type_args,
                                        name,
                                        explicit_fn_args.as_deref(),
                                        args,
                                        expected,
                                        span,
                                    )?
                                }
                                Declaration::Table(TableKind::Owned) if name == "new" => self
                                    .table_new(
                                        head_type_args,
                                        explicit_fn_args.as_deref(),
                                        args,
                                        expected,
                                        span,
                                    )?,
                                Declaration::Table(kind) => {
                                    return Err(invalid(
                                        span,
                                        format!("{} has no such associated function", kind.name()),
                                    ));
                                }
                                Declaration::RawPtr(_)
                                | Declaration::RawSpan(_)
                                | Declaration::CInteger(_) => self.ffi_associated(
                                    decl,
                                    head_type_args,
                                    name,
                                    explicit_fn_args.as_deref(),
                                    args,
                                    expected,
                                    span,
                                )?,
                                Declaration::Struct(_)
                                | Declaration::Enum(_)
                                | Declaration::Map
                                | Declaration::List
                                | Declaration::Box
                                | Declaration::Arena
                                | Declaration::ArenaVal
                                | Declaration::File
                                | Declaration::Text(_)
                                | Declaration::Pool(_)
                                | Declaration::Sync(_) => {
                                    // Associated inherent function or enum variant constructor
                                    if let Some((fn_id, impl_subst)) = self.find_inherent_assoc(
                                        decl,
                                        head_type_args.as_deref(),
                                        name,
                                        span,
                                    )? {
                                        self.function_call_with_impl_subst(
                                            fn_id,
                                            impl_subst,
                                            None,
                                            explicit_fn_args.as_deref(),
                                            args,
                                            expected,
                                            span,
                                        )?
                                    } else {
                                        if matches!(
                                            decl,
                                            Declaration::Map
                                                | Declaration::List
                                                | Declaration::Box
                                                | Declaration::Arena
                                                | Declaration::ArenaVal
                                                | Declaration::File
                                                | Declaration::Text(_)
                                                | Declaration::Pool(_)
                                                | Declaration::Sync(_)
                                        ) {
                                            return Err(invalid(
                                                span,
                                                "type has no such associated function",
                                            ));
                                        }
                                        let mut expr = self.construct_variant(
                                            inner_callee,
                                            positional()?,
                                            expected,
                                        )?;
                                        expr.span = span;
                                        return Ok(expr);
                                    }
                                }
                                _ => return Err(invalid(callee.span, "unresolved callable")),
                            }
                        } else if let E::Name(target) = &base.kind
                            && self.lookup(base)?.is_none()
                            && self.find_local(target).is_none()
                            && let Some(target) = scalar(target)
                            && target.integer_bounds().is_some()
                            && matches!(name.as_str(), "parse" | "parse_radix")
                        {
                            self.parse_integer(target, name == "parse_radix", &positional()?, span)?
                        } else if let E::Name(target) = &base.kind
                            && self.lookup(base)?.is_none()
                            && self.find_local(target).is_none()
                            && let Some(target) = scalar(target)
                            && matches!(name.as_str(), "from" | "try_from")
                        {
                            self.convert(target, name == "try_from", &positional()?, span)?
                        } else {
                            // Dot method call: Ch 1 order:
                            // 1. Inherent method on receiver type
                            // 2. Built-in method on built-in sequence/str/etc.
                            // 3. In-scope trait / declared bound method
                            let base = self.expr(base, None)?;
                            let recv_ty = self.normalize(&base.ty);
                            if matches!(recv_ty, Type::Dyn(_)) || erased_box(&recv_ty).is_some() {
                                let (ty, kind) = self.dyn_method(
                                    base,
                                    name,
                                    explicit_fn_args.as_deref(),
                                    args,
                                    span,
                                )?;
                                self.expect(span, &ty, expected)?;
                                return Ok(self.node(span, ty, kind));
                            }
                            let (base, recv_ty) = if let Type::Box(elem) = &recv_ty
                                && !self.has_box_trait_method(&base.ty, name, span)
                            {
                                (self.box_payload(base)?, (**elem).clone())
                            } else {
                                (base, recv_ty)
                            };
                            if matches!(recv_ty, Type::Scope | Type::TaskHandle(_)) {
                                self.scope_method(
                                    base,
                                    recv_ty,
                                    name,
                                    explicit_fn_args.as_deref(),
                                    args,
                                    span,
                                )?
                            } else if let Some((id, impl_subst)) =
                                self.inherent(&recv_ty, name, span)?
                            {
                                if let Some(projection) = projection
                                    && self.program().functions[id.0].accessor.is_some()
                                {
                                    let (_, type_args, args) = self.function_arguments(
                                        id,
                                        impl_subst,
                                        Some(base),
                                        explicit_fn_args.as_deref(),
                                        args,
                                        None,
                                        span,
                                    )?;
                                    let kind =
                                        self.projection_if(id, type_args, args, span, projection)?;
                                    return Ok(self.node(span, Type::Void, kind));
                                }
                                self.function_call_with_impl_subst(
                                    id,
                                    impl_subst,
                                    Some(base),
                                    explicit_fn_args.as_deref(),
                                    args,
                                    expected,
                                    span,
                                )?
                            } else if let Some(res) = self.table_method(
                                &base,
                                name,
                                explicit_fn_args.as_deref(),
                                args,
                                span,
                            )? {
                                res
                            } else if let Some(res) = self.raw_method(
                                &base,
                                name,
                                explicit_fn_args.as_deref(),
                                args,
                                expected,
                                span,
                            )? {
                                res
                            } else if let Ok((index, ty @ Type::FnPointer(_))) =
                                self.field(&base.ty, name, span)
                            {
                                let callee =
                                    self.project(base, Projection::Field(index), ty, span, None)?;
                                return self.invoke(callee, args, expected, span);
                            } else if let Some(res) =
                                self.try_builtin_method(&base, name, &positional()?, span)?
                            {
                                res
                            } else {
                                self.dot_trait_method(
                                    base,
                                    name,
                                    explicit_fn_args.as_deref(),
                                    args,
                                    expected,
                                    span,
                                )?
                            }
                        }
                    }
                    E::Name(name)
                        if binding.is_none()
                            && matches!(name.as_str(), "print" | "print_or_exit" | "print_to") =>
                    {
                        self.print_arguments(name, args, span)?
                    }
                    E::Name(name)
                        if (binding.is_none() && self.find_local(name).is_none()
                            || matches!(binding, Some(Binding::Standard(_))))
                            && matches!(name.as_str(), "assert" | "drop" | "min" | "max") =>
                    {
                        self.builtin(name, &positional()?, expected, span)?
                    }
                    E::Case(_) => {
                        let mut expr =
                            self.construct_variant(inner_callee, positional()?, expected)?;
                        expr.span = span;
                        return Ok(expr);
                    }
                    E::Name(name)
                        if binding.is_none()
                            && matches!(name.as_str(), "Some" | "None" | "Ok" | "Err") =>
                    {
                        let mut expr =
                            self.construct_variant(inner_callee, positional()?, expected)?;
                        expr.span = span;
                        return Ok(expr);
                    }
                    _ => return Err(invalid(callee.span, "unresolved callable")),
                }
            }
        };
        self.expect(span, &ty, expected)?;
        if let C::Call(CallTarget::Function(..) | CallTarget::TraitMethod { .. }, args) = &kind {
            self.checker.check_view_storage(&ty, &self.env, span)?;
            for arg in args {
                self.checker
                    .check_view_storage(&arg.value.ty, &self.env, arg.value.span)?;
            }
        }
        Ok(self.node(span, ty, kind))
    }

    fn find_inherent_assoc(
        &self,
        decl: Declaration,
        explicit_type_args: Option<&[Type]>,
        name: &str,
        span: Span,
    ) -> Result<Option<(FnId, Vec<Option<Type>>)>> {
        for (idx, f) in self.program().functions.iter().enumerate() {
            if f.name != name {
                continue;
            }
            let Some(owner) = &f.inherent_on else {
                continue;
            };
            let matches_owner = match (decl, owner) {
                (Declaration::Struct(a), Type::Struct(b, _)) => a == *b,
                (Declaration::Enum(a), Type::Enum(b, _)) => a == *b,
                (Declaration::Sync(a), Type::Sync(b, _)) => {
                    a == *b && f.params.first().is_none_or(|p| p.name != "self")
                }
                (Declaration::Text(TextType::Bytes), Type::List(_))
                    if f.params.first().is_none_or(|p| p.name != "self") =>
                {
                    true
                }
                (Declaration::Text(kind), _) => {
                    kind.ty() == *owner && f.params.first().is_none_or(|p| p.name != "self")
                }
                (Declaration::Map, Type::Map { .. })
                | (Declaration::List, Type::List(_))
                | (Declaration::Box, Type::Box(_))
                | (Declaration::Arena, Type::Arena)
                | (Declaration::File, Type::File)
                | (Declaration::Pool(PoolKind::Pool), Type::Pool(PoolKind::Pool, _)) => {
                    if f.params.first().is_some_and(|p| p.name == "self") {
                        continue;
                    }
                    true
                }
                _ => false,
            };
            if !matches_owner {
                continue;
            }
            let mut bindings = vec![None; f.impl_generic_count];
            if let Some(args) = explicit_type_args.or(match decl {
                Declaration::Text(TextType::Bytes) => Some(&[][..]),
                _ => None,
            }) {
                let target = match decl {
                    Declaration::Struct(id) => Type::Struct(id, args.to_vec()),
                    Declaration::Enum(id) => Type::Enum(id, args.to_vec()),
                    Declaration::Pool(kind) => super::pool::pool_type(kind, args.to_vec(), span)?,
                    Declaration::Sync(kind) => super::sync::sync_type(kind, args.to_vec(), span)?,
                    Declaration::Text(kind) if args.is_empty() => kind.ty(),
                    Declaration::Text(_) => {
                        return Err(invalid(span, "type does not take arguments"));
                    }
                    Declaration::File => {
                        if !args.is_empty() {
                            return Err(invalid(span, "File does not take type arguments"));
                        }
                        Type::File
                    }
                    Declaration::Arena => {
                        if !args.is_empty() {
                            return Err(invalid(span, "Arena does not take type arguments"));
                        }
                        Type::Arena
                    }
                    Declaration::Box => {
                        let [elem] = args else {
                            return Err(invalid(span, "Box expects one type argument"));
                        };
                        Type::Box(Box::new(elem.clone()))
                    }
                    Declaration::List => {
                        let [elem] = args else {
                            return Err(invalid(span, "List expects one type argument"));
                        };
                        Type::List(Box::new(elem.clone()))
                    }
                    Declaration::Map => {
                        let [key, value] = args else {
                            return Err(invalid(span, "Map expects two type arguments"));
                        };
                        Type::map(key.clone(), value.clone())
                    }
                    _ => unreachable!(),
                };
                if !unify_pattern(owner, &target, &mut bindings) {
                    continue;
                }
            }
            if !f.is_pub && self.checker.module(f.span.file) != self.checker.module(span.file) {
                return Err(invalid(span, format!("method {name} is private")));
            }
            return Ok(Some((FnId(idx), bindings)));
        }
        Ok(None)
    }

    fn inherent(
        &self,
        ty: &Type,
        name: &str,
        span: Span,
    ) -> Result<Option<(FnId, Vec<Option<Type>>)>> {
        for (idx, f) in self.program().functions.iter().enumerate() {
            if f.name != name || (f.is_builtin && !f.is_pub && f.span.file != span.file) {
                continue;
            }
            let Some(owner) = &f.inherent_on else {
                continue;
            };
            if matches!(
                owner,
                Type::Map { .. }
                    | Type::List(_)
                    | Type::Box(_)
                    | Type::Arena
                    | Type::File
                    | Type::Pool(PoolKind::Pool, _)
                    | Type::Sync(..)
            ) && f.params.first().is_none_or(|p| p.name != "self")
            {
                continue;
            }
            let mut bindings = vec![None; f.impl_generic_count];
            if !unify_pattern(owner, ty, &mut bindings) {
                continue;
            }
            // Check impl-level bounds if already solved.
            if let Some(subst) = bindings.iter().cloned().collect::<Option<Vec<_>>>() {
                let mut bounds_ok = true;
                for (i, gp) in f.generics.params[..f.impl_generic_count].iter().enumerate() {
                    for b in &gp.bounds {
                        let sub_b =
                            b.substitute_and_normalize(self.program(), &self.env.generics, &subst);
                        if !subst[i].implements_trait(self.program(), &self.env.generics, &sub_b) {
                            bounds_ok = false;
                            break;
                        }
                    }
                    if !bounds_ok {
                        break;
                    }
                }
                if !bounds_ok {
                    continue;
                }
            }
            if !f.is_pub
                && f.span.file != span.file
                && self.checker.module(f.span.file) != self.checker.module(span.file)
            {
                return Err(invalid(span, format!("method {name} is private")));
            }
            return Ok(Some((FnId(idx), bindings)));
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn qualified_trait_call(
        &mut self,
        trait_id: TraitId,
        explicit_trait_args: Option<Vec<Type>>,
        method_name: &str,
        explicit_fn_args: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        if trait_id == self.program().builtins.drop_trait && method_name == "drop" {
            return Err(Diagnostic::invalid(
                "V1011",
                "Drop.drop cannot be called directly; use drop(take x)",
            )
            .at(span));
        }
        let tr = self.program().traits[trait_id.0].clone();
        let Some(method_index) = tr.methods.iter().position(|m| m.name == method_name) else {
            return Err(invalid(
                span,
                format!("trait {} has no method {method_name}", tr.name),
            ));
        };
        let tm = tr.methods[method_index].clone();
        let trait_arity = tr.generics.params.len();
        let fn_arity = tm.generics.params.len();
        // Substitution slots: [Self, trait_args..., fn_args...]
        let total = 1 + trait_arity + fn_arity;
        let mut solved: Vec<Option<Type>> = vec![None; total];
        if let Some(mut targs) = explicit_trait_args {
            self.checker
                .complete_trait_args(trait_id, &mut targs, span)?;
            for (i, t) in targs.into_iter().enumerate() {
                solved[1 + i] = Some(t);
            }
        }
        if let Some(fargs) = explicit_fn_args {
            if fargs.len() != fn_arity {
                return Err(invalid(
                    span,
                    format!("method {method_name} expects {fn_arity} type arguments"),
                ));
            }
            for (i, t) in fargs.iter().enumerate() {
                solved[1 + trait_arity + i] = Some(t.clone());
            }
        }
        if tm.params.len() != args.len() {
            return Err(invalid(span, "incorrect number of arguments"));
        }
        // Ch 1: Qualified call treats ALL parameters (including `self`) as written arguments!
        let mut checked = Vec::with_capacity(args.len());
        let mut used = BTreeSet::new();
        for (pos, arg) in args.iter().enumerate() {
            let index = match &arg.name {
                Some(name) => tm
                    .params
                    .iter()
                    .position(|p| &p.name == name)
                    .ok_or_else(|| {
                        invalid(arg.value.span, format!("unknown parameter label {name}"))
                    })?,
                None => pos,
            };
            if !used.insert(index) {
                return Err(invalid(arg.value.span, "parameter supplied twice"));
            }
            checked.push(self.trait_argument(&tm.params[index], &arg.value, &mut solved)?);
        }
        let call_ret_template = match &tm.result_header_err {
            Some(err) => Type::result(tm.return_ty.clone(), err.clone()),
            None => tm.return_ty.clone(),
        };
        if let Some(exp) = expected {
            let norm_exp = self.normalize(exp);
            unify_pattern(&call_ret_template, &norm_exp, &mut solved);
        }
        let full_subst: Vec<Type> = solved
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                opt.ok_or_else(|| {
                    invalid(
                        span,
                        format!(
                            "cannot infer type argument #{i} for {}.{}",
                            tr.name, tm.name
                        ),
                    )
                })
            })
            .collect::<Result<_>>()?;
        let receiver_ty = full_subst[0].clone();
        let trait_args = full_subst[1..1 + trait_arity].to_vec();
        let fn_args = full_subst[1 + trait_arity..].to_vec();

        // Check receiver implements Trait[trait_args].
        let trait_ref = TraitRef {
            trait_id,
            args: trait_args.clone(),
        };
        if !receiver_ty.implements_trait(self.program(), &self.env.generics, &trait_ref) {
            return Err(invalid(
                span,
                format!(
                    "type {} does not implement {}",
                    receiver_ty.display_in(self.program(), &self.env.generics),
                    trait_ref.display_in(self.program(), &self.env.generics)
                ),
            ));
        }
        self.check_method_bounds(&tm.generics, &fn_args, &full_subst, span)?;
        // Re-verify all argument types against substituted & normalized param types.
        for checked_arg in &checked {
            let want = tm.params[checked_arg.parameter]
                .ty
                .substitute_and_normalize(self.program(), &self.env.generics, &full_subst);
            self.verify_arg_type(checked_arg, tm.params[checked_arg.parameter].intent, &want)?;
        }
        let ret_ty = self.method_result(&tm, &full_subst);
        Ok((
            ret_ty,
            C::Call(
                CallTarget::TraitMethod {
                    trait_id,
                    method_index,
                    receiver_ty,
                    trait_args,
                    fn_args,
                },
                checked,
            ),
        ))
    }

    fn dot_trait_method(
        &mut self,
        mut base: CheckedExpr,
        name: &str,
        explicit_fn_args: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let recv_ty = self.normalize(&base.ty);
        let mut candidates: Vec<(TraitRef, usize)> = Vec::new();

        if matches!(
            recv_ty,
            Type::Param(_) | Type::AssocProj { .. } | Type::Opaque(..)
        ) {
            // CHECK-ONCE GENERICS: ONLY declared bounds (and supertraits) on this generic param!
            for tr in collect_bound_traits(self.program(), &self.env.generics, &recv_ty) {
                if let Some(m_idx) = self.program().traits[tr.trait_id.0]
                    .methods
                    .iter()
                    .position(|m| m.name == name)
                    && !candidates.iter().any(|(c, _)| c == &tr)
                {
                    candidates.push((tr, m_idx));
                }
            }
        } else {
            // Concrete receiver: collect in-scope traits (plus supertraits of implemented ones).
            let mut queue = self.checker.traits_in_scope(span.file);
            if matches!(name, "find" | "find_map") {
                let b = self.program().builtins;
                queue.extend([b.each_trait, b.each_stream_trait]);
            }
            let mut checked_traits = BTreeSet::new();
            while let Some(tid) = queue.pop() {
                if !checked_traits.insert(tid) {
                    continue;
                }
                let tr_def = &self.program().traits[tid.0];
                // Check if `recv_ty` implements `tid` (either with 0 args or via matching impl).
                let matched_refs: Vec<TraitRef> = if tr_def.generics.params.is_empty() {
                    let tr = TraitRef {
                        trait_id: tid,
                        args: Vec::new(),
                    };
                    if recv_ty.implements_trait(self.program(), &self.env.generics, &tr) {
                        vec![tr]
                    } else {
                        Vec::new()
                    }
                } else {
                    self.program()
                        .impls
                        .iter()
                        .filter_map(|imp| {
                            if imp.trait_ref.trait_id != tid {
                                return None;
                            }
                            let mut bindings = vec![None; imp.generics.params.len()];
                            if !unify_pattern(&imp.target_ty, &recv_ty, &mut bindings) {
                                return None;
                            }
                            let subst: Vec<Type> = bindings.into_iter().collect::<Option<_>>()?;
                            let tr = imp.trait_ref.substitute_and_normalize(
                                self.program(),
                                &self.env.generics,
                                &subst,
                            );
                            if recv_ty.implements_trait(self.program(), &self.env.generics, &tr) {
                                Some(tr)
                            } else {
                                None
                            }
                        })
                        .collect()
                };
                for tr in
                    matched_refs
                        .into_iter()
                        .chain(stable_traversal(self.program(), &recv_ty, tid))
                {
                    if let Some(m_idx) = self.program().traits[tid.0]
                        .methods
                        .iter()
                        .position(|m| m.name == name)
                        && !candidates.iter().any(|(c, _)| c == &tr)
                    {
                        candidates.push((tr.clone(), m_idx));
                    }
                    // Supertraits of an implemented in-scope trait are also reachable.
                    for sup in &self.program().traits[tid.0].supertraits {
                        queue.push(sup.trait_id);
                    }
                }
            }
        }

        if candidates.is_empty() {
            if name == "drop" {
                return Err(Diagnostic::invalid(
                    "V1011",
                    "Drop.drop cannot be called directly; use drop(take x)",
                )
                .at(span));
            }
            return Err(invalid(
                span,
                format!(
                    "unknown method {name} for {}",
                    recv_ty.display_in(self.program(), &self.env.generics)
                ),
            ));
        }
        if candidates.len() > 1 {
            return Err(invalid(
                span,
                format!("ambiguous trait method {name}; qualify with Trait.{name}(...)"),
            ));
        }
        let (trait_ref, method_index) = candidates.pop().unwrap();
        if trait_ref.trait_id == self.program().builtins.drop_trait {
            return Err(Diagnostic::invalid(
                "V1011",
                "Drop.drop cannot be called directly; use drop(take x)",
            )
            .at(span));
        }

        let tr = self.program().traits[trait_ref.trait_id.0].clone();
        let tm = tr.methods[method_index].clone();
        let trait_arity = tr.generics.params.len();
        let fn_arity = tm.generics.params.len();
        let mut solved: Vec<Option<Type>> = vec![None; 1 + trait_arity + fn_arity];
        solved[0] = Some(recv_ty.clone());
        for (i, a) in trait_ref.args.iter().enumerate() {
            solved[1 + i] = Some(a.clone());
        }
        if let Some(fargs) = explicit_fn_args {
            if fargs.len() != fn_arity {
                return Err(invalid(
                    span,
                    format!("method {name} expects {fn_arity} type arguments"),
                ));
            }
            for (i, t) in fargs.iter().enumerate() {
                solved[1 + trait_arity + i] = Some(t.clone());
            }
        }

        let self_param = tm
            .params
            .first()
            .filter(|p| p.name == "self")
            .ok_or_else(|| invalid(span, "associated trait function requires Trait.name(...)"))?;
        let self_acq = match self_param.intent {
            ParamIntent::Read => Acquisition::Read,
            ParamIntent::Mut => {
                self.writable_expr(&base)?;
                Acquisition::Mut
            }
            ParamIntent::Take if self.is_copy(&base.ty) => Acquisition::Copy,
            ParamIntent::Take => {
                base = self.take_box_receiver(base)?;
                Acquisition::Move
            }
        };
        if tm.params.len() != args.len() + 1 {
            return Err(invalid(span, "incorrect number of arguments"));
        }
        if let Some(expected) = expected {
            let mut inferred = solved.clone();
            let template = match tm.result_header_err.as_ref() {
                Some(err) if partial_subst(err, &solved) != Some(Type::Never) => {
                    Type::result(tm.return_ty.clone(), err.clone())
                }
                _ => tm.return_ty.clone(),
            };
            if unify_pattern(&template, &self.normalize(expected), &mut inferred) {
                solved = inferred;
            }
        }
        let mut checked = vec![CheckedArgument {
            parameter: 0,
            acquisition: self_acq,
            value: base,
        }];
        let mut used = BTreeSet::from([0]);
        for (pos, arg) in args.iter().enumerate() {
            let index = match &arg.name {
                Some(label) => {
                    tm.params
                        .iter()
                        .position(|p| &p.name == label)
                        .ok_or_else(|| {
                            invalid(arg.value.span, format!("unknown parameter label {label}"))
                        })?
                }
                None => pos + 1,
            };
            if !used.insert(index) {
                return Err(invalid(arg.value.span, "parameter supplied twice"));
            }
            checked.push(self.trait_argument(&tm.params[index], &arg.value, &mut solved)?);
        }
        let call_ret_template = match &tm.result_header_err {
            Some(err) => Type::result(tm.return_ty.clone(), err.clone()),
            None => tm.return_ty.clone(),
        };
        if let Some(exp) = expected {
            let norm_exp = self.normalize(exp);
            unify_pattern(&call_ret_template, &norm_exp, &mut solved);
        }
        let full_subst: Vec<Type> = solved
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                opt.ok_or_else(|| {
                    invalid(
                        span,
                        format!(
                            "cannot infer type argument #{i} for {}.{}",
                            tr.name, tm.name
                        ),
                    )
                })
            })
            .collect::<Result<_>>()?;
        let fn_args = full_subst[1 + trait_arity..].to_vec();
        self.check_method_bounds(&tm.generics, &fn_args, &full_subst, span)?;
        for checked_arg in checked.iter().skip(1) {
            let want = tm.params[checked_arg.parameter]
                .ty
                .substitute_and_normalize(self.program(), &self.env.generics, &full_subst);
            self.verify_arg_type(checked_arg, tm.params[checked_arg.parameter].intent, &want)?;
        }
        let ret_ty = self.method_result(&tm, &full_subst);
        Ok((
            ret_ty,
            C::Call(
                CallTarget::TraitMethod {
                    trait_id: trait_ref.trait_id,
                    method_index,
                    receiver_ty: recv_ty,
                    trait_args: trait_ref.args,
                    fn_args,
                },
                checked,
            ),
        ))
    }

    fn check_method_bounds(
        &self,
        generics: &GenericParams,
        fn_args: &[Type],
        subst: &[Type],
        span: Span,
    ) -> Result<()> {
        let program = self.program();
        let env = &self.env.generics;
        let check = |ty: &Type, bounds: &[TraitRef]| {
            for bound in bounds {
                let bound = bound.substitute_and_normalize(program, env, subst);
                if !ty.implements_trait(program, env, &bound) {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            ty.display_in(program, env),
                            bound.display_in(program, env),
                        ),
                    ));
                }
            }
            Ok(())
        };
        for (param, arg) in generics.params.iter().zip(fn_args) {
            check(arg, &param.bounds)?;
        }
        for (ty, bounds) in &generics.predicates {
            check(&ty.substitute_and_normalize(program, env, subst), bounds)?;
        }
        Ok(())
    }

    fn function_call(
        &mut self,
        id: FnId,
        receiver: Option<CheckedExpr>,
        explicit_type_args: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let impl_count = self.program().functions[id.0].impl_generic_count;
        self.function_call_with_impl_subst(
            id,
            vec![None; impl_count],
            receiver,
            explicit_type_args,
            args,
            expected,
            span,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn function_call_with_impl_subst(
        &mut self,
        id: FnId,
        impl_bindings: Vec<Option<Type>>,
        receiver: Option<CheckedExpr>,
        explicit_type_args: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        self.require_callable_unsafe(self.program().functions[id.0].boundary.abi(), span)?;
        if self.program().functions[id.0].accessor.is_some() {
            return Err(invalid(
                span,
                "an accessor must be invoked by a yielding if let",
            ));
        }
        let (ret, type_args, args) = self.function_arguments(
            id,
            impl_bindings,
            receiver,
            explicit_type_args,
            args,
            expected,
            span,
        )?;
        Ok((ret, C::Call(CallTarget::Function(id, type_args), args)))
    }

    #[allow(clippy::too_many_arguments)]
    fn function_arguments(
        &mut self,
        id: FnId,
        impl_bindings: Vec<Option<Type>>,
        receiver: Option<CheckedExpr>,
        explicit_type_args: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, Vec<Type>, Vec<CheckedArgument>)> {
        let f = self.program().functions[id.0].clone();
        let total_generics = f.generics.params.len();
        let mut solved: Vec<Option<Type>> = vec![None; total_generics];
        for (i, b) in impl_bindings.into_iter().enumerate() {
            if i < total_generics {
                solved[i] = b;
            }
        }
        if let Some(explicit) = explicit_type_args {
            let own_explicit_indices: Vec<usize> = (f.impl_generic_count..total_generics)
                .filter(|&i| !f.generics.params[i].implicit)
                .collect();
            if explicit.len() != own_explicit_indices.len() {
                return Err(invalid(
                    span,
                    format!(
                        "{} expects {} explicit type arguments, found {}",
                        f.name,
                        own_explicit_indices.len(),
                        explicit.len()
                    ),
                ));
            }
            for (slot, ty) in own_explicit_indices.into_iter().zip(explicit) {
                solved[slot] = Some(ty.clone());
            }
        }

        self.infer_box_constructor(&f, expected, &mut solved);
        let mut checked = Vec::new();
        let mut used = BTreeSet::new();
        if let Some(mut value) = receiver {
            let param = f
                .params
                .first()
                .filter(|p| p.name == "self")
                .ok_or_else(|| invalid(span, "associated function requires a type name"))?;
            let acquisition = match param.intent {
                ParamIntent::Read => Acquisition::Read,
                ParamIntent::Mut => {
                    self.writable_expr(&value)?;
                    Acquisition::Mut
                }
                ParamIntent::Take if self.is_copy(&value.ty) => Acquisition::Copy,
                ParamIntent::Take => {
                    value = self.take_box_receiver(value)?;
                    Acquisition::Move
                }
            };
            let norm = self.normalize(&value.ty);
            unify_pattern(&param.ty, &norm, &mut solved);
            checked.push(CheckedArgument {
                parameter: 0,
                acquisition,
                value,
            });
            used.insert(0);
        }
        let offset = checked.len();
        let atomic = super::sync::atomic_method(&f);
        if f.params.len() < args.len() + offset
            || (atomic.is_none() && f.params.len() != args.len() + offset)
        {
            return Err(invalid(span, "incorrect number of arguments"));
        }
        for (position, arg) in args.iter().enumerate() {
            let index = match &arg.name {
                Some(name) => f
                    .params
                    .iter()
                    .position(|p| &p.name == name)
                    .ok_or_else(|| {
                        invalid(arg.value.span, format!("unknown parameter label {name}"))
                    })?,
                None => position + offset,
            };
            if !used.insert(index) {
                return Err(invalid(arg.value.span, "parameter supplied twice"));
            }
            let p = &f.params[index];
            let hint = self.argument_hint(p, &solved, arg.value.span)?;
            let mut checked_arg = self.argument(&arg.value, index, p.intent, hint.as_ref())?;
            let norm_arg_ty = self.normalize(&checked_arg.value.ty);
            unify_arg_with_coercion(&p.ty, &norm_arg_ty, p.intent, &mut solved);
            // If hint was None (generic param) and array->span coercion applies now that we know p.ty:
            if hint.is_none()
                && let Some(sub_p) =
                    partial_subst_and_norm(self.program(), &self.env.generics, &p.ty, &solved)
            {
                match (p.intent, &sub_p, &checked_arg.value.ty) {
                    (
                        ParamIntent::Read,
                        Type::Span(want),
                        Type::Array { elem, .. } | Type::List(elem),
                    ) if elem == want => {
                        checked_arg.acquisition = Acquisition::Span;
                    }
                    (
                        ParamIntent::Mut,
                        Type::MutSpan(want),
                        Type::Array { elem, .. } | Type::List(elem),
                    ) if elem == want => {
                        self.writable_expr(&checked_arg.value)?;
                        checked_arg.acquisition = Acquisition::MutSpan;
                    }
                    _ => {}
                }
            }
            checked.push(checked_arg);
        }
        if let Some(op) = atomic
            && (0..f.params.len())
                .any(|i| !used.contains(&i) && !super::sync::atomic_order_slots(op).contains(&i))
        {
            return Err(invalid(span, "missing required atomic argument"));
        }
        let call_ret_template = f.call_type();
        if let Some(exp) = expected {
            let norm_exp = self.normalize(exp);
            unify_pattern(&call_ret_template, &norm_exp, &mut solved);
        }
        let type_args: Vec<Type> = solved
            .into_iter()
            .enumerate()
            .map(|(i, opt)| {
                opt.ok_or_else(|| {
                    invalid(
                        span,
                        format!(
                            "cannot infer type argument for {} in call to {}",
                            f.generics.params[i].name, f.name
                        ),
                    )
                })
            })
            .collect::<Result<_>>()?;

        // Verify all declared generic bounds & where predicates on `f`.
        for (i, gp) in f.generics.params.iter().enumerate() {
            for bound in &gp.bounds {
                let sub_b =
                    bound.substitute_and_normalize(self.program(), &self.env.generics, &type_args);
                if !type_args[i].implements_trait(self.program(), &self.env.generics, &sub_b) {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            type_args[i].display_in(self.program(), &self.env.generics),
                            sub_b.display_in(self.program(), &self.env.generics)
                        ),
                    ));
                }
            }
        }
        for (pred_ty, bounds) in &f.generics.predicates {
            let sub_ty =
                pred_ty.substitute_and_normalize(self.program(), &self.env.generics, &type_args);
            for bound in bounds {
                let sub_b =
                    bound.substitute_and_normalize(self.program(), &self.env.generics, &type_args);
                if !sub_ty.implements_trait(self.program(), &self.env.generics, &sub_b) {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            sub_ty.display_in(self.program(), &self.env.generics),
                            sub_b.display_in(self.program(), &self.env.generics)
                        ),
                    ));
                }
            }
        }
        // Re-verify all arguments against substituted & normalized param types.
        for checked_arg in checked.iter().skip(offset) {
            let want = f.params[checked_arg.parameter].ty.substitute_and_normalize(
                self.program(),
                &self.env.generics,
                &type_args,
            );
            self.verify_arg_type(checked_arg, f.params[checked_arg.parameter].intent, &want)?;
        }
        let ret_ty = call_ret_template.substitute_and_normalize(
            self.program(),
            &self.env.generics,
            &type_args,
        );
        if let Some(op) = atomic {
            self.checker
                .finish_atomic_arguments(op, &type_args[0], &mut checked, span)?;
        }
        Ok((ret_ty, type_args, checked))
    }

    fn trait_argument(
        &mut self,
        param: &CheckedParam,
        source: &ast::Expr,
        solved: &mut [Option<Type>],
    ) -> Result<CheckedArgument> {
        // A projecting callback can infer its result type once the visit's
        // parameter types are known. Check the closure only once.
        let (mut inner, intent) = argument_intent(source);
        while let E::Group(expr) = &inner.kind {
            inner = expr;
        }
        if let Type::Callable(sig) = &param.ty
            && partial_subst(&sig.result, solved).is_none()
            && intent.is_none_or(|written| written == param.intent)
            && let Some(params) = sig
                .params
                .iter()
                .map(|(intent, ty)| {
                    Some((
                        *intent,
                        partial_subst_and_norm(self.program(), &self.env.generics, ty, solved)?,
                    ))
                })
                .collect::<Option<Vec<_>>>()
        {
            let value = match &inner.kind {
                E::Closure {
                    mode,
                    parameters,
                    result,
                    body,
                } => self.closure(
                    inner.span,
                    *mode,
                    parameters,
                    result.as_ref(),
                    body,
                    None,
                    Some(&params),
                    None,
                )?,
                _ => {
                    let hint = match self.lookup_decl(inner)? {
                        Some(Declaration::Function(id)) => Some(Type::Callable(Box::new(
                            super::ffi::function_signature(&self.program().functions[id.0]),
                        ))),
                        _ => None,
                    };
                    self.expr(inner, hint.as_ref())?
                }
            };
            let actual = self
                .callable_signature(&value.ty)
                .ok_or_else(|| invalid(value.span, "expected a callable argument"))?;
            if !unify_pattern(&sig.result, &self.normalize(&actual.result), solved) {
                return Err(invalid(
                    value.span,
                    "callback result does not match the method signature",
                ));
            }
            return self.callback_argument(value, param.local.0, param.intent);
        }
        let hint = self.argument_hint(param, solved, source.span)?;
        let checked = self.argument(source, param.local.0, param.intent, hint.as_ref())?;
        let actual = self.normalize(&checked.value.ty);
        unify_arg_with_coercion(&param.ty, &actual, param.intent, solved);
        Ok(checked)
    }

    fn callback_argument(
        &self,
        value: CheckedExpr,
        parameter: usize,
        intent: ParamIntent,
    ) -> Result<CheckedArgument> {
        let acquisition = if matches!(value.ty, Type::FnPointer(_)) {
            Acquisition::Copy
        } else if intent == ParamIntent::Take {
            Acquisition::Move
        } else if self
            .callable_signature(&value.ty)
            .is_some_and(|sig| sig.owned && sig.mode == CallableMode::Mut)
        {
            Acquisition::Mut
        } else {
            Acquisition::Read
        };
        self.check_callable_access(&value, acquisition)?;
        Ok(CheckedArgument {
            parameter,
            acquisition,
            value,
        })
    }

    fn argument_hint(
        &self,
        param: &CheckedParam,
        solved: &[Option<Type>],
        span: Span,
    ) -> Result<Option<Type>> {
        let hint = partial_subst_and_norm(self.program(), &self.env.generics, &param.ty, solved);
        if matches!(param.ty, Type::Callable(_)) && hint.is_none() {
            return Err(unsupported(
                span,
                "callback signature inference before its generic arguments are known; supply explicit type arguments",
            ));
        }
        Ok(hint)
    }

    fn verify_arg_type(
        &self,
        arg: &CheckedArgument,
        intent: ParamIntent,
        want: &Type,
    ) -> Result<()> {
        let coerced = match (intent, want, &arg.value.ty) {
            (ParamIntent::Read, Type::Span(w), Type::Array { elem, .. } | Type::List(elem))
                if self.normalize(elem) == self.normalize(w)
                    && arg.acquisition == Acquisition::Span =>
            {
                true
            }
            (ParamIntent::Mut, Type::MutSpan(w), Type::Array { elem, .. } | Type::List(elem))
                if self.normalize(elem) == self.normalize(w)
                    && arg.acquisition == Acquisition::MutSpan =>
            {
                true
            }
            _ => false,
        };
        if !coerced {
            self.expect(arg.value.span, &arg.value.ty, Some(want))?;
        }
        Ok(())
    }

    fn argument(
        &mut self,
        source: &ast::Expr,
        parameter: usize,
        intent: ParamIntent,
        expected: Option<&Type>,
    ) -> Result<CheckedArgument> {
        let (source, written) = argument_intent(source);
        if (intent == ParamIntent::Mut && written != Some(ParamIntent::Mut))
            || written.is_some_and(|written| written != intent)
        {
            return Err(Diagnostic::invalid(
                "V1003",
                "argument intent does not match the parameter; exclusive access requires mut",
            )
            .at(source.span));
        }
        let view = matches!(
            (intent, expected),
            (ParamIntent::Read, Some(Type::Span(_))) | (ParamIntent::Mut, Some(Type::MutSpan(_)))
        );
        let array = if view && let Some(Type::Span(elem) | Type::MutSpan(elem)) = expected {
            let len = match &source.kind {
                E::Array(items) => Some(items.len() as u64),
                E::Repeat(_, len) => Some(self.checker.length(len)?),
                _ => None,
            };
            len.map(|len| Type::Array {
                elem: elem.clone(),
                len,
            })
        } else {
            None
        };
        let box_target = expected.filter(|ty| erased_box(ty).is_some());
        let dyn_target = match expected {
            Some(Type::Dyn(interface)) => Some(interface),
            _ => None,
        };
        let hint = if view {
            array.as_ref()
        } else if box_target.is_some() || dyn_target.is_some() {
            None
        } else {
            expected
        };
        let mut value = self.expr_with_access(source, hint, intent == ParamIntent::Mut)?;
        if matches!(expected, Some(Type::Callable(_))) {
            self.expect(source.span, &value.ty, expected)?;
            return self.callback_argument(value, parameter, intent);
        }
        if let Some(target) = dyn_target {
            value = self.erase_borrow(value, target, intent)?;
            return Ok(CheckedArgument {
                parameter,
                acquisition: if intent == ParamIntent::Mut {
                    Acquisition::Mut
                } else {
                    Acquisition::Read
                },
                value,
            });
        }
        if matches!(value.ty, Type::Dyn(_)) {
            return Err(invalid(
                value.span,
                "a bare dyn place requires an explicit dyn parameter",
            ));
        }
        if let Some(target) = box_target
            && intent == ParamIntent::Take
        {
            if written == Some(ParamIntent::Take) {
                value = self.own(value)?;
            }
            value = self.erase_owner(value, target)?;
        }
        if is_scoped_callable(&value.ty) {
            return Err(Diagnostic::invalid("V1005", "scoped callable requires a resolved scoped parameter; it cannot pass as an ordinary value").at(source.span));
        }
        let coercion = match (intent, expected, &value.ty) {
            (
                ParamIntent::Read,
                Some(Type::Span(want)),
                Type::Array { elem, .. } | Type::List(elem),
            ) if self.normalize(elem) == self.normalize(want) => Some(Acquisition::Span),
            (
                ParamIntent::Mut,
                Some(Type::MutSpan(want)),
                Type::Array { elem, .. } | Type::List(elem),
            ) if self.normalize(elem) == self.normalize(want) => Some(Acquisition::MutSpan),
            _ => None,
        };
        if coercion.is_none() {
            self.expect(source.span, &value.ty, expected)?;
        }
        let acquisition = match intent {
            ParamIntent::Read => coercion.unwrap_or(Acquisition::Read),
            ParamIntent::Mut => {
                let place = value
                    .place()
                    .ok_or_else(|| invalid(value.span, "mut argument requires a writable place"))?;
                self.writable(place)?;
                coercion.unwrap_or(Acquisition::Mut)
            }
            ParamIntent::Take if self.is_copy(&value.ty) => Acquisition::Copy,
            ParamIntent::Take => {
                if value.place().is_some() && written != Some(ParamIntent::Take) {
                    return Err(Diagnostic::invalid(
                        "V1002",
                        "passing a named affine value requires take",
                    )
                    .at(value.span));
                }
                value = self.own(value)?;
                Acquisition::Move
            }
        };
        if value.place().is_some() && acquisition == Acquisition::Copy {
            value.acquisition = Some(Acquisition::Copy);
        }
        Ok(CheckedArgument {
            parameter,
            acquisition,
            value,
        })
    }

    fn builtin(
        &mut self,
        name: &str,
        args: &[&ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let (ty, op, values) = match (name, args) {
            ("assert", [arg]) => (
                Type::Void,
                BuiltinOp::Assert,
                vec![self.argument(arg, 0, ParamIntent::Read, Some(&Type::Bool))?],
            ),
            ("drop", [arg]) => (
                Type::Void,
                BuiltinOp::Drop,
                vec![self.argument(arg, 0, ParamIntent::Take, None)?],
            ),
            ("min" | "max", [left, right]) => {
                let (left, right) =
                    if expected.is_none() && untyped_number(left) && !untyped_number(right) {
                        let right = self.argument(right, 1, ParamIntent::Read, None)?;
                        (
                            self.argument(left, 0, ParamIntent::Read, Some(&right.value.ty))?,
                            right,
                        )
                    } else {
                        let left = self.argument(left, 0, ParamIntent::Read, expected)?;
                        let right =
                            self.argument(right, 1, ParamIntent::Read, Some(&left.value.ty))?;
                        (left, right)
                    };
                if left.value.ty.integer_bounds().is_none() {
                    return Err(invalid(span, "min and max require integer operands"));
                }
                (
                    left.value.ty.clone(),
                    if name == "min" {
                        BuiltinOp::Min
                    } else {
                        BuiltinOp::Max
                    },
                    vec![left, right],
                )
            }
            _ => return Err(invalid(span, "incorrect number of builtin arguments")),
        };
        Ok((ty, C::Call(CallTarget::Builtin(op), values)))
    }

    fn convert(
        &mut self,
        target: Type,
        fallible: bool,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let [arg] = args else {
            return Err(invalid(span, "conversion requires one operand"));
        };
        let argument = self.argument(arg, 0, ParamIntent::Read, None)?;
        if target.integer_bounds().is_none() || argument.value.ty.integer_bounds().is_none() {
            return Err(invalid(
                span,
                "expected integer types for scalar conversion",
            ));
        }
        let ty = if fallible {
            Type::result(target.clone(), Type::NumericError)
        } else {
            target.clone()
        };
        Ok((
            ty,
            C::Call(
                CallTarget::Builtin(BuiltinOp::Convert { target, fallible }),
                vec![argument],
            ),
        ))
    }

    fn try_builtin_method(
        &mut self,
        base: &CheckedExpr,
        name: &str,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        let elem = base.ty.element();
        let sequence = elem.is_some() || base.ty == Type::Str;
        let range = Type::Range(Box::new(Type::Int));
        let (op, ty, access, parameter) = match name {
            "wrapping_add" if base.ty.integer_bounds().is_some() => (
                BuiltinOp::WrappingAdd,
                base.ty.clone(),
                Acquisition::Copy,
                Some(&base.ty),
            ),
            "len" if sequence => (BuiltinOp::Len, Type::Int, Acquisition::Read, None),
            "is_empty" if sequence => (BuiltinOp::IsEmpty, Type::Bool, Acquisition::Read, None),
            "contains" if let Some(elem) = elem => {
                if !elem.is_equal_in(self.program(), &self.env.generics) {
                    return Err(invalid(span, "contains requires Equal elements"));
                }
                (
                    BuiltinOp::SequenceContains(None),
                    Type::Bool,
                    Acquisition::Read,
                    Some(elem),
                )
            }
            "span"
                if matches!(
                    base.ty,
                    Type::Array { .. } | Type::Span(_) | Type::MutSpan(_) | Type::List(_)
                ) =>
            {
                (
                    BuiltinOp::Span,
                    Type::Span(Box::new(elem.unwrap().clone())),
                    Acquisition::Span,
                    None,
                )
            }
            "as_span" if matches!(base.ty, Type::MutSpan(_)) => (
                BuiltinOp::Span,
                Type::Span(Box::new(elem.unwrap().clone())),
                Acquisition::Span,
                None,
            ),
            "span_mut"
                if matches!(
                    base.ty,
                    Type::Array { .. } | Type::MutSpan(_) | Type::List(_)
                ) =>
            {
                (
                    BuiltinOp::SpanMut,
                    Type::MutSpan(Box::new(elem.unwrap().clone())),
                    Acquisition::MutSpan,
                    None,
                )
            }
            "as_bytes" if base.ty == Type::Str => (
                BuiltinOp::AsBytes,
                Type::Span(Box::new(Type::U8)),
                Acquisition::Read,
                None,
            ),
            "get" if sequence => {
                let elem = elem.cloned().unwrap_or(Type::U8);
                if !self.is_copy(&elem) {
                    return Err(invalid(span, "get requires a Copy element"));
                }
                (
                    BuiltinOp::Get,
                    Type::Option(Box::new(elem)),
                    Acquisition::Read,
                    Some(&Type::Int),
                )
            }
            "slice" | "try_slice" if sequence => {
                let access = if matches!(base.ty, Type::MutSpan(_)) {
                    Acquisition::MutSpan
                } else if matches!(base.ty, Type::Array { .. } | Type::List(_)) {
                    Acquisition::Span
                } else {
                    Acquisition::Read
                };
                let ty = match &base.ty {
                    Type::Array { elem, .. } | Type::List(elem) => Type::Span(elem.clone()),
                    ty => ty.clone(),
                };
                let fallible = name == "try_slice";
                let ty = if fallible {
                    Type::result(ty, Type::SliceError)
                } else {
                    ty
                };
                (BuiltinOp::Slice { fallible }, ty, access, Some(&range))
            }
            "split_at" if elem.is_some() => {
                let (ty, access) = if matches!(base.ty, Type::MutSpan(_) | Type::List(_)) {
                    (
                        Type::MutSpan(Box::new(elem.unwrap().clone())),
                        Acquisition::MutSpan,
                    )
                } else {
                    (
                        Type::Span(Box::new(elem.unwrap().clone())),
                        Acquisition::Span,
                    )
                };
                (
                    BuiltinOp::SplitAt,
                    Type::Tuple(vec![ty.clone(), ty]),
                    access,
                    Some(&Type::Int),
                )
            }
            _ if elem == Some(&Type::U8) && matches!(base.ty, Type::Span(_) | Type::MutSpan(_)) => {
                let (stripped, fallible) = name
                    .strip_prefix("try_")
                    .map_or((name, false), |name| (name, true));
                let (width, scalar) = match stripped {
                    "read_u16_be" | "read_u16_le" => (2, Type::U16),
                    "read_u32_be" | "read_u32_le" => (4, Type::U32),
                    "read_u64_be" | "read_u64_le" => (8, Type::U64),
                    _ => return Ok(None),
                };
                let ty = if fallible {
                    Type::result(scalar, Type::SliceError)
                } else {
                    scalar
                };
                (
                    BuiltinOp::ReadEndian {
                        width,
                        little: stripped.ends_with("_le"),
                        fallible,
                    },
                    ty,
                    Acquisition::Read,
                    Some(&Type::Int),
                )
            }
            _ => return Ok(None),
        };
        if matches!(access, Acquisition::Mut | Acquisition::MutSpan) {
            self.writable_expr(base)?;
        }
        let mut values = vec![CheckedArgument {
            parameter: 0,
            acquisition: access,
            value: base.clone(),
        }];
        match (parameter, args) {
            (None, []) => {}
            (Some(ty), [arg]) => values.push(self.argument(arg, 1, ParamIntent::Read, Some(ty))?),
            _ => return Err(invalid(span, "incorrect method arity")),
        }
        Ok(Some((ty, C::Call(CallTarget::Builtin(op), values))))
    }
}

fn callable_signature(ty: &Type) -> Option<&CallableSignature> {
    match ty {
        Type::Callable(sig) | Type::FnPointer(sig) => Some(sig),
        Type::Closure(shape) => Some(&shape.signature),
        _ => None,
    }
}

fn is_scoped_callable(ty: &Type) -> bool {
    matches!(ty, Type::Callable(_)) || matches!(ty, Type::Closure(shape) if !shape.signature.owned)
}

fn partial_subst(ty: &Type, solved: &[Option<Type>]) -> Option<Type> {
    if solved.is_empty() {
        return Some(ty.clone());
    }
    match ty {
        Type::Callable(sig) | Type::FnPointer(sig) => {
            let signature = Box::new(CallableSignature {
                abi: sig.abi,
                owned: sig.owned,
                mode: sig.mode,
                params: sig
                    .params
                    .iter()
                    .map(|(intent, ty)| Some((*intent, partial_subst(ty, solved)?)))
                    .collect::<Option<_>>()?,
                result: partial_subst(&sig.result, solved)?,
            });
            Some(if matches!(ty, Type::Callable(_)) {
                Type::Callable(signature)
            } else {
                Type::FnPointer(signature)
            })
        }
        Type::Param(i) => solved.get(*i).and_then(Clone::clone),
        Type::Array { elem, len } => Some(Type::Array {
            elem: Box::new(partial_subst(elem, solved)?),
            len: *len,
        }),
        Type::RawPtr(m, elem) => Some(Type::RawPtr(*m, Box::new(partial_subst(elem, solved)?))),
        Type::Span(elem) => Some(Type::Span(Box::new(partial_subst(elem, solved)?))),
        Type::MutSpan(elem) => Some(Type::MutSpan(Box::new(partial_subst(elem, solved)?))),
        Type::Table(kind, row) => Some(Type::Table(*kind, Box::new(partial_subst(row, solved)?))),
        Type::List(elem) => Some(Type::List(Box::new(partial_subst(elem, solved)?))),
        Type::Box(elem) => Some(Type::Box(Box::new(partial_subst(elem, solved)?))),
        Type::Dyn(interface) => {
            let mut missing = false;
            let interface = interface.map_types(|ty| {
                partial_subst(ty, solved).unwrap_or_else(|| {
                    missing = true;
                    Type::Void
                })
            });
            (!missing).then(|| Type::Dyn(Box::new(interface)))
        }
        Type::Sync(kind, elem) => Some(Type::Sync(*kind, Box::new(partial_subst(elem, solved)?))),
        Type::TaskHandle(elem) => Some(Type::TaskHandle(Box::new(partial_subst(elem, solved)?))),
        Type::ArenaVal(elem) => Some(Type::ArenaVal(Box::new(partial_subst(elem, solved)?))),
        Type::Pool(kind, elem) => Some(Type::pool(*kind, partial_subst(elem, solved)?)),
        Type::Range(elem) => Some(Type::Range(Box::new(partial_subst(elem, solved)?))),
        Type::Option(elem) => Some(Type::Option(Box::new(partial_subst(elem, solved)?))),
        Type::Result { ok, err } => Some(Type::result(
            partial_subst(ok, solved)?,
            partial_subst(err, solved)?,
        )),
        Type::Tuple(items) => Some(Type::Tuple(
            items
                .iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Struct(id, args) => Some(Type::Struct(
            *id,
            args.iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Enum(id, args) => Some(Type::Enum(
            *id,
            args.iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Opaque(id, args) => Some(Type::Opaque(
            *id,
            args.iter()
                .map(|t| partial_subst(t, solved))
                .collect::<Option<_>>()?,
        )),
        Type::Map { key, value } => Some(Type::Map {
            key: Box::new(partial_subst(key, solved)?),
            value: Box::new(partial_subst(value, solved)?),
        }),
        Type::AssocProj {
            base,
            trait_ref,
            assoc,
        } => Some(Type::AssocProj {
            base: Box::new(partial_subst(base, solved)?),
            trait_ref: TraitRef {
                trait_id: trait_ref.trait_id,
                args: trait_ref
                    .args
                    .iter()
                    .map(|ty| partial_subst(ty, solved))
                    .collect::<Option<_>>()?,
            },
            assoc: assoc.clone(),
        }),
        _ => Some(ty.clone()),
    }
}

fn partial_subst_and_norm(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
    solved: &[Option<Type>],
) -> Option<Type> {
    partial_subst(ty, solved).map(|t| t.normalize(program, env))
}

fn unify_arg_with_coercion(
    param_ty: &Type,
    arg_ty: &Type,
    intent: ParamIntent,
    solved: &mut [Option<Type>],
) {
    if !unify_pattern(param_ty, arg_ty, solved) {
        match (intent, param_ty, arg_ty) {
            (ParamIntent::Read, Type::Span(want), Type::Array { elem, .. } | Type::List(elem))
            | (
                ParamIntent::Mut,
                Type::MutSpan(want),
                Type::Array { elem, .. } | Type::List(elem),
            ) => {
                unify_pattern(want, elem, solved);
            }
            _ => {}
        }
    }
}

fn substitute_payload(
    program: &CheckedProgram,
    env: &GenericParams,
    payload: &VariantPayload,
    args: &[Type],
) -> VariantPayload {
    match payload {
        VariantPayload::Unit => VariantPayload::Unit,
        VariantPayload::Tuple(types) => VariantPayload::Tuple(
            types
                .iter()
                .map(|t| t.substitute_and_normalize(program, env, args))
                .collect(),
        ),
        VariantPayload::Record(fields) => VariantPayload::Record(
            fields
                .iter()
                .map(|f| CheckedField {
                    name: f.name.clone(),
                    is_pub: f.is_pub,
                    ty: f.ty.substitute_and_normalize(program, env, args),
                    span: f.span,
                })
                .collect(),
        ),
    }
}

fn projects_through_span(expr: &CheckedExpr) -> bool {
    let mut current = expr;
    while let C::Project(base, part) = &current.kind {
        if matches!(part, Projection::Index(_))
            && matches!(base.ty, Type::Span(_) | Type::MutSpan(_) | Type::List(_))
        {
            return true;
        }
        current = base;
    }
    false
}

fn is_fallible_traversal(expr: &CheckedExpr) -> bool {
    matches!(expr.ty, Type::Result { .. }) && matches!(expr.kind, C::Traversal(_))
}

fn argument_intent(source: &ast::Expr) -> (&ast::Expr, Option<ParamIntent>) {
    match &source.kind {
        E::Unary("mut", inner) => (inner, Some(ParamIntent::Mut)),
        E::Unary("take", inner) => (inner, Some(ParamIntent::Take)),
        E::Group(inner) => argument_intent(inner),
        _ => (source, None),
    }
}

impl Body<'_, '_> {
    fn pattern(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        mutable: bool,
    ) -> Result<CheckedPattern> {
        let mut names = BTreeSet::new();
        self.pattern_inner(pattern, ty, mutable, &mut names)
    }

    fn pattern_inner(
        &mut self,
        pattern: &ast::Pattern,
        ty: &Type,
        mutable: bool,
        names: &mut BTreeSet<String>,
    ) -> Result<CheckedPattern> {
        let ty = self.normalize(ty);
        let span = pattern.span;
        let kind = match &pattern.kind {
            P::Wildcard => Pat::Wildcard,
            P::Literal(lit) | P::Negative(lit) => {
                let (actual, val) =
                    literal(lit, Some(&ty), matches!(pattern.kind, P::Negative(_)), span)?;
                self.expect(span, &actual, Some(&ty))?;
                Pat::Literal(val)
            }
            P::Path {
                contextual: false,
                names: path,
            } if path.len() == 1 && path[0] != "None" => {
                let name = &path[0];
                if !names.insert(name.clone()) {
                    return Err(invalid(span, "duplicate pattern binding"));
                }
                Pat::Bind(self.local(name, ty.clone(), mutable, span))
            }
            P::Path { .. } | P::Constructor(..) => {
                let (head, parts) = match &pattern.kind {
                    P::Constructor(head, args) => (head.as_ref(), args.as_slice()),
                    _ => (pattern, &[][..]),
                };
                let (_, variant, payload, _) = self.pattern_variant(head, &ty)?;
                let types = match payload {
                    VariantPayload::Unit => Vec::new(),
                    VariantPayload::Tuple(types) => types,
                    _ => return Err(invalid(span, "variant requires a record pattern")),
                };
                if parts.len() != types.len() {
                    return Err(invalid(span, "incorrect variant pattern arity"));
                }
                let parts = parts
                    .iter()
                    .zip(&types)
                    .enumerate()
                    .map(|(i, (part, ty))| Ok((i, self.pattern_inner(part, ty, mutable, names)?)))
                    .collect::<Result<_>>()?;
                Pat::Variant(variant, parts)
            }
            P::Tuple(parts) => {
                if parts.is_empty() && ty == Type::Void {
                    Pat::Wildcard
                } else {
                    let Type::Tuple(types) = &ty else {
                        return Err(invalid(span, "tuple pattern requires a tuple"));
                    };
                    if parts.len() != types.len() {
                        return Err(invalid(span, "incorrect tuple pattern arity"));
                    }
                    Pat::Tuple(
                        parts
                            .iter()
                            .zip(types)
                            .map(|(part, ty)| self.pattern_inner(part, ty, mutable, names))
                            .collect::<Result<_>>()?,
                    )
                }
            }
            P::Record(head, parts) => {
                let (fields, owner, variant) = if let Type::Struct(id, args) = &ty {
                    let P::Path {
                        contextual: false,
                        names: path,
                    } = &head.kind
                    else {
                        return Err(invalid(head.span, "expected a struct name"));
                    };
                    let names_ref: Vec<&str> = path.iter().map(String::as_str).collect();
                    let matches_self = names_ref.as_slice() == ["Self"]
                        && matches!(&self.env.self_ty, Some(Type::Struct(sid, _)) if sid == id);
                    if !matches_self {
                        let decl = self.checker.lookup_decl(head.span, &names_ref)?;
                        if !matches!(decl, Some(Declaration::Struct(found)) if found == *id) {
                            return Err(invalid(
                                head.span,
                                "record pattern names a different struct",
                            ));
                        }
                    }
                    let s = &self.program().structs[id.0];
                    let fields: Vec<CheckedField> = s
                        .fields
                        .iter()
                        .map(|f| CheckedField {
                            name: f.name.clone(),
                            is_pub: f.is_pub,
                            ty: f.ty.substitute_and_normalize(
                                self.program(),
                                &self.env.generics,
                                args,
                            ),
                            span: f.span,
                        })
                        .collect();
                    (fields, s.span, None)
                } else {
                    let (_, variant, payload, owner) = self.pattern_variant(head, &ty)?;
                    let VariantPayload::Record(fields) = payload else {
                        return Err(invalid(span, "expected a record payload"));
                    };
                    (fields, owner, Some(variant))
                };
                let mut seen = BTreeSet::new();
                let mut rest = false;
                let mut values = Vec::new();
                for (name, pat) in parts {
                    if matches!(pat.kind, P::Rest) {
                        if rest {
                            return Err(invalid(pat.span, "duplicate rest pattern"));
                        }
                        rest = true;
                        continue;
                    }
                    let (index, field) = self.visible_field(&fields, owner, name, pat.span)?;
                    if !seen.insert(index) {
                        return Err(invalid(pat.span, "duplicate field pattern"));
                    }
                    values.push((index, self.pattern_inner(pat, &field.ty, mutable, names)?));
                }
                if !rest && fields.len() != values.len() {
                    return Err(invalid(span, "record pattern needs every field or .."));
                }
                match (&ty, variant) {
                    (Type::Struct(id, _), _) => Pat::Record(*id, values),
                    (_, Some(id)) => Pat::Variant(id, values),
                    _ => unreachable!(),
                }
            }
            _ => return Err(unsupported(span, "pattern")),
        };
        Ok(CheckedPattern { ty, span, kind })
    }

    fn pattern_variant(
        &self,
        head: &ast::Pattern,
        expected: &Type,
    ) -> Result<(Type, VariantId, VariantPayload, Span)> {
        let P::Path { contextual, names } = &head.kind else {
            return Err(invalid(head.span, "expected a variant name"));
        };
        let (name, prefix) = names.split_last().unwrap();
        if !*contextual && !prefix.is_empty() {
            let prefix_refs: Vec<&str> = prefix.iter().map(String::as_str).collect();
            let matches_self = prefix_refs.as_slice() == ["Self"]
                && matches!(
                    (&self.env.self_ty, expected),
                    (Some(Type::Enum(a, _)), Type::Enum(b, _)) if a == b
                );
            if !matches_self {
                let Some(decl) = self.checker.lookup_decl(head.span, &prefix_refs)? else {
                    return Err(invalid(head.span, "unknown enum in pattern"));
                };
                if !matches!((decl, expected), (Declaration::Enum(id), Type::Enum(want, _)) if id == *want)
                {
                    return Err(invalid(head.span, "pattern names a different enum"));
                }
            }
        }
        self.variant(Some(expected), name, head.span)
    }

    fn irrefutable(&self, pattern: &CheckedPattern) -> bool {
        covered(
            self.program(),
            &self.env.generics,
            std::slice::from_ref(&pattern.ty),
            &[vec![Some(pattern)]],
        )
    }

    fn exhaustive(&self, ty: &Type, arms: &[CheckedArm], span: Span) -> Result<()> {
        let rows: Vec<_> = arms
            .iter()
            .filter(|arm| arm.guard.is_none())
            .map(|arm| vec![Some(&arm.pattern)])
            .collect();
        if covered(
            self.program(),
            &self.env.generics,
            std::slice::from_ref(ty),
            &rows,
        ) {
            Ok(())
        } else {
            Err(invalid(span, "non-exhaustive match"))
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Constructor {
    Variant(VariantId),
    Product,
    Bool(bool),
}

fn covered(
    program: &CheckedProgram,
    env: &GenericParams,
    types: &[Type],
    rows: &[Vec<Option<&CheckedPattern>>],
) -> bool {
    if rows.is_empty() {
        return matches!(types.first(), Some(Type::Never));
    }
    if rows
        .iter()
        .any(|row| row.iter().all(|pattern| wildcard(*pattern)))
    {
        return true;
    }
    let Some((first, rest)) = types.split_first() else {
        return true;
    };
    let variants = match first.normalize(program, env) {
        Type::Option(ty) => vec![
            (Constructor::Variant(VariantId::None), vec![]),
            (Constructor::Variant(VariantId::Some), vec![*ty]),
        ],
        Type::Result { ok, err } => vec![
            (Constructor::Variant(VariantId::Ok), vec![*ok]),
            (Constructor::Variant(VariantId::Err), vec![*err]),
        ],
        Type::Enum(id, args) => program.enums[id.0]
            .variants
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let payload = substitute_payload(program, env, &v.payload, &args);
                let field_types = match payload {
                    VariantPayload::Unit => Vec::new(),
                    VariantPayload::Tuple(ts) => ts,
                    VariantPayload::Record(fs) => fs.into_iter().map(|f| f.ty).collect(),
                };
                (Constructor::Variant(VariantId::Enum(id, i)), field_types)
            })
            .collect(),
        Type::Struct(id, args) => vec![(
            Constructor::Product,
            program.structs[id.0]
                .fields
                .iter()
                .map(|f| f.ty.substitute_and_normalize(program, env, &args))
                .collect(),
        )],
        Type::Tuple(types) => vec![(Constructor::Product, types)],
        Type::Bool => vec![
            (Constructor::Bool(false), vec![]),
            (Constructor::Bool(true), vec![]),
        ],
        Type::Never => return true,
        _ => {
            let rows: Vec<_> = rows
                .iter()
                .filter(|row| wildcard(row[0]))
                .map(|row| row[1..].to_vec())
                .collect();
            return !rows.is_empty() && covered(program, env, rest, &rows);
        }
    };
    variants.into_iter().all(|(tag, mut fields)| {
        let rows: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let mut expanded = vec![None; fields.len()];
                if let Some(pattern) = row[0].filter(|p| !wildcard(Some(p))) {
                    match &pattern.kind {
                        Pat::Variant(id, values) if tag == Constructor::Variant(*id) => {
                            for (index, value) in values {
                                expanded[*index] = Some(value);
                            }
                        }
                        Pat::Tuple(values) if tag == Constructor::Product => {
                            expanded
                                .iter_mut()
                                .zip(values)
                                .for_each(|(field, value)| *field = Some(value));
                        }
                        Pat::Record(_, values) if tag == Constructor::Product => {
                            for (index, value) in values {
                                expanded[*index] = Some(value);
                            }
                        }
                        Pat::Literal(Constant::Bool(value)) if tag == Constructor::Bool(*value) => {
                        }
                        _ => return None,
                    }
                }
                expanded.extend_from_slice(&row[1..]);
                Some(expanded)
            })
            .collect();
        fields.extend_from_slice(rest);
        covered(program, env, &fields, &rows)
    })
}

fn wildcard(pattern: Option<&CheckedPattern>) -> bool {
    pattern.is_none_or(|p| matches!(p.kind, Pat::Wildcard | Pat::Bind(_)))
}
