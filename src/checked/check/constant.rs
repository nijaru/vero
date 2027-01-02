use super::*;
use crate::checked::const_eval::validate_scalar_block;

impl Checker<'_> {
    pub(in crate::checked) fn constant(&mut self, id: DeclId) -> Result<(Type, Constant)> {
        if let Some(value) = self.constants.get(&id) {
            return Ok(value.clone());
        }
        let decl = self.hir.declaration(id);
        let DeclKind::Const { ty, value, .. } = &decl.kind else {
            return Err(invalid(decl.span, "expected a constant declaration"));
        };
        if !self.active_consts.insert(id) {
            return Err(invalid(decl.span, "cyclic constant definition"));
        }
        if self.active_consts.len() > 128 {
            return Err(crate::checked::const_expr::limit(
                decl.span,
                "constant dependency depth exceeds 128",
            ));
        }
        let mut env = TypeEnv::default();
        let ty = ty.as_ref().map(|ty| self.ty_in(ty, &mut env)).transpose()?;
        let checked = self.check_const_expression(value, ty.as_ref(), &env)?;
        let value = self.checked.eval_scalar(&checked, &[])?;
        let result = (checked.ty, value);
        self.active_consts.remove(&id);
        self.constants.insert(id, result.clone());
        Ok(result)
    }

    pub(in crate::checked) fn is_constant_context(&self) -> bool {
        self.const_context != 0
    }

    pub(in crate::checked) fn prepare_const_header(&mut self, id: FnId) -> Result<()> {
        let Some(&decl) = self.const_sources.get(&id) else {
            return Ok(());
        };
        if self.const_headers_done.contains(&id) {
            return Ok(());
        }
        if !self.const_headers_active.insert(id) {
            return Err(invalid(decl.span, "cyclic const fn signature"));
        }
        let pending = PendingFn {
            id,
            decl,
            impl_generics: GenericParams::default(),
            self_ty: None,
            impl_trait: None,
        };
        self.header(&pending)?;
        self.const_headers_active.remove(&id);
        self.const_headers_done.insert(id);
        Ok(())
    }

    pub(in crate::checked) fn prepare_const_fn(&mut self, id: FnId) -> Result<()> {
        let Some(&decl) = self.const_sources.get(&id) else {
            return Ok(());
        };
        self.prepare_const_header(id)?;
        if !self.const_bodies_started.insert(id) {
            return Ok(());
        }
        let DeclKind::Function(f) = &decl.kind else {
            unreachable!()
        };
        let signature = self.checked.functions[id.0].clone();
        if signature.result_header_err.is_some()
            || !signature.from_sources.is_empty()
            || !const_scalar(&signature.return_ty, true)
            || signature
                .params
                .iter()
                .any(|p| p.intent.access() == ParamIntent::Mut || !const_scalar(&p.ty, false))
        {
            return Err(invalid(
                decl.span,
                "const fn requires scalar parameters and result, without mutable access or failure",
            ));
        }
        let source = f
            .body
            .as_ref()
            .ok_or_else(|| invalid(decl.span, "const fn requires a body"))?;
        self.enter_const_context(decl.span)?;
        let result = body::check(
            self,
            signature.generics,
            None,
            None,
            &signature.params,
            &[],
            signature.return_ty,
            None,
            None,
            body::Owner::Function(id),
            source,
        );
        self.const_context -= 1;
        let (locals, block) = result?;
        validate_scalar_block(&self.checked, &block)?;
        self.checked.functions[id.0].locals = locals;
        self.checked.functions[id.0].body = block;
        self.checked.pending_const_bodies.remove(&id);
        Ok(())
    }

    fn enter_const_context(&mut self, span: Span) -> Result<()> {
        if self.const_context >= 64 {
            return Err(crate::checked::const_expr::limit(
                span,
                "constant checking dependency depth exceeds 64",
            ));
        }
        self.const_context += 1;
        Ok(())
    }

    fn check_const_expression(
        &mut self,
        source: &ast::Expr,
        hint: Option<&Type>,
        env: &TypeEnv,
    ) -> Result<CheckedExpr> {
        let checked = self.typed_const_expression(source, hint, env)?;
        crate::checked::const_eval::validate_scalar_expression(&self.checked, &checked)?;
        Ok(checked)
    }

    fn typed_const_expression(
        &mut self,
        source: &ast::Expr,
        hint: Option<&Type>,
        env: &TypeEnv,
    ) -> Result<CheckedExpr> {
        self.enter_const_context(source.span)?;
        let result = body::declaration_expression(self, env.clone(), source, hint, None);
        self.const_context -= 1;
        result
    }

    pub(in crate::checked) fn const_argument(
        &mut self,
        arg: &TypeArgument,
        expected: &Type,
        env: &mut TypeEnv,
    ) -> Result<Type> {
        let expr;
        let source = match arg {
            TypeArgument::Constant(expr) => expr,
            TypeArgument::Type(ty) => {
                return Err(invalid(
                    ty.span,
                    "expected a constant argument; use `const` before an expression",
                ));
            }
            TypeArgument::PathArg(ty) => {
                expr = type_as_expression(ty)?;
                &expr
            }
            TypeArgument::Named(_, value) => {
                return self.const_argument(value, expected, env);
            }
        };
        if matches!(expected, Type::Index(_)) && integer_literal(source) {
            // A contextually typed const literal is an Index only after
            // its value is proved in range. This does not coerce int places
            // or unchecked literals to Index at runtime call sites.
            let argument = self.const_expression_type(source, &Type::Int, env)?;
            let value = argument
                .as_const_integer()
                .expect("a checked integer literal");
            let arg = ConstExpr::typed_argument(expected.clone(), ConstExprKind::Integer(value));
            self.checked.validate_const_type(&arg, source.span)?;
            return Ok(arg);
        }
        self.const_expression_type(source, expected, env)
    }

    pub(in crate::checked) fn const_expression_type(
        &mut self,
        source: &ast::Expr,
        expected: &Type,
        env: &TypeEnv,
    ) -> Result<Type> {
        let checked = self.check_const_expression(source, Some(expected), env)?;
        self.expression_term(&checked)
    }

    pub(in crate::checked) fn array_length_argument(
        &mut self,
        arg: &TypeArgument,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Type> {
        let length = self.const_argument(arg, &Type::Int, env)?;
        self.check_length(&length, span)?;
        Ok(length)
    }

    pub(in crate::checked) fn check_length(&self, ty: &Type, span: Span) -> Result<()> {
        self.checked.validate_const_type(
            &Type::Array {
                elem: Box::new(Type::Void),
                len: Box::new(ty.clone()),
            },
            span,
        )
    }

    pub(in crate::checked) fn prepare_callback_default(
        &mut self,
        key: (FnId, usize),
    ) -> Result<()> {
        let Some((source, env)) = self.pending_callbacks.remove(&key) else {
            return Ok(());
        };
        let (id, index) = key;
        let function = &self.checked.functions[id.0];
        let arity = function.params.len();
        let ty = function.params[index].ty.clone();
        // An empty declaration scope excludes parameters and caller locals.
        // Only formation is constant; invocation is ordinary runtime code.
        let mut value = body::declaration_expression(self, env, &source, Some(&ty), Some(id))?;
        walk::walk_expr(&mut value, self.default_capabilities.entry(id).or_default());
        let (Type::Closure(shape), CheckedExprKind::Closure(captures)) = (value.ty, value.kind)
        else {
            return Err(invalid(
                source.span,
                "callback default requires a function or capture-free closure",
            ));
        };
        if !captures.is_empty() {
            return Err(invalid(
                source.span,
                "callback default cannot capture local values",
            ));
        }
        self.checked
            .parameter_defaults
            .entry(id)
            .or_insert_with(|| vec![None; arity])[index] = Some(ParameterDefault::Callback(shape));
        Ok(())
    }

    pub(super) fn parameter_default(
        &mut self,
        source: &ast::Expr,
        expected: &Type,
        env: &TypeEnv,
        owner: FnId,
    ) -> Result<ParameterDefault> {
        let mut checked = self.typed_const_expression(source, Some(expected), env)?;
        // Preserve the same checked facts as a body before folding the default.
        walk::walk_expr(
            &mut checked,
            self.default_capabilities.entry(owner).or_default(),
        );
        let scalar = |value: &CheckedExpr| -> Result<ConstExpr> {
            crate::checked::const_eval::validate_scalar_expression(&self.checked, value)?;
            let Type::Const(term) = self.expression_term(value)? else {
                unreachable!()
            };
            Ok(*term)
        };
        match &checked.kind {
            CheckedExprKind::Variant(VariantId::None, _) => Ok(ParameterDefault::Absent),
            CheckedExprKind::Variant(VariantId::Some, fields) => {
                scalar(&fields[0].1).map(ParameterDefault::Present)
            }
            _ => scalar(&checked).map(ParameterDefault::Scalar),
        }
    }

    fn expression_term(&self, checked: &CheckedExpr) -> Result<Type> {
        match expression_term(&self.checked, checked) {
            Ok(expr) => {
                let ty = Type::Const(Box::new(expr));
                if ty.has_generic() {
                    Ok(ty)
                } else {
                    self.checked.eval_const_type(&ty, checked.span)
                }
            }
            Err(_) => {
                let value = self.checked.eval_scalar(checked, &[])?;
                ConstExpr::value(checked.ty.clone(), value)
                    .ok_or_else(|| invalid(checked.span, "expected a scalar const argument"))
            }
        }
    }
}

