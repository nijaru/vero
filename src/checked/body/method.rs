use super::call::CallHint;
use super::*;

// A specialized inherent pattern (e.g. Map[Text, V]) can fix an argument
// of the generic receiver. Match both so the checked call still carries the
// full substitution, including the key, for effects and specialization.
fn receiver_pattern<'a>(f: &'a CheckedFunction, owner: &Type) -> Option<&'a Type> {
    f.params
        .first()
        .filter(|p| p.name == "self" && p.ty != *owner)
        .map(|p| &p.ty)
}

impl Body<'_, '_> {
    pub(super) fn method_result(&self, method: &CheckedTraitMethod, args: &[Type]) -> Type {
        method
            .call_type()
            .substitute_and_normalize(self.program(), &self.env.generics, args)
    }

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

    fn diagnostic_argument(&self, arg: &Type, span: Span) -> String {
        arg.display_argument(self.program(), &self.env.generics, &|id| {
            self.checker.function_path(span, id)
        })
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
        for &fn_id in self.program().inherent_methods(name) {
            let idx = fn_id.0;
            let f = &self.program().functions[idx];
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
                | (Declaration::Table(TableKind::Owned), Type::Table(TableKind::Owned, _))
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
            // Without an explicit owner an associated call must infer the
            // general key from self, not assume a specialized probe pattern.
            let receiver = receiver_pattern(f, owner);
            if explicit_type_args.is_none() && receiver.is_some() {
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
                    Declaration::Table(kind) => {
                        let [row] = args else {
                            return Err(invalid(span, "Table expects one row type"));
                        };
                        Type::Table(kind, Box::new(row.clone()))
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
                if !self.unify_pattern(owner, &target, &mut bindings)
                    || receiver.is_some_and(|ty| !self.unify_pattern(ty, &target, &mut bindings))
                {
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
        missing_bound: &mut Option<Diagnostic>,
        exclusive: bool,
    ) -> Result<Option<(FnId, Vec<Option<Type>>)>> {
        'candidate: for &fn_id in self.program().inherent_methods(name) {
            let idx = fn_id.0;
            let f = &self.program().functions[idx];
            if f.builtin_projection_intent()
                .is_some_and(|intent| (intent == ProjectionIntent::Mut) != exclusive)
            {
                continue;
            }
            if f.is_builtin && !f.is_pub && f.span.file != span.file {
                continue;
            }
            let Some(owner) = &f.inherent_on else {
                continue;
            };
            if f.params.first().is_none_or(|p| p.name != "self") {
                continue;
            }
            let mut bindings = vec![None; f.generics.params.len()];
            if !self.unify_pattern(owner, ty, &mut bindings)
                || receiver_pattern(f, owner)
                    .is_some_and(|pattern| !self.unify_pattern(pattern, ty, &mut bindings))
            {
                continue;
            }
            // A module receiver's generics belong to the function; ordinary
            // argument inference binds them from self, as in a direct call.
            bindings.truncate(f.impl_generic_count);
            let visible = f.is_pub
                || f.span.file == span.file
                || self.checker.module(f.span.file) == self.checker.module(span.file);
            // A trait method or callable field can still win. Keep the reason
            // this receiver failed only for the final no-candidate diagnostic.
            if let Some(subst) = bindings.iter().cloned().collect::<Option<Vec<_>>>() {
                for (i, gp) in f.generics.params[..f.impl_generic_count].iter().enumerate() {
                    for bound in &gp.bounds {
                        let bound = bound.substitute_and_normalize(
                            self.program(),
                            &self.env.generics,
                            &subst,
                        );
                        if !subst[i].implements_trait(self.program(), &self.env.generics, &bound) {
                            if visible {
                                *missing_bound = Some(invalid(
                                    span,
                                    format!(
                                        "method {name} requires {} to implement {}",
                                        subst[i].display_in(self.program(), &self.env.generics),
                                        bound.display_in(self.program(), &self.env.generics)
                                    ),
                                ));
                            }
                            continue 'candidate;
                        }
                    }
                }
            }
            if !visible {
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
        context: CallHint<'_>,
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
        let checked = self.trait_arguments(&tm, None, args, context, &mut solved, span)?;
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
                            if !self.unify_pattern(&imp.target_ty, recv_ty, &mut bindings) {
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
                for tr in matched_refs {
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn dot_trait_method(
        &mut self,
        base: CheckedExpr,
        missing_bound: Option<Diagnostic>,
        name: &str,
        explicit_fn_args: Option<&[TypeArgument]>,
        args: &[ast::Argument],
        context: CallHint<'_>,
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
            if let Some(reason) = missing_bound {
                return Err(reason);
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
            let mut choices = Vec::new();
            let mut imports = std::collections::BTreeSet::new();
            for (tr, index) in candidates {
                let method = &self.program().traits[tr.trait_id.0].methods[index];
                let access = match method.params[0].intent {
                    ParamIntent::Mut | ParamIntent::RangeMut => "mut ",
                    ParamIntent::Take => "take ",
                    ParamIntent::Read | ParamIntent::RangeRead => "",
                };
                let rest = if method.params.len() > 1 { ", ..." } else { "" };
                let (path, import) = self.checker.trait_path(span, tr.trait_id);
                imports.extend(import);
                let label = tr.display_with(&|_| path.clone(), &|arg| {
                    self.diagnostic_argument(arg, span)
                });
                let path = label.replacen('[', ".[", 1);
                let suffix = if let Some(written) = explicit_fn_args {
                    let params = method.generics.params.clone();
                    let prefix = std::iter::once(Some(recv_ty.clone()))
                        .chain(tr.args.into_iter().map(Some))
                        .collect::<Vec<_>>();
                    match self.resolve_method_generics(&params, written, &prefix, span) {
                        Ok(args) => format!(
                            ".[{}]",
                            args.iter()
                                .map(|arg| self.diagnostic_argument(arg, span))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ),
                        Err(_) => ".[ ... ]".to_owned(),
                    }
                } else {
                    String::new()
                };
                choices.push((
                    label,
                    format!("{path}.{name}{suffix}({access}receiver{rest})"),
                ));
            }
            choices.sort();
            // dot_trait_candidates already deduplicates by TraitRef, not spelling.
            let (labels, calls): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
            return Err(invalid(
                span,
                format!(
                    "ambiguous trait method {name}; matches {}",
                    labels.join(", ")
                ),
            )
            .hint({
                let mut steps: Vec<_> = imports.into_iter().collect();
                steps.push(format!("qualify the call: {}", calls.join(" or ")));
                steps.join("; ")
            }));
        }
        self.resolved_trait_method(
            base,
            candidates.pop().unwrap(),
            explicit_fn_args,
            args,
            context,
            span,
        )
    }

    pub(super) fn resolved_trait_method(
        &mut self,
        mut base: CheckedExpr,
        (trait_ref, method_index): (TraitRef, usize),
        explicit_fn_args: Option<&[TypeArgument]>,
        args: &[ast::Argument],
        context: CallHint<'_>,
        span: Span,
    ) -> Result<(Type, C)> {
        let recv_ty = self.normalize(&base.ty);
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
            ParamIntent::Read | ParamIntent::RangeRead => Acquisition::Read,
            ParamIntent::Mut | ParamIntent::RangeMut => {
                let fresh = trait_ref.trait_id == self.program().builtins.cursor_trait
                    && !matches!(base.kind, C::Place(_) | C::Project(..));
                if !fresh {
                    self.writable_expr(&base)?;
                }
                Acquisition::Mut
            }
            ParamIntent::Take if self.is_copy(&base.ty) => Acquisition::Copy,
            ParamIntent::Take => {
                base = self.consume_receiver(base)?;
                Acquisition::Move
            }
        };
        let checked = self.trait_arguments(
            &tm,
            Some(CheckedArgument {
                parameter: 0,
                acquisition: self_acq,
                value: base,
            }),
            args,
            context,
            &mut solved,
            span,
        )?;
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
        context: CallHint<'_>,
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
        let checked = self.trait_arguments(&tm, None, args, context, &mut solved, span)?;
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

    // Only dot calls have already acquired the receiver. All other arguments,
    // including an explicitly written self, are checked in source order.
    fn trait_arguments(
        &mut self,
        method: &CheckedTraitMethod,
        receiver: Option<CheckedArgument>,
        args: &[ast::Argument],
        context: CallHint<'_>,
        solved: &mut [Option<Type>],
        span: Span,
    ) -> Result<Vec<CheckedArgument>> {
        let offset = usize::from(receiver.is_some());
        if method.params.len() != args.len() + offset {
            return Err(invalid(span, "incorrect number of arguments"));
        }
        self.infer_call_result(&method.call_type(), context, solved);
        let mut checked = Vec::with_capacity(method.params.len());
        checked.extend(receiver);
        let (indices, _) = self.map_arguments(
            &method.params,
            offset,
            args,
            solved,
            Some((method.span, method.name.as_str())),
        )?;
        let mut pending = None;
        for (arg, index) in args.iter().zip(indices) {
            self.complete_cursor_bounds(&method.generics, solved, &mut pending);
            checked.push(self.trait_argument(&method.params[index], &arg.value, solved)?);
        }
        self.complete_cursor_bounds(&method.generics, solved, &mut pending);
        Ok(checked)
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
                let name = if i == 0 {
                    "Self"
                } else if i <= trait_arity {
                    &tr.generics.params[i - 1].name
                } else {
                    &method.generics.params[i - trait_arity - 1].name
                };
                invalid(
                    span,
                    format!(
                        "cannot infer type argument {name} for {}.{}",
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
