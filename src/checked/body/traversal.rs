use super::*;

impl Body<'_, '_> {
    fn control(&self) -> Type {
        Type::Enum(self.program().builtins.control_enum, Vec::new())
    }

    fn control_case(&mut self, span: Span, stop: bool) -> CheckedExpr {
        let case = self.program().builtins.control_case(stop);
        self.node(span, self.control(), C::Variant(case, Vec::new()))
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

    // Check the source exactly once. Only owned cursors need a loop-local slot.
    pub(super) fn cursor_condition(
        &mut self,
        pattern: &ast::Pattern,
        source: CheckedExpr,
        intent: Option<ParamIntent>,
    ) -> Result<(CheckedCondition, Option<CheckedStmt>)> {
        self.ensure_transfer(pattern.span)?;
        let span = source.span;
        let (receiver, binding) = if source.place().is_some() && intent != Some(ParamIntent::Take) {
            if intent != Some(ParamIntent::Mut) {
                return Err(invalid(
                    span,
                    "use `in mut cursor` to advance a named cursor or `in take cursor` to consume it",
                ));
            }
            (source, None)
        } else {
            let value = self.own(source)?;
            let local = self.local("$cursor", value.ty.clone(), true, span);
            (
                self.slot_expr(local, span),
                Some(self.bind_slot(local, value)),
            )
        };
        let ty = self.normalize(&receiver.ty);
        // A loop selects the protocol, not a dot call named "next".
        let (result, kind) = if matches!(ty, Type::Dyn(_)) || ty.is_erased_box() {
            self.dyn_method(receiver, erasure::DynLookup::Cursor, None, &[], span)?
        } else {
            let mut witnesses = self.cursor_witnesses(&ty).into_iter();
            let Some(cursor) = witnesses.next() else {
                return Err(self.missing_cursor(&ty, span));
            };
            if witnesses.next().is_some() {
                return Err(invalid(
                    span,
                    "ambiguous cursor loop: multiple Cursor[Item] implementations",
                ));
            }
            self.resolved_trait_method(
                receiver,
                (cursor, 0),
                None,
                &[],
                call::CallHint::Exact(None),
                span,
            )?
        };
        let value = self.node(span, result, kind);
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

    pub(super) fn missing_cursor(&self, ty: &Type, span: Span) -> Diagnostic {
        invalid(
            span,
            format!(
                "cursor loop requires Cursor[Item] for {}",
                ty.display_in(self.program(), &self.env.generics)
            ),
        )
        .hint("implement Cursor[Item] or call a custom step explicitly with `for let Some(x) = source.next() { ... }`")
    }

    pub(super) fn cursor_witnesses(&self, receiver: &Type) -> BTreeSet<TraitRef> {
        let trait_id = self.program().builtins.cursor_trait;
        let mut witnesses: Vec<_> =
            collect_bound_traits(self.program(), &self.env.generics, receiver);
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

    pub(super) fn collection_step(
        &self,
        ty: &Type,
        intent: ParamIntent,
        span: Span,
    ) -> Result<Option<(Type, BuiltinOp)>> {
        use ParamIntent::{Mut, Read, Take};
        let stored = |item: &Type| {
            (
                item.clone(),
                BuiltinOp::Traverse {
                    intent,
                    visit: None,
                },
            )
        };
        let hash = |item, entry| {
            (
                item,
                BuiltinOp::HashTraverse {
                    item: entry,
                    intent,
                    visit: None,
                },
            )
        };
        let denied = || invalid(span, "collection does not support this iteration intent");
        let step = match ty {
            Type::List(elem) | Type::Deque(elem) | Type::Array { elem, .. } => stored(elem),
            Type::Pool(PoolKind::Pool, elem) => stored(elem),
            Type::Table(kind, row) => {
                if *kind == TableKind::Shared && intent != Read
                    || *kind != TableKind::Owned && intent == Take
                {
                    return Err(denied());
                }
                stored(row)
            }
            Type::Span(elem) if intent == Read => stored(elem),
            Type::MutSpan(elem) if intent != Take => stored(elem),
            Type::Str | Type::Text if intent == Read => stored(&Type::U8),
            Type::Struct(id, args) if *id == self.program().builtins.set_struct => {
                if intent == Mut {
                    return Err(denied());
                }
                hash(args[0].clone(), EntryVisit::Set)
            }
            Type::Map { key, value } => hash(
                Type::Tuple(vec![(**key).clone(), (**value).clone()]),
                if intent == Mut {
                    EntryVisit::EntryMut
                } else {
                    EntryVisit::Pair
                },
            ),
            Type::Opaque(id, args) => match self.program().opaques[id.0].collection {
                Some(CollectionView::Map(entry))
                    if intent
                        == if entry == EntryVisit::ValueMut {
                            Mut
                        } else {
                            Read
                        } =>
                {
                    hash(args[usize::from(entry != EntryVisit::Key)].clone(), entry)
                }
                Some(CollectionView::Simd { mutable })
                    if intent == if mutable { Mut } else { Read } =>
                {
                    (
                        Type::Simd(Box::new(args[0].clone()), Box::new(args[1].clone())),
                        BuiltinOp::SimdChunksVisit {
                            mutable,
                            width: 0,
                            visit: None,
                        },
                    )
                }
                Some(_) => return Err(denied()),
                None => return Ok(None),
            },
            Type::Span(_) | Type::MutSpan(_) | Type::Str | Type::Text => return Err(denied()),
            _ => return Ok(None),
        };
        Ok(Some(step))
    }

    // Direct collection storage is not a trait witness. The compiler owns
    // both ends of this internal visit, including all nonlocal exits.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn collection_loop(
        &mut self,
        id: LoopId,
        label: &Option<String>,
        pattern: &ast::Pattern,
        receiver_intent: ParamIntent,
        item: &Type,
        operation: BuiltinOp,
        mut source: CheckedExpr,
        body: &ast::Block,
        span: Span,
    ) -> Result<CheckedExpr> {
        use ParamIntent::{Mut, Read, Take};
        let entry = matches!(
            operation,
            BuiltinOp::HashTraverse {
                item: EntryVisit::EntryMut,
                ..
            }
        );
        let mut block = empty_block(span);
        let acquisition = match receiver_intent {
            Read | ParamIntent::RangeRead => Acquisition::Read,
            Mut | ParamIntent::RangeMut => {
                if let Some(place) = source.place() {
                    self.writable(place)?;
                } else {
                    // A fresh mutable collection view needs addressable storage.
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
                owner: self.owner,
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
                range_parameters: self.range_parameters.clone(),
                guard_bindings: self.guard_bindings.clone(),
                outer_count: Some(outer_count),
                visit: Some(Visit {
                    id,
                    outer_loops,
                    pending: Vec::new(),
                }),
                visit_places: self.visit_places.clone(),
                widen_index_at: None,
                propagated_call: None,
            };
            child.scopes.push(BTreeMap::new());
            child.loops.push(LoopContext {
                id,
                label: label.clone(),
                expected: BreakHint::Exact(Some(Type::Void)),
                result: None,
                induction: None,
                index_bounds: BTreeMap::new(),
            });
            // Mutable entries use the same two-argument ABI as each_entry.
            // Never expose a mutable tuple containing the resident key.
            let inputs = if entry {
                let invalid_entry = || {
                    invalid(
                        pattern.span,
                        "mutable map iteration requires (key, mut value)",
                    )
                };
                let P::Tuple(parts) = &pattern.kind else {
                    return Err(invalid_entry());
                };
                let [key, value] = parts.as_slice() else {
                    return Err(invalid_entry());
                };
                let P::Access(ast::Intent::Mut, inner) = &value.kind else {
                    return Err(invalid_entry());
                };
                let Type::Tuple(types) = item else {
                    unreachable!()
                };
                vec![(key, &types[0], Read), (inner.as_ref(), &types[1], Mut)]
            } else {
                vec![(pattern, item, receiver_intent)]
            };
            let mut parameters = Vec::new();
            let mut bindings = Vec::new();
            for (pattern, item, item_intent) in inputs {
                let mutable = item_intent == Mut;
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
                parameters.push(param);
                bindings.extend(binding);
            }
            let mut checked = child.block(body, Some(&Type::Void), true)?;
            if let Some(tail) = checked.tail.take() {
                checked.statements.push(CheckedStmt::Expression(*tail));
            }
            checked.statements.splice(..0, bindings);
            checked.tail = Some(Box::new(child.control_case(body.span, false)));
            checked.ty = control.clone();
            let visitor = child.finish_closure(
                span,
                body.span,
                None,
                entry.then(CallableEffects::map_entry).as_ref(),
                parameters,
                checked,
                control,
                None,
                CallableMode::Serial,
                false,
                None,
                matches!(source.ty, Type::Map { .. }).then_some(closure::Site::Map(source.id)),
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
            Type::Void,
            C::Call(
                CallTarget::Builtin(operation),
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
        // Resume outer exits only after releasing the storage and capture loans.
        block.statements.push(CheckedStmt::Expression(call));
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
            let value = self.slot_expr(payload, pending_span);
            let value = self.own(value)?;
            let resume = self.route_exit(pending_span, pending.exit, Some(Box::new(value)));
            let mut yes = empty_block(pending_span);
            yes.ty = Type::Never;
            yes.tail = Some(Box::new(resume));
            let check = self.node(
                pending_span,
                Type::Void,
                C::If(Box::new(CheckedCondition::Let(pattern, read)), yes, None),
            );
            block.statements.push(CheckedStmt::Expression(check));
        }
        Ok(self.node(span, Type::Void, C::Block(block)))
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
            Pat::Bind(local) if intent.access() == ParamIntent::Read && !self.is_copy(&pat.ty) => {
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
        let transfer = |exit, value| C::Transfer { exit, value };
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
        let payload = value.ty.clone();
        let ty = Type::Option(Box::new(payload.clone()));
        let slot = self.local("$pending_exit", ty.clone(), true, span);
        self.visit.as_mut().unwrap().pending.push(PendingExit {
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
