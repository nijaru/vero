use super::*;
use super::{
    call::{CallHint, argument_intent},
    closure::is_scoped_callable,
};

impl CheckedExpr {
    // A copy or move still records its source place for ownership analysis,
    // but does not designate that storage for a subsequent write or loan.
    pub(super) fn require_storage(&self) -> Result<()> {
        if matches!(
            self.acquisition,
            Some(Acquisition::Copy | Acquisition::Move)
        ) {
            return Err(
                Diagnostic::invalid("V1003", "a copied or moved value is not a place")
                    .at(self.span),
            );
        }
        Ok(())
    }
}

impl Body<'_, '_> {
    pub(super) fn own(&self, mut expr: CheckedExpr) -> Result<CheckedExpr> {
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
                "cannot move non-Copy element out of an indexed range",
            )
            .at(expr.span));
        }
        if !self.is_copy(&expr.ty) {
            self.check_project_move(&expr)?;
            if matches!(expr.kind, C::Project(..)) {
                expr.acquisition = Some(Acquisition::Move);
            }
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

    pub(super) fn check_project_move(&self, expr: &CheckedExpr) -> Result<()> {
        if expr.place().is_some_and(|p| {
            p.projections
                .iter()
                .any(|part| matches!(part, Projection::BoxPayload))
        }) {
            return Err(invalid(
                expr.span,
                "cannot move a payload or field out of a Box",
            ));
        }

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

    // A fresh exclusive descriptor can lend its backing without a writable
    // binding. This does not let a call replace an arbitrary receiver or
    // borrow an owner temporary. Projections still need ordinary place checks.
    pub(super) fn reborrow_receiver(&self, expr: &CheckedExpr) -> Result<()> {
        if matches!(
            expr.ty,
            Type::MutSpan(_) | Type::Table(TableKind::Exclusive, _)
        ) && !matches!(expr.kind, C::Place(_) | C::Project(..))
        {
            expr.require_storage()
        } else {
            self.writable_expr(expr)
        }
    }

    pub(super) fn writable_expr(&self, expr: &CheckedExpr) -> Result<()> {
        expr.require_storage()?;
        super::super::pool::reject_pool_view_write(expr)?;
        match &expr.kind {
            C::Place(place) => self.writable(place),
            C::Project(base, Projection::Index(_)) => {
                if matches!(base.ty, Type::MutSpan(_)) {
                    Ok(())
                } else {
                    Err(Diagnostic::invalid(
                        "V1003",
                        "cannot mutate through a read-only range or temporary",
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

    pub(super) fn yield_place(&mut self, source: &ast::Expr, span: Span) -> Result<CheckedStmt> {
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
        value.require_storage()?;
        let place = value
            .place()
            .filter(|p| {
                p.root == LocalId(0) || self.projection_roots.get(&p.root) == Some(&LocalId(0))
            })
            .ok_or_else(|| {
                invalid(
                    value.span,
                    "yield must lend a direct place in the receiver footprint",
                )
            })?;
        if contract.intent == ProjectionIntent::Mut {
            self.check_pointer_slot(ParamIntent::Mut, &value, Some(&contract.ty))?;
            self.writable(place)?;
        }
        value.acquisition = Some(match contract.intent {
            ProjectionIntent::Read => Acquisition::Read,
            ProjectionIntent::Mut => Acquisition::Mut,
        });
        self.yield_sites.insert(value.id, value.span);
        Ok(CheckedStmt::Yield(value))
    }

    pub(super) fn projection_call(
        &mut self,
        accessor: FnId,
        type_args: Vec<Type>,
        args: Vec<CheckedArgument>,
        span: Span,
        projection: ProjectionUse<'_>,
    ) -> Result<(Type, C)> {
        let ProjectionUse {
            context,
            required,
            pattern,
            body,
            otherwise,
        } = projection;
        let contract = self.program().functions[accessor.0]
            .accessor
            .as_ref()
            .unwrap();
        if contract.always != required {
            return Err(invalid(
                span,
                if required {
                    "accessor can skip the body; use if let"
                } else if self.program().functions[accessor.0]
                    .result_header_err
                    .is_some()
                {
                    "fallible accessor requires with; handle the block result with ? or catch"
                } else {
                    "accessor always yields; use with"
                },
            ));
        }
        let receiver = &args[0].value;
        receiver.require_storage()?;
        let Some(place) = receiver.place() else {
            return Err(unsupported(
                receiver.span,
                "accessor receivers other than direct places",
            ));
        };
        let root = self.projection_roots.get(&place.root).copied();
        let receiver_param = &self.program().functions[accessor.0].params[0];
        // A shared read follows the binding's existing loan. Publishing
        // a replacement would also need the original destination.
        if self.locals[place.root.0].borrowed
            && root.is_none()
            && receiver_param.intent.access() != ParamIntent::Read
        {
            return Err(unsupported(
                receiver.span,
                "mutable accessor through a borrowed binding",
            ));
        }
        if place
            .projections
            .iter()
            .any(|p| matches!(p, Projection::Column(..)))
        {
            return Err(unsupported(
                receiver.span,
                "accessor receiver through a column",
            ));
        }
        let root = root.unwrap_or(place.root);
        let ty =
            contract
                .ty
                .substitute_and_normalize(self.program(), &self.env.generics, &type_args);
        self.checker.check_view_storage(&ty, &self.env, span)?;
        for arg in &args {
            self.checker
                .check_view_storage(&arg.value.ty, &self.env, arg.value.span)?;
        }
        // A guard or span lends the storage-eligible payload it protects; its
        // dependency keeps the backing alive but is not a payload alias.
        let map_entry = matches!(receiver.ty, Type::Map { .. })
            && self.program().functions[accessor.0].span == builtin_span()
            && root == place.root;
        if !map_entry
            && !contract.publish_receiver
            && receiver_param.intent.access() != ParamIntent::Read
            && ((matches!(receiver.ty, Type::Map { .. })
                && ty.may_carry_view(self.program(), &self.env.generics))
                || ty.is_view_in(self.program(), &self.env.generics))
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
        let outer = self.scopes.len();
        self.scopes.push(BTreeMap::new());
        let binding = self.bind_local(name, ty, mutable, pattern.span)?;
        self.locals[binding.0].borrowed = true;
        self.projection_roots.insert(binding, root);
        let (ty, body, otherwise) = if required {
            let error = self.program().functions[accessor.0]
                .result_header_err
                .as_ref()
                .map(|err| {
                    err.substitute_and_normalize(self.program(), &self.env.generics, &type_args)
                });
            let expected = match (error.as_ref(), context) {
                (Some(_), CallHint::Success(ty)) => Some(ty),
                (Some(_), CallHint::Exact(Some(Type::Result { ok, .. }))) => Some(ok.as_ref()),
                (Some(_), _) => None,
                (None, _) => context.exact(),
            };
            let body = self.join_block(body, context, expected)?;
            self.scopes.pop();
            let ty = if let Some(err) = error {
                // A diverging hit leaves only acquisition failure. Keep unit
                // as the default success type for a statement-like body.
                let ok = if body.ty == Type::Never {
                    expected.cloned().unwrap_or(Type::Void)
                } else {
                    body.ty.clone()
                };
                Type::result(ok, err)
            } else {
                body.ty.clone()
            };
            (ty, body, None)
        } else {
            self.if_arms(outer, body, otherwise, context, span)?
        };
        self.projection_roots.remove(&binding);
        Ok((
            ty,
            C::WithProjection {
                accessor,
                type_args,
                args,
                binding,
                body,
                otherwise,
            },
        ))
    }

    pub(super) fn project(
        &mut self,
        base: CheckedExpr,
        projection: Projection,
        ty: Type,
        span: Span,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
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
        self.finish_expr(span, ty, kind, expected)
    }

    pub(super) fn require_replaceable(&self, place: &CheckedPlace) -> Result<()> {
        if place.projections.is_empty() && self.range_parameters.contains(&place.root) {
            return Err(invalid(
                place.span,
                "cannot rebind a borrowed range; use `mut dst: view [T]` or `mut dst: view mut [T]` for a replaceable descriptor",
            ));
        }
        Ok(())
    }

    pub(super) fn writable(&self, place: &CheckedPlace) -> Result<()> {
        let local = &self.locals[place.root.0];
        let mut ty = local.ty.clone();
        let mut writable = local.mutable;
        for part in &place.projections {
            ty = match (part, self.normalize(&ty)) {
                (Projection::BoxPayload, Type::Box(elem)) => *elem,
                (Projection::Index(_), ty) if self.program().gpu.descriptor(&ty).is_some() => {
                    use super::super::gpu::GpuType;
                    let (kind, args) = self.program().gpu.descriptor(&ty).unwrap();
                    writable &= kind == GpuType::MutSpan;
                    if kind == GpuType::Tile {
                        let id = self
                            .program()
                            .gpu
                            .types
                            .iter()
                            .find(|(_, (k, _))| *k == GpuType::TileRow)
                            .unwrap()
                            .0;
                        Type::Struct(*id, vec![args[0].clone(), args[2].clone()])
                    } else {
                        args[0].clone()
                    }
                }
                (Projection::Index(_), Type::Span(elem)) => {
                    if writable {
                        let message = if matches!(local.ty, Type::Span(_)) {
                            let name = &local.name;
                            let item = elem.display_in(self.program(), &self.env.generics);
                            format!(
                                "cannot mutate an immutable place through a shared view; use `mut {name}: [{item}]` for element access"
                            )
                        } else {
                            "cannot mutate an immutable place through a shared view; store a `view mut [T]` for element access".into()
                        };
                        return Err(Diagnostic::invalid("V1003", message).at(place.span));
                    }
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

    pub(super) fn field(&self, ty: &Type, name: &str, span: Span) -> Result<(usize, Type)> {
        match self.normalize(ty) {
            Type::ArenaVal(elem) | Type::Pool(PoolKind::PoolView, elem) => {
                self.field(&elem, name, span)
            }
            Type::Struct(id, args) => {
                let s = &self.program().structs[id.0];
                let (index, field) = self.visible_field(&s.fields, s.span, name, span)?;
                self.checker.note_field(span, name, id, index);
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

    pub(super) fn visible_field<'t>(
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
}

// A marker denotes a path that can fall through having yielded. A return
// kills that path; a loop back edge must never be reached with a marker.
// Yields in value operands (and other unhandled shapes) are not continuations.
pub(super) struct YieldShape {
    pub(super) unvisited: BTreeMap<ExprId, Span>,
}

impl YieldShape {
    pub(super) fn check(mut self, block: &CheckedBlock) -> Result<()> {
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
                exit: Exit::Return | Exit::ReturnOk,
                value: None,
                ..
            }
        ) {
            return Ok(None);
        }
        let site = match &expr.kind {
            C::Block(block) => self.block(block, prior)?,
            C::Propagate { value, .. } | C::Catch(value, _)
                if matches!(value.kind, C::WithProjection { .. }) =>
            {
                self.expr(value, prior)?
            }
            // A value-producing caller block is an operand, not a place
            // to forward the provider's suspended continuation.
            C::WithProjection { body, .. } if !matches!(body.ty, Type::Void | Type::Never) => None,
            C::If(_, body, otherwise)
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
            C::Match(_, arms) => {
                // Only arm bodies are continuations. Check each independently,
                // retaining a witness from any yielded path that falls through.
                let mut site = None;
                for arm in arms {
                    let branch = self.expr(&arm.body, prior)?;
                    site = site.or(branch);
                }
                site
            }
            C::Loop(_, head, body) if !matches!(head.as_ref(), CheckedLoopHead::Loop) => {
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

pub(super) fn projects_through_span(expr: &CheckedExpr) -> bool {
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
