//! Local result inference for branches and arrays. Only effect-free tails can wait
//! for a sibling. Keep their checked statements and lexical bindings.
use super::call::CallHint;
use super::*;
use crate::syntax::lexer::Literal;

// A sibling pointer can supply closure parameter types, but must not
// constrain an already typed pointer before the two signatures are joined.
pub(super) fn sibling_hint<'a>(ty: &'a Type, source: &ast::Expr) -> Option<&'a Type> {
    fn closure_tail(expr: &ast::Expr) -> bool {
        match &expr.kind {
            E::Closure { .. } => true,
            E::Group(inner) | E::Comptime(inner) => closure_tail(inner),
            E::Block(block) => block.tail.as_deref().is_some_and(closure_tail),
            E::If {
                body, otherwise, ..
            } => {
                body.tail.as_deref().is_some_and(closure_tail)
                    || otherwise.as_deref().is_some_and(closure_tail)
            }
            E::Match { arms, .. } => arms.iter().any(|arm| closure_tail(&arm.body)),
            _ => false,
        }
    }
    (ty != &Type::Never && (!matches!(ty, Type::FnPointer(_)) || closure_tail(source)))
        .then_some(ty)
}

// A value crossing a join needs one storable representation, independent
// of which function was selected. Direct arguments retain their shape.
pub(super) fn callable_join(expected: Option<&Type>) -> Option<Type> {
    let Type::Callable(want) = expected? else {
        return None;
    };
    // Retain the invocation contract until each literal has been checked.
    // Only a capture-free result is canonicalized to a plain pointer.
    Some(Type::FnPointer(want.clone()))
}

enum Evidence {
    Independent,
    NeedsContext,
    Default(Type),
}

#[derive(Default)]
struct JoinContext {
    fallback: Option<Type>,
    known: Option<Type>,
    fields: Vec<JoinContext>,
    result: Option<Box<[JoinContext; 2]>>,
}

impl JoinContext {
    // Combine defaults only after all siblings have contributed their types.
    fn resolved(&self) -> Option<Type> {
        if let Some(ty) = &self.known {
            return Some(ty.clone());
        }
        if let Some(parts) = &self.result {
            return Some(Type::result(parts[0].resolved()?, parts[1].resolved()?));
        }
        if !self.fields.is_empty() {
            return self
                .fields
                .iter()
                .map(Self::resolved)
                .collect::<Option<Vec<_>>>()
                .map(Type::Tuple);
        }
        self.fallback.clone()
    }
}

