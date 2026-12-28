use super::*;

pub(super) fn check_discard(expr: &CheckedExpr) -> Result<()> {
    if matches!(expr.ty, Type::Result { .. }) && matches!(expr.kind, C::Traversal(_)) {
        return Err(invalid(expr.span, "fallible traversal result must be used")
            .hint("Put `?` after the loop's closing brace (`}?`) to propagate the error, or use `catch` to handle it."));
    }
    Ok(())
}

impl Body<'_, '_> {
    pub(super) fn method_result(&self, method: &CheckedTraitMethod, args: &[Type]) -> Type {
        let subst =
            |ty: &Type| ty.substitute_and_normalize(self.program(), &self.env.generics, args);
        let ok = subst(&method.return_ty);
        match method.result_header_err.as_ref().map(subst) {
            Some(err) if err != Type::Never => Type::result(ok, err),
            _ => ok,
        }
    }

    fn control(&self) -> Type {
        Type::Enum(self.program().builtins.control_enum, Vec::new())
    }

    fn control_case(&mut self, span: Span, stop: bool) -> CheckedExpr {
        let id = self.program().builtins.control_enum;
        self.node(
            span,
            self.control(),
            C::Variant(VariantId::Enum(id, usize::from(stop)), Vec::new()),
        )
    }

    pub(super) fn slot_expr(&mut self, local: LocalId, span: Span) -> CheckedExpr {
        let ty = self.locals[local.0].ty.clone();
        self.node(
            span,
            ty.clone(),
            C::Place(CheckedPlace {
                root: local,
                projections: Vec::new(),
                ty,
                span,
            }),
        )
    }

    fn bind_slot(&self, local: LocalId, value: CheckedExpr) -> CheckedStmt {
        CheckedStmt::Bind {
            pattern: self.slot_pattern(local, value.span),
            value,
            otherwise: None,
        }
    }

    pub(super) fn slot_pattern(&self, local: LocalId, span: Span) -> CheckedPattern {
        CheckedPattern {
            ty: self.locals[local.0].ty.clone(),
            span,
            kind: Pat::Bind(local),
        }
    }

    pub(super) fn each_adapter(
        &mut self,
        result: Type,
        args: Vec<CheckedArgument>,
        span: Span,
    ) -> Result<(Type, C)> {
        let Type::Opaque(template, mut types) = result else {
            unreachable!()
        };
        let [source, callback]: [_; 2] = args.try_into().expect("checked adapter arguments");
        if source.parameter != 0 {
            return Err(invalid(
                span,
                "supply the traversal source before its callback",
            ));
        }
        // Borrow places, but embed temporary producers and callbacks directly.
        // In particular a chained adapter must not point into a dead stack slot.
        let capture = |name: &str, value: CheckedExpr, access| Capture {
            requirements: vec![],
            name: name.into(),
            intent: if access == Acquisition::Mut {
                ParamIntent::Mut
            } else {
                ParamIntent::Read
            },
            formation: if let Some(owned @ (Acquisition::Move | Acquisition::Copy)) =
                value.acquisition
            {
                // Explicit transfers still carry their source place for loan checking.
                owned
            } else if value.place().is_none() {
                Acquisition::Move
            } else if access == Acquisition::Read
                && matches!(value.ty, Type::Span(_) | Type::Str | Type::Range(_))
                && self.is_copy(&value.ty)
            {
                // Keep the descriptor, not an address into a callee's frame.
                // Its inherited backing still participates in loan checking.
                Acquisition::Copy
            } else {
                access
            },
            value,
            accesses: vec![],
            exit_sources: vec![],
            writebacks: vec![],
        };
        let captures = vec![
            capture("source", source.value, source.acquisition),
            capture("callback", callback.value, callback.acquisition),
        ];
        let mut opaque = self.program().opaques[template.0].clone();
        let Some(Type::Closure(shape)) = &mut opaque.hidden else {
            unreachable!()
        };
        for ((formation, _), capture) in shape.fields.iter_mut().zip(&captures) {
            *formation = capture.formation;
        }
        *types.last_mut().unwrap() = captures[1].value.ty.clone();
        opaque.span = span;
        let id = OpaqueId(self.program().opaques.len());
        self.checker.checked.opaques.push(opaque);
        Ok((Type::Opaque(id, types), C::Closure(captures)))
    }

