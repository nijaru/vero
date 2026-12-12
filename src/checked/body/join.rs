//! Local result inference for branches and arrays. Only effect-free tails can wait
//! for a sibling. Keep their checked statements and lexical bindings.
use super::*;
use crate::syntax::lexer::Literal;

enum Evidence {
    Independent,
    NeedsContext,
    Default(Type),
}

#[derive(Default)]
struct JoinContext {
    fallback: Option<Type>,
}

enum Branch<'a> {
    Checked(CheckedExpr),
    Tail(&'a ast::Expr),
    Block(
        &'a ast::Block,
        CheckedBlock,
        BTreeMap<String, LocalId>,
        Span,
    ),
}

impl Body<'_, '_> {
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

    fn prepare_branch<'a>(
        &mut self,
        expr: &'a ast::Expr,
        hint: Option<&Type>,
        context: &mut JoinContext,
    ) -> Result<Branch<'a>> {
        let mut inner = expr;
        while let E::Group(group) = &inner.kind {
            inner = group;
        }
        if hint.is_none()
            && let E::Block(source) = &inner.kind
        {
            let block = self.block_statements(source)?;
            if block.ty != Type::Never
                && let Some(tail) = source.tail.as_deref()
                && self.defer_tail(tail, context)?
            {
                return Ok(Branch::Block(
                    source,
                    block,
                    self.scopes.pop().unwrap(),
                    expr.span,
                ));
            }
            return Ok(Branch::Checked(
                self.arm_block(block, source, None, expr.span)?,
            ));
        }
        if hint.is_none() && self.defer_tail(expr, context)? {
            return Ok(Branch::Tail(expr));
        }
        Ok(Branch::Checked(self.value(expr, hint)?))
    }

    fn finish_branch(
        &mut self,
        value: Branch<'_>,
        ty: &Type,
        context: &JoinContext,
    ) -> Result<CheckedExpr> {
        let hint = (ty != &Type::Never)
            .then_some(ty)
            .or(context.fallback.as_ref());
        match value {
            Branch::Checked(body) => Ok(body),
            Branch::Tail(expr) => self.value(expr, hint),
            Branch::Block(source, block, locals, span) => {
                self.scopes.push(locals);
                self.arm_block(block, source, hint, span)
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
                    checked.push(value);
                }
                other => pending.push(other),
            }
        }
        for earlier in pending {
            checked.push(self.finish_branch(earlier, &Type::Never, &context)?);
        }
        let elem = elem
            .or(context.fallback)
            .or_else(|| checked.first().map(|value| value.ty.clone()))
            .ok_or_else(|| invalid(span, "empty array requires a contextual element type"))?;
        Ok((elem, checked))
    }

    pub(super) fn if_arms(
        &mut self,
        outer: usize,
        body: &ast::Block,
        otherwise: Option<&ast::Expr>,
        expected: Option<&Type>,
    ) -> Result<(CheckedBlock, Option<Box<CheckedExpr>>)> {
        let block = self.block_statements(body)?;
        let mut context = JoinContext::default();
        Ok(
            if let Some(other) = otherwise
                && expected.is_none()
                && block.ty != Type::Never
                && let Some(tail) = body.tail.as_deref()
                && self.defer_tail(tail, &mut context)?
            {
                // Only the context-dependent tail remains. Neither the
                // block's locals nor if-let bindings are visible in else.
                let inner = self.scopes.split_off(outer);
                let branch = self.prepare_branch(other, None, &mut context)?;
                let other = self.finish_branch(branch, &Type::Never, &context)?;
                self.scopes.extend(inner);
                let hint = (other.ty != Type::Never).then_some(&other.ty);
                let body = self.finish_block(block, body, hint, true)?;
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
                let fallback = expected.or_else(|| (body.ty != Type::Never).then_some(&body.ty));
                let otherwise = otherwise
                    .as_ref()
                    .map(|expr| self.value(expr, fallback))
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
        expected: Option<&Type>,
    ) -> Result<(Type, Vec<CheckedArm>)> {
        let mut ty = Type::Never;
        let mut context = JoinContext::default();
        let mut pending = Vec::with_capacity(arms.len());
        for arm in arms {
            let (pattern, guard) = self.arm_head(arm, &scrutinee.ty, scrutinee)?;
            let hint = expected.or_else(|| (ty != Type::Never).then_some(&ty));
            let value = self.prepare_branch(&arm.body, hint, &mut context)?;
            if let Branch::Checked(body) = &value {
                ty = self.join(&ty, &body.ty, body.span)?;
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
                cleanup: Vec::new(),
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
