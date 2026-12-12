use super::call::partial_subst;
use super::*;

impl Body<'_, '_> {
    pub(super) fn inherent_method_generics(
        &mut self,
        id: FnId,
        written: Option<&[TypeArgument]>,
        prefix: &[Option<Type>],
        span: Span,
    ) -> Result<Option<Vec<Type>>> {
        let Some(written) = written else {
            return Ok(None);
        };
        let f = &self.program().functions[id.0];
        let params = f.generics.params[f.impl_generic_count..].to_vec();
        self.resolve_method_generics(&params, written, prefix, span)
            .map(Some)
    }

    fn resolve_method_generics(
        &mut self,
        params: &[GenericParam],
        written: &[TypeArgument],
        prefix: &[Option<Type>],
        span: Span,
    ) -> Result<Vec<Type>> {
        let prefix = prefix.iter().enumerate().map(|(i, ty)| {
            ty.clone().map_or_else(|| {
                if params.iter().any(|p| p.const_ty.as_ref().is_some_and(|ty| ty.contains_param(i))) {
                    Err(invalid(span, "a dependent const method argument requires explicit receiver type arguments"))
                } else {
                    Ok(Type::Param(i))
                }
            }, Ok)
        }).collect::<Result<Vec<_>>>()?;
        self.checker
            .resolve_generic_suffix(written, params, &prefix, &mut self.env, span)
    }