    // A pull loop is a while-let, not a visit. Only a fresh cursor needs
    // storage in the enclosing block; a named cursor is advanced in place.
    pub(super) fn pull_condition(
        &mut self,
        pattern: &ast::Pattern,
        marker: Option<Span>,
        source: &ast::Expr,
    ) -> Result<(CheckedCondition, Option<CheckedStmt>)> {
        self.ensure_transfer(pattern.span)?;
        let (source, intent) = super::call::argument_intent(source);
        let span = source.span;
        fn is_place(expr: &ast::Expr) -> bool {
            match &expr.kind {
                E::Name(_) => true,
                E::Field(base, _) => is_place(base),
                _ => false,
            }
        }
        let (receiver, binding) = match (&source.kind, intent) {
            (_, Some(ParamIntent::Mut)) if is_place(source) => (source.clone(), None),
            (E::Call(..) | E::Propagate(_), None | Some(ParamIntent::Mut)) => {
                let value = self.value(source, None)?;
                let name = "$cursor";
                let local = self.local(name, value.ty.clone(), true, span);
                (
                    ast::Expr {
                        span,
                        kind: E::Name(name.into()),
                    },
                    Some(self.bind_slot(local, value)),
                )
            }
            _ => {
                return Err(invalid(
                    span,
                    if marker.is_some() && intent.is_none() && is_place(source) {
                        "`for x?` advances a cursor: use `for x? in mut cursor { ... }`; for a fallible Each source use `for x in source { ... }?`"
                    } else {
                        "use 'in mut cursor' for a named cursor or supply a fresh cursor call"
                    },
                ));
            }
        };
        let method = ast::Expr {
            span,
            kind: E::Field(Box::new(receiver), "next".into()),
        };
        let call = ast::Expr {
            span,
            kind: E::Call(Box::new(method), vec![]),
        };
        let step = self.sum_value(&call, None)?;
        if !matches!(&step.kind, C::Call(_, args) if matches!(args.as_slice(), [arg] if arg.acquisition == Acquisition::Mut))
        {
            return Err(invalid(span, "cursor loop requires next(mut self)"));
        }
        let value = match (marker, &step.ty) {
            (Some(marker), Type::Result { ok, .. }) if matches!(**ok, Type::Option(_)) => {
                self.propagate_value(step, None, marker)?
            }
            (None, Type::Option(_)) => step,
            (None, Type::Result { .. }) => {
                return Err(invalid(
                    span,
                    "fallible cursor requires `for x? in mut cursor` or `while let Some(x) = cursor.next() catch e => ...`",
                ));
            }
            (Some(_), _) => {
                return Err(invalid(
                    span,
                    "fallible loop requires next(mut self) returning an optional item or an error",
                ));
            }
            _ => {
                return Err(invalid(
                    span,
                    "cursor loop requires next(mut self) returning an optional item",
                ));
            }
        };
        let value = self.acquire_pattern_value(value, true)?;
        let Type::Option(item) = &value.ty else {
            unreachable!()
        };
        let inner = self.pattern(pattern, item, false)?;
        if !self.irrefutable(&inner) {
            return Err(invalid(
                pattern.span,
                "cursor loop binding must be irrefutable",
            ));
        }
        let some = CheckedPattern {
            span: pattern.span,
            ty: value.ty.clone(),
            kind: Pat::Variant(VariantId::Some, vec![(0, inner)]),
        };
        Ok((CheckedCondition::Let(some, value), binding))
    }