pub(super) fn const_scalar(ty: &Type, allow_void: bool) -> bool {
    ty.integer_bounds().is_some()
        || matches!(ty, Type::Bool | Type::F32 | Type::F64 | Type::Index(_))
        || allow_void && matches!(ty, Type::Void | Type::Never)
}

pub(in crate::checked) fn expression_term(
    program: &CheckedProgram,
    expr: &CheckedExpr,
) -> Result<ConstExpr> {
    use CheckedExprKind as C;
    use ConstExprKind as T;
    let child = |e: &CheckedExpr| expression_term(program, e).map(Box::new);
    let kind = match &expr.kind {
        C::Literal(value) => literal_term(value),
        C::Const(id) => literal_term(&program.consts[id.0].value),
        C::ConstParam(i) => T::Param(*i),
        C::ConstValue(e) => return Ok((**e).clone()),
        C::Unary(op, e) => T::Unary(*op, child(e)?),
        C::Binary(op, a, b) => T::Binary(*op, child(a)?, child(b)?),
        C::Call(CallTarget::Builtin(BuiltinOp::Simd(SimdOp::ExactOrTrap)), args)
            if !matches!(expr.ty, Type::Simd(..)) =>
        {
            T::Exact(child(&args[0].value)?)
        }
        C::Catch(..) if super::super::const_eval::exact_trap_operand(expr).is_some() => T::Exact(
            child(super::super::const_eval::exact_trap_operand(expr).unwrap())?,
        ),
        C::Call(
            CallTarget::Builtin(
                BuiltinOp::Simd(SimdOp::Widen | SimdOp::RoundTo) | BuiltinOp::IndexWiden,
            ),
            args,
        ) if !matches!(expr.ty, Type::Simd(..)) => T::Convert(child(&args[0].value)?),
        C::Call(CallTarget::Function(id, ty), args) => T::Call(
            *id,
            ty.clone(),
            args.iter()
                .map(|a| Ok((a.parameter, expression_term(program, &a.value)?)))
                .collect::<Result<_>>()?,
        ),
        C::If(cond, yes, Some(no))
            if yes.statements.is_empty()
                && let CheckedCondition::Value(cond) = &**cond
                && let Some(yes) = &yes.tail =>
        {
            T::If(child(cond)?, child(yes)?, child(no)?)
        }
        C::Block(b)
            if b.statements.is_empty()
                && let Some(tail) = &b.tail =>
        {
            return expression_term(program, tail);
        }
        _ => return Err(invalid(expr.span, "expected a scalar type argument")),
    };
    Ok(ConstExpr {
        ty: expr.ty.clone(),
        kind,
    })
}

