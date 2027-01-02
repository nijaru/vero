use super::*;

impl Checker<'_> {
    pub(super) fn trait_scope_env(&self, trait_id: TraitId) -> TypeEnv {
        let tr = &self.checked.traits[trait_id.0];
        let mut params = Vec::with_capacity(1 + tr.generics.params.len());
        let trait_args: Vec<Type> = tr
            .generics
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| p.argument(i).shift_params(1))
            .collect();
        params.push(GenericParam {
            callable: None,
            name: "Self".into(),
            bounds: vec![TraitRef {
                trait_id,
                args: trait_args,
            }],
            implicit: false,
            const_ty: None,
            default: None,
        });
        for gp in &tr.generics.params {
            params.push(GenericParam {
                callable: gp.callable.clone(),
                name: gp.name.clone(),
                bounds: gp
                    .bounds
                    .iter()
                    .map(|b| TraitRef {
                        trait_id: b.trait_id,
                        args: b.args.iter().map(|t| t.shift_params(1)).collect(),
                    })
                    .collect(),
                implicit: gp.implicit,
                const_ty: gp.const_ty.as_ref().map(|t| t.shift_params(1)),
                default: gp.default.as_ref().map(|t| t.shift_params(1)),
            });
        }
        TypeEnv::from_generics(
            GenericParams {
                params,
                ..Default::default()
            },
            Some(Type::Param(0)),
        )
    }

    pub(super) fn resolve_generics(
        &mut self,
        generics: &[ast::Generic],
        predicates: &[(ast::Type, Vec<ast::Type>)],
        self_ty: Option<Type>,
        span: Span,
    ) -> Result<GenericParams> {
        let mut env = TypeEnv::from_generics(GenericParams::default(), self_ty);
        self.append_generics(&mut env, generics, predicates, span)?;
        Ok(env.generics)
    }

    pub(super) fn append_generics(
        &mut self,
        env: &mut TypeEnv,
        generics: &[ast::Generic],
        predicates: &[(ast::Type, Vec<ast::Type>)],
        span: Span,
    ) -> Result<GenericParams> {
        let base = env.generics.params.len();
        let mut own = reserve_generic_names(generics, span)?;
        for gp in &own.params {
            if env
                .generics
                .params
                .iter()
                .any(|existing| existing.name == gp.name)
            {
                return Err(invalid(
                    span,
                    format!("duplicate generic parameter {}", gp.name),
                ));
            }
            env.generics.params.push(gp.clone());
        }
        for (i, g) in generics.iter().enumerate() {
            let index = base + i;
            let mut earlier = env.clone();
            earlier.generics.params.truncate(index);
            if g.constant {
                let [ty] = g.bounds.as_slice() else {
                    return Err(invalid(
                        span,
                        "const generic parameter requires a scalar type",
                    ));
                };
                let ty = self.ty_in(ty, &mut earlier)?;
                if !matches!(ty, Type::Bool | Type::Index(_)) && ty.integer_bounds().is_none() {
                    return Err(invalid(
                        span,
                        "const generic parameter requires bool, an integer, or Index",
                    ));
                }
                env.generics.params[index].const_ty = Some(ty.clone());
                if let Some(value) = &g.default {
                    env.generics.params[index].default =
                        Some(self.const_argument(value, &ty, &mut earlier)?);
                }
            } else if let Some(default) = &g.default {
                let TypeArgument::Type(ty) = default else {
                    return Err(invalid(span, "expected a type default"));
                };
                env.generics.params[index].default = Some(self.ty_in(ty, &mut earlier)?);
            }
        }
        for (i, g) in generics.iter().enumerate().filter(|(_, g)| !g.constant) {
            let mut bounds = Vec::new();
            for b in &g.bounds {
                if let TypeKind::Callable { parameters, .. } = &b.kind {
                    let names = parameters.iter().map(|p| p.name.clone()).collect();
                    let mut signature = self.callable_signature(b, env)?;
                    signature.owned = true;
                    if env.generics.params[base + i]
                        .callable
                        .replace((names, signature))
                        .is_some()
                    {
                        return Err(invalid(b.span, "duplicate callable bound"));
                    }
                } else {
                    bounds.push(self.resolve_trait_ref(b, env)?);
                }
            }
            env.generics.params[base + i].bounds = bounds;
        }
        let inherited_bounds = env.generics.params[..base]
            .iter()
            .map(|param| param.bounds.len())
            .collect::<Vec<_>>();
        let inherited_predicates = env.generics.predicates.len();
        self.apply_predicates(env, predicates)?;
        own.params = env.generics.params[base..].to_vec();
        own.predicates = env.generics.predicates[inherited_predicates..].to_vec();
        for (index, len) in inherited_bounds.into_iter().enumerate() {
            let bounds = &env.generics.params[index].bounds[len..];
            if !bounds.is_empty() {
                own.predicates.push((Type::Param(index), bounds.to_vec()));
            }
        }
        Ok(own)
    }

    fn apply_predicates(
        &mut self,
        env: &mut TypeEnv,
        predicates: &[(ast::Type, Vec<ast::Type>)],
    ) -> Result<()> {
        fn add(params: &mut GenericParams, ty: Type, bounds: Vec<TraitRef>) {
            if let Type::Param(idx) = ty
                && idx < params.params.len()
            {
                params.params[idx].bounds.extend(bounds);
            } else {
                params.predicates.push((ty, bounds));
            }
        }

        if predicates.is_empty() {
            return Ok(());
        }
        // Discover usable bounds to a fixed point. Probing must not commit deferred
        // checks in an incomplete environment. Even successful projections need
        // resolving again: a later bound may make them ambiguous.
        let mut pending = predicates
            .iter()
            .flat_map(|(lhs, bounds)| bounds.iter().map(move |bound| (lhs, bound)))
            .collect::<Vec<_>>();
        let mut scope = env.clone();
        if pending.len() > 1 {
            let mut probe = self.clone();
            while !pending.is_empty() {
                let before = pending.len();
                pending.retain(|(lhs, bound)| {
                    let mut trial = scope.clone();
                    let Ok(ty) = probe.ty_in(lhs, &mut trial) else {
                        return true;
                    };
                    let Ok(bound) = probe.resolve_trait_ref(bound, &mut trial) else {
                        return true;
                    };
                    add(&mut scope.generics, ty, vec![bound]);
                    false
                });
                if pending.len() == before {
                    break;
                }
            }
        }
        for (lhs, rhs_bounds) in predicates {
            let ty = self.ty_in(lhs, &mut scope)?;
            let mut resolved = Vec::new();
            for b in rhs_bounds {
                resolved.push(self.resolve_trait_ref(b, &mut scope)?);
            }
            add(&mut env.generics, ty, resolved);
        }
        Ok(())
    }

    pub(in crate::checked) fn resolve_trait_ref(
        &mut self,
        ty: &ast::Type,
        env: &mut TypeEnv,
    ) -> Result<TraitRef> {
        let span = ty.span;
        let TypeKind::Path(segments) = &ty.kind else {
            return Err(invalid(span, "expected a trait name"));
        };
        let end = segments.last().unwrap();
        if segments[..segments.len() - 1]
            .iter()
            .any(|s| !s.arguments.is_empty())
        {
            return Err(unsupported(span, "generic qualification in trait bound"));
        }
        let names: Vec<&str> = segments.iter().map(|s| s.name.as_str()).collect();
        let Some(Declaration::Trait(trait_id)) = self.lookup_decl(span, &names)? else {
            return Err(invalid(span, format!("unknown trait {}", end.name)));
        };
        let params = self.checked.traits[trait_id.0].generics.clone();
        let mut args =
            self.resolve_written_generic_args(&end.arguments, &params.params, env, span)?;
        self.complete_trait_args(trait_id, &mut args, span)?;
        Ok(TraitRef { trait_id, args })
    }

    pub(in crate::checked) fn complete_trait_args(
        &self,
        trait_id: TraitId,
        args: &mut Vec<Type>,
        span: Span,
    ) -> Result<()> {
        let tr = &self.checked.traits[trait_id.0];
        let arity = tr.generics.params.len();
        if args.len() <= arity {
            while args.len() < arity {
                let Some(Some(default)) = tr.defaults.get(args.len()) else {
                    break;
                };
                let default = default.substitute(args);
                self.checked.validate_const_type(&default, span)?;
                args.push(default.normalize(&self.checked, &GenericParams::default()));
            }
            if args.len() == arity {
                return Ok(());
            }
        }
        Err(invalid(
            span,
            format!("trait {} expects {arity} type arguments", tr.name),
        ))
    }

    pub(in crate::checked) fn callable_signature(
        &mut self,
        ty: &ast::Type,
        env: &mut TypeEnv,
    ) -> Result<CallableSignature> {
        let TypeKind::Callable {
            lends,
            mode,
            parameters,
            result,
            from,
        } = &ty.kind
        else {
            unreachable!()
        };
        let pure = matches!(mode, Some("pure" | "pure own"));
        let owned = matches!(mode, Some("own" | "own mut" | "own once" | "pure own"));
        let abi = match *mode {
            Some("unsafe fn") => CallableAbi::Unsafe,
            Some("extern C fn") => CallableAbi::C,
            _ => CallableAbi::Native,
        };
        let mode = match *mode {
            None | Some("pure" | "pure own" | "fn" | "unsafe fn" | "extern C fn" | "own") => {
                CallableMode::Serial
            }
            Some("mut" | "own mut") => CallableMode::Mut,
            Some("once" | "own once") => CallableMode::Once,
            _ => {
                return Err(unsupported(
                    ty.span,
                    "owned callable interfaces or unsafe function pointers",
                ));
            }
        };
        let saved = std::mem::replace(&mut env.allow_some, false);
        let signature: Result<_> = (|| {
            let mut names = BTreeMap::new();
            let mut params = Vec::new();
            for (i, p) in parameters.iter().enumerate() {
                if p.name != "_" && names.insert(p.name.as_str(), i).is_some() {
                    return Err(invalid(p.span, "duplicate callable input name"));
                }
                let mut intent = param_intent(p.accesses.first().map(|a| a.intent));
                let ty = self.parameter_type(
                    p.ty.as_ref().expect("typed invocation input"),
                    env,
                    &mut intent,
                )?;
                params.push(CheckedParam {
                    local: LocalId(i),
                    name: p.name.clone(),
                    intent,
                    ty,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    span: p.span,
                });
            }
            // The implicit receiver is not an invocation input. Keep it
            // out of ordinary argument elision and ABI type resolution.
            if abi == CallableAbi::Native {
                names.insert("self", parameters.len());
            }
            let mut written = (**result).clone();
            let bounds = self.result_bounds(&mut written, from.as_ref())?;
            let result = self.ty_in(&written, env)?;
            let from = self.signature_effects(
                parameters,
                &mut params,
                &names,
                env,
                true,
                None,
                bounds,
                &result,
            )?;
            Ok(CallableSignature {
                effects: CallableEffects {
                    lending: self.resolve_lending(parameters, lends, &params, &names, env, true)?,
                    pure,
                    ..CallableEffects::new(&params, from)
                },
                abi,
                owned,
                send: false,
                share: false,
                mode,
                params: params.into_iter().map(|p| (p.intent, p.ty)).collect(),
                result,
            })
        })();
        env.allow_some = saved;
        let mut signature = signature?;
        if self.lending_resolved {
            lending::callable(&self.checked, &env.generics, &mut signature, ty.span)?;
        }
        if abi == CallableAbi::C {
            if let Some(pending) = &mut self.pending_c_signatures {
                pending.push((signature.clone(), ty.span));
            } else {
                ffi::validate_signature(&self.checked, &signature, ty.span)?;
            }
        }
        Ok(signature)
    }

    pub(super) fn resolve_alias(&mut self, id: DeclId, span: Span) -> Result<()> {
        if self.checked.aliases.contains_key(&id) {
            return Ok(());
        }
        if self.active_aliases.len() >= 64 {
            return Err(const_expr::limit(
                span,
                "type alias expansion depth exceeds 64",
            ));
        }
        if !self.active_aliases.insert(id) {
            return Err(invalid(span, "cyclic type alias"));
        }
        let decl = self.hir.declaration(id);
        let DeclKind::Type {
            name,
            generics,
            bounds,
            value: Some(value),
        } = &decl.kind
        else {
            unreachable!("reserved alias")
        };
        if !bounds.is_empty() {
            return Err(invalid(
                decl.span,
                "put alias bounds on the generic parameters",
            ));
        }
        let params = self.resolve_generics(generics, &[], None, decl.span)?;
        let mut env = TypeEnv::from_generics(params, None);
        env.infer_signature_constraints = true;
        let target = self.ty_in(value, &mut env)?;
        self.checked.aliases.insert(
            id,
            CheckedAlias {
                name: name.clone(),
                is_pub: decl.public,
                generics: env.generics,
                target,
                span: decl.span,
            },
        );
        self.active_aliases.remove(&id);
        Ok(())
    }

    pub(in crate::checked) fn alias_type(
        &mut self,
        id: DeclId,
        written: &[TypeArgument],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Type> {
        self.resolve_alias(id, span)?;
        let params = self.checked.aliases[&id].generics.clone();
        let args = self.resolve_nominal_args(written, &params, env, span)?;
        self.require_nominal_bounds(&params, &args, env, span)?;
        if self.validate_bounds {
            self.check_type_bounds(&params, &args, env, span)?;
        } else {
            self.defer_type_bounds(&params, &args, env, span);
        }
        let target = &self.checked.aliases[&id].target;
        if !types::substitution_fits([target], &args) {
            return Err(const_expr::limit(
                span,
                "type alias expansion exceeds the substitution node limit",
            ));
        }
        let ty = target.substitute_and_normalize(&self.checked, &env.generics, &args);
        self.checked.validate_const_type(&ty, span)?;
        if self.validate_bounds {
            self.require_view_storage(&ty, env, span)?;
        }
        Ok(ty)
    }

    fn defer_type_bounds(
        &mut self,
        params: &GenericParams,
        args: &[Type],
        env: &TypeEnv,
        span: Span,
    ) {
        if params
            .params
            .iter()
            .any(|p| !p.bounds.is_empty() || p.callable.is_some())
        {
            self.pending_type_bounds
                .push((params.clone(), args.to_vec(), env.clone(), span));
        }
    }

    pub(super) fn check_type_bounds(
        &self,
        params: &GenericParams,
        args: &[Type],
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        for (i, gp) in params.params.iter().enumerate() {
            if let Some((_, signature)) = &gp.callable {
                let required = signature
                    .map_types(|t| t.substitute_and_normalize(&self.checked, &env.generics, args));
                let witness = match &args[i] {
                    Type::Param(slot) => env
                        .generics
                        .params
                        .get(*slot)
                        .and_then(|g| g.callable.as_ref())
                        .map(|(_, sig)| sig),
                    Type::Closure(shape) => Some(&shape.signature),
                    Type::FnPointer(sig) | Type::Callable(sig) => Some(sig.as_ref()),
                    _ => None,
                };
                if !witness.is_some_and(|w| required.accepts(w)) {
                    return Err(invalid(
                        span,
                        "type argument does not satisfy callable bound",
                    ));
                }
            }
            for bound in &gp.bounds {
                let sub = bound.substitute_and_normalize(&self.checked, &env.generics, args);
                if !args[i].implements_trait(&self.checked, &env.generics, &sub) {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            args[i].display_in(&self.checked, &env.generics),
                            sub.display_in(&self.checked, &env.generics)
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    pub(in crate::checked) fn parameter_type(
        &mut self,
        ty: &ast::Type,
        env: &mut TypeEnv,
        intent: &mut ParamIntent,
    ) -> Result<Type> {
        if let TypeKind::BorrowedRange(elem) = &ty.kind
            && *intent != ParamIntent::Take
        {
            let elem = Box::new(self.ty_in(elem, env)?);
            return Ok(if intent.access() == ParamIntent::Mut {
                *intent = ParamIntent::RangeMut;
                Type::MutSpan(elem)
            } else {
                *intent = ParamIntent::RangeRead;
                Type::Span(elem)
            });
        }
        self.ty_in(ty, env)
    }

    pub(in crate::checked) fn ty_in(&mut self, ty: &ast::Type, env: &mut TypeEnv) -> Result<Type> {
        let span = ty.span;
        Ok(match &ty.kind {
            TypeKind::Sourced(..) => {
                return Err(invalid(
                    span,
                    "component dependencies belong on tuple or wrapper results",
                ));
            }
            TypeKind::FieldSourced(..) => {
                return Err(invalid(
                    span,
                    "field result dependencies belong on a view struct result",
                ));
            }
            TypeKind::BorrowedRange(_) => {
                return Err(invalid(
                    span,
                    "[T] is only valid on borrowed parameters; use view [T] or view mut [T] for a stored value",
                ));
            }
            TypeKind::RangeView { mutable, elem } => {
                let elem = Box::new(self.ty_in(elem, env)?);
                if *mutable {
                    Type::MutSpan(elem)
                } else {
                    Type::Span(elem)
                }
            }
            TypeKind::Void => Type::Void,
            TypeKind::Never => Type::Never,
            TypeKind::Callable {
                mode: Some("fn" | "unsafe fn" | "extern C fn"),
                ..
            } => Type::FnPointer(Box::new(self.callable_signature(ty, env)?)),
            TypeKind::CallableResult(..) => {
                return Err(invalid(
                    span,
                    "a callable with + Send or + Share must be a direct function result, a parameter, a closure literal annotation, or an owned callback inside Box; put any factory error after the markers",
                ));
            }
            TypeKind::Callable { .. } => {
                return Err(unsupported(
                    span,
                    "a callback type outside a parameter, direct result, closure literal annotation or owned callback inside Box",
                ));
            }
            TypeKind::Bound { mode: "dyn", .. } => {
                return Err(invalid(
                    span,
                    "bare dyn is only permitted as a borrowed parameter or inside Box",
                ));
            }
            TypeKind::Bound { mode: "opaque", .. } => {
                return Err(invalid(
                    span,
                    "`opaque` is only permitted in a function result",
                ));
            }
            TypeKind::Tuple(types) => {
                if types.is_empty() {
                    Type::Void
                } else {
                    Type::Tuple(
                        types
                            .iter()
                            .map(|ty| self.ty_in(ty, env))
                            .collect::<Result<_>>()?,
                    )
                }
            }
            TypeKind::Option(elem) => Type::Option(Box::new(self.ty_in(elem, env)?)),
            // Callback inference needs the whole call type of a written closure header.
            TypeKind::Fallible(ok, err) => {
                Type::result(self.ty_in(ok, env)?, self.ty_in(err, env)?)
            }
            TypeKind::Bound {
                mode: "some",
                bounds,
            } => {
                if !env.allow_some {
                    return Err(invalid(
                        span,
                        "`some Trait` is only permitted in function parameter types",
                    ));
                }
                let mut resolved_bounds = Vec::with_capacity(bounds.len());
                for b in bounds {
                    resolved_bounds.push(self.resolve_trait_ref(b, env)?);
                }
                let idx = env.generics.params.len();
                env.generics.params.push(GenericParam {
                    callable: None,
                    name: format!("$some{idx}"),
                    bounds: resolved_bounds,
                    implicit: true,
                    const_ty: None,
                    default: None,
                });
                Type::Param(idx)
            }
            TypeKind::Projection {
                receiver,
                trait_,
                name,
            } => {
                let base = self.ty_in(receiver, env)?;
                let trait_ref = self.resolve_trait_ref(trait_, env)?;
                let tr = &self.checked.traits[trait_ref.trait_id.0];
                if !tr.assoc_types.iter().any(|a| a.name == *name) {
                    return Err(invalid(
                        span,
                        format!("trait {} has no associated type {name}", tr.name),
                    ));
                }
                if self.validate_bounds
                    && !base.implements_trait(&self.checked, &env.generics, &trait_ref)
                {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            base.display_in(&self.checked, &env.generics),
                            trait_ref.display_in(&self.checked, &env.generics)
                        ),
                    ));
                }
                Type::AssocProj {
                    base: Box::new(base),
                    trait_ref,
                    assoc: name.clone(),
                }
                .normalize(&self.checked, &env.generics)
            }
            TypeKind::Path(segments) => {
                if segments[0].name == "Self" && segments[0].arguments.is_empty() {
                    let Some(self_ty) = env.self_ty.clone() else {
                        return Err(invalid(
                            span,
                            "`Self` is only available in traits and impls",
                        ));
                    };
                    return self.resolve_assoc_path(self_ty, &segments[1..], env, span);
                }

                if let Some(idx) = env
                    .generics
                    .params
                    .iter()
                    .position(|gp| gp.name == segments[0].name)
                    && segments[0].arguments.is_empty()
                {
                    if env.generics.params[idx].const_ty.is_some() {
                        return Err(invalid(
                            span,
                            "a const generic parameter is a value, not a type",
                        ));
                    }
                    return self.resolve_assoc_path(Type::Param(idx), &segments[1..], env, span);
                }

                let end = segments.last().unwrap();
                if segments[..segments.len() - 1]
                    .iter()
                    .any(|segment| !segment.arguments.is_empty())
                {
                    return Err(unsupported(span, "generic qualification"));
                }
                let names: Vec<&str> = segments.iter().map(|s| s.name.as_str()).collect();
                let binding = self.lookup(span, names.iter().copied())?;
                let decl = self
                    .resolve_binding(binding.as_ref(), (segments.len() == 1).then_some(&end.name));
                let args = &end.arguments;
                if let Some(decl) = decl {
                    match decl {
                        Declaration::Alias(id) => self.alias_type(id, args, env, span)?,
                        Declaration::RawPtr(_) | Declaration::CVoid | Declaration::CInteger(_) => {
                            self.ffi_type(decl, args, env, span)?
                        }
                        Declaration::Index | Declaration::Simd | Declaration::Mask => self
                            .simd_head(decl, args, env, span)?
                            .normalize(&self.checked, &env.generics),
                        Declaration::Table(kind) => self.table_type(kind, args, env, span)?,
                        Declaration::Mut => {
                            let [TypeArgument::Type(arg) | TypeArgument::PathArg(arg)] =
                                args.as_slice()
                            else {
                                return Err(invalid(span, "Mut expects one type argument"));
                            };
                            Type::Mut(Box::new(self.ty_in(arg, env)?))
                        }
                        Declaration::Arena => {
                            if !args.is_empty() {
                                return Err(invalid(span, "Arena does not take type arguments"));
                            }
                            Type::Arena
                        }
                        Declaration::Box => self.box_type(args, env, span)?,
                        Declaration::List | Declaration::Deque | Declaration::ArenaVal => {
                            let [elem] = self
                                .resolve_type_args(args, env, span)?
                                .try_into()
                                .map_err(|_| {
                                    invalid(span, format!("{} expects one type argument", end.name))
                                })?;
                            match decl {
                                Declaration::List => {
                                    self.require_element("List", &elem, env, span)?;
                                    Type::List(Box::new(elem))
                                }
                                Declaration::Deque => {
                                    self.require_element("Deque", &elem, env, span)?;
                                    Type::Deque(Box::new(elem))
                                }
                                _ => {
                                    self.require_storage("Arena", &elem, env, span)?;
                                    Type::ArenaVal(Box::new(elem))
                                }
                            }
                        }
                        Declaration::Text(kind) => {
                            if !args.is_empty() {
                                return Err(invalid(span, "type does not take arguments"));
                            }
                            kind.ty()
                        }
                        Declaration::File => {
                            if !args.is_empty() {
                                return Err(invalid(span, "File does not take type arguments"));
                            }
                            Type::File
                        }
                        Declaration::Scope | Declaration::TaskHandle => body::scope::scope_type(
                            decl,
                            self.resolve_type_args(args, env, span)?,
                            span,
                        )?,
                        Declaration::Sync(kind) => {
                            let ty = sync::sync_type(
                                kind,
                                self.resolve_type_args(args, env, span)?,
                                span,
                            )?;
                            self.require_view_storage(&ty, env, span)?;
                            ty
                        }
                        Declaration::Pool(kind) => {
                            let ty = pool::pool_type(
                                kind,
                                self.resolve_type_args(args, env, span)?,
                                span,
                            )?;
                            self.require_view_storage(&ty, env, span)?;
                            ty
                        }
                        Declaration::Map => {
                            let [key, value] = self
                                .resolve_type_args(args, env, span)?
                                .try_into()
                                .map_err(|_| invalid(span, "Map expects two type arguments"))?;
                            self.require_map_storage(&key, &value, env, span)?;
                            if self.validate_bounds {
                                self.check_map_key_traits(&key, &env.generics, span)?;
                            } else {
                                // Storage is checked again on the complete signature
                                // after layouts. Only key implementations need to wait
                                // until all trait implementations have been registered.
                                self.pending_map_keys.push((
                                    key.clone(),
                                    env.generics.clone(),
                                    span,
                                ));
                            }
                            Type::map(key, value)
                        }
                        Declaration::Struct(id) => {
                            let params = self.checked.structs[id.0].generics.clone();
                            let resolved = self.resolve_nominal_args(args, &params, env, span)?;
                            self.require_nominal_bounds(&params, &resolved, env, span)?;
                            if !self.validate_bounds {
                                self.defer_type_bounds(&params, &resolved, env, span);
                            }
                            self.check_nominal_struct_instantiation(id, &resolved, env, span)?;
                            Type::Struct(id, resolved)
                        }
                        Declaration::Enum(id) => {
                            let params = self.checked.enums[id.0].generics.clone();
                            let resolved = self.resolve_nominal_args(args, &params, env, span)?;
                            self.require_nominal_bounds(&params, &resolved, env, span)?;
                            if !self.validate_bounds {
                                self.defer_type_bounds(&params, &resolved, env, span);
                            }
                            self.check_nominal_enum_instantiation(id, &resolved, env, span)?;
                            Type::Enum(id, resolved)
                        }
                        _ => {
                            return Err(invalid(span, format!("{} is not a type", end.name)));
                        }
                    }
                } else {
                    let name = match &binding {
                        Some(Binding::Standard(path)) => path.last().map(String::as_str),
                        None if segments.len() == 1 => Some(end.name.as_str()),
                        _ => None,
                    };
                    if let Some(name) = name {
                        if args.is_empty() {
                            return scalar(name)
                                .ok_or_else(|| invalid(span, format!("unknown type {name}")));
                        }
                        match (name, args.as_slice()) {
                            ("Array", [elem, len]) => {
                                let (TypeArgument::Type(elem) | TypeArgument::PathArg(elem)) = elem
                                else {
                                    return Err(invalid(span, "expected a type argument"));
                                };
                                let elem = Box::new(self.ty_in(elem, env)?);
                                let len = Box::new(self.array_length_argument(len, env, span)?);
                                Type::Array { elem, len }
                            }
                            ("Mut", [TypeArgument::Type(arg) | TypeArgument::PathArg(arg)]) => {
                                Type::Mut(Box::new(self.ty_in(arg, env)?))
                            }
                            ("Option", [TypeArgument::Type(arg) | TypeArgument::PathArg(arg)]) => {
                                Type::Option(Box::new(self.ty_in(arg, env)?))
                            }
                            ("Range", [TypeArgument::Type(arg) | TypeArgument::PathArg(arg)]) => {
                                Type::Range(Box::new(self.ty_in(arg, env)?))
                            }
                            (
                                "Result",
                                [
                                    TypeArgument::Type(ok) | TypeArgument::PathArg(ok),
                                    TypeArgument::Type(err) | TypeArgument::PathArg(err),
                                ],
                            ) => Type::result(self.ty_in(ok, env)?, self.ty_in(err, env)?),
                            _ => {
                                return Err(invalid(
                                    span,
                                    format!("unknown type or invalid arguments for {name}"),
                                ));
                            }
                        }
                    } else {
                        return Err(invalid(span, format!("unknown type {}", end.name)));
                    }
                }
            }
            _ => return Err(unsupported(span, "type expression")),
        })
    }

    pub(in crate::checked) fn resolve_written_generic_args(
        &mut self,
        arguments: &[TypeArgument],
        params: &[GenericParam],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Vec<Type>> {
        self.resolve_generic_suffix(arguments, params, &[], env, span)
    }

    pub(in crate::checked) fn resolve_generic_suffix(
        &mut self,
        arguments: &[TypeArgument],
        params: &[GenericParam],
        prefix: &[Type],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Vec<Type>> {
        let explicit: Vec<_> = params.iter().filter(|p| !p.implicit).collect();
        let mut ordered = vec![None; explicit.len()];
        let mut next = 0;
        for argument in arguments {
            let (slot, value) = match argument {
                TypeArgument::Named(name, value) => {
                    let slot = explicit
                        .iter()
                        .position(|p| &p.name == name)
                        .ok_or_else(|| {
                            invalid(span, format!("unknown generic parameter {name}"))
                        })?;
                    (slot, &**value)
                }
                _ => {
                    let i = next;
                    next += 1;
                    (i, argument)
                }
            };
            let Some(entry) = ordered.get_mut(slot) else {
                return Err(invalid(span, "too many generic arguments"));
            };
            if entry.replace(value).is_some() {
                return Err(invalid(span, "generic parameter supplied twice"));
            }
        }
        let mut out = prefix.to_vec();
        let count = ordered
            .iter()
            .rposition(Option::is_some)
            .map_or(0, |i| i + 1);
        for (i, (source, param)) in ordered.into_iter().zip(explicit).take(count).enumerate() {
            let ty = match (source, &param.const_ty) {
                (Some(source), Some(ty)) => {
                    let ty = ty.substitute(&out).normalize(&self.checked, &env.generics);
                    self.const_argument(source, &ty, env)?
                }
                (Some(TypeArgument::Type(ty) | TypeArgument::PathArg(ty)), None) => {
                    self.ty_in(ty, env)?
                }
                (Some(_), None) => return Err(invalid(span, "expected a type argument")),
                (None, _) => param
                    .default
                    .as_ref()
                    .map(|t| t.substitute(&out))
                    .ok_or_else(|| {
                        invalid(
                            span,
                            format!("missing generic argument {} at slot {}", param.name, i + 1),
                        )
                    })?,
            };
            out.push(ty);
        }
        Ok(out.split_off(prefix.len()))
    }

    pub(in crate::checked) fn resolve_nominal_args(
        &mut self,
        arguments: &[TypeArgument],
        params: &GenericParams,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Vec<Type>> {
        let mut args = self.resolve_written_generic_args(arguments, &params.params, env, span)?;
        for p in &params.params[args.len()..] {
            let t = p
                .default
                .as_ref()
                .ok_or_else(|| invalid(span, format!("missing generic argument {}", p.name)))?
                .substitute(&args);
            self.checked.validate_const_type(&t, span)?;
            args.push(t.normalize(&self.checked, &env.generics));
        }
        Ok(args)
    }

    pub(super) fn resolve_type_args(
        &mut self,
        args: &[TypeArgument],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Vec<Type>> {
        let mut resolved = Vec::with_capacity(args.len());
        for arg in args {
            match arg {
                TypeArgument::Type(ty) | TypeArgument::PathArg(ty) => {
                    resolved.push(self.ty_in(ty, env)?)
                }
                _ => return Err(invalid(span, "expected a type argument")),
            }
        }
        Ok(resolved)
    }

    pub(in crate::checked) fn check_nominal_struct_instantiation(
        &self,
        id: StructId,
        args: &[Type],
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        if !self.validate_bounds {
            return Ok(());
        }
        self.check_type_bounds(&self.checked.structs[id.0].generics, args, env, span)?;
        self.check_view_storage(&Type::Struct(id, args.to_vec()), env, span)
    }

    pub(in crate::checked) fn check_nominal_enum_instantiation(
        &self,
        id: EnumId,
        args: &[Type],
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        if !self.validate_bounds {
            return Ok(());
        }
        self.check_type_bounds(&self.checked.enums[id.0].generics, args, env, span)?;
        self.check_view_storage(&Type::Enum(id, args.to_vec()), env, span)
    }

    /// Validate the visible type after substitution, including nominal types
    /// introduced by an inferred result. Never infer bounds from a body.
    pub(in crate::checked) fn check_view_storage(
        &self,
        ty: &Type,
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        self.require_view_storage(ty, &mut env.clone(), span)
    }

    pub(super) fn require_view_storage(
        &self,
        ty: &Type,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        let program = &self.checked;
        let mut pending = vec![(ty.clone(), 0)];
        let mut seen = BTreeSet::new();
        while let Some((ty, depth)) = pending.pop() {
            let ty = ty.normalize(program, &env.generics);
            if !seen.insert(ty.clone()) {
                continue;
            }
            if depth > types::MAX_STORAGE_DEPTH {
                return Err(Diagnostic::new(
                    "V1011",
                    DiagClass::ImplementationLimit,
                    format!(
                        "nominal storage type depth exceeds {}",
                        types::MAX_STORAGE_DEPTH
                    ),
                )
                .at(span));
            }
            // A phantom argument need not be Storable, but any retaining
            // types written inside it must still be well formed.
            if let Type::Struct(_, args) | Type::Enum(_, args) = &ty {
                pending.extend(args.iter().cloned().map(|ty| (ty, depth + 1)));
            }
            let (children, restriction): (Vec<Type>, _) = match ty {
                Type::Simd(..) | Type::Mask(_) => {
                    if self.validate_bounds {
                        self.require_simd_type(&ty, &mut env.clone(), span)?;
                    }
                    continue;
                }
                Type::Sync(kind, elem) => {
                    self.check_sync_item(kind, &elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::Table(_, row) => {
                    if self.validate_bounds {
                        self.check_table_row(&row, &env.generics, span)?;
                    }
                    (vec![*row], None)
                }
                Type::Box(elem) => {
                    if !matches!(*elem, Type::Dyn(_) | Type::Callable(_)) {
                        self.require_storage("Box", &elem, env, span)?;
                    }
                    (vec![*elem], None)
                }
                Type::ArenaVal(elem) => {
                    self.require_storage("Arena", &elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::List(elem) => {
                    self.require_element("List", &elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::Deque(elem) => {
                    self.require_element("Deque", &elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::Pool(PoolKind::Pool, elem) => {
                    self.require_storage("Pool", &elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::Map { key, value } => {
                    self.require_map_storage(&key, &value, env, span)?;
                    if self.validate_bounds {
                        self.check_map_key_traits(&key, &env.generics, span)?;
                    }
                    (vec![*key, *value], None)
                }
                Type::Struct(id, _) => (
                    ty.nominal_components(program),
                    (!program.structs[id.0].is_view).then_some("an owning struct"),
                ),
                Type::Enum(id, _) => (
                    ty.nominal_components(program),
                    (!program.enums[id.0].is_view).then_some("an enum"),
                ),
                Type::Array { elem, .. }
                | Type::Option(elem)
                | Type::Span(elem)
                | Type::MutSpan(elem)
                | Type::Mut(elem) => (vec![*elem], None),
                Type::Result { ok, err } => (vec![*ok, *err], None),
                Type::Tuple(items) => (items, None),
                Type::Callable(sig) | Type::FnPointer(sig) => (
                    sig.params
                        .into_iter()
                        .map(|(_, t)| t)
                        .chain([sig.result])
                        .collect(),
                    None,
                ),
                Type::TaskHandle(elem)
                | Type::RawPtr(_, elem)
                | Type::Range(elem)
                | Type::Pool(_, elem) => (vec![*elem], None),
                Type::Opaque(_, args) => (args, None),
                Type::Dyn(interface) => (interface.types().cloned().collect(), None),
                Type::AssocProj {
                    base, trait_ref, ..
                } => (std::iter::once(*base).chain(trait_ref.args).collect(), None),
                _ => continue,
            };
            if let Some(owner) = restriction {
                for child in &children {
                    self.require_storage(owner, child, env, span)?;
                }
            }
            pending.extend(children.into_iter().map(|ty| (ty, depth + 1)));
        }
        Ok(())
    }

    fn resolve_assoc_path(
        &self,
        mut base: Type,
        path: &[ast::TypeSegment],
        env: &TypeEnv,
        span: Span,
    ) -> Result<Type> {
        if path.is_empty() {
            return Ok(base);
        }
        if path.len() > types::MAX_STORAGE_DEPTH {
            return Err(invalid(span, "associated type path is too deep"));
        }
        // Keep each projection's declared bounds available for the next lookup,
        // even when an impl already gives Self.A a concrete binding.
        for segment in path {
            if !segment.arguments.is_empty() {
                return Err(invalid(
                    span,
                    format!(
                        "associated type {} does not take generic arguments",
                        segment.name
                    ),
                ));
            }
            base = self.resolve_assoc_proj(base, &segment.name, env, span)?;
        }
        Ok(base.normalize(&self.checked, &env.generics))
    }

    fn resolve_assoc_proj(
        &self,
        base: Type,
        assoc: &str,
        env: &TypeEnv,
        span: Span,
    ) -> Result<Type> {
        let declares = |tr: &TraitRef| {
            self.checked.traits[tr.trait_id.0]
                .assoc_types
                .iter()
                .any(|a| a.name == assoc)
        };
        let trait_ref = if let Some(tr) = &env.impl_trait
            && env.self_ty.as_ref() == Some(&base)
            && declares(tr)
        {
            tr.clone()
        } else {
            let mut candidates =
                types::assoc_candidates(&self.checked, &env.generics, &base, assoc);
            let Some(tr) = candidates.next() else {
                return Err(invalid(
                    span,
                    format!(
                        "no bound on {} declares associated type {assoc}",
                        base.display_in(&self.checked, &env.generics)
                    ),
                ));
            };
            if candidates.any(|other| other != tr) {
                let name = base.display_in(&self.checked, &env.generics);
                return Err(invalid(
                    span,
                    format!(
                        "ambiguous associated type {assoc} on {name}; use type[{name} as Trait].{assoc}"
                    ),
                ));
            }
            tr
        };
        Ok(Type::AssocProj {
            base: Box::new(base),
            trait_ref,
            assoc: assoc.into(),
        })
    }

    pub(super) fn fields_in(
        &mut self,
        fields: &[ast::Field],
        env: &mut TypeEnv,
    ) -> Result<Vec<CheckedField>> {
        let mut names = BTreeSet::new();
        fields
            .iter()
            .map(|field| {
                if !names.insert(&field.name) {
                    return Err(invalid(field.span, "duplicate field"));
                }
                Ok(CheckedField {
                    name: field.name.clone(),
                    is_pub: field.public,
                    ty: self.ty_in(&field.ty, env)?,
                    span: field.span,
                })
            })
            .collect()
    }

    pub(in crate::checked) fn result_in(
        &mut self,
        written: Option<&ast::Type>,
        env: &mut TypeEnv,
    ) -> Result<(Type, Option<Type>)> {
        match written {
            Some(ast::Type {
                kind: TypeKind::Fallible(ok, err),
                ..
            }) => Ok((self.ty_in(ok, env)?, Some(self.ty_in(err, env)?))),
            Some(ty) => Ok((self.ty_in(ty, env)?, None)),
            None => Ok((Type::Void, None)),
        }
    }

    pub(in crate::checked) fn callback_interface(
        &mut self,
        inner: &ast::Type,
        markers: &[ast::Type],
        env: &mut TypeEnv,
    ) -> Result<CallableSignature> {
        let mut sig = self.callable_signature(inner, env)?;
        (_, sig.send, sig.share) = self.callable_markers(markers, sig.mode, env)?;
        Ok(sig)
    }

    pub(super) fn callable_markers(
        &mut self,
        markers: &[ast::Type],
        mode: CallableMode,
        env: &mut TypeEnv,
    ) -> Result<(Vec<TraitRef>, bool, bool)> {
        let mut bounds = Vec::new();
        let mut send = false;
        let mut share = false;
        for marker in markers {
            let bound = self.resolve_trait_ref(marker, env)?;
            if bound.trait_id == self.checked.builtins.send_trait {
                if send {
                    return Err(invalid(marker.span, "duplicate Send marker on callable"));
                }
                send = true;
            } else if bound.trait_id == self.checked.builtins.share_trait {
                if share {
                    return Err(invalid(marker.span, "duplicate Share marker on callable"));
                }
                if mode != CallableMode::Serial {
                    return Err(invalid(
                        marker.span,
                        "Share on a callable requires shared serial invocation, not mut or once",
                    ));
                }
                share = true;
            } else {
                return Err(invalid(marker.span, "expected Send or Share on a callable"));
            }
            bounds.push(bound);
        }
        Ok((bounds, send, share))
    }

    pub(super) fn opaque_result(
        &mut self,
        ty: &ast::Type,
        env: &mut TypeEnv,
        dependent: bool,
    ) -> Result<Type> {
        let (interface, markers) = match &ty.kind {
            TypeKind::CallableResult(inner, markers) => (inner.as_ref(), markers.as_slice()),
            _ => (ty, &[][..]),
        };
        let (callable, bounds) = match &interface.kind {
            TypeKind::Callable {
                mode: None | Some("pure" | "mut" | "once"),
                ..
            } => {
                let mut sig = self.callable_signature(interface, env)?;
                // Result position supplies the hidden environment. Its backing
                // is checked separately against the factory's from clause.
                sig.owned = true;
                let (bounds, _, _) = self.callable_markers(markers, sig.mode, env)?;
                (Some(sig), bounds)
            }
            TypeKind::Bound {
                mode: "opaque",
                bounds,
            } => {
                let mut resolved = Vec::new();
                for bound in bounds {
                    if matches!(bound.kind, TypeKind::Callable { .. }) {
                        return Err(invalid(
                            bound.span,
                            "write a callable result directly, without `opaque` or `own`",
                        ));
                    }
                    resolved.push(self.resolve_trait_ref(bound, env)?);
                }
                (None, resolved)
            }
            _ if !markers.is_empty() => {
                return Err(invalid(ty.span, "expected a direct callable result"));
            }
            _ => return self.ty_in(ty, env),
        };
        let id = OpaqueId(self.checked.opaques.len());
        self.checked.opaques.push(CheckedOpaque {
            collection: None,
            bounds,
            callable,
            dependent,
            hidden: None,
            span: ty.span,
        });
        Ok(Type::Opaque(
            id,
            env.generics
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| p.argument(i))
                .collect(),
        ))
    }
}
