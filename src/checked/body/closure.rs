use super::place::projects_through_span;
use super::*;

pub(super) enum Site {
    Task(scope::Task),
    Map(ExprId),
}

pub(super) struct ClosureHints<'a> {
    pub params: &'a [(ParamIntent, Type)],
    pub result: Option<&'a Type>,
    pub effects: &'a CallableEffects,
    pub solved: Option<&'a mut [Option<Type>]>,
}

impl<'a> ClosureHints<'a> {
    pub fn from_signature(
        sig: &'a CallableSignature,
        solved: Option<&'a mut [Option<Type>]>,
    ) -> Self {
        Self {
            params: &sig.params,
            result: Some(&sig.result),
            effects: &sig.effects,
            solved,
        }
    }

    fn resolve(&self, body: &Body<'_, '_>, ty: &Type) -> Option<Type> {
        match self.solved.as_deref() {
            Some(solved) => {
                super::call::partial_subst_and_norm(body.program(), &body.env.generics, ty, solved)
            }
            None => Some(ty.clone()),
        }
    }
}

impl Body<'_, '_> {
    /// Adapting a scoped literal to a pure parameter adds an obligation on
    /// its existing checked body, not a new type for the binding.
    pub(super) fn require_callback_actions(&mut self, actual: &Type, want: &CallableSignature) {
        if want.effects.pure
            && !want.owned
            && let Type::Closure(shape) = actual
            && !shape.signature.effects.pure
            && shape.is_scoped_literal(self.program())
        {
            self.checker
                .checked
                .action_bounds
                .insert(shape.function, ActionBound::Pure);
        }
    }