    pub(super) fn traversal_witnesses(
        &self,
        receiver: &Type,
        trait_id: TraitId,
    ) -> BTreeSet<TraitRef> {
        let mut witnesses: Vec<_> =
            collect_bound_traits(self.program(), &self.env.generics, receiver);
        witnesses.extend(stable_traversal(self.program(), receiver, trait_id));
        witnesses.extend(self.program().impls.iter().filter_map(|imp| {
            if imp.trait_ref.trait_id != trait_id {
                return None;
            }
            let mut solutions = vec![None; imp.generics.params.len()];
            if !self.unify_pattern(&imp.target_ty, receiver, &mut solutions) {
                return None;
            }
            let subst: Vec<Type> = solutions.into_iter().collect::<Option<_>>()?;
            let witness =
                imp.trait_ref
                    .substitute_and_normalize(self.program(), &self.env.generics, &subst);
            receiver
                .implements_trait(self.program(), &self.env.generics, &witness)
                .then_some(witness)
        }));
        witnesses
            .into_iter()
            .filter(|w| w.trait_id == trait_id)
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn traversal(
        &mut self,
        id: LoopId,
        label: &Option<String>,
        pattern: &ast::Pattern,
        mutable: bool,
        written: Option<ParamIntent>,
        mut source: CheckedExpr,
        body: &ast::Block,
        span: Span,
    ) -> Result<CheckedExpr> {
        use ParamIntent::{Mut, Read, Take};
        let b = self.program().builtins;
        let (trait_id, receiver_intent, item_intent) = match (mutable, written) {
            (false, None) => (b.each_trait, Read, Read),
            (true, None) => (b.each_mut_trait, Mut, Mut),
            (false, Some(Take)) => (b.each_take_trait, Take, Take),
            _ => return Err(invalid(span, "conflicting for traversal intents")),
        };
        let recv = self.normalize(&source.ty);
        let witnesses = self.traversal_witnesses(&recv, trait_id);
        let trait_name = &self.program().traits[trait_id.0].name;
        let witness = match witnesses.len() {
            1 => witnesses.into_iter().next().unwrap(),
            0 => {
                return Err(invalid(
                    source.span,
                    format!("missing {trait_name} traversal witness"),
                ));
            }
            _ => {
                return Err(invalid(
                    source.span,
                    format!("ambiguous {trait_name} traversal witness"),
                ));
            }
        };
        let [item, err] = witness.args.as_slice() else {
            unreachable!()
        };
        let result_ty = if *err == Type::Never {
            Type::Void
        } else {
            Type::result(Type::Void, err.clone())
        };
        let mut block = empty_block(span);
        block.ty = result_ty.clone();
        let acquisition = match receiver_intent {
            Read => Acquisition::Read,
            Mut => {
                if let Some(place) = source.place() {
                    self.writable(place)?;
                } else {
                    // An advancing producer may be a freshly prepared value,
                    // such as `mut file.lines()`. Lend its private stack slot.
                    let site = source.span;
                    let slot = self.local("$producer", source.ty.clone(), true, site);
                    block
                        .statements
                        .push(self.bind_slot(slot, self.own(source)?));
                    source = self.slot_expr(slot, site);
                }
                Acquisition::Mut
            }
            Take => {
                source = self.own(source)?;
                source.acquisition.unwrap_or(Acquisition::Move)
            }
        };
        let control = self.control();
        let outer_count = self.locals.len();
        let outer_loops = self.loops.len();
        let (mut visitor, pending, inferred) = {
            let mut child = Body {
                reporting: self.reporting,
                checker: self.checker,
                env: self.env.clone(),
                infer_return: false,
                ret: self.ret.clone(),
                defining_opaque: self.defining_opaque,
                err: self.err.clone(),
                locals: self.locals.clone(),
                scopes: self.scopes.clone(),
                registrars: self.registrars.clone(),
                loops: self.loops.clone(),
                next_loop: self.next_loop,
                next_defer: 0,
                in_defer: self.in_defer,
                in_unsafe: self.in_unsafe,
                accessor: None,
                yield_sites: BTreeMap::new(),
                projection_roots: BTreeMap::new(),
                guard_bindings: self.guard_bindings.clone(),
                outer_count: Some(outer_count),
                visit: Some(Visit {
                    id,
                    outer_loops,
                    pending: Vec::new(),
                }),
                visit_places: self.visit_places.clone(),
                widen_index_at: None,
            };
            child.scopes.push(BTreeMap::new());
            child.loops.push(LoopContext {
                id,
                label: label.clone(),
                breaks: false,
                result: Some(Type::Void),
                induction: None,
                index_bounds: BTreeMap::new(),
            });
            let pattern = child.pattern(pattern, item, mutable)?;
            if !child.irrefutable(&pattern) {
                return Err(invalid(pattern.span, "for pattern must be irrefutable"));
            }
            let (parameter, binding) = if let Pat::Bind(local) = pattern.kind {
                (local, None)
            } else {
                let local = child.local("$item", item.clone(), mutable, pattern.span);
                if mutable {
                    child.bind_visit_places(&pattern, local, &mut Vec::new())?;
                    (local, None)
                } else {
                    let mut value = child.slot_expr(local, pattern.span);
                    value.acquisition = Some(if item_intent == Take {
                        Acquisition::Move
                    } else {
                        Acquisition::MatchRead
                    });
                    child.mark_visit_pattern(&pattern, item_intent);
                    (
                        local,
                        Some(CheckedStmt::Bind {
                            pattern,
                            value,
                            otherwise: None,
                        }),
                    )
                }
            };
            let param = CheckedParam {
                local: parameter,
                name: child.locals[parameter.0].name.clone(),
                ty: item.clone(),
                intent: item_intent,
                regions: Vec::new(),
                writeback_from: Vec::new(),
                span,
            };
            let mut checked = child.block(body, Some(&Type::Void), true)?;
            if let Some(tail) = checked.tail.take() {
                checked.statements.push(CheckedStmt::Expression(*tail));
            }
            if let Some(binding) = binding {
                checked.statements.insert(0, binding);
            }
            checked.tail = Some(Box::new(child.control_case(body.span, false)));
            checked.ty = control.clone();
            let visitor = child.finish_closure(
                span,
                body.span,
                None,
                None,
                vec![param],
                checked,
                control,
                None,
                CallableMode::Serial,
                false,
                None,
                None,
            )?;
            let pending = child.visit.take().unwrap().pending;
            (visitor, pending, child.loops)
        };
        self.loops.clone_from_slice(&inferred[..outer_loops]);
        let mut dispatch = Vec::new();
        let C::Closure(captures) = &mut visitor.kind else {
            unreachable!()
        };
        for pending in pending {
            let Some(capture) = captures
                .iter_mut()
                .find(|c| c.value.place().is_some_and(|p| p.root == pending.slot))
            else {
                // A statically divergent payload cannot be published.
                continue;
            };
            let ty = Type::Option(Box::new(pending.payload.clone()));
            let slot = self.local("$pending_exit", ty.clone(), true, pending.span);
            let none = self.node(pending.span, ty, C::Variant(VariantId::None, Vec::new()));
            block.statements.push(self.bind_slot(slot, none));
            capture.value = self.slot_expr(slot, pending.span);
            dispatch.push((slot, pending));
        }
        let call = self.node(
            span,
            result_ty.clone(),
            C::Call(
                CallTarget::TraitMethod {
                    trait_id,
                    method_index: 0,
                    receiver_ty: recv,
                    trait_args: witness.args,
                    fn_args: Vec::new(),
                },
                vec![
                    CheckedArgument {
                        parameter: 0,
                        acquisition,
                        value: source,
                    },
                    CheckedArgument {
                        parameter: 1,
                        acquisition: Acquisition::Read,
                        value: visitor,
                    },
                ],
            ),
        );
        // The producer's own result is kept separate from exits requested by the
        // body. Test those slots only after the producer has returned and released
        // the receiver and capture loans, and before exposing its result.
        if dispatch.is_empty() {
            block.tail = Some(Box::new(call));
        } else {
            let result = self.local("$traversal_result", result_ty, false, span);
            block.statements.push(self.bind_slot(result, call));
            for (slot, pending) in dispatch {
                let pending_span = pending.span;
                let read = self.slot_expr(slot, pending_span);
                let read = self.own(read)?;
                let payload = self.local("$payload", pending.payload, false, pending_span);
                let pattern = CheckedPattern {
                    ty: read.ty.clone(),
                    span: pending_span,
                    kind: Pat::Variant(
                        VariantId::Some,
                        vec![(0, self.slot_pattern(payload, pending_span))],
                    ),
                };
                let value = if let Some(value) = pending.protected {
                    value
                } else {
                    let value = self.slot_expr(payload, pending_span);
                    self.own(value)?
                };
                let resume = self.route_exit(pending_span, pending.exit, Some(Box::new(value)));
                let mut yes = empty_block(pending_span);
                yes.ty = Type::Never;
                yes.tail = Some(Box::new(resume));
                let check = self.node(
                    pending_span,
                    Type::Void,
                    C::If(
                        Box::new(CheckedCondition::Let(pattern, read)),
                        yes,
                        None,
                        Vec::new(),
                    ),
                );
                block.statements.push(CheckedStmt::Expression(check));
            }
            let result_expr = self.slot_expr(result, span);
            block.tail = Some(Box::new(self.own(result_expr)?));
        }
        Ok(self.node(span, block.ty.clone(), C::Traversal(block)))
    }

    // Mutable destructuring introduces names for field projections, not
    // independent locals: reads, writes and borrows use the yielded place.
    fn bind_visit_places(
        &mut self,
        pat: &CheckedPattern,
        root: LocalId,
        path: &mut Vec<Projection>,
    ) -> Result<()> {
        match &pat.kind {
            Pat::Bind(local) => {
                self.visit_places.insert(
                    *local,
                    CheckedPlace {
                        root,
                        projections: path.clone(),
                        ty: pat.ty.clone(),
                        span: pat.span,
                    },
                );
                self.locals[local.0].ty = Type::Void;
            }
            Pat::Wildcard => {}
            Pat::Tuple(parts) => {
                for (index, part) in parts.iter().enumerate() {
                    path.push(Projection::Field(index));
                    self.bind_visit_places(part, root, path)?;
                    path.pop();
                }
            }
            Pat::Record(_, fields) => {
                for (index, part) in fields {
                    path.push(Projection::Field(*index));
                    self.bind_visit_places(part, root, path)?;
                    path.pop();
                }
            }
            _ => {
                return Err(unsupported(
                    pat.span,
                    "mutable traversal pattern other than field projections",
                ));
            }
        }
        Ok(())
    }

    fn mark_visit_pattern(&mut self, pat: &CheckedPattern, intent: ParamIntent) {
        match &pat.kind {
            Pat::Bind(local) if intent == ParamIntent::Read && !self.is_copy(&pat.ty) => {
                self.locals[local.0].borrowed = true;
            }
            Pat::Tuple(parts) => {
                for part in parts {
                    self.mark_visit_pattern(part, intent);
                }
            }
            Pat::Record(_, fields) | Pat::Variant(_, fields) => {
                for (_, part) in fields {
                    self.mark_visit_pattern(part, intent);
                }
            }
            _ => {}
        }
    }

    pub(super) fn route_exit(
        &mut self,
        span: Span,
        exit: Exit,
        value: Option<Box<CheckedExpr>>,
    ) -> CheckedExpr {
        let transfer = |exit, value| C::Transfer {
            exit,
            value,
            cleanup: Vec::new(),
        };
        let Some(visit) = &self.visit else {
            return self.node(span, Type::Never, transfer(exit, value));
        };
        if let Exit::Break(id) | Exit::Continue(id) = exit {
            if id == visit.id {
                let control = self.control_case(span, matches!(exit, Exit::Break(_)));
                let ret = self.node(
                    span,
                    Type::Never,
                    transfer(Exit::Return, Some(Box::new(control))),
                );
                return if let Some(value) = value {
                    let mut block = empty_block(span);
                    block.ty = Type::Never;
                    block.statements.push(CheckedStmt::Expression(*value));
                    block.tail = Some(Box::new(ret));
                    self.node(span, Type::Never, C::Block(block))
                } else {
                    ret
                };
            }
            if self.loops[visit.outer_loops..]
                .iter()
                .any(|context| context.id == id)
            {
                return self.node(span, Type::Never, transfer(exit, value));
            }
        }
        let value = value.map_or_else(|| self.node(span, Type::Void, C::Tuple(Vec::new())), |v| *v);
        if value.ty == Type::Never {
            return value;
        }
        let outer = self.outer_count.expect("visit has an enclosing frame");
        let protect = value.place().is_some_and(|p| {
            p.root.0 < outer
                && p.projections
                    .iter()
                    .all(|part| matches!(part, Projection::Field(_)))
        }) && (value.acquisition == Some(Acquisition::Move)
            || value.ty.may_carry_view(self.program(), &self.env.generics));
        let (value, protected) = if protect {
            (self.node(span, Type::Void, C::Tuple(vec![])), Some(value))
        } else {
            (value, None)
        };
        let payload = value.ty.clone();
        let ty = Type::Option(Box::new(payload.clone()));
        let slot = self.local("$pending_exit", ty.clone(), true, span);
        self.visit.as_mut().unwrap().pending.push(PendingExit {
            protected,
            slot,
            exit,
            payload,
            span,
        });
        let place = CheckedPlace {
            root: slot,
            projections: Vec::new(),
            ty: ty.clone(),
            span,
        };
        let some = self.node(span, ty, C::Variant(VariantId::Some, vec![(0, value)]));
        let control = self.control_case(span, true);
        let mut block = empty_block(span);
        block.ty = Type::Never;
        block.statements.push(CheckedStmt::Assign {
            place,
            op: None,
            value: some,
        });
        // The producer observes Stop only after visitor cleanup. Request
        // cancellation now, after protecting the outgoing value, for each
        // crossed scope owned by an enclosing frame. Its ordinary exit
        // still owns the drain. Scopes local to the visitor are handled
        // by the checked cleanup plan for the return below.
        let target = match exit {
            Exit::Break(id) | Exit::Continue(id) => Some(
                self.loops
                    .iter()
                    .position(|l| l.id == id)
                    .expect("active loop"),
            ),
            _ => None,
        };
        for i in (0..self.registrars.len()).rev() {
            let (local, depth) = self.registrars[i];
            if local.0 >= outer || target.is_some_and(|index| index >= depth) {
                continue;
            }
            let value = self.slot_expr(local, span);
            let cancel = self.node(
                span,
                Type::Void,
                C::Call(
                    CallTarget::Builtin(BuiltinOp::ScopeCancel),
                    vec![CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value,
                    }],
                ),
            );
            block.statements.push(CheckedStmt::Expression(cancel));
        }
        block.tail = Some(Box::new(self.node(
            span,
            Type::Never,
            transfer(Exit::Return, Some(Box::new(control))),
        )));
        self.node(span, Type::Never, C::Block(block))
    }
}
