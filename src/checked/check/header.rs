use super::*;

impl Checker<'_> {
    pub(super) fn require_debug(&self, ty: Option<&Type>, span: Span) -> Result<()> {
        if ty.is_some_and(|ty| !ty.is_debug(&self.checked)) {
            return Err(invalid(
                span,
                "a fallible main or test requires a Debug error type",
            ));
        }
        Ok(())
    }

    pub(super) fn reserve_function(
        &mut self,
        decl: &ast::Decl,
        inherent_on: Option<Type>,
        impl_trait: Option<ImplId>,
        impl_generic_count: usize,
    ) -> FnId {
        let id = FnId(self.checked.functions.len());
        if must_use(decl) {
            self.checked.must_use_functions.insert(id);
        }
        self.checked.functions.push(CheckedFunction {
            lending: Default::default(),
            name: decl.name().unwrap().into(),
            accessor: None,
            inherent_on,
            impl_trait,
            impl_generic_count,
            is_pub: decl.public,
            is_builtin: false,
            generics: GenericParams::default(),
            params: Vec::new(),
            return_ty: Type::Void,
            result_header_err: None,
            from_sources: Vec::new(),
            locals: Vec::new(),
            body: empty_block(decl.span),
            boundary: ffi::boundary(decl),
            may_suspend: false,
            may_park: false,
            may_block: false,
            closure: None,
            once_captures: Vec::new(),
            span: decl.span,
        });
        id
    }

    pub(super) fn header(&mut self, pending: &PendingFn<'_>) -> Result<()> {
        let DeclKind::Function(f) = &pending.decl.kind else {
            unreachable!()
        };
        let is_accessor = matches!(f.flavor, ast::FunctionFlavor::Accessor { .. });
        if let ast::FunctionFlavor::Portable(signature)
        | ast::FunctionFlavor::PurePortable(signature) = f.flavor
        {
            self.checked.portable_functions.insert(pending.id);
            self.checked
                .gpu
                .portable_headers
                .insert(pending.id, signature);
        }
        if f.flavor == ast::FunctionFlavor::Const && pending.self_ty.is_some() {
            return Err(unsupported(pending.decl.span, "const method"));
        }
        if !is_accessor
            && !matches!(
                f.flavor,
                ast::FunctionFlavor::Normal
                    | ast::FunctionFlavor::Pure
                    | ast::FunctionFlavor::PurePortable(_)
                    | ast::FunctionFlavor::Via(_)
                    | ast::FunctionFlavor::Portable(_)
                    | ast::FunctionFlavor::Const
                    | ast::FunctionFlavor::Unsafe
                    | ast::FunctionFlavor::ExternC
                    | ast::FunctionFlavor::Kernel(_)
            )
        {
            return Err(unsupported(pending.decl.span, "function flavor"));
        }
        if is_accessor {
            if pending.self_ty.is_none() || pending.impl_trait.is_some() {
                return Err(invalid(
                    pending.decl.span,
                    "an accessor must be an inherent method",
                ));
            }
            let Some(receiver) = f
                .parameters
                .first()
                .filter(|p| p.name == "self" && p.ty.is_none())
            else {
                return Err(invalid(
                    pending.decl.span,
                    "an accessor requires a self receiver",
                ));
            };
            if receiver
                .accesses
                .iter()
                .any(|a| a.intent == ast::Intent::Take)
            {
                return Err(invalid(
                    receiver.span,
                    "an accessor must borrow its receiver",
                ));
            }
            if f.from.is_some() || f.requires.is_some() {
                return Err(unsupported(
                    pending.decl.span,
                    "accessor from or requires clauses",
                ));
            }
        }
        if f.flavor == ast::FunctionFlavor::ExternC {
            ffi::validate_header(f, pending.self_ty.is_some(), pending.decl.span)?;
        }
        let mut env =
            TypeEnv::from_generics(pending.impl_generics.clone(), pending.self_ty.clone());
        if let Some((impl_id, trait_id, _)) = pending.impl_trait {
            env.impl_trait = Some((
                trait_id,
                self.checked.impls[impl_id.0].assoc_bindings.clone(),
            ));
        }
        // If the binders are omitted, introduce their declaration names before resolving any
        // explicit where predicates or parameter types in this implementation.
        if f.generics.is_empty()
            && let Some((impl_id, trait_id, method_idx)) = pending.impl_trait
        {
            let implementation = &self.checked.impls[impl_id.0];
            let mut sub = vec![implementation.target_ty.clone()];
            sub.extend(implementation.trait_ref.args.iter().cloned());
            for param in &self.checked.traits[trait_id.0].methods[method_idx]
                .generics
                .params
            {
                if env
                    .generics
                    .params
                    .iter()
                    .any(|other| other.name == param.name)
                {
                    return Err(invalid(
                        pending.decl.span,
                        format!(
                            "inherited method parameter {} conflicts with an impl parameter",
                            param.name,
                        ),
                    ));
                }
                let inherited = GenericParam {
                    callable: param.callable.clone(),
                    name: param.name.clone(),
                    bounds: Vec::new(),
                    implicit: param.implicit,
                    const_ty: param
                        .const_ty
                        .as_ref()
                        .map(|ty| ty.substitute_and_normalize(&self.checked, &env.generics, &sub)),
                    default: param.default.as_ref().map(|value| value.substitute(&sub)),
                };
                sub.push(inherited.argument(env.generics.params.len()));
                env.generics.params.push(inherited);
            }
        }
        self.finish_header(pending, f, env)
    }

    fn function_generics(
        &mut self,
        pending: &PendingFn<'_>,
        f: &ast::Function,
        env: &mut TypeEnv,
    ) -> Result<GenericParams> {
        let span = pending.decl.span;
        let Some(index) = f.generics.iter().position(|g| g.pack) else {
            return self.append_generics(env, &f.generics, &f.predicates, span);
        };
        if index + 1 != f.generics.len() {
            return Err(invalid(span, "a generic pack binder must be trailing"));
        }
        if pending.impl_trait.is_some()
            || !matches!(
                f.flavor,
                ast::FunctionFlavor::Normal | ast::FunctionFlavor::Unsafe
            )
        {
            return Err(unsupported(
                span,
                "packs outside ordinary functions and inherent methods",
            ));
        }
        let pack = &f.generics[index];
        if pack.default.is_some() || pack.bounds.is_empty() {
            return Err(invalid(
                span,
                "a pack binder requires an element bound and no default",
            ));
        }
        let own = self.append_generics(env, &f.generics[..index], &f.predicates, span)?;
        if env.generics.params.iter().any(|g| g.name == pack.name) {
            return Err(invalid(span, "duplicate generic pack name"));
        }
        // The element witness isn't a scalar type name. Only a visit can
        // introduce an element, and it sees exactly these bounds.
        let bounds = pack
            .bounds
            .iter()
            .map(|b| self.resolve_trait_ref(b, env))
            .collect::<Result<_>>()?;
        let slot = env.generics.params.len();
        env.generics.params.push(GenericParam {
            callable: None,
            name: format!("...{}", pack.name),
            bounds,
            implicit: false,
            const_ty: None,
            default: None,
        });
        let mut packs = f
            .parameters
            .iter()
            .filter_map(|p| match &p.ty.as_ref()?.kind {
                TypeKind::Pack(elem) => Some((p, elem)),
                _ => None,
            });
        let Some((p, elem)) = packs.next() else {
            return Err(invalid(span, "pack binder requires a pack parameter"));
        };
        if let Some((extra, _)) = packs.next() {
            return Err(invalid(extra.span, "only one pack parameter is allowed"));
        }
        if !matches!(&elem.kind, TypeKind::Path(parts) if matches!(parts.as_slice(), [part] if part.name == pack.name && part.arguments.is_empty()))
        {
            return Err(invalid(
                elem.span,
                "pack parameter must name the pack binder",
            ));
        }
        if p.default.is_some() || p.name == "self" {
            return Err(invalid(
                p.span,
                "a pack cannot have a default or be a receiver",
            ));
        }
        self.checked.parameter_binders.insert(
            (p.span.file, p.span.start),
            ParameterBinder::Pack {
                slot,
                witness_end: slot + 1,
            },
        );
        Ok(own)
    }

    fn finish_header(
        &mut self,
        pending: &PendingFn<'_>,
        f: &ast::Function,
        mut env: TypeEnv,
    ) -> Result<()> {
        let impl_base = pending.impl_generics.params.len();
        let mut method_own = self.function_generics(pending, f, &mut env)?;
        if f.generics.is_empty() {
            method_own.params = env.generics.params[impl_base..].to_vec();
            method_own
                .predicates
                .retain(|(ty, _)| !matches!(ty, Type::Param(index) if *index >= impl_base));
        }

        // For trait impl methods, compute the expected substituted trait method signature.
        let expected_trait_sig = if let Some((impl_id, trait_id, method_idx)) = pending.impl_trait {
            let imp = &self.checked.impls[impl_id.0];
            let tr = &self.checked.traits[trait_id.0];
            let tm = &tr.methods[method_idx];
            if tm.portable && !matches!(f.flavor, ast::FunctionFlavor::Portable(_)) {
                return Err(invalid(
                    pending.decl.span,
                    "trait requirement needs a portable fn implementation",
                ));
            }
            if method_own.params.len() != tm.generics.params.len() {
                return Err(invalid(
                    pending.decl.span,
                    format!(
                        "impl method {} expects {} generic parameters, found {}",
                        f.name,
                        tm.generics.params.len(),
                        method_own.params.len()
                    ),
                ));
            }
            let mut sub =
                Vec::with_capacity(1 + imp.trait_ref.args.len() + method_own.params.len());
            sub.push(imp.target_ty.clone());
            sub.extend(imp.trait_ref.args.iter().cloned());
            for (i, (actual, required)) in method_own
                .params
                .iter()
                .zip(&tm.generics.params)
                .enumerate()
            {
                let ty = required
                    .const_ty
                    .as_ref()
                    .map(|ty| ty.substitute_and_normalize(&self.checked, &env.generics, &sub));
                if actual.const_ty != ty {
                    return Err(invalid(
                        pending.decl.span,
                        format!(
                            "impl method {} const parameter {} does not match the trait requirement",
                            f.name, required.name
                        ),
                    ));
                }
                sub.push(actual.argument(impl_base + i));
            }
            let expected_bounds = tm
                .generics
                .params
                .iter()
                .map(|param| {
                    param
                        .bounds
                        .iter()
                        .map(|bound| {
                            bound.substitute_and_normalize(&self.checked, &env.generics, &sub)
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            let expected_predicates = tm
                .generics
                .predicates
                .iter()
                .map(|(ty, bounds)| {
                    (
                        ty.substitute_and_normalize(&self.checked, &env.generics, &sub),
                        bounds
                            .iter()
                            .map(|bound| {
                                bound.substitute_and_normalize(&self.checked, &env.generics, &sub)
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>();
            let bounds_agree = |a: &[TraitRef], b: &[TraitRef]| {
                a.iter()
                    .map(|bound| bound.normalize(&self.checked, &env.generics))
                    .collect::<BTreeSet<_>>()
                    == b.iter().cloned().collect()
            };
            let predicate_set = |predicates: &[(Type, Vec<TraitRef>)]| {
                predicates
                    .iter()
                    .flat_map(|(ty, bounds)| {
                        bounds.iter().map(|bound| {
                            (
                                ty.normalize(&self.checked, &env.generics),
                                bound.normalize(&self.checked, &env.generics),
                            )
                        })
                    })
                    .collect::<BTreeSet<_>>()
            };
            if method_own
                .params
                .iter()
                .zip(&expected_bounds)
                .any(|(actual, expected)| {
                    !actual.bounds.is_empty() && !bounds_agree(&actual.bounds, expected)
                })
                || (!method_own.predicates.is_empty()
                    && predicate_set(&method_own.predicates) != predicate_set(&expected_predicates))
            {
                return Err(invalid(
                    pending.decl.span,
                    format!(
                        "impl method {} generic bounds do not match trait requirement",
                        f.name,
                    ),
                ));
            }
            for (param, bounds) in env.generics.params[impl_base..]
                .iter_mut()
                .zip(expected_bounds)
            {
                param.bounds = bounds;
            }
            for (ty, bounds) in expected_predicates {
                if let Type::Param(index) = ty {
                    env.generics.params[index].bounds.extend(bounds);
                } else {
                    env.generics.predicates.push((ty, bounds));
                }
            }
            let expected_params: Vec<CheckedParam> = tm
                .params
                .iter()
                .map(|p| CheckedParam {
                    local: p.local,
                    name: p.name.clone(),
                    intent: p.intent,
                    regions: Vec::new(),
                    writeback_from: p.writeback_from.clone(),
                    ty: p
                        .ty
                        .substitute_and_normalize(&self.checked, &env.generics, &sub),
                    span: p.span,
                })
                .collect();
            let expected_ret =
                tm.return_ty
                    .substitute_and_normalize(&self.checked, &env.generics, &sub);
            let expected_err = tm
                .result_header_err
                .as_ref()
                .map(|e| e.substitute_and_normalize(&self.checked, &env.generics, &sub))
                .filter(|e| *e != Type::Never);
            Some((
                expected_params,
                expected_ret,
                expected_err,
                tm.from_sources.clone(),
                tm.lending.clone(),
            ))
        } else {
            None
        };

        let public_contract = pending.decl.public
            || pending
                .impl_trait
                .is_some_and(|(_, trait_id, _)| self.checked.traits[trait_id.0].is_pub)
            || matches!(
                pending.self_ty.as_ref().map(|ty| ty.normalize(&self.checked, &env.generics)),
                Some(Type::Struct(id, _)) if self.checked.structs[id.0].is_pub
            );
        let (params, ret, err, from, lending) = self.resolve_fn_signature(
            f,
            pending.decl.span,
            &mut env,
            pending.self_ty.clone(),
            expected_trait_sig.as_ref(),
            !matches!(f.flavor, ast::FunctionFlavor::Accessor { .. }),
            public_contract,
        )?;

        if pending
            .impl_trait
            .is_some_and(|(_, id, _)| id == self.checked.builtins.drop_trait)
            && (ret != Type::Void || err.is_some())
        {
            return Err(invalid(
                pending.decl.span,
                "Drop.drop must be non-fallible and non-suspending",
            ));
        }
        let (accessor, ret) = if let ast::FunctionFlavor::Accessor { always } = f.flavor {
            let intent = match f.result_intent {
                Some(ast::Intent::Read) => ProjectionIntent::Read,
                Some(ast::Intent::Mut) if params[0].intent.access() == ParamIntent::Mut => {
                    ProjectionIntent::Mut
                }
                Some(ast::Intent::Mut) => {
                    return Err(invalid(
                        params[0].span,
                        "mutable yield requires a mut receiver footprint",
                    ));
                }
                _ => {
                    return Err(invalid(
                        pending.decl.span,
                        "accessor result requires read or mut intent",
                    ));
                }
            };
            if matches!(ret, Type::Void | Type::Never) {
                return Err(invalid(
                    pending.decl.span,
                    "accessor result must describe a place type",
                ));
            }
            if err.is_some() && !always {
                return Err(invalid(
                    pending.decl.span,
                    "a fallible accessor must use accessor always",
                ));
            }
            // The projection loan ends before the caller receives an error.
            // Accessors have no result-backing clause to extend that loan.
            if err
                .as_ref()
                .is_some_and(|e| e.may_carry_view(&self.checked, &env.generics))
            {
                return Err(invalid(
                    pending.decl.span,
                    "an accessor error cannot carry a view",
                ));
            }
            // An ungranted field cannot supply the yielded place or be
            // rebound by the provider, even in deferred cleanup.
            let receiver = &params[0];
            let dependent_access = || {
                receiver.regions.iter().any(|grant| {
                    regions::may_carry_view(
                        &self.checked,
                        &env.generics,
                        &receiver.ty,
                        grant.region,
                    )
                })
            };
            // Shared inputs can supply backing, but cannot be destinations
            // for the replacement. Storing them still requires a declared source.
            let publish_receiver = intent == ProjectionIntent::Mut
                && params[1..].iter().all(|p| {
                    p.intent.access() == ParamIntent::Read
                        && ownership::only_shared_backing(&self.checked, &env.generics, &p.ty)
                })
                && receiver.regions.len() <= 1
                && matches!(ret, Type::Str | Type::Span(_))
                && receiver.ty.may_carry_view(&self.checked, &env.generics)
                && ownership::only_shared_backing(&self.checked, &env.generics, &receiver.ty);
            if receiver.intent.access() != ParamIntent::Read
                && !publish_receiver
                && (ret.may_carry_view(&self.checked, &env.generics) || dependent_access())
            {
                return Err(unsupported(
                    pending.decl.span,
                    "mutable accessors with view-bearing receiver grants or yielded types",
                ));
            }
            (
                Some(CheckedAccessor {
                    publish_receiver,
                    always,
                    intent,
                    ty: ret,
                }),
                Type::Void,
            )
        } else {
            (None, ret)
        };
        let mut defaults = Vec::new();
        for (raw, param) in f.parameters.iter().zip(&params) {
            let default = if let Some(source) = &raw.default {
                if param.intent.access() == ParamIntent::Mut || param.name == "self" {
                    return Err(invalid(
                        source.span,
                        "mutable parameters and receivers cannot have defaults",
                    ));
                }
                if matches!(&param.ty, Type::Callable(sig) if !sig.owned) {
                    self.pending_callbacks
                        .insert((pending.id, defaults.len()), (source.clone(), env.clone()));
                    None
                } else {
                    Some(self.parameter_default(source, &param.ty, &env)?)
                }
            } else {
                None
            };
            defaults.push(default);
        }
        if defaults.iter().any(Option::is_some) {
            self.checked.parameter_defaults.insert(pending.id, defaults);
        }
        let id = pending.id.0;
        let checked = &mut self.checked.functions[id];
        checked.accessor = accessor;
        checked.generics = env.generics;
        checked.params = params;
        let bound = match &f.flavor {
            ast::FunctionFlavor::Pure | ast::FunctionFlavor::PurePortable(_) => {
                Some(ActionBound::Pure)
            }
            ast::FunctionFlavor::Via(name) => {
                let Some(index) = checked.params.iter().position(|p| p.name == *name) else {
                    return Err(invalid(
                        pending.decl.span,
                        format!("unknown via parameter `{name}`"),
                    ));
                };
                let param = &checked.params[index];
                if !matches!(&param.ty, Type::Callable(sig) if !sig.owned && sig.mode == CallableMode::Serial)
                {
                    return Err(invalid(param.span, "via requires a scoped serial callback"));
                }
                Some(ActionBound::Via(index))
            }
            _ => None,
        };
        if let Some(bound) = bound {
            self.checked.action_bounds.insert(pending.id, bound);
        }
        checked.return_ty = ret;
        checked.result_header_err = err;
        checked.from_sources = from;
        checked.lending = lending;
        if checked.boundary.abi() == CallableAbi::C {
            let signature = ffi::function_signature(checked);
            ffi::validate_signature(&self.checked, &signature, pending.decl.span)?;
        }
        if let ast::FunctionFlavor::Kernel(profile) = &f.flavor {
            self.gpu_header(pending.id, profile)?;
        }
        Ok(())
    }

    fn dependency_struct_field(
        &mut self,
        ty: &Type,
        name: &str,
        span: Span,
        env: &TypeEnv,
        public_contract: bool,
        context: &str,
    ) -> Result<(usize, Type)> {
        let norm = ty.normalize(&self.checked, &env.generics);
        let Type::Struct(id, args) = norm else {
            return Err(invalid(
                span,
                format!(
                    "type {} has no field {name} for a {context}",
                    ty.display_in(&self.checked, &env.generics)
                ),
            ));
        };
        let owner = self.checked.structs[id.0].span;
        let same_module = self.module(owner.file) == self.module(span.file);
        // A callback field can read a sibling of its own enclosing struct.
        // Resolve just that selector, not the callback again.
        if let Some(&decl) = self.pending_structs.get(&id) {
            let DeclKind::Struct { fields, .. } = &self.hir.declaration(decl).kind else {
                unreachable!()
            };
            let (index, field) = fields
                .iter()
                .enumerate()
                .find(|(_, f)| f.name == name)
                .ok_or_else(|| invalid(span, format!("unknown field {name} in {context}")))?;
            if !field.public && (public_contract || !same_module) {
                return Err(invalid(span, format!("field {name} is private")));
            }
            if !self.active_fields.insert((id, Some(index))) {
                return Err(invalid(span, "cyclic field dependency in type signature"));
            }
            let mut scope =
                TypeEnv::from_generics(self.checked.structs[id.0].generics.clone(), None);
            let ty = self.ty_in(&field.ty, &mut scope)?;
            self.active_fields.remove(&(id, Some(index)));
            return Ok((
                index,
                ty.substitute_and_normalize(&self.checked, &env.generics, &args),
            ));
        }
        let fields = &self.checked.structs[id.0].fields;
        let (index, field) = fields
            .iter()
            .enumerate()
            .find(|(_, field)| field.name == name)
            .ok_or_else(|| invalid(span, format!("unknown field {name} in {context}")))?;
        if !field.is_pub && (public_contract || !same_module) {
            return Err(invalid(span, format!("field {name} is private")));
        }
        Ok((
            index,
            field
                .ty
                .substitute_and_normalize(&self.checked, &env.generics, &args),
        ))
    }

    fn resolve_dependency_source(
        &mut self,
        term: &ast::DependencyTerm,
        params: &[CheckedParam],
        names: &BTreeMap<&str, usize>,
        env: &TypeEnv,
        public_contract: bool,
        context: &str,
    ) -> Result<DependencySource> {
        let index = *names
            .get(term.name.as_str())
            .ok_or_else(|| invalid(term.span, format!("unknown {context} {}", term.name)))?;
        if index == params.len() && term.name == "self" {
            if !term.operation.is_empty()
                || !term.selector.is_empty()
                || context != "from parameter"
            {
                return Err(invalid(term.span, "invalid callable receiver dependency"));
            }
            return Ok(if term.inherited {
                DependencySource::inherited(index, vec![])
            } else {
                DependencySource::broad(index)
            });
        }
        let mut ty = params[index].ty.clone();
        let mut selector: Vec<LoanProjection> = Vec::new();
        let mut label = if term.inherited {
            format!("value {}", term.name)
        } else {
            term.name.clone()
        };
        for part in &term.selector {
            match part {
                ast::DependencySelector::Field(name, span) => {
                    let norm = ty.normalize(&self.checked, &env.generics);
                    match norm.clone() {
                        Type::Struct(..) => {
                            let (field_index, field_ty) = self.dependency_struct_field(
                                &norm,
                                name,
                                *span,
                                env,
                                public_contract,
                                "dependency selector",
                            )?;
                            selector.push(LoanProjection::Field(field_index));
                            label.push_str(&format!(".{name}"));
                            ty = field_ty;
                        }
                        Type::Tuple(fields) => {
                            let field_index: usize = name.parse().map_err(|_| {
                                invalid(
                                    *span,
                                    format!("unknown tuple field {name} in dependency selector"),
                                )
                            })?;
                            let field_ty = fields.get(field_index).ok_or_else(|| {
                                invalid(
                                    *span,
                                    format!("unknown tuple field {name} in dependency selector"),
                                )
                            })?;
                            selector.push(LoanProjection::Field(field_index));
                            label.push_str(&format!(".{name}"));
                            ty = field_ty.clone();
                        }
                        _ => {
                            return Err(invalid(
                                *span,
                                format!(
                                    "type {} has no field {name} for a dependency selector",
                                    norm.display_in(&self.checked, &env.generics)
                                ),
                            ));
                        }
                    }
                }
                ast::DependencySelector::Element(span) => {
                    let norm = ty.normalize(&self.checked, &env.generics);
                    let elem = match norm {
                        Type::Array { elem, .. } | Type::Span(elem) | Type::MutSpan(elem) => {
                            (*elem).clone()
                        }
                        _ => {
                            return Err(invalid(
                                *span,
                                "`[*]` dependency selector requires a checked array or range",
                            ));
                        }
                    };
                    selector.push(LoanProjection::Index(None));
                    label.push_str("[*]");
                    ty = elem;
                }
            }
        }
        let mut bindings = Vec::new();
        for (formal, terms) in &term.substitutions {
            if bindings
                .iter()
                .any(|input: &LendingInput| &input.name == formal)
            {
                return Err(invalid(term.span, "duplicate formal substitution"));
            }
            bindings.push(LendingInput {
                name: formal.clone(),
                param_index: 0,
                terms: terms
                    .iter()
                    .map(|t| {
                        self.resolve_dependency_source(
                            t,
                            params,
                            names,
                            env,
                            public_contract,
                            context,
                        )
                    })
                    .collect::<Result<_>>()?,
            });
        }
        Ok(DependencySource {
            resolved: None,
            operation: term.operation.clone(),
            bindings,
            component: Vec::new(),
            param: index,
            inherited: term.inherited,
            selector,
            label,
        })
    }

    pub(super) fn resolve_lending(
        &mut self,
        parameters: &[ast::Parameter],
        result: &[ast::LendingClause],
        params: &[CheckedParam],
        names: &BTreeMap<&str, usize>,
        env: &TypeEnv,
        public_contract: bool,
    ) -> Result<LendingContract> {
        let mut contract = LendingContract::default();
        for (index, clauses) in std::iter::once((None, result)).chain(
            parameters
                .iter()
                .enumerate()
                .map(|(i, p)| (Some(i), p.lends.as_slice())),
        ) {
            let mut bounds = Vec::<LendingBound>::new();
            for clause in clauses {
                if bounds
                    .iter()
                    .any(|b| b.path == clause.path && b.growth == clause.growth)
                    || (clause.growth && index.is_none())
                {
                    return Err(invalid(clause.span, "invalid or duplicate lending bound"));
                }
                let sources = clause
                    .terms
                    .iter()
                    .map(|term| {
                        self.resolve_dependency_source(
                            term,
                            params,
                            names,
                            env,
                            public_contract,
                            "lending source",
                        )
                    })
                    .collect::<Result<Vec<_>>>()?;
                if clause.growth
                    && let Some(p) = index.map(|i| &params[i])
                    && (p.intent.access() != ParamIntent::Mut
                        || sources
                            .iter()
                            .any(|s| !p.writeback_sources().any(|w| w == s)))
                {
                    return Err(invalid(
                        clause.span,
                        "lending growth requires a corresponding mutable writeback permission",
                    ));
                }
                bounds.push(LendingBound {
                    operation: None,
                    path: clause.path.clone(),
                    growth: clause.growth,
                    sources,
                    span: clause.span,
                });
            }
            if !bounds.is_empty() {
                contract.0.insert(index, bounds);
            }
        }
        Ok(contract)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn resolve_fn_signature(
        &mut self,
        f: &ast::Function,
        decl_span: Span,
        env: &mut TypeEnv,
        receiver: Option<Type>,
        expected_trait: Option<&FnSignature>,
        allow_opaque_result: bool,
        public_contract: bool,
    ) -> Result<FnSignature> {
        if let Some((expected_params, ..)) = expected_trait
            && f.parameters.len() != expected_params.len()
        {
            return Err(invalid(
                decl_span,
                format!(
                    "impl method {} expects {} parameters, found {}",
                    f.name,
                    expected_params.len(),
                    f.parameters.len()
                ),
            ));
        }

        let mut names = BTreeMap::new();
        env.allow_some = expected_trait.is_none();
        env.infer_signature_constraints = expected_trait.is_none();
        let mut params = Vec::with_capacity(f.parameters.len());
        for (index, p) in f.parameters.iter().enumerate() {
            if p.name != "_" && names.insert(p.name.as_str(), index).is_some() {
                return Err(invalid(p.span, "duplicate parameter"));
            }
            let regions = regions::receiver(
                &self.checked,
                p,
                receiver.as_ref(),
                expected_trait.is_some(),
            )?;
            for grant in &regions {
                let region_name =
                    &self.checked.structs[grant.region.0.0].regions[grant.region.1].name;
                self.note_region(p.span, region_name, grant.region);
            }
            let trait_param = expected_trait.map(|(ep, ..)| &ep[index]);
            let intent = if !regions.is_empty() {
                if regions
                    .iter()
                    .any(|grant| grant.intent == ProjectionIntent::Mut)
                {
                    ParamIntent::Mut
                } else {
                    ParamIntent::Read
                }
            } else if let Some(a) = p.accesses.first() {
                match a.intent {
                    ast::Intent::Read => ParamIntent::Read,
                    ast::Intent::Mut => ParamIntent::Mut,
                    ast::Intent::Take => ParamIntent::Take,
                }
            } else if let Some(tp) = trait_param
                && p.ty.is_none()
                && p.name != "self"
            {
                tp.intent
            } else {
                ParamIntent::Read
            };
            let mut intent = intent;
            let ty = if let Some(ty) = &p.ty {
                if matches!(ty.kind, TypeKind::Pack(_)) {
                    let Some(ParameterBinder::Pack { slot, .. }) =
                        self.checked.parameter_binder(p.span)
                    else {
                        return Err(invalid(
                            p.span,
                            "pack parameter requires a trailing pack binder",
                        ));
                    };
                    if intent.access() != ParamIntent::Read {
                        return Err(invalid(
                            p.span,
                            "pack parameters are read-only; mut and take are not allowed",
                        ));
                    }
                    Type::Param(slot)
                } else if let Some((inner, markers)) = match &ty.kind {
                    TypeKind::Callable {
                        mode:
                            None
                            | Some(
                                "pure" | "pure own" | "mut" | "once" | "own" | "own mut"
                                | "own once",
                            ),
                        ..
                    } => Some((ty, &[][..])),
                    TypeKind::CallableResult(inner, markers)
                        if matches!(
                            inner.kind,
                            TypeKind::Callable {
                                mode: None
                                    | Some(
                                        "pure"
                                            | "pure own"
                                            | "mut"
                                            | "once"
                                            | "own"
                                            | "own mut"
                                            | "own once",
                                    ),
                                ..
                            }
                        ) =>
                    {
                        Some((inner.as_ref(), markers.as_slice()))
                    }
                    _ => None,
                } {
                    if !p.accesses.is_empty() {
                        return Err(invalid(
                            p.span,
                            "declare callback invocation mode on its type, not the parameter binding",
                        ));
                    }
                    let mut signature = self.callable_signature(inner, env)?;
                    let (bounds, send, share) =
                        self.callable_markers(markers, signature.mode, env)?;
                    if signature.owned && allow_opaque_result && expected_trait.is_none() {
                        // Give each environment its own abstract identity. This lets
                        // ordinary moves, local storage and opaque results preserve
                        // its representation without exposing captures to the body.
                        let slot = env.generics.params.len();
                        env.generics.params.push(GenericParam {
                            callable: None,
                            name: format!("own {}", p.name),
                            bounds: bounds.clone(),
                            implicit: true,
                            const_ty: None,
                            default: None,
                        });
                        let opaque = OpaqueId(self.checked.opaques.len());
                        self.checked.opaques.push(CheckedOpaque {
                            collection: None,
                            bounds,
                            callable: Some(signature.clone()),
                            dependent: false,
                            hidden: Some(Type::Param(slot)),
                            span: ty.span,
                        });
                        self.checked.parameter_binders.insert(
                            (p.span.file, p.span.start),
                            ParameterBinder::Owned { slot, opaque },
                        );
                    }
                    signature.send = send;
                    signature.share = share;
                    if signature.owned || signature.mode == CallableMode::Once {
                        intent = ParamIntent::Take;
                    }
                    Type::Callable(Box::new(signature))
                } else if let TypeKind::Bound {
                    mode: "dyn",
                    bounds,
                } = &ty.kind
                {
                    self.dyn_type(bounds, env, ty.span)?
                } else {
                    self.parameter_type(ty, env, &mut intent)?
                }
            } else if p.name == "self" {
                receiver
                    .clone()
                    .ok_or_else(|| invalid(p.span, "self is only available in methods"))?
            } else if let Some(tp) = trait_param {
                // A written `mut` can repeat the access mode while inheriting
                // the requirement's range type, just like an unmarked input.
                if intent == tp.intent.access() {
                    intent = tp.intent;
                }
                tp.ty.clone()
            } else {
                return Err(invalid(p.span, "parameter type required"));
            };
            if matches!(ty, Type::Dyn(_)) && intent == ParamIntent::Take {
                return Err(invalid(p.span, "a bare dyn parameter cannot use take"));
            }
            if let Some(tp) = trait_param {
                if intent != tp.intent {
                    return Err(invalid(
                        p.span,
                        format!(
                            "impl method parameter {} intent does not match trait requirement",
                            p.name
                        ),
                    ));
                }
                let norm_ty = ty.normalize(&self.checked, &env.generics);
                let norm_tp = tp.ty.normalize(&self.checked, &env.generics);
                if norm_ty != norm_tp {
                    return Err(invalid(
                        p.span,
                        format!(
                            "impl method parameter {} has type {}, expected {}",
                            p.name,
                            norm_ty.display_in(&self.checked, &env.generics),
                            norm_tp.display_in(&self.checked, &env.generics)
                        ),
                    ));
                }
            }
            params.push(CheckedParam {
                local: LocalId(index),
                name: p.name.clone(),
                intent,
                regions,
                writeback_from: Vec::new(),
                ty,
                span: p.span,
            });
        }
        env.allow_some = false;

        let mut result = f.result.clone();
        let bounds = match &mut result {
            Some(ty) => self.result_bounds(ty, f.from.as_ref())?,
            None => vec![result_sources::Bound::Component {
                path: vec![],
                terms: f.from.clone(),
            }],
        };
        let explicit = bounds.iter().any(result_sources::Bound::is_explicit);
        let (ret, err) = if let Some((_, exp_ret, exp_err, ..)) = expected_trait {
            if result.is_none() {
                (exp_ret.clone(), exp_err.clone())
            } else {
                let (r, e) = self.result_in(result.as_ref(), env)?;
                let nr = r.normalize(&self.checked, &env.generics);
                let ne = e
                    .as_ref()
                    .map(|ty| ty.normalize(&self.checked, &env.generics));
                let er = exp_ret.normalize(&self.checked, &env.generics);
                let ee = exp_err
                    .as_ref()
                    .map(|ty| ty.normalize(&self.checked, &env.generics));
                if nr != er || ne != ee {
                    return Err(invalid(
                        decl_span,
                        format!(
                            "impl method {} return type does not match trait requirement",
                            f.name
                        ),
                    ));
                }
                (r, e)
            }
        } else if allow_opaque_result && let Some(written) = &result {
            let dependent = bounds.iter().any(|bound| match bound {
                result_sources::Bound::Component { path, terms } => {
                    !matches!(path.first(), Some(LoanProjection::Variant(VariantId::Err)))
                        && terms
                            .as_ref()
                            .is_some_and(|clause| !clause.terms.is_empty())
                }
                result_sources::Bound::Fields { .. } => false,
            });
            match &written.kind {
                TypeKind::Fallible(ok, err) => (
                    self.opaque_result(ok, env, dependent)?,
                    Some(self.ty_in(err, env)?),
                ),
                _ => (self.opaque_result(written, env, dependent)?, None),
            }
        } else {
            self.result_in(result.as_ref(), env)?
        };

        env.infer_signature_constraints = false;
        let call_ty = err
            .as_ref()
            .map_or_else(|| ret.clone(), |e| Type::result(ret.clone(), e.clone()));
        let mut from = self.signature_effects(
            &f.parameters,
            &mut params,
            &names,
            env,
            public_contract,
            expected_trait,
            bounds,
            &call_ty,
        )?;
        if let Some((_, _, _, exp_from, _)) = expected_trait {
            if !explicit {
                from = exp_from.clone();
            } else if !from.iter().all(|actual| {
                exp_from.iter().any(|maximum| {
                    actual.param == maximum.param
                        && (maximum.operation.is_empty()
                            || (actual.operation.starts_with(&maximum.operation)
                                && actual.bindings == maximum.bindings))
                        && actual.component.starts_with(&maximum.component)
                        && (!maximum.inherited
                            || (actual.inherited && actual.selector.starts_with(&maximum.selector)))
                })
            }) {
                return Err(invalid(
                    decl_span,
                    format!(
                        "impl method {} `from` dependencies do not match trait requirement",
                        f.name
                    ),
                )
                .hint("Omit all `from` clauses to inherit the trait's result dependencies."));
            }
        }
        let lending = self.resolve_lending(
            &f.parameters,
            &f.lends,
            &params,
            &names,
            env,
            public_contract,
        )?;
        if let Some((index, _)) = self.checked.pack(&params)
            && from
                .iter()
                .chain(params.iter().flat_map(CheckedParam::writeback_sources))
                .any(|s| s.param == index)
        {
            return Err(invalid(
                params[index].span,
                "a pack cannot be a backing dependency source",
            ));
        }
        Ok((params, ret, err, from, lending))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn signature_effects(
        &mut self,
        written: &[ast::Parameter],
        params: &mut [CheckedParam],
        names: &BTreeMap<&str, usize>,
        env: &TypeEnv,
        public_contract: bool,
        expected_trait: Option<&FnSignature>,
        bounds: Vec<result_sources::Bound>,
        call_ty: &Type,
    ) -> Result<Vec<DependencySource>> {
        let explicit = bounds.iter().any(result_sources::Bound::is_explicit);
        let mut from = Vec::new();
        for (index, raw) in written.iter().enumerate() {
            let mut resolve = |terms: &[ast::DependencyTerm]| -> Result<Vec<DependencySource>> {
                let mut origins = Vec::new();
                for term in terms {
                    let source = self.resolve_dependency_source(
                        term,
                        params,
                        names,
                        env,
                        public_contract,
                        "writeback dependency",
                    )?;
                    if index == source.param
                        || !eligible_source_param(
                            &self.checked,
                            &env.generics,
                            &params[source.param],
                        )
                        || origins.contains(&source)
                    {
                        return Err(invalid(
                            term.span,
                            format!("invalid writeback dependency on {}", term.name),
                        ));
                    }
                    origins.push(source);
                }
                origins.sort_unstable();
                Ok(origins)
            };
            let mut origins = resolve(&raw.writeback_from)?;
            // Receiver grants are flattened in declaration order by regions::receiver.
            let mut bounded = Vec::new();
            for (i, access) in raw
                .accesses
                .iter()
                .flat_map(|a| a.regions.iter().map(move |_| a))
                .enumerate()
            {
                if !access.writeback_from.is_empty() {
                    if !origins.is_empty() {
                        return Err(invalid(
                            raw.span,
                            "cannot combine receiver and regional writeback bounds",
                        ));
                    }
                    bounded.push((i, resolve(&access.writeback_from)?));
                }
            }
            let param = &mut params[index];
            for (i, sources) in bounded {
                let grant = &mut param.regions[i];
                if grant.intent != ProjectionIntent::Mut
                    || !regions::may_carry_view(
                        &self.checked,
                        &env.generics,
                        &param.ty,
                        grant.region,
                    )
                {
                    return Err(invalid(
                        raw.span,
                        "regional writeback requires a view-bearing mut region",
                    ));
                }
                grant.writeback_from = sources;
            }
            if !origins.is_empty()
                && (!matches!(param.intent.access(), ParamIntent::Mut | ParamIntent::Take)
                    || !param.ty.may_carry_view(&self.checked, &env.generics))
            {
                return Err(invalid(
                    raw.span,
                    "writeback dependencies require a view-bearing mut or take parameter",
                ));
            }
            if let Some((expected, ..)) = expected_trait {
                let expected = &expected[index].writeback_from;
                if origins.is_empty() {
                    origins.clone_from(expected);
                } else if &origins != expected {
                    return Err(invalid(
                        raw.span,
                        "writeback dependencies do not match trait requirement",
                    )
                    .hint("Omit `<=` here to inherit the trait's writeback sources."));
                }
            }
            param.writeback_from = origins;
        }
        let mut resolved = Vec::new();
        for bound in bounds {
            match bound {
                result_sources::Bound::Component { path, terms } => {
                    resolved.push((path, terms));
                }
                result_sources::Bound::Fields { path, fields } => {
                    let ty =
                        result_sources::component(&self.checked, &env.generics, call_ty, &path);
                    self.expand_result_field_bounds(
                        &ty,
                        &path,
                        fields,
                        env,
                        public_contract,
                        &mut resolved,
                    )?;
                }
            }
        }
        for (component, terms) in resolved {
            let ty = result_sources::component(&self.checked, &env.generics, call_ty, &component);
            let carries = ty.may_carry_view(&self.checked, &env.generics);
            let Some(clause) = terms else {
                if carries && (expected_trait.is_none() || explicit) {
                    elide_sources(
                        &self.checked,
                        &env.generics,
                        params,
                        &ty,
                        component,
                        &mut from,
                    );
                }
                continue;
            };
            if !carries && clause.terms.is_empty() {
                return Err(invalid(
                    clause.span,
                    "from () requires a result that can carry a view",
                ));
            }
            for term in &clause.terms {
                let mut source = self.resolve_dependency_source(
                    term,
                    params,
                    names,
                    env,
                    public_contract,
                    "from parameter",
                )?;
                source.component.clone_from(&component);
                if !carries
                    || params
                        .get(source.param)
                        .is_some_and(|p| !eligible_source_param(&self.checked, &env.generics, p))
                    || from.contains(&source)
                {
                    return Err(invalid(
                        term.span,
                        format!("invalid from dependency on {}", term.name),
                    ));
                }
                from.push(source);
            }
        }
        // Dependencies are sets, not acquisition sequences. Canonicalize before
        // comparing impls with requirements or publishing a checked signature.
        from.sort_unstable();
        Ok(from)
    }

    fn expand_result_field_bounds(
        &mut self,
        ty: &Type,
        base: &[LoanProjection],
        fields: ast::FieldSources,
        env: &TypeEnv,
        public_contract: bool,
        out: &mut Vec<(Vec<LoanProjection>, Option<ast::ResultSources>)>,
    ) -> Result<()> {
        let norm = ty.normalize(&self.checked, &env.generics);
        let Type::Struct(id, ..) = &norm else {
            return Err(invalid(
                fields.span,
                "field result dependencies require a view struct result",
            ));
        };
        if !self.checked.structs[id.0].is_view {
            return Err(invalid(
                fields.span,
                "field result dependencies require a view struct result",
            ));
        }
        let mut explicit: BTreeMap<Vec<LoanProjection>, ast::ResultSources> = BTreeMap::new();
        for field in fields.fields {
            let mut current = norm.clone();
            let mut path = base.to_vec();
            for (name, span) in &field.path {
                if let Type::Struct(id, _) = &current {
                    self.resolve_struct_fields(*id, *span)?;
                }
                let (index, next) = self.dependency_struct_field(
                    &current,
                    name,
                    *span,
                    env,
                    public_contract,
                    "result field dependency",
                )?;
                path.push(LoanProjection::Field(index));
                current = next;
            }
            if explicit.contains_key(&path) {
                return Err(invalid(field.span, "duplicate result field dependency"));
            }
            if explicit
                .keys()
                .any(|existing| existing.starts_with(&path) || path.starts_with(existing))
            {
                return Err(invalid(
                    field.span,
                    "cannot combine whole and component result dependencies",
                ));
            }
            explicit.insert(path, field.sources);
        }
        self.expand_view_fields(&norm, base, fields.span, &explicit, env, out)
    }

    fn expand_view_fields(
        &self,
        ty: &Type,
        base: &[LoanProjection],
        span: Span,
        explicit: &BTreeMap<Vec<LoanProjection>, ast::ResultSources>,
        env: &TypeEnv,
        out: &mut Vec<(Vec<LoanProjection>, Option<ast::ResultSources>)>,
    ) -> Result<()> {
        let norm = ty.normalize(&self.checked, &env.generics);
        let Type::Struct(id, args) = &norm else {
            return Err(invalid(
                span,
                "field result dependencies require a view struct result",
            ));
        };
        let fields = &self.checked.structs[id.0].fields;
        if !self.checked.structs[id.0].is_view {
            return Err(invalid(
                span,
                "field result dependencies require a view struct result",
            ));
        }
        for (index, field) in fields.iter().enumerate() {
            let mut path = base.to_vec();
            path.push(LoanProjection::Field(index));
            let field_ty = field
                .ty
                .substitute_and_normalize(&self.checked, &env.generics, args);
            if let Some(clause) = explicit.get(&path) {
                out.push((path, Some(clause.clone())));
            } else if explicit
                .keys()
                .any(|candidate| candidate.len() > path.len() && candidate.starts_with(&path))
            {
                self.expand_view_fields(&field_ty, &path, span, explicit, env, out)?;
            } else if field_ty.may_carry_view(&self.checked, &env.generics) {
                out.push((path, None));
            }
        }
        Ok(())
    }
}

pub(super) fn elide_sources(
    program: &CheckedProgram,
    generics: &GenericParams,
    params: &[CheckedParam],
    result: &Type,
    component: Vec<LoanProjection>,
    out: &mut Vec<DependencySource>,
) {
    if let Some(mut source) = elided_source(program, generics, params) {
        source.component = component;
        let input = params[source.param].ty.normalize(program, generics);
        result_sources::elide_component(program, generics, result, &input, source, out);
    }
}

fn elided_source(
    program: &CheckedProgram,
    generics: &GenericParams,
    params: &[CheckedParam],
) -> Option<DependencySource> {
    let mut inputs = params.iter().enumerate().filter(|(_, p)| {
        let ty = p.ty.normalize(program, generics);
        if matches!(&ty, Type::Callable(sig) if !sig.owned) {
            return false;
        }
        if p.intent.access() == ParamIntent::Read
            && (matches!(ty, Type::Bool | Type::F32 | Type::F64 | Type::Index(_))
                || ty.integer_bounds().is_some())
        {
            return false;
        }
        eligible_source_param(program, generics, p)
    });
    let (index, p) = inputs.next()?;
    if inputs.next().is_some() {
        return None;
    }
    let mut source = DependencySource::broad(index);
    source.inherited = p.intent == ParamIntent::Take;
    Some(source)
}

fn eligible_source_param(
    program: &CheckedProgram,
    generics: &GenericParams,
    p: &CheckedParam,
) -> bool {
    p.intent != ParamIntent::Take || p.ty.may_carry_view(program, generics)
}

pub(in crate::checked) fn param_intent(intent: Option<ast::Intent>) -> ParamIntent {
    match intent {
        Some(ast::Intent::Mut) => ParamIntent::Mut,
        Some(ast::Intent::Take) => ParamIntent::Take,
        None | Some(ast::Intent::Read) => ParamIntent::Read,
    }
}