    pub(super) fn check_callable_access(
        &self,
        value: &CheckedExpr,
        acquisition: Acquisition,
    ) -> Result<()> {
        match acquisition {
            Acquisition::Move => {
                if projects_through_span(value)
                    || value
                        .place()
                        .is_some_and(|p| self.guard_bindings.contains(&p.root))
                {
                    return Err(Diagnostic::invalid("V1002", "cannot consume a callable through an indexed range or a guarded pattern binding").at(value.span));
                }
                self.check_project_move(value)?;
            }
            Acquisition::Mut => {
                // Only an owned `mut` callable requires writable (`var`)
                // storage; a scoped callable borrows its captures exclusively
                // without requiring the binding itself to be writable.
                if self
                    .callable_signature(&value.ty)
                    .is_some_and(|sig| sig.owned)
                {
                    value.require_storage()?;
                    let place = value.place().ok_or_else(|| {
                        invalid(
                            value.span,
                            "mutable owned invocation requires writable callable storage",
                        )
                    })?;
                    self.writable(place)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn invoke(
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
            _ if self.callable_requires_exclusive_access(&callee.ty) => Acquisition::Mut,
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
        self.finish_expr(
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
            expected,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn closure(
        &mut self,
        span: Span,
        captures: Option<&[String]>,
        mode: Option<&str>,
        parameters: &[ast::ClosureParam],
        result: Option<&ast::Type>,
        source: &ast::Expr,
        expected: Option<&Type>,
        partial: Option<ClosureHints<'_>>,
        site: Option<Site>,
    ) -> Result<CheckedExpr> {
        let task = match &site {
            Some(Site::Task(t)) => Some(t),
            _ => None,
        };
        let mut hint = expected
            .and_then(callable_signature)
            .map(|sig| ClosureHints::from_signature(sig, None))
            .or(partial);
        let owned = matches!(mode, Some("own" | "own mut" | "own once"));
        let mode = if task.is_some() {
            CallableMode::Once
        } else {
            match mode {
                Some("once" | "own once") => CallableMode::Once,
                Some("mut" | "own mut") => CallableMode::Mut,
                None | Some("own") => CallableMode::Serial,
                _ => return Err(unsupported(span, "closure mode")),
            }
        };
        if hint
            .as_ref()
            .is_some_and(|h| h.params.len() != parameters.len())
        {
            return Err(invalid(
                span,
                "closure parameter count does not match its context",
            ));
        }
        // Resolve written types before filling gaps: in (T, T) -> T,
        // either annotation provides context for the other input and result.
        let mut annotations = Vec::with_capacity(parameters.len());
        for (i, p) in parameters.iter().enumerate() {
            let mut intent = if task.is_some() {
                ParamIntent::Take
            } else {
                let expected = hint.as_ref().map_or(ParamIntent::Read, |h| h.params[i].0);
                match p.intent {
                    Some(i) if param_intent(Some(i)) != expected.access() => param_intent(Some(i)),
                    _ => expected,
                }
            };
            let mut annotation =
                p.ty.as_ref()
                    .map(|ty| {
                        intent = intent.access();
                        self.checker.parameter_type(ty, &mut self.env, &mut intent)
                    })
                    .transpose()?;
            if let Some(input) = task.as_ref().and_then(|t| t.input.as_ref()) {
                self.expect(span, &input.value.ty, annotation.as_ref())?;
                annotation = Some(input.value.ty.clone());
            }
            if let Some(ty) = &annotation
                && let Some(h) = &mut hint
                && let Some(solved) = h.solved.as_deref_mut()
            {
                self.unify_pattern(&h.params[i].1, &self.normalize(ty), solved);
            }
            annotations.push((intent, annotation));
        }
        let (ret_hint, err) = if result.is_some() {
            let (ret, err) = self.checker.result_in(result, &mut self.env)?;
            if let Some(h) = &mut hint
                && let Some(template) = h.result
                && let Some(solved) = h.solved.as_deref_mut()
            {
                let actual = match &err {
                    Some(err) => Type::result(ret.clone(), err.clone()),
                    None => ret.clone(),
                };
                self.unify_pattern(template, &self.normalize(&actual), solved);
            }
            (Some(ret), err)
        } else {
            // Context describes the invocation result, not a `!` header.
            (hint.as_ref().and_then(|h| h.resolve(self, h.result?)), None)
        };
        let effects = hint.as_ref().map(|h| h.effects);
        let outer_count = self.locals.len();
        let mut child = Body {
            owner: self.owner,
            reporting: false,
            checker: self.checker,
            env: self.env.clone(),
            infer_return: ret_hint.is_none(),
            ret: ret_hint.clone().unwrap_or(Type::Void),
            defining_opaque: None,
            err: err.clone(),
            locals: self.locals.clone(),
            scopes: self.scopes.clone(),
            registrars: Vec::new(),
            loops: Vec::new(),
            next_loop: 0,
            next_defer: 0,
            in_defer: false,
            in_unsafe: self.in_unsafe,
            accessor: None,
            yield_sites: BTreeMap::new(),
            projection_roots: BTreeMap::new(),
            range_parameters: self.range_parameters.clone(),
            guard_bindings: self.guard_bindings.clone(),
            outer_count: Some(outer_count),
            visit: None,
            visit_places: self.visit_places.clone(),
            widen_index_at: None,
            propagated_call: None,
        };
        let mut selected = BTreeSet::new();
        if let Some(names) = captures {
            for name in names {
                let id = child
                    .find_local(name)
                    .ok_or_else(|| invalid(span, format!("unknown capture '{name}'")))?;
                if !selected.insert(id) {
                    return Err(invalid(span, "duplicate capture"));
                }
                child.locals[id.0].mutable = true;
            }
        } else if owned {
            // A copied or moved capture occupies new storage. Whether that
            // storage may be updated depends on the invocation mode.
            for local in &mut child.locals {
                local.mutable = true;
            }
        }
        child.scopes.callable_start = child.scopes.len();
        child.scopes.push(BTreeMap::new());
        let mut explicit = Vec::new();
        for (i, (p, (intent, annotation))) in parameters.iter().zip(annotations).enumerate() {
            if child.scopes.last().unwrap().contains_key(&p.name) {
                return Err(invalid(span, "duplicate closure parameter"));
            }
            let ty = annotation
                .or_else(|| hint.as_ref().and_then(|h| h.resolve(&child, &h.params[i].1)))
                .ok_or_else(|| invalid(span, format!(
                    "cannot infer the type of closure parameter '{}'; annotate it or supply explicit type arguments",
                    p.name
                )))?;
            let local = child.local(
                &p.name,
                ty.clone(),
                intent.access() != ParamIntent::Read,
                span,
            );
            if intent.borrows_range() {
                child.range_parameters.insert(local);
            }
            explicit.push(CheckedParam {
                local,
                name: p.name.clone(),
                intent,
                regions: Vec::new(),
                writeback_from: Vec::new(),
                ty,
                span,
            });
        }
        let body = if let E::Block(block) = &source.kind {
            child.callable_block(block)?
        } else {
            let value = child.value(source, ret_hint.as_ref())?;
            let mut body = empty_block(source.span);
            body.ty = value.ty.clone();
            body.tail = Some(Box::new(value));
            body
        };
        let ret = if ret_hint.is_none() && !child.infer_return {
            child.expect(source.span, &body.ty, Some(&child.ret))?;
            child.ret.clone()
        } else {
            ret_hint.unwrap_or_else(|| body.ty.clone())
        };
        child.finish_closure(
            span,
            source.span,
            expected,
            effects,
            explicit,
            body,
            ret,
            err,
            mode,
            owned,
            captures.map(|_| &selected),
            site,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_closure(
        &mut self,
        span: Span,
        body_span: Span,
        expected: Option<&Type>,
        effects: Option<&CallableEffects>,
        mut explicit: Vec<CheckedParam>,
        mut body: CheckedBlock,
        ret: Type,
        err: Option<Type>,
        mode: CallableMode,
        owned: bool,
        selected: Option<&BTreeSet<LocalId>>,
        site: Option<Site>,
    ) -> Result<CheckedExpr> {
        let (task, map_source) = match site {
            Some(Site::Task(task)) => (Some(task), None),
            Some(Site::Map(receiver)) => (None, Some(receiver)),
            None => (None, None),
        };
        let task_registrar = task.as_ref().map(|t| t.registrar);
        // Bind the supplied argument as field zero, even when unused. A
        // task entry is still nullary and executes only after admission.
        let mut params = Vec::new();
        let input = task.and_then(|t| t.input).map(|arg| {
            let param = explicit.pop().expect("checked task input");
            let name = param.name.clone();
            params.push(param);
            Capture {
                requirements: vec![],
                name,
                intent: ParamIntent::Take,
                formation: arg.acquisition,
                value: arg.value,
                accesses: Vec::new(),
                moves: vec![],
                exit_holes: vec![],
                exit_sources: None,
                writebacks: Vec::new(),
            }
        });
        let task = task_registrar.is_some();
        let child = self;
        let outer_count = child.outer_count.unwrap();
        let pending: BTreeSet<_> = child
            .visit
            .iter()
            .flat_map(|v| v.pending.iter().map(|p| p.slot))
            .collect();
        let unresolved_view = |ty: &Type| {
            generic_capture(ty) && ty.may_carry_view(&child.checker.checked, &child.env.generics)
        };
        let result = err
            .as_ref()
            .map_or_else(|| ret.clone(), |err| Type::result(ret.clone(), err.clone()));
        let mut invocation = effects.cloned().unwrap_or_default();
        if effects.is_none() && result.may_carry_view(child.program(), &child.env.generics) {
            header::elide_sources(
                child.program(),
                &child.env.generics,
                &explicit,
                &result.normalize(child.program(), &child.env.generics),
                Vec::new(),
                &mut invocation.from,
            );
        }
        let mut signature = CallableSignature {
            effects: invocation,
            abi: CallableAbi::Native,
            owned,
            send: false,
            share: false,
            mode,
            params: explicit.iter().map(|p| (p.intent, p.ty.clone())).collect(),
            result,
        };
        let mut sources = Vec::new();
        let mut once_captures = Vec::new();
        let mut return_captures = Vec::new();
        let mut task_inputs = task.then(|| ownership::TaskInputs {
            registrar: None,
            borrowed: BTreeSet::new(),
        });
        let mut bindings = ownership::CaptureBindings {
            is_closure: true,
            is_visitor: child.visit.is_some(),
            map_source,
            ..Default::default()
        };
        let profiles = ownership::captures(
            child.program(),
            &child.env.generics,
            &child.locals,
            &mut body,
            |local| local.0 < outer_count || pending.contains(&local),
            selected.into_iter().flatten().map(|&root| (root, span)),
        )?;
        bindings.params = params.len()..params.len() + profiles.len();
        for (capture, profile) in profiles {
            let root = capture.root;
            let owned = selected.map_or(owned, |locals| locals.contains(&root));
            let original = child.locals[root.0].clone();
            let ty = capture
                .fields
                .iter()
                .fold(original.ty.clone(), |ty, index| {
                    ty.project_field(child.program(), &child.env.generics, *index)
                });
            // Traversals borrow the storage, not the owner. A visit may
            // transfer it only if the next visit cannot observe a hole.
            let moves = if child.visit.is_some() {
                profile.moves(&capture)
            } else {
                Vec::new()
            };
            let (mut intent, site, accesses) = profile.finish(
                &capture,
                !owned
                    && child.visit.is_some()
                    && matches!(ty, Type::Array { .. })
                    && ty.may_carry_view(child.program(), &child.env.generics)
                    && ownership::shared_access(child.program(), &child.env.generics, &ty, &[]),
            );
            if !moves.is_empty() {
                intent = ParamIntent::Mut;
            }
            if !owned && selected.is_some() {
                signature.owned = false;
                if intent == ParamIntent::Take {
                    return Err(invalid(
                        site,
                        "moving an unlisted capture requires naming it in take(...)",
                    ));
                }
            }
            if matches!(expected, Some(Type::FnPointer(want)) if !want.owned || !owned) {
                return Err(invalid(
                    site,
                    "a native function pointer requires a capture-free closure",
                ));
            }
            if is_scoped_callable(&ty) {
                if owned {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "owned closure cannot capture a scoped callable",
                    )
                    .at(site));
                }
                if intent == ParamIntent::Take && !task {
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
            if owned && mode == CallableMode::Serial && intent.access() == ParamIntent::Mut {
                return Err(invalid(
                    site,
                    "mutating an owned capture requires an own mut or own once closure",
                ));
            }
            if owned
                && matches!(ty, Type::Map { .. })
                && ty.may_carry_view(child.program(), &child.env.generics)
            {
                return Err(Diagnostic::invalid(
                    "V1005",
                    "owned closure cannot capture a map with borrowed entries",
                )
                .at(site));
            }
            if !task
                && unresolved_view(&ty)
                && (owned || (child.visit.is_none() && intent.access() != ParamIntent::Read))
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
            } else if intent.access() == ParamIntent::Mut {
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
            if mode == CallableMode::Once
                && matches!(formation, Acquisition::Move | Acquisition::Copy)
            {
                once_captures.push(local);
            }
            child.locals.push(CheckedLocal {
                name: original.name.clone(),
                ty: ty.clone(),
                mutable: intent.access() != ParamIntent::Read,
                borrowed: false,
                span: site,
            });
            params.push(CheckedParam {
                local,
                name: original.name.clone(),
                intent,
                regions: Vec::new(),
                writeback_from: Vec::new(),
                ty: ty.clone(),
                span: site,
            });
            if !moves.is_empty() {
                bindings.owner_captures.insert(local);
            }
            if pending.contains(&root) {
                bindings.exit_slots.insert(local);
            } else {
                if !owned && !accesses.is_empty() {
                    bindings
                        .capture_accesses
                        .insert(params.len() - 1, accesses.clone());
                }
                if child.visit.is_some() {
                    bindings
                        .exit_inputs
                        .insert(params.len() - 1, accesses.clone());
                }
            }
            sources.push((
                local,
                original.name,
                intent,
                formation,
                if owned { Vec::new() } else { accesses },
                moves,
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
            bindings.root_types.entry(root).or_insert(original.ty);
            bindings.locals.insert(capture, local);
            bindings.decl_spans.insert(local, original.span);
        }
        let env_len = params.len();
        if task && owned {
            // A transferred descriptor may publish inherited backing, never
            // a borrow of storage destroyed with this environment.
            for target in bindings.params.clone() {
                if once_captures.contains(&params[target].local) {
                    params[target].writeback_from = bindings
                        .params
                        .clone()
                        .filter(|&source| source != target)
                        .map(|source| DependencySource::inherited(source, Vec::new()))
                        .collect();
                }
            }
        }
        let formation = |i: usize| sources[i - bindings.params.start].3;
        if !signature.owned {
            let read_captures: Vec<_> = bindings
                .params
                .clone()
                .filter(|&i| formation(i) == Acquisition::Read)
                .collect();
            for target in bindings.params.clone() {
                let param = &mut params[target];
                if formation(target) == Acquisition::Mut
                    && !bindings.exit_slots.contains(&param.local)
                {
                    param.writeback_from = read_captures
                        .iter()
                        .copied()
                        .filter(|&source| source != target)
                        .map(DependencySource::broad)
                        .collect();
                }
            }
        }
        // Invocation input indices exclude the environment. In the checked
        // function, captures precede explicit parameters.
        for (i, mut param) in explicit.into_iter().enumerate() {
            if let Some(writes) = signature.effects.writes.get(&i) {
                param.writeback_from = writes.clone();
                for source in &mut param.writeback_from {
                    source.shift_params(env_len);
                }
            }
            params.push(param);
        }
        body.exit = Some(if err.is_some() {
            Exit::ReturnOk
        } else {
            Exit::Return
        });
        let mut return_sources: Vec<DependencySource> = return_captures
            .iter()
            .map(|&i| DependencySource::broad(i))
            .collect();
        if !task
            && !bindings.params.is_empty()
            && signature
                .result
                .may_carry_view(child.program(), &child.env.generics)
            && ((owned && effects.is_none())
                || signature
                    .effects
                    .from
                    .iter()
                    .any(|s| s.param == signature.params.len()))
        {
            // A scoped environment can only lend storage borrowed from
            // its caller, never an owner destroyed with the closure.
            return_sources.extend(
                bindings
                    .params
                    .clone()
                    .filter(|&i| owned || formation(i) == Acquisition::Read)
                    .map(DependencySource::broad),
            );
            if effects.is_none() {
                signature
                    .effects
                    .from
                    .push(DependencySource::broad(signature.params.len()));
            }
        }
        return_sources.extend(
            signature
                .effects
                .from
                .iter()
                .filter(|s| s.param < signature.params.len())
                .cloned()
                .map(|mut source| {
                    source.shift_params(env_len);
                    source
                }),
        );
        let is_drop = child
            .env
            .impl_trait
            .as_ref()
            .is_some_and(|tr| tr.trait_id == child.program().builtins.drop_trait);
        bindings.lending = signature.effects.lending.after_captures(env_len);
        let effects_hint_inferred = effects.is_none();
        let context = bindings.resolve(&mut body, task_inputs.clone(), child.owner);
        // Keep resolved LocalIds stable. Outer storage is represented only by
        // the capture parameters, never by an implicit copy of the old locals.
        for (i, local) in child.locals.iter_mut().enumerate() {
            if i < outer_count || pending.contains(&LocalId(i)) {
                local.ty = Type::Void;
                local.borrowed = false;
            }
        }
        let fun = FnId(child.checker.checked.functions.len());
        let mut generics = child.env.generics.clone();
        generics.const_bounds.clear();
        generics.const_ne.clear();
        let type_args = generics
            .params
            .iter()
            .enumerate()
            .map(|(i, param)| param.argument(i))
            .collect::<Vec<_>>();
        child.checker.checked.functions.push(CheckedFunction {
            lending: bindings.lending.clone(),
            name: format!("closure@{}", span.start),
            inherent_on: None,
            accessor: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: false,
            generics,
            params: params.clone(),
            return_ty: ret,
            result_header_err: err,
            from_sources: return_sources.clone(),
            locals: vec![],
            body: super::super::check::empty_block(body.span),
            closure: Some(Box::new(context)),
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            may_park: false,
            may_block: false,
            once_captures: once_captures.clone(),
            span: body_span,
        });
        let program = child.program();
        let mut mir = crate::mir::lower::function_body(
            program,
            &crate::mir::GenericTypeEnv::new(program),
            fun,
            &child.locals,
            &body,
        );
        ownership::validate_body(program, fun, &mir.0)?;
        let mut effects = ownership::check(
            child.checker,
            &child.env.generics,
            &params,
            &child.locals,
            &return_sources,
            is_drop,
            &bindings,
            &once_captures,
            task_inputs,
            &mut mir,
        )?;
        if map_source.is_some() && !effects.entry_stores_key {
            signature.effects.writes.remove(&1);
        }
        // For inferred environments distinguish borrowing a captured owner
        // from forwarding an external view (or returning no capture at all).
        if owned && !task && effects_hint_inferred {
            let receiver = signature.params.len();
            signature.effects.from.retain_mut(|source| {
                if source.param != receiver {
                    return true;
                }
                source.kind = if effects.borrowed_storage.range(..env_len).next().is_none() {
                    SourceKind::Value
                } else {
                    SourceKind::Broad
                };
                effects.returned.range(..env_len).next().is_some()
            });
        }
        let f = &mut child.checker.checked.functions[fun.0];
        f.locals = std::mem::take(&mut child.locals);
        f.body = body;
        if !owned && !task {
            // Keep the checked literal's actual capture sources for immediate
            // invocation (notably lazy map defaults). The public callable
            // signature still describes the whole environment.
            f.from_sources.retain_mut(|source| {
                if !bindings.params.contains(&source.param) {
                    return true;
                }
                if !effects.borrowed_storage.contains(&source.param) {
                    source.kind = SourceKind::Value;
                }
                effects.returned.contains(&source.param)
            });
        }
        if task {
            f.from_sources = effects
                .returned
                .into_iter()
                .map(DependencySource::broad)
                .collect();
        }
        child.checker.checked.mir.functions.insert(fun, mir);
        // A contextual promise is an obligation on this body, not
        // evidence that the literal is already pure.
        if signature.effects.pure {
            child
                .checker
                .checked
                .action_bounds
                .insert(fun, ActionBound::Pure);
        }
        if let Some(Type::FnPointer(want)) = expected
            && env_len == 0
        {
            let ty = pointer_signature(signature, want, span)?;
            child.expect(span, &ty, expected)?;
            return Ok(child.node(span, ty, C::FunctionAddress(fun, type_args)));
        }
        let mut captures = Vec::with_capacity(env_len);
        captures.extend(input);
        for (local, name, intent, formation, accesses, moves, place) in sources {
            let value = child.node(place.span, place.ty.clone(), C::Place(place));
            captures.push(Capture {
                requirements: effects
                    .capture_requirements
                    .remove(&local)
                    .unwrap_or_default(),
                name,
                intent,
                formation,
                value,
                accesses,
                moves,
                exit_holes: effects.exit_holes.remove(&local).unwrap_or_default(),
                exit_sources: effects.exits.remove(&local),
                writebacks: effects.writebacks.remove(&local).unwrap_or_default(),
            });
        }
        let fields = captures
            .iter()
            .map(|c| (c.formation, c.value.ty.clone()))
            .collect();
        let ty = Type::Closure(Box::new(ClosureShape {
            function: fun,
            named_captures: selected.is_some(),
            type_args,
            signature,
            fields,
        }));
        child.expect(span, &ty, expected)?;
        Ok(child.node(span, ty, C::Closure(captures)))
    }
    /// Whether invoking or forwarding this callable requires exclusive access to
    /// its environment (for mutable owned state or a potentially mutating scoped capture).
    pub(super) fn callable_requires_exclusive_access(&self, ty: &Type) -> bool {
        let Some(sig) = self.callable_signature(ty) else {
            return false;
        };
        if sig.owned {
            sig.mode == CallableMode::Mut
        } else if sig.mode == CallableMode::Once || sig.share || matches!(ty, Type::FnPointer(_)) {
            false
        } else if let Type::Closure(shape) = ty {
            shape
                .fields
                .iter()
                .any(|(formation, _)| *formation == Acquisition::Mut)
        } else {
            // A scoped callable parameter may hide an environment with exclusive captures.
            true
        }
    }
}

pub(super) fn pointer_signature(
    signature: CallableSignature,
    want: &CallableSignature,
    span: Span,
) -> Result<Type> {
    if want.owned && !signature.owned {
        return Err(super::call::owned_callback_error(span));
    }
    if signature.mode > want.mode {
        return Err(invalid(
            span,
            "closure invocation mode does not satisfy the requested callback",
        ));
    }
    Ok(signature.into_pointer())
}

pub(super) fn callable_signature(ty: &Type) -> Option<&CallableSignature> {
    match ty {
        Type::Callable(sig) | Type::FnPointer(sig) => Some(sig),
        Type::Closure(shape) => Some(&shape.signature),
        _ => ty.boxed_callable(),
    }
}

// A scoped closure inherits all enclosing type arguments for specialization.
// Only its environment and callable interface can carry a generic dependency.
fn generic_capture(ty: &Type) -> bool {
    match ty {
        Type::Closure(shape) if !shape.signature.owned => {
            shape.fields.iter().any(|(_, t)| generic_capture(t))
                || shape.signature.params.iter().any(|(_, t)| t.has_generic())
                || shape.signature.result.has_generic()
        }
        _ => ty.has_generic(),
    }
}

pub(super) fn is_scoped_callable(ty: &Type) -> bool {
    matches!(ty, Type::Callable(_)) || matches!(ty, Type::Closure(shape) if !shape.signature.owned)
}