enum Branch<'a> {
    Checked(Box<CheckedExpr>),
    Tail(&'a ast::Expr),
    Tuple(Span, Vec<Branch<'a>>),
    Result(Span, &'a str, Option<ParamIntent>, Box<Branch<'a>>),
    Block(
        Box<Branch<'a>>,
        CheckedBlock,
        BTreeMap<String, LocalId>,
        Span,
    ),
}

impl Body<'_, '_> {
    // Only result expressions inherit a partial callback hint. Unsolved
    // callee parameters are never types in the caller's environment.
    pub(super) fn join_value(
        &mut self,
        expr: &ast::Expr,
        context: CallHint<'_>,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        if matches!(context, CallHint::Closure(..)) {
            let value = self.expr_inner(expr, context, false)?;
            self.own(value)
        } else {
            self.value(expr, expected)
        }
    }

    pub(super) fn join_block(
        &mut self,
        source: &ast::Block,
        context: CallHint<'_>,
        expected: Option<&Type>,
    ) -> Result<CheckedBlock> {
        let block = self.block_statements(source)?;
        if matches!(context, CallHint::Closure(..))
            && block.ty != Type::Never
            && let Some(tail) = &source.tail
        {
            let value = self.join_value(tail, context, None)?;
            self.complete_block(block, value, None, source.span)
        } else {
            self.finish_block(block, source, expected, true)
        }
    }

    fn evidence(&self, expr: &ast::Expr) -> Result<Evidence> {
        use Evidence::*;
        Ok(match &expr.kind {
            E::Group(inner) => self.evidence(inner)?,
            E::Block(block)
                if block.statements.is_empty()
                    && let Some(tail) = &block.tail =>
            {
                self.evidence(tail)?
            }
            E::Array(items) => {
                // A row can wait only if every cell can wait. Preserve its
                // shape when lifting a numeric default to the outer join.
                let mut row = JoinContext::default();
                for item in items {
                    if !self.defer_tail(item, &mut row)? {
                        return Ok(Independent);
                    }
                }
                match row.fallback {
                    Some(elem) => Default(Type::Array {
                        elem: Box::new(elem),
                        len: Box::new(Type::const_integer(items.len() as i128)),
                    }),
                    None => NeedsContext,
                }
            }
            E::Case(_) => NeedsContext,
            E::Name(name) if self.find_local(name).is_none() && self.lookup(expr)?.is_none() => {
                NeedsContext
            }
            E::Literal(Literal::Integer { suffix: None, .. }) => Default(Type::Int),
            E::Literal(Literal::Float { suffix: None, .. }) => Default(Type::F64),
            E::Unary("-", inner) if super::expr::untyped_number(inner) => self.evidence(inner)?,
            E::Call(callee, args)
                if let [arg] = args.as_slice()
                    && arg.name.is_none()
                    && matches!(&callee.kind, E::Name(name) | E::Case(name) if name == "Some")
                    && matches!(self.evidence(callee)?, NeedsContext) =>
            {
                match self.evidence(&arg.value)? {
                    Independent => Independent,
                    NeedsContext => NeedsContext,
                    Default(elem) => Default(Type::Option(Box::new(elem))),
                }
            }
            _ => Independent,
        })
    }

    fn defer_tail(&self, expr: &ast::Expr, context: &mut JoinContext) -> Result<bool> {
        match self.evidence(expr)? {
            Evidence::Independent => return Ok(false),
            Evidence::NeedsContext => {}
            Evidence::Default(ty) => {
                context.fallback.get_or_insert(ty);
            }
        }
        Ok(true)
    }

    fn prepare_component<'a>(
        &mut self,
        item: &'a ast::Expr,
        field: &mut JoinContext,
    ) -> Result<Branch<'a>> {
        let value = self.prepare_branch(item, None, field)?;
        if let Branch::Checked(body) = &value
            && body.ty != Type::Never
        {
            field.known.get_or_insert_with(|| body.ty.clone());
        }
        Ok(value)
    }

    fn prepare_tail<'a>(
        &mut self,
        expr: &'a ast::Expr,
        context: &mut JoinContext,
    ) -> Result<Option<Branch<'a>>> {
        let mut inner = expr;
        while let E::Group(group) = &inner.kind {
            inner = group;
        }
        if let E::Call(callee, args) = &inner.kind
            && let E::Name(name) = &callee.kind
            && matches!(name.as_str(), "Ok" | "Err")
            && let [arg] = args.as_slice()
            && arg.name.is_none()
            && matches!(self.evidence(callee)?, Evidence::NeedsContext)
        {
            if !context.fields.is_empty() {
                return Err(invalid(expr.span, "expected a tuple, found a result"));
            }
            let parts = context.result.get_or_insert_with(Default::default);
            let payload =
                self.prepare_component(&arg.value, &mut parts[usize::from(name == "Err")])?;
            if let (Some(ok), Some(err)) = (&parts[0].known, &parts[1].known) {
                context.known = Some(Type::result(ok.clone(), err.clone()));
            }
            let (_, written) = super::call::argument_intent(&arg.value);
            return Ok(Some(Branch::Result(
                expr.span,
                name,
                written,
                Box::new(payload),
            )));
        }
        if let E::Tuple(items) = &inner.kind
            && !items.is_empty()
        {
            if context.result.is_some() {
                return Err(invalid(expr.span, "expected a result, found a tuple"));
            }
            if context.fields.is_empty() {
                context
                    .fields
                    .resize_with(items.len(), JoinContext::default);
            } else if context.fields.len() != items.len() {
                return Err(invalid(
                    expr.span,
                    format!(
                        "expected {} tuple fields, found {}",
                        context.fields.len(),
                        items.len()
                    ),
                ));
            }
            let mut fields = Vec::with_capacity(items.len());
            for (item, field) in items.iter().zip(&mut context.fields) {
                fields.push(self.prepare_component(item, field)?);
            }
            // A complete product can also contextualize a later nonliteral
            // (for example, a generic call returning the whole tuple).
            context.known = context
                .fields
                .iter()
                .map(|field| field.known.clone())
                .collect::<Option<Vec<_>>>()
                .map(Type::Tuple);
            return Ok(Some(Branch::Tuple(expr.span, fields)));
        }
        Ok(self
            .defer_tail(expr, context)?
            .then_some(Branch::Tail(expr)))
    }

    fn prepare_branch<'a>(
        &mut self,
        expr: &'a ast::Expr,
        hint: Option<&Type>,
        context: &mut JoinContext,
    ) -> Result<Branch<'a>> {
        if let Some(ty) = hint.or(context.known.as_ref()) {
            return Ok(Branch::Checked(Box::new(self.value(expr, Some(ty))?)));
        }
        let mut inner = expr;
        while let E::Group(group) = &inner.kind {
            inner = group;
        }
        if let E::Block(source) = &inner.kind {
            let block = self.block_statements(source)?;
            if block.ty != Type::Never
                && let Some(tail) = source.tail.as_deref()
                && let Some(pending) = self.prepare_tail(tail, context)?
            {
                return Ok(Branch::Block(
                    Box::new(pending),
                    block,
                    self.scopes.pop().unwrap(),
                    expr.span,
                ));
            }
            return Ok(Branch::Checked(Box::new(
                self.arm_block(block, source, None, expr.span)?,
            )));
        }
        if let Some(value) = self.prepare_tail(expr, context)? {
            return Ok(value);
        }
        Ok(Branch::Checked(Box::new(self.value(expr, hint)?)))
    }

    fn finish_branch(
        &mut self,
        value: Branch<'_>,
        ty: &Type,
        context: &JoinContext,
    ) -> Result<CheckedExpr> {
        let hint = (ty != &Type::Never)
            .then_some(ty)
            .or(context.known.as_ref())
            .or(context.fallback.as_ref());
        match value {
            Branch::Checked(body) => Ok(*body),
            Branch::Tail(expr) => self.value(expr, hint),
            Branch::Result(span, name, written, payload) => {
                let parts = context.result.as_ref().unwrap();
                let inferred;
                let expected = if let Some(ty) = hint {
                    ty
                } else {
                    inferred = context.resolved().ok_or_else(|| {
                        let missing = if parts[0].resolved().is_none() {
                            "success"
                        } else {
                            "error"
                        };
                        invalid(
                            span,
                            format!(
                                "cannot infer the {missing} type of Result; supply a result type"
                            ),
                        )
                    })?;
                    &inferred
                };
                let (ty, id, shape, _) = self.variant(Some(expected), name, span)?;
                let VariantPayload::Tuple(types) = shape else {
                    return Err(invalid(span, "expected a single-payload variant"));
                };
                let [want] = types.as_slice() else {
                    return Err(invalid(span, "incorrect variant arity"));
                };
                let field = &parts[usize::from(name == "Err")];
                let value = self.finish_branch(*payload, want, field)?;
                self.require_take(&value, written, None)?;
                self.expect(value.span, &value.ty, Some(want))?;
                let result = self.node(span, ty, C::Variant(id, vec![(0, value)]));
                self.own(result)
            }
            Branch::Tuple(span, fields) => {
                let mut values = Vec::with_capacity(fields.len());
                for (i, (value, field)) in fields.into_iter().zip(&context.fields).enumerate() {
                    let want = match hint {
                        Some(Type::Tuple(types)) => types.get(i),
                        _ => None,
                    }
                    .or(field.known.as_ref());
                    let item = self.finish_branch(value, want.unwrap_or(&Type::Never), field)?;
                    self.expect(item.span, &item.ty, want)?;
                    values.push(item);
                }
                let ty = Type::Tuple(values.iter().map(|v| v.ty.clone()).collect());
                self.expect(span, &ty, hint)?;
                let tuple = self.node(span, ty, C::Tuple(values));
                self.own(tuple)
            }
            Branch::Block(tail, block, locals, span) => {
                self.scopes.push(locals);
                let value = self.finish_branch(*tail, ty, context)?;
                let block = self.complete_block(block, value, hint, span)?;
                let value = self.node(span, block.ty.clone(), C::Block(block));
                self.own(value)
            }
        }
    }

    pub(super) fn array_elements(
        &mut self,
        items: &[ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, Vec<CheckedExpr>)> {
        let mut context = JoinContext::default();
        let mut pending = Vec::new();
        let mut checked = Vec::with_capacity(items.len());
        let mut elem = expected.cloned();
        for item in items {
            if let Some(ty) = &elem {
                checked.push(self.value(item, Some(ty))?);
                continue;
            }
            // Check statements now. Only the prefix lacking a type needs
            // to wait for the first independently typed element.
            match self.prepare_branch(item, None, &mut context)? {
                Branch::Checked(value) if value.ty != Type::Never => {
                    for earlier in pending.drain(..) {
                        checked.push(self.finish_branch(earlier, &value.ty, &context)?);
                    }
                    elem = Some(value.ty.clone());
                    checked.push(*value);
                }
                other => pending.push(other),
            }
        }
        for earlier in pending {
            let value =
                self.finish_branch(earlier, elem.as_ref().unwrap_or(&Type::Never), &context)?;
            if elem.is_none() && value.ty != Type::Never {
                elem = Some(value.ty.clone());
            }
            checked.push(value);
        }
        let elem = elem
            .or_else(|| (!checked.is_empty()).then_some(Type::Never))
            .ok_or_else(|| invalid(span, "empty array requires a contextual element type"))?;
        Ok((elem, checked))
    }

    pub(super) fn if_arms(
        &mut self,
        outer: usize,
        body: &ast::Block,
        otherwise: Option<&ast::Expr>,
        hint: CallHint<'_>,
        span: Span,
    ) -> Result<(Type, CheckedBlock, Option<Box<CheckedExpr>>)> {
        let (body, otherwise) = self.check_if_arms(outer, body, otherwise, hint)?;
        let ty = self.join(
            &body.ty,
            otherwise.as_ref().map_or(&Type::Void, |e| &e.ty),
            hint.exact(),
            span,
        )?;
        Ok((ty, body, otherwise))
    }

    fn check_if_arms(
        &mut self,
        outer: usize,
        body: &ast::Block,
        otherwise: Option<&ast::Expr>,
        hint: CallHint<'_>,
    ) -> Result<(CheckedBlock, Option<Box<CheckedExpr>>)> {
        if matches!(hint, CallHint::Closure(..))
            && let Some(other) = otherwise
        {
            let body = self.join_block(body, hint, None)?;
            self.scopes.pop();
            return Ok((body, Some(Box::new(self.join_value(other, hint, None)?))));
        }
        let expected = hint.exact();
        let pointer = otherwise.and_then(|_| callable_join(expected));
        let expected = pointer.as_ref().or(expected);
        let block = self.block_statements(body)?;
        let mut context = JoinContext::default();
        Ok(
            if let Some(other) = otherwise
                && expected.is_none()
                && block.ty != Type::Never
                && let Some(tail) = body.tail.as_deref()
                && let Some(pending) = self.prepare_tail(tail, &mut context)?
            {
                // Only the context-dependent tail remains. Neither the
                // block's locals nor if-let bindings are visible in else.
                let inner = self.scopes.split_off(outer);
                let branch = self.prepare_branch(other, None, &mut context)?;
                let other = self.finish_branch(branch, &Type::Never, &context)?;
                self.scopes.extend(inner);
                let hint = (other.ty != Type::Never).then_some(&other.ty);
                let tail = self.finish_branch(pending, &other.ty, &context)?;
                let body = self.complete_block(block, tail, hint, body.span)?;
                self.scopes.pop();
                (body, Some(Box::new(other)))
            } else {
                let hint = if otherwise.is_some() {
                    expected
                } else {
                    Some(&Type::Void)
                };
                let body = self.finish_block(block, body, hint, true)?;
                self.scopes.pop();
                let otherwise = otherwise
                    .map(|expr| self.value(expr, expected.or_else(|| sibling_hint(&body.ty, expr))))
                    .transpose()?
                    .map(Box::new);
                (body, otherwise)
            },
        )
    }

    pub(super) fn match_arms(
        &mut self,
        scrutinee: &CheckedExpr,
        arms: &[ast::Arm],
        call_hint: CallHint<'_>,
    ) -> Result<(Type, Vec<CheckedArm>)> {
        let expected = call_hint.exact();
        let mut ty = Type::Never;
        let mut context = JoinContext::default();
        let pointer = callable_join(expected);
        let expected = pointer.as_ref().or(expected);
        let mut pending = Vec::with_capacity(arms.len());
        for arm in arms {
            let (pattern, guard) = self.arm_head(arm, &scrutinee.ty, scrutinee)?;
            let hint = expected.or_else(|| sibling_hint(&ty, &arm.body));
            let value = if matches!(call_hint, CallHint::Closure(..)) {
                Branch::Checked(Box::new(self.join_value(&arm.body, call_hint, None)?))
            } else {
                self.prepare_branch(&arm.body, hint, &mut context)?
            };
            if let Branch::Checked(body) = &value {
                ty = self.join(&ty, &body.ty, expected, body.span)?;
            }
            self.scopes.pop();
            pending.push((pattern, guard, value));
        }
        let mut checked = Vec::with_capacity(arms.len());
        for (pattern, guard, value) in pending {
            let body = self.finish_branch(value, &ty, &context)?;
            if ty == Type::Never {
                ty = body.ty.clone();
            }
            checked.push(CheckedArm {
                pattern,
                guard,
                body,
            });
        }
        Ok((ty, checked))
    }

    fn arm_block(
        &mut self,
        block: CheckedBlock,
        source: &ast::Block,
        hint: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let block = self.finish_block(block, source, hint, true)?;
        let value = self.node(span, block.ty.clone(), C::Block(block));
        self.own(value)
    }
}