    pub(super) fn find_inherent_assoc(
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
                | (Declaration::Deque, Type::Deque(_))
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
                    Declaration::Pool(kind) => {
                        super::super::pool::pool_type(kind, args.to_vec(), span)?
                    }
                    Declaration::Sync(kind) => {
                        super::super::sync::sync_type(kind, args.to_vec(), span)?
                    }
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
                    Declaration::Deque => {
                        let [elem] = args else {
                            return Err(invalid(span, "Deque expects one type argument"));
                        };
                        Type::Deque(Box::new(elem.clone()))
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

    pub(super) fn inherent(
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
            if f.params.first().is_none_or(|p| p.name != "self") {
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
    pub(super) fn qualified_trait_call(
        &mut self,
        trait_id: TraitId,
        explicit_trait_args: Option<Vec<Type>>,
        method_name: &str,
        explicit_fn_args: Option<&[TypeArgument]>,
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
        if let Some(written) = explicit_fn_args {
            let fargs = self.resolve_method_generics(
                &tm.generics.params,
                written,
                &solved[..1 + trait_arity],
                span,
            )?;
            for (i, t) in fargs.into_iter().enumerate() {
                solved[1 + trait_arity + i] = Some(t);
            }
        }
        if tm.params.len() != args.len() {
            return Err(invalid(span, "incorrect number of arguments"));
        }
        let fixed = solved.clone();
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
            checked.push(self.trait_argument(
                &tm.params[index],
                &arg.value,
                &fixed,
                &mut solved,
            )?);
        }
        let call_ret_template = match &tm.result_header_err {
            Some(err) => Type::result(tm.return_ty.clone(), err.clone()),
            None => tm.return_ty.clone(),
        };
        if let Some(exp) = expected {
            let norm_exp = self.normalize(exp);
            unify_pattern(&call_ret_template, &norm_exp, &mut solved);
        }
        let full_subst = self.finish_trait_subst(&tr, &tm, solved, span)?;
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

    fn dot_trait_candidates(
        &self,
        recv_ty: &Type,
        name: &str,
        span: Span,
    ) -> Vec<(TraitRef, usize)> {
        let receiver_method = |m: &CheckedTraitMethod| {
            m.name == name && m.params.first().is_some_and(|p| p.name == "self")
        };
        let mut candidates: Vec<(TraitRef, usize)> = Vec::new();

        if matches!(
            recv_ty,
            Type::Param(_) | Type::AssocProj { .. } | Type::Opaque(..)
        ) {
            // CHECK-ONCE GENERICS: ONLY declared bounds (and supertraits) on this generic param!
            for tr in collect_bound_traits(self.program(), &self.env.generics, recv_ty) {
                if let Some(m_idx) = self.program().traits[tr.trait_id.0]
                    .methods
                    .iter()
                    .position(receiver_method)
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
                if tr_def.supertraits.is_empty() && !tr_def.methods.iter().any(receiver_method) {
                    continue;
                }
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
                            if !unify_pattern(&imp.target_ty, recv_ty, &mut bindings) {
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
                        .chain(stable_traversal(self.program(), recv_ty, tid))
                {
                    if let Some(m_idx) = self.program().traits[tid.0]
                        .methods
                        .iter()
                        .position(receiver_method)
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

        candidates
    }

    // Intrinsic methods can also implement a trait. Count that checked
    // function once, but never choose between unrelated declarations by arity.
    pub(super) fn check_dot_collision(
        &self,
        ty: &Type,
        name: &str,
        inherent: Option<FnId>,
        field: bool,
        span: Span,
    ) -> Result<()> {
        let witness = inherent
            .and_then(|id| self.program().functions[id.0].impl_trait)
            .map(|id| &self.program().impls[id.0].trait_ref);
        if (field && inherent.is_some())
            || self
                .dot_trait_candidates(ty, name, span)
                .iter()
                .any(|(tr, _)| Some(tr) != witness)
        {
            return Err(invalid(
                span,
                format!(
                    "ambiguous dot call {name}; qualify with Type.{name}(...), Trait.{name}(...) or (value.{name})(...)"
                ),
            ));
        }
        Ok(())
    }

    pub(super) fn dot_trait_method(
        &mut self,
        mut base: CheckedExpr,
        name: &str,
        explicit_fn_args: Option<&[TypeArgument]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let recv_ty = self.normalize(&base.ty);
        let mut candidates = self.dot_trait_candidates(&recv_ty, name, span);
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
        if let Some(written) = explicit_fn_args {
            let fargs = self.resolve_method_generics(
                &tm.generics.params,
                written,
                &solved[..1 + trait_arity],
                span,
            )?;
            for (i, t) in fargs.into_iter().enumerate() {
                solved[1 + trait_arity + i] = Some(t);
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
        let fixed = solved.clone();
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
            checked.push(self.trait_argument(
                &tm.params[index],
                &arg.value,
                &fixed,
                &mut solved,
            )?);
        }
        let call_ret_template = match &tm.result_header_err {
            Some(err) => Type::result(tm.return_ty.clone(), err.clone()),
            None => tm.return_ty.clone(),
        };
        if let Some(exp) = expected {
            let norm_exp = self.normalize(exp);
            unify_pattern(&call_ret_template, &norm_exp, &mut solved);
        }
        let full_subst = self.finish_trait_subst(&tr, &tm, solved, span)?;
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

    /// Static (associated) trait function call on a generic type parameter,
    /// `T.name(...)`: resolves only against the parameter's declared bounds
    /// (check-once generics) and only to trait methods without a receiver.
    /// The call keeps the parameter as its receiver type; lowering
    /// concretizes it per instantiation, exactly like an instance call on a
    /// value of type `T`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn static_param_trait_call(
        &mut self,
        param: usize,
        param_name: &str,
        name: &str,
        explicit_fn_args: Option<&[TypeArgument]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let recv_ty = Type::Param(param);
        let mut candidates: Vec<(TraitRef, usize)> = Vec::new();
        let mut receiver_method: Option<String> = None;
        for tr in collect_bound_traits(self.program(), &self.env.generics, &recv_ty) {
            let Some(m_idx) = self.program().traits[tr.trait_id.0]
                .methods
                .iter()
                .position(|m| m.name == name)
            else {
                continue;
            };
            let tm = &self.program().traits[tr.trait_id.0].methods[m_idx];
            if tm.params.first().is_some_and(|p| p.name == "self") {
                receiver_method
                    .get_or_insert_with(|| self.program().traits[tr.trait_id.0].name.clone());
                continue;
            }
            if !candidates.iter().any(|(c, _)| c == &tr) {
                candidates.push((tr, m_idx));
            }
        }
        if candidates.is_empty() {
            if let Some(trait_name) = receiver_method {
                return Err(invalid(
                    span,
                    format!(
                        "{param_name}.{name} requires a receiver; call it on a value or qualify {trait_name}.{name}(...)"
                    ),
                ));
            }
            return Err(invalid(
                span,
                format!(
                    "type parameter {param_name} has no associated function {name} in its declared bounds"
                ),
            ));
        }
        if candidates.len() > 1 {
            return Err(invalid(
                span,
                format!(
                    "ambiguous associated function {name} for {param_name}; qualify with Trait.{name}(...)"
                ),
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
        if let Some(written) = explicit_fn_args {
            let fargs = self.resolve_method_generics(
                &tm.generics.params,
                written,
                &solved[..1 + trait_arity],
                span,
            )?;
            for (i, t) in fargs.into_iter().enumerate() {
                solved[1 + trait_arity + i] = Some(t);
            }
        }
        if tm.params.len() != args.len() {
            return Err(invalid(span, "incorrect number of arguments"));
        }
        let fixed = solved.clone();
        let mut checked = Vec::with_capacity(args.len());
        let mut used = BTreeSet::new();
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
                None => pos,
            };
            if !used.insert(index) {
                return Err(invalid(arg.value.span, "parameter supplied twice"));
            }
            checked.push(self.trait_argument(
                &tm.params[index],
                &arg.value,
                &fixed,
                &mut solved,
            )?);
        }
        let call_ret_template = match &tm.result_header_err {
            Some(err) => Type::result(tm.return_ty.clone(), err.clone()),
            None => tm.return_ty.clone(),
        };
        if let Some(exp) = expected {
            let norm_exp = self.normalize(exp);
            unify_pattern(&call_ret_template, &norm_exp, &mut solved);
        }
        let full_subst = self.finish_trait_subst(&tr, &tm, solved, span)?;
        let trait_args = full_subst[1..1 + trait_arity].to_vec();
        let fn_args = full_subst[1 + trait_arity..].to_vec();
        self.check_method_bounds(&tm.generics, &fn_args, &full_subst, span)?;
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
                    trait_id: trait_ref.trait_id,
                    method_index,
                    receiver_ty: recv_ty,
                    trait_args,
                    fn_args,
                },
                checked,
            ),
        ))
    }

    fn finish_trait_subst(
        &self,
        tr: &CheckedTrait,
        method: &CheckedTraitMethod,
        solved: Vec<Option<Type>>,
        span: Span,
    ) -> Result<Vec<Type>> {
        let trait_arity = tr.generics.params.len();
        let mut subst = Vec::with_capacity(solved.len());
        for (i, arg) in solved.into_iter().enumerate() {
            let default = if i == 0 {
                None
            } else if i <= trait_arity {
                tr.defaults
                    .get(i - 1)
                    .and_then(Option::as_ref)
                    .map(|ty| ty.substitute(&subst[1..]))
            } else {
                method.generics.params[i - trait_arity - 1]
                    .default
                    .as_ref()
                    .map(|ty| ty.substitute(&subst))
            };
            let arg = arg.or(default).ok_or_else(|| {
                invalid(
                    span,
                    format!(
                        "cannot infer type argument #{i} for {}.{}",
                        tr.name, method.name
                    ),
                )
            })?;
            self.program().validate_const_type(&arg, span)?;
            subst.push(self.normalize(&arg));
        }
        Ok(subst)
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
}
