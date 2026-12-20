use super::place::projects_through_span;
use super::*;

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
                    return Err(Diagnostic::invalid("V1002", "cannot consume a callable through an indexed span or a guarded pattern binding").at(value.span));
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

    pub(super) fn closure(
        &mut self,
        literal: &ast::Expr,
        expected: Option<&Type>,
        partial: Option<ClosureHints<'_>>,
        task: Option<scope::Task>,
    ) -> Result<CheckedExpr> {
        let E::Closure {
            captures,
            mode,
            parameters,
            result,
            body: source,
        } = &literal.kind
        else {
            unreachable!("closure checking requires a literal")
        };
        let span = literal.span;
        let result = result.as_ref();
        let mode = *mode;
        let mut selected = Vec::new();
        for capture in captures {
            let name = &capture.name;
            let id = self
                .find_local(name)
                .ok_or_else(|| invalid(capture.span, format!("unknown capture local '{name}'")))?;
            if selected.iter().any(|&(seen, _)| seen == id) {
                return Err(invalid(capture.span, format!("duplicate capture '{name}'")));
            }
            let ty = &self.locals[id.0].ty;
            if is_scoped_callable(ty) || matches!(ty, Type::Scope | Type::Dyn(_)) {
                return Err(invalid(
                    capture.span,
                    "this local can only be borrowed by a closure",
                ));
            }
            if !capture.take && !self.is_copy(ty) {
                return Err(Diagnostic::invalid(
                    "V1002",
                    format!("snapshot of '{name}' requires Copy"),
                )
                .at(capture.span)
                .hint(format!(
                    "Write `take {name}` to transfer ownership, or omit it to borrow."
                )));
            }
            selected.push((id, capture.span));
        }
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
            let mut annotation = p.ty.as_ref().map(|ty| self.ty(ty)).transpose()?;
            if let Some(input) = task.as_ref().and_then(|t| t.input.as_ref()) {
                self.expect(span, &input.value.ty, annotation.as_ref())?;
                annotation = Some(input.value.ty.clone());
            }
            if let Some(ty) = &annotation
                && let Some(h) = &mut hint
                && let Some(solved) = h.solved.as_deref_mut()
            {
                unify_pattern(&h.params[i].1, &self.normalize(ty), solved);
            }
            annotations.push(annotation);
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
                unify_pattern(template, &self.normalize(&actual), solved);
            }
            (Some(ret), err)
        } else {
            (hint.as_ref().and_then(|h| h.resolve(self, h.result?)), None)
        };
        let effects = hint.as_ref().map(|h| h.effects);
        let outer_count = self.locals.len();
        let mut child = Body {
            reporting: false,
            checker: self.checker,
            env: self.env.clone(),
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
            guard_bindings: self.guard_bindings.clone(),
            outer_count: Some(outer_count),
            visit: None,
            visit_places: self.visit_places.clone(),
            widen_index_at: None,
        };
        if owned {
            // A copied or moved capture occupies new storage. Whether that
            // storage may be updated depends on the invocation mode.
            for local in &mut child.locals {
                local.mutable = true;
            }
        }
        for &(id, _) in &selected {
            child.locals[id.0].mutable = true;
        }
        child.scopes.push(BTreeMap::new());
        let mut explicit = Vec::new();
        for (i, (p, annotation)) in parameters.iter().zip(annotations).enumerate() {
            if child.scopes.last().unwrap().contains_key(&p.name) {
                return Err(invalid(span, "duplicate closure parameter"));
            }
            let intent = if task.is_some() {
                ParamIntent::Take
            } else {
                p.intent.map_or_else(
                    || hint.as_ref().map_or(ParamIntent::Read, |h| h.params[i].0),
                    |intent| param_intent(Some(intent)),
                )
            };
            let ty = annotation
                .or_else(|| hint.as_ref().and_then(|h| h.resolve(&child, &h.params[i].1)))
                .ok_or_else(|| invalid(span, format!(
                    "cannot infer the type of closure parameter '{}'; annotate it or supply explicit type arguments",
                    p.name
                )))?;
            let local = child.local(&p.name, ty.clone(), intent != ParamIntent::Read, span);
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
            child.block(block, ret_hint.as_ref(), true)?
        } else {
            let value = child.value(source, ret_hint.as_ref())?;
            let mut body = empty_block(source.span);
            body.ty = value.ty.clone();
            body.tail = Some(Box::new(value));
            body
        };
        let ret = ret_hint.unwrap_or_else(|| body.ty.clone());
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
            &selected,
            task,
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
        mut mode: CallableMode,
        owned: bool,
        selected: &[(LocalId, Span)],
        task: Option<scope::Task>,
    ) -> Result<CheckedExpr> {
        let task_registrar = task.as_ref().map(|t| t.registrar);
        // Bind the supplied argument as field zero, even when unused. A
        // task entry is still nullary and executes only after admission.
        let mut params = Vec::new();
        let input = task.and_then(|t| t.input).map(|arg| {
            let param = explicit.pop().expect("checked task input");
            let name = param.name.clone();
            params.push(param);
            Capture {
                name,
                intent: ParamIntent::Take,
                formation: arg.acquisition,
                value: arg.value,
                accesses: Vec::new(),
                exit_sources: Vec::new(),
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
        if effects.is_none()
            && result.may_carry_view(child.program(), &child.env.generics)
            && let Some(source) =
                header::elided_source(child.program(), &child.env.generics, &explicit)
        {
            invocation.from.push(source);
        }
        let invocation_params = explicit.iter().map(|p| (p.intent, p.ty.clone())).collect();
        let mut sources = Vec::new();
        let mut once_captures = Vec::new();
        let mut return_captures = Vec::new();
        let mut task_inputs = task.then(|| ownership::TaskInputs {
            registrar: None,
            borrowed: BTreeSet::new(),
        });
        let mut bindings = ownership::CaptureBindings {
            is_closure: true,
            ..Default::default()
        };
        if let Some(visit) = &child.visit {
            for pending in &visit.pending {
                if let Some(value) = &pending.protected
                    && value.acquisition == Some(Acquisition::Move)
                {
                    bindings.exit_moves.insert(
                        pending.slot,
                        value.place().expect("protected exit place").clone(),
                    );
                }
            }
        }
        let protected = child
            .visit
            .iter()
            .flat_map(|visit| visit.pending.iter().filter_map(|p| p.protected.as_ref()));
        let mut profiles = ownership::captures(
            child.program(),
            &child.env.generics,
            &child.locals,
            &body,
            |local| local.0 < outer_count || pending.contains(&local),
            protected,
            selected,
        )?;
        // Selected locals are whole places. Acquire them in source order,
        // then append the normal inferred loans, retaining their projections.
        let mut ordered = Vec::with_capacity(profiles.len());
        for &(root, site) in selected {
            let place = ownership::CapturePlace {
                root,
                fields: vec![],
            };
            let profile = profiles
                .remove(&place)
                .expect("selected capture was seeded");
            let (intent, _, _) = profile.finish(&place);
            ordered.push((place, intent, site, Vec::new()));
        }
        let owned = owned || (!selected.is_empty() && profiles.is_empty());
        if !selected.is_empty() && !task {
            // Determine consumption before assigning cleanup to *any*
            // field: a later move also makes earlier owners single-use.
            if ordered
                .iter()
                .any(|(_, intent, ..)| *intent == ParamIntent::Take)
            {
                mode = CallableMode::Once;
            } else if let Some((_, _, site, _)) = ordered
                .iter()
                .find(|(_, intent, ..)| *intent == ParamIntent::Mut)
            {
                if !owned {
                    return Err(invalid(
                        *site,
                        "mixed closures can mutate borrowed locals but not value captures",
                    ));
                }
                mode = CallableMode::Mut;
            }
        }
        for (capture, profile) in profiles {
            let (intent, site, accesses) = profile.finish(&capture);
            if !selected.is_empty() && intent == ParamIntent::Take {
                let name = &child.locals[capture.root.0].name;
                return Err(Diagnostic::invalid(
                    "V1002",
                    format!("moving '{name}' requires `take {name}` in the capture list"),
                )
                .at(site));
            }
            ordered.push((capture, intent, site, accesses));
        }
        bindings.params = params.len()..params.len() + ordered.len();
        for (index, (capture, intent, site, accesses)) in ordered.into_iter().enumerate() {
            let by_value = owned || index < selected.len();
            let root = capture.root;
            let original = child.locals[root.0].clone();
            let ty = capture.fields.iter().fold(original.ty, |ty, index| {
                ty.project_field(child.program(), &child.env.generics, *index)
            });
            if matches!(expected, Some(Type::FnPointer(_))) {
                return Err(invalid(
                    site,
                    "a native function pointer requires a capture-free closure",
                ));
            }
            if is_scoped_callable(&ty) {
                if task {
                    return Err(invalid(
                        site,
                        "scoped callable cannot outlive the call that accepts it in a spawned task",
                    ));
                }
                if owned {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "owned closure cannot capture a scoped callable",
                    )
                    .at(site));
                }
                if intent == ParamIntent::Take {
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
            if by_value && mode == CallableMode::Serial && intent == ParamIntent::Mut {
                return Err(invalid(
                    site,
                    "mutating an owned capture requires an own mut or own once closure",
                ));
            }
            if !task
                && unresolved_view(&ty)
                && (by_value || (child.visit.is_none() && intent != ParamIntent::Read))
            {
                return Err(unsupported(
                    site,
                    "capture with unresolved view dependencies",
                ));
            }
            let formation = if by_value || intent == ParamIntent::Take {
                if child.is_copy(&ty) {
                    Acquisition::Copy
                } else {
                    Acquisition::Move
                }
            } else if intent == ParamIntent::Mut {
                Acquisition::Mut
            } else {
                Acquisition::Read
            };
            if task {
                child.check_task_capture(
                    &ty,
                    formation,
                    if by_value { &[] } else { &accesses },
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
            if mode == CallableMode::Once && formation == Acquisition::Move {
                once_captures.push(local);
            }
            child.locals.push(CheckedLocal {
                name: original.name.clone(),
                ty: ty.clone(),
                mutable: intent != ParamIntent::Read,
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
            if pending.contains(&root) {
                bindings.exit_slots.insert(local);
            } else {
                if !by_value && !accesses.is_empty() {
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
                if by_value { Vec::new() } else { accesses },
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
            bindings.locals.insert(capture, local);
            bindings.decl_spans.insert(local, original.span);
        }
        let signature = CallableSignature {
            effects: invocation,
            abi: CallableAbi::Native,
            owned,
            mode,
            params: invocation_params,
            result,
        };
        let env_len = params.len();
        if !owned {
            // A view of storage owned by this environment cannot be
            // published through a caller's borrowed mutable destination.
            let read_captures: Vec<_> = bindings
                .params
                .clone()
                .skip(selected.len())
                .filter(|&i| params[i].intent == ParamIntent::Read)
                .collect();
            for target in bindings.params.clone() {
                let param = &mut params[target];
                if param.intent == ParamIntent::Mut && !bindings.exit_slots.contains(&param.local) {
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
                    source.param += env_len;
                }
            }
            params.push(param);
        }
        let exit = if err.is_some() {
            Exit::ReturnOk
        } else {
            Exit::Return
        };
        let mut return_sources: Vec<DependencySource> = return_captures
            .iter()
            .map(|&i| DependencySource::broad(i))
            .collect();
        return_sources.extend(signature.effects.from.iter().cloned().map(|mut source| {
            source.param += env_len;
            source
        }));
        let mut effects = ownership::check(
            &mut child.checker.checked,
            &child.env.generics,
            &params,
            &child.locals,
            &return_sources,
            &mut body,
            exit,
            false,
            &bindings,
            &once_captures,
            task_inputs,
        )?;
        // Keep resolved LocalIds stable. Outer storage is represented only by
        // the capture parameters, never by an implicit copy of the old locals.
        for (i, local) in child.locals.iter_mut().enumerate() {
            if i < outer_count || pending.contains(&LocalId(i)) {
                local.ty = Type::Void;
                local.borrowed = false;
            }
        }
        let fun = FnId(child.checker.checked.functions.len());
        if !bindings.exit_slots.is_empty() {
            child.checker.visit_exits.insert(fun, bindings.exit_slots);
        }
        let generics = child.env.generics.clone();
        let type_args = generics
            .params
            .iter()
            .enumerate()
            .map(|(i, param)| param.argument(i))
            .collect::<Vec<_>>();
        child.checker.checked.functions.push(CheckedFunction {
            name: format!("closure@{}", span.start),
            inherent_on: None,
            accessor: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: false,
            generics,
            params,
            return_ty: ret,
            result_header_err: err,
            from_sources: if task {
                effects
                    .returned
                    .into_iter()
                    .map(DependencySource::broad)
                    .collect()
            } else {
                return_sources
            },
            locals: std::mem::take(&mut child.locals),
            body,
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures,
            span: body_span,
        });
        if matches!(expected, Some(Type::FnPointer(_))) {
            let ty = Type::FnPointer(Box::new(CallableSignature {
                owned: false,
                mode: CallableMode::Serial,
                ..signature
            }));
            child.expect(span, &ty, expected)?;
            return Ok(child.node(span, ty, C::FunctionAddress(fun, type_args)));
        }
        let mut captures = Vec::with_capacity(env_len);
        captures.extend(input);
        for (local, name, intent, formation, accesses, place) in sources {
            let value = child.node(place.span, place.ty.clone(), C::Place(place));
            captures.push(Capture {
                name,
                intent,
                formation,
                value,
                accesses,
                exit_sources: effects.exits.remove(&local).unwrap_or_default(),
                writebacks: effects.writebacks.remove(&local).unwrap_or_default(),
            });
        }
        let fields = captures
            .iter()
            .map(|c| (c.formation, c.value.ty.clone()))
            .collect();
        let ty = Type::Closure(Box::new(ClosureShape {
            function: fun,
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
        } else if sig.mode == CallableMode::Once || matches!(ty, Type::FnPointer(_)) {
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
