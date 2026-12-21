use super::call::partial_subst;
use super::*;

enum VariantArgs<'a> {
    Tuple(&'a [&'a ast::Expr]),
    Record(&'a [ast::Argument]),
}

impl Body<'_, '_> {
    pub(super) fn resolve_explicit_type_args(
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

    pub(super) fn written_generic_args(
        &mut self,
        decl: Declaration,
        args: &[ast::TypeArgument],
        span: Span,
    ) -> Result<Option<Vec<Type>>> {
        let (params, nominal) = match decl {
            Declaration::Function(id) => {
                self.checker.prepare_const_header(id)?;
                let f = &self.program().functions[id.0];
                (
                    GenericParams {
                        params: f.generics.params[f.impl_generic_count..].to_vec(),
                        predicates: vec![],
                    },
                    false,
                )
            }
            Declaration::Struct(id) => (self.program().structs[id.0].generics.clone(), true),
            Declaration::Enum(id) => (self.program().enums[id.0].generics.clone(), true),
            Declaration::Trait(id) => (self.program().traits[id.0].generics.clone(), false),
            _ => return Ok(None),
        };
        if nominal {
            self.checker
                .resolve_nominal_args(args, &params, &mut self.env, span)
                .map(Some)
        } else {
            self.checker
                .resolve_written_generic_args(args, &params.params, &mut self.env, span)
                .map(Some)
        }
    }

    pub(super) fn expr_generic_args(args: &[ast::Expr]) -> Vec<ast::TypeArgument> {
        args.iter()
            .map(|arg| match expr_to_ast_type(arg) {
                Ok(ty) => ast::TypeArgument::Type(ty),
                Err(_) => ast::TypeArgument::Constant(arg.clone()),
            })
            .collect()
    }

    pub(super) fn resolve_expr_type_args(
        &mut self,
        args: &[ast::Expr],
        pointee: bool,
    ) -> Result<Vec<Type>> {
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
    fn alias_head(&mut self, expr: &ast::Expr) -> Result<Option<Type>> {
        let head = match &expr.kind {
            E::Specialize(inner, _) | E::Index(inner, _) => inner.as_ref(),
            _ => expr,
        };
        let Some(Declaration::Alias(id)) = self.lookup_decl(head)? else {
            return Ok(None);
        };
        let converted;
        let args = match &expr.kind {
            E::Specialize(_, args) => args.as_slice(),
            E::Index(_, args) => {
                converted = Self::expr_generic_args(args);
                &converted
            }
            _ => &[],
        };
        self.checker
            .alias_type(id, args, &mut self.env, expr.span)
            .map(Some)
    }

    pub(super) fn scalar_head(&mut self, expr: &ast::Expr) -> Result<Option<Type>> {
        if let E::Name(target) = &expr.kind
            && self.find_local(target).is_none()
            && self.lookup(expr)?.is_none()
        {
            return Ok(scalar(target));
        }
        self.alias_head(expr)
    }

    pub(super) fn type_head_expr(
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
        // Alias arguments bind the alias, not necessarily the target's
        // parameters (they may be reordered, fixed, or unused).
        if let Some(ty) = self.alias_head(expr)? {
            let (decl, args) = match ty {
                Type::Struct(id, args) => (Declaration::Struct(id), args),
                Type::Enum(id, args) => (Declaration::Enum(id), args),
                Type::List(t) => (Declaration::List, vec![*t]),
                Type::Box(t) => (Declaration::Box, vec![*t]),
                Type::Deque(t) => (Declaration::Deque, vec![*t]),
                Type::Map { key, value } => (Declaration::Map, vec![*key, *value]),
                Type::Pool(kind, t) => (Declaration::Pool(kind), vec![*t]),
                Type::Sync(kind, t) => (Declaration::Sync(kind), vec![*t]),
                Type::Table(kind, t) => (Declaration::Table(kind), vec![*t]),
                Type::Text => (Declaration::Text(TextType::Text), vec![]),
                Type::TextBuilder => (Declaration::Text(TextType::Builder), vec![]),
                Type::Str => (Declaration::Text(TextType::Str), vec![]),
                Type::File => (Declaration::File, vec![]),
                Type::Arena => (Declaration::Arena, vec![]),
                ty @ Type::Simd(..) => (Declaration::Simd, simd_type_arguments(ty)),
                ty @ Type::Mask(_) => (Declaration::Mask, simd_type_arguments(ty)),
                ty @ Type::Index(_) => (Declaration::Index, simd_type_arguments(ty)),
                _ => return Ok(None),
            };
            return Ok(Some((decl, Some(args))));
        }
        let is_type_head = |decl| {
            matches!(
                decl,
                Declaration::Struct(_)
                    | Declaration::Enum(_)
                    | Declaration::Trait(_)
                    | Declaration::Map
                    | Declaration::List
                    | Declaration::Deque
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
                    | Declaration::Index
                    | Declaration::Simd
                    | Declaration::Mask
            )
        };
        match &expr.kind {
            E::Specialize(inner, raw_args) => {
                if let Some(decl) = self.lookup_decl(inner)?.filter(|&decl| is_type_head(decl)) {
                    if matches!(
                        decl,
                        Declaration::Index | Declaration::Simd | Declaration::Mask
                    ) {
                        let ty =
                            self.checker
                                .simd_type(decl, raw_args, &mut self.env, expr.span)?;
                        return Ok(Some((decl, Some(simd_type_arguments(ty)))));
                    }
                    let args =
                        if let Some(args) = self.written_generic_args(decl, raw_args, expr.span)? {
                            args
                        } else {
                            self.resolve_explicit_type_args(
                                raw_args,
                                matches!(decl, Declaration::RawPtr(_)),
                            )?
                        };
                    return Ok(Some((decl, Some(args))));
                }
            }
            E::Index(inner, raw_args) => {
                if let Some(decl) = self.lookup_decl(inner)?.filter(|&decl| is_type_head(decl)) {
                    if matches!(
                        decl,
                        Declaration::Index | Declaration::Simd | Declaration::Mask
                    ) {
                        let args = raw_args
                            .iter()
                            .enumerate()
                            .map(|(i, arg)| {
                                if matches!(decl, Declaration::Simd) && i == 0 {
                                    Ok(TypeArgument::Type(expr_to_ast_type(arg)?))
                                } else {
                                    Ok(TypeArgument::Constant(arg.clone()))
                                }
                            })
                            .collect::<Result<Vec<_>>>()?;
                        let ty = self
                            .checker
                            .simd_type(decl, &args, &mut self.env, expr.span)?;
                        return Ok(Some((decl, Some(simd_type_arguments(ty)))));
                    }
                    let args = if let Some(args) = self.written_generic_args(
                        decl,
                        &Self::expr_generic_args(raw_args),
                        expr.span,
                    )? {
                        args
                    } else {
                        self.resolve_expr_type_args(
                            raw_args,
                            matches!(decl, Declaration::RawPtr(_)),
                        )?
                    };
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

    pub(super) fn enum_head_expr(
        &mut self,
        expr: &ast::Expr,
    ) -> Result<Option<(EnumId, Option<Vec<Type>>)>> {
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

    pub(super) fn record(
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
            for (index, _) in &values {
                self.checker
                    .note_field(span, &s.fields[*index].name, id, *index);
            }
            let final_args =
                self.complete_inferred_args(&s.generics.params, solved, &s.name, span)?;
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
        if let Some(value) =
            self.inferred_variant(constructor, VariantArgs::Record(args), expected, span)?
        {
            return Ok(value);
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

    pub(super) fn complete_inferred_args(
        &self,
        params: &[GenericParam],
        inferred: Vec<Option<Type>>,
        owner: &str,
        span: Span,
    ) -> Result<Vec<Type>> {
        let mut result = Vec::with_capacity(params.len());
        for (param, inferred) in params.iter().zip(inferred) {
            let value = inferred
                .or_else(|| param.default.as_ref().map(|d| d.substitute(&result)))
                .ok_or_else(|| {
                    invalid(
                        span,
                        format!(
                            "cannot infer generic argument for {} in {owner}",
                            param.name
                        ),
                    )
                })?;
            self.program().validate_const_type(&value, span)?;
            result.push(self.normalize(&value));
        }
        Ok(result)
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
            let value = if matches!(hint, Some(Type::Option(_))) {
                self.argument(&arg.value, index, ParamIntent::Take, hint.as_ref())?
                    .value
            } else {
                self.value(&arg.value, hint.as_ref())?
            };
            if !solved.is_empty() {
                // The completed substitution is checked against every field below.
                unify_pattern(&field.ty, &self.normalize(&value.ty), solved);
            }
            values.push((index, value));
        }
        if fields.len() != values.len() {
            return Err(invalid(span, "record literal must initialize every field"));
        }
        Ok(values)
    }

    // A qualified constructor identifies the enum even without an expected
    // type. Infer in source order, then verify each field by declaration index.
    fn inferred_variant(
        &mut self,
        constructor: &ast::Expr,
        args: VariantArgs<'_>,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<Option<CheckedExpr>> {
        let E::Field(base, name) = &constructor.kind else {
            return Ok(None);
        };
        let Some((id, None)) = self.enum_head_expr(base)? else {
            return Ok(None);
        };
        let decl = &self.program().enums[id.0];
        if decl.generics.params.is_empty()
            || matches!(expected.map(|ty| self.normalize(ty)), Some(Type::Enum(other, _)) if other == id)
        {
            return Ok(None);
        }
        let (index, variant) = decl
            .variants
            .iter()
            .enumerate()
            .find(|(_, v)| v.name == *name)
            .ok_or_else(|| invalid(constructor.span, format!("unknown enum variant {name}")))?;
        let mut solved = vec![None; decl.generics.params.len()];
        let owner = decl.span;
        let payload = variant.payload.clone();
        let values = match (args, &payload) {
            (VariantArgs::Tuple(args), VariantPayload::Tuple(types)) => {
                if args.len() != types.len() {
                    return Err(invalid(span, "incorrect variant arity"));
                }
                let mut values = Vec::with_capacity(args.len());
                for (i, (arg, ty)) in args.iter().zip(types).enumerate() {
                    let hint = partial_subst(ty, &solved);
                    let value = self.variant_argument(arg, hint.as_ref())?;
                    unify_pattern(ty, &self.normalize(&value.ty), &mut solved);
                    values.push((i, value));
                }
                values
            }
            (VariantArgs::Record(args), VariantPayload::Record(fields)) => {
                self.record_values_inferred(fields, owner, args, &mut solved, span)?
            }
            (VariantArgs::Record(_), _) => {
                return Err(invalid(span, "constructor does not have record fields"));
            }
            _ => {
                return Err(invalid(
                    span,
                    "variant requires explicit type arguments or record fields",
                ));
            }
        };
        let decl = &self.program().enums[id.0];
        let inferred =
            self.complete_inferred_args(&decl.generics.params, solved, &decl.name, span)?;
        self.checker
            .check_nominal_enum_instantiation(id, &inferred, &self.env, span)?;
        for (i, value) in &values {
            let template = match &payload {
                VariantPayload::Tuple(types) => &types[*i],
                VariantPayload::Record(fields) => &fields[*i].ty,
                VariantPayload::Unit => unreachable!(),
            };
            let want =
                template.substitute_and_normalize(self.program(), &self.env.generics, &inferred);
            self.expect(value.span, &value.ty, Some(&want))?;
        }
        let ty = Type::Enum(id, inferred);
        self.expect(span, &ty, expected)?;
        let variant_name = &self.program().enums[id.0].variants[index].name;
        self.checker.note_variant(span, variant_name, id, index);
        Ok(Some(self.node(
            span,
            ty,
            C::Variant(VariantId::Enum(id, index), values),
        )))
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

    pub(super) fn variant(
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
                self.checker.note_variant(span, name, *id, index);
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

    fn variant_argument(
        &mut self,
        source: &ast::Expr,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let value = self.expr(source, expected)?;
        let (_, written) = super::call::argument_intent(source);
        self.require_take(&value, written, None)?;
        self.own(value)
    }

    /// A bare tuple variant is a capture-free callable, not a call with
    /// zero arguments. Resolve its enum before checking the callable body.
    pub(super) fn variant_value(
        &mut self,
        constructor: &ast::Expr,
        expected: Option<&Type>,
        result_hint: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let span = constructor.span;
        let hint = expected.and_then(callable_signature);
        let result = hint.map(|s| &s.result).or(expected).or(result_hint);
        let (ty, id, payload, _) = self.variant_expr(constructor, result)?;
        let types = match payload {
            VariantPayload::Unit => {
                return self.finish_expr(span, ty, C::Variant(id, vec![]), expected);
            }
            VariantPayload::Record(_) => {
                return Err(invalid(span, "variant requires named fields"));
            }
            VariantPayload::Tuple(types) => types,
        };
        let mut child = expression_body(self.checker, self.env.clone());
        child.outer_count = Some(0);
        child.scopes.push(BTreeMap::new());
        let mut params = Vec::new();
        let mut fields = Vec::new();
        for (i, field) in types.into_iter().enumerate() {
            let name = format!("$field{i}");
            let local = child.local(&name, field.clone(), true, span);
            params.push(CheckedParam {
                local,
                name,
                intent: ParamIntent::Take,
                regions: vec![],
                writeback_from: vec![],
                ty: field,
                span,
            });
            let value = child.slot_expr(local, span);
            fields.push((i, child.own(value)?));
        }
        let mut body = empty_block(span);
        body.ty = ty.clone();
        body.tail = Some(Box::new(child.node(
            span,
            ty.clone(),
            C::Variant(id, fields),
        )));
        child.finish_closure(
            span,
            span,
            expected,
            hint.map(|s| &s.effects),
            params,
            body,
            ty,
            None,
            CallableMode::Serial,
            hint.is_some_and(|s| s.owned),
            None,
        )
    }

    pub(super) fn construct_variant(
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
            let value = self.variant_argument(source, None)?;
            return Ok(self.node(
                span,
                Type::Option(Box::new(value.ty.clone())),
                C::Variant(VariantId::Some, vec![(0, value)]),
            ));
        }
        if let Some(value) =
            self.inferred_variant(constructor, VariantArgs::Tuple(&args), expected, span)?
        {
            return Ok(value);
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
            .map(|(i, (arg, ty))| Ok((i, self.variant_argument(arg, Some(ty))?)))
            .collect::<Result<_>>()?;
        Ok(self.node(span, ty, C::Variant(id, values)))
    }
}

/// Convert an expression parsed inside brackets `f[T, U]` into an `ast::Type`.
pub(super) fn expr_to_ast_type(expr: &ast::Expr) -> Result<ast::Type> {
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

fn simd_type_arguments(ty: Type) -> Vec<Type> {
    match ty {
        Type::Index(n) | Type::Mask(n) => vec![*n],
        Type::Bool => vec![Type::const_integer(1)],
        Type::Simd(elem, n) => vec![*elem, *n],
        elem if elem.is_simd_lane() => vec![elem, Type::const_integer(1)],
        _ => unreachable!("SIMD type head"),
    }
}

pub(super) fn substitute_payload(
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