fn literal_term(value: &Constant) -> ConstExprKind {
    match value {
        Constant::Integer(n) => ConstExprKind::Integer(*n),
        Constant::Bool(b) => ConstExprKind::Bool(*b),
        Constant::Float(f) => ConstExprKind::Float(f.to_bits()),
        Constant::Str(s) => ConstExprKind::Str(s.clone()),
        Constant::Bytes(b) => ConstExprKind::Bytes(b.clone()),
    }
}

fn integer_literal(expr: &ast::Expr) -> bool {
    use crate::syntax::lexer::Literal;
    match &expr.kind {
        ExprKind::Literal(Literal::Integer { suffix: None, .. }) => true,
        ExprKind::Group(expr) | ExprKind::Unary("-", expr) => integer_literal(expr),
        _ => false,
    }
}

fn type_as_expression(ty: &ast::Type) -> Result<ast::Expr> {
    use ast::Expr as E;
    let TypeKind::Path(parts) = &ty.kind else {
        return Err(invalid(ty.span, "expected a const generic argument"));
    };
    let mut result = None;
    for part in parts {
        if !part.arguments.is_empty() {
            return Err(invalid(ty.span, "expected a const generic argument"));
        }
        result = Some(E {
            span: ty.span,
            kind: match result {
                None => ExprKind::Name(part.name.clone()),
                Some(base) => ExprKind::Field(Box::new(base), part.name.clone()),
            },
        });
    }
    Ok(result.unwrap())
}
