use super::*;

impl Builder<'_> {
    fn inspect(&mut self, expr: &CheckedExpr, acquisition: Option<Acquisition>) {
        let (call, arguments) = match &expr.kind {
            CheckedExprKind::Call(target, args) => (
                Some(target.clone()),
                args.iter().map(|a| a.acquisition).collect(),
            ),
            CheckedExprKind::WithProjection {
                accessor,
                type_args,
                args,
                ..
            } => (
                Some(CallTarget::Function(*accessor, type_args.clone())),
                args.iter().map(|a| a.acquisition).collect(),
            ),
            _ => (None, Vec::new()),
        };
        self.exprs.entry(expr.id).or_insert_with(|| InspectedExpr {
            span: expr.span,
            target: match &expr.kind {
                CheckedExprKind::Place(place) if place.projections.is_empty() => {
                    let local = &self.locals[place.root.0];
                    Some(inspect::SourceTarget::Local(local.span, local.name.clone()))
                }
                CheckedExprKind::FunctionAddress(id, _) => Some(
                    inspect::SourceTarget::Declaration(Declaration::Function(*id)),
                ),
                CheckedExprKind::Const(id) => {
                    Some(inspect::SourceTarget::Declaration(Declaration::Const(*id)))
                }
                CheckedExprKind::Record(id, _) => {
                    Some(inspect::SourceTarget::Declaration(Declaration::Struct(*id)))
                }
                CheckedExprKind::Variant(VariantId::Enum(id, index), _) => {
                    Some(inspect::SourceTarget::EnumVariant(*id, *index))
                }
                _ => call.as_ref().and_then(inspect::SourceTarget::call),
            },
            ty: expr.ty.clone(),
            origins: OriginSet::new(),
            loans: Vec::new(),
            acquisition,
            call,
            arguments,
            captures: match &expr.kind {
                CheckedExprKind::Closure(captures) => captures
                    .iter()
                    // An adapter may own a temporary rather than borrow a local.
                    .filter_map(|c| {
                        let place = c.value.place()?;
                        Some(InspectedCapture {
                            name: c.name.clone(),
                            root: place.root,
                            path: place
                                .projections
                                .iter()
                                .map(|p| match p {
                                    Projection::Field(i) => Part::Field(*i),
                                    Projection::BoxPayload => Part::BoxPayload,
                                    Projection::Column(i, _) => Part::Column(*i),
                                    Projection::Index(_) => Part::Index(None),
                                })
                                .collect(),
                            intent: c.intent,
                            formation: c.formation,
                            accesses: c.accesses.clone(),
                        })
                    })
                    .collect(),
                _ => Vec::new(),
            },
        });
    }

    pub(super) fn place(&mut self, place: &mut CheckedPlace) -> Footprint {
        if let Some((capture, local)) = self.capture_bindings.locals.iter().find(|(capture, _)| {
            capture.root == place.root
                && capture.fields.len() <= place.projections.len()
                && capture.fields.iter().zip(&place.projections).all(|(field, projection)| matches!(projection, Projection::Field(index) if index == field))
        }) {
            place.root = *local;
            place.projections.drain(..capture.fields.len());
        }
        let mut base = Footprint {
            root: place.root,
            path: Vec::new(),
        };
        // Native evaluation walks the place left to right. After an indirect
        // projection we already have an address into someone else's storage;
        // evaluating a later index must not invalidate that address.
        let indirect = place
            .projections
            .iter()
            .rposition(|p| matches!(p, Projection::Index(_)))
            .and_then(|last| {
                self.projection_bases(place).take(last).position(|(p, ty)| {
                    matches!(
                        p,
                        Projection::BoxPayload | Projection::Index(_) | Projection::Column(..)
                    ) || matches!(ty, Type::ArenaVal(_) | Type::Pool(PoolKind::PoolView, _))
                })
            });
        let derefs = indirect
            .map(|_| self.deref_projections(place))
            .unwrap_or_default();
        for (i, projection) in place.projections.iter_mut().enumerate() {
            let pin = if let Projection::Index(index) = projection
                && indirect.is_some_and(|first| first < i)
            {
                let out = Slot::IndexBase(index.id);
                self.emit(Event::Access {
                    out,
                    whole_receiver: false,
                    access: Access {
                        place: base.clone(),
                        deref_projections: derefs
                            .iter()
                            .copied()
                            .take_while(|pos| *pos < i)
                            .collect(),
                        acquisition: Acquisition::Read,
                        span: place.span,
                        carry: false,
                        descriptor: false,
                        shared_backing: true,
                        lifetime_only: false,
                        loan: true,
                    },
                });
                Some(out)
            } else {
                None
            };
            base.path.push(self.part(projection));
            if let Some(pin) = pin {
                self.emit(Event::Use(vec![pin]));
            }
        }
        base
    }

    fn part(&mut self, projection: &mut Projection) -> Part {
        match projection {
            Projection::BoxPayload => Part::BoxPayload,
            Projection::Field(field) => Part::Field(*field),
            Projection::Column(field, _) => Part::Column(*field),
            Projection::Index(index) => {
                self.expr(index);
                let n = match &index.kind {
                    CheckedExprKind::Literal(Constant::Integer(n)) => Some(*n),
                    CheckedExprKind::Const(id) => match self.program.consts[id.0].value {
                        Constant::Integer(n) => Some(n),
                        _ => None,
                    },
                    _ => None,
                };
                Part::Index(n)
            }
        }
    }

    pub(super) fn acquire(
        &mut self,
        expr: &mut CheckedExpr,
        acquisition: Acquisition,
        carry_backing: bool,
    ) {
        self.acquire_with(
            expr,
            acquisition,
            carry_backing.then_some(expr.id),
            &[],
            false,
        );
    }

    pub(super) fn acquire_with(
        &mut self,
        expr: &mut CheckedExpr,
        acquisition: Acquisition,
        borrower: Option<ExprId>,
        requested: &[CaptureAccess],
        whole_receiver: bool,
    ) {
        let column = match &expr.kind {
            CheckedExprKind::Place(place) => place.projections.last(),
            CheckedExprKind::Project(_, projection) => Some(projection),
            _ => None,
        };
        // Passing a column descriptor by value transfers the reborrow, not
        // a part of the table owner. Form the reborrow even for value bindings.
        let column = match column {
            Some(Projection::Column(_, ty)) => Some(matches!(ty, Type::MutSpan(_))),
            _ => None,
        };
        let acquisition = if let Some(mutable) = column {
            if mutable && acquisition != Acquisition::Read {
                Acquisition::MutSpan
            } else {
                Acquisition::Span
            }
        } else {
            acquisition
        };
        let carry_backing = borrower.is_some() || column.is_some();
        self.inspect(expr, Some(acquisition));
        if matches!(
            expr.kind,
            CheckedExprKind::Place(_) | CheckedExprKind::Project(..)
        ) {
            expr.acquisition = Some(acquisition);
        }
        if let CheckedExprKind::Place(place) = &mut expr.kind {
            let footprint = self.place(place);
            self.places.insert(expr.id, footprint.clone());
            let access = Access {
                place: footprint,
                deref_projections: self.deref_projections(place),
                acquisition,
                span: expr.span,
                carry: expr.ty.may_carry_view(self.program, self.env()) || carry_backing,
                descriptor: matches!(
                    expr.ty,
                    Type::Table(TableKind::Shared | TableKind::Exclusive, _)
                ) || (column.is_none()
                    && matches!(
                        expr.ty,
                        Type::Span(_)
                            | Type::MutSpan(_)
                            | Type::Str
                            | Type::Pool(PoolKind::PoolView, _)
                    ))
                    || matches!(
                        self.program.gpu.kind(&expr.ty),
                        Some(
                            super::super::gpu::GpuType::Span | super::super::gpu::GpuType::MutSpan
                        )
                    ),
                shared_backing: loans::only_shared_backing(self.program, self.env(), &expr.ty),
                // Locking lends a guard tied to the owner's lifetime, not
                // a loan of the protected payload through the mutex handle.
                lifetime_only: matches!(
                    expr.ty,
                    Type::Arena | Type::Scope | Type::Sync(SyncKind::Mutex, _)
                ) && acquisition == Acquisition::Read,
                loan: carry_backing
                    || matches!(acquisition, Acquisition::Mut | Acquisition::MutSpan),
            };
            let out = Slot::Expr(expr.id);
            self.emit(if requested.is_empty() {
                Event::Access {
                    out,
                    access,
                    whole_receiver,
                }
            } else {
                regions::access_set(self.program, self.env(), &expr.ty, out, access, requested)
            });
        } else if carry_backing && matches!(expr.kind, CheckedExprKind::Project(_, _)) {
            let id = expr.id;
            let span = expr.span;
            let out = Slot::Expr(id);
            self.inspect(expr, expr.acquisition);
            if let CheckedExprKind::Project(source, projection) = &mut expr.kind {
                let access = if column == Some(true) && acquisition == Acquisition::MutSpan {
                    Acquisition::MutSpan
                } else {
                    Acquisition::Read
                };
                // A field or element borrows the enclosing temporary for this
                // argument. A column instead creates a view of the table.
                if column.is_some() {
                    self.acquire(source, access, true);
                } else {
                    self.acquire_with(source, access, borrower, &[], false);
                }
                let part = self.part(projection);
                if matches!(part, Part::Index(_))
                    && matches!(source.ty, Type::Span(_) | Type::MutSpan(_))
                {
                    self.read_index(source, span, part);
                }
                self.set(out, vec![(vec![], Slot::Expr(source.id), vec![part])]);
            }
        } else {
            self.expr(expr);
            if matches!(
                acquisition,
                Acquisition::Read | Acquisition::Mut | Acquisition::Span | Acquisition::MutSpan
            ) {
                self.extend_temporary(expr);
            }
            if let Some(borrower) = borrower
                && !(matches!(&expr.ty, Type::Opaque(id, _) if self.program.opaques[id.0].dependent)
                    && Self::borrowed_cursor_root(expr).is_some())
                && (!expr.ty.may_carry_view(self.program, self.env())
                    || may_own_backing(self.program, self.env(), &expr.ty))
            {
                let inputs = if expr.ty.may_carry_view(self.program, self.env()) {
                    vec![(vec![], Slot::Expr(expr.id), vec![])]
                } else {
                    vec![]
                };
                self.emit(Event::Value {
                    out: Slot::Expr(expr.id),
                    inputs,
                    fixed: [Dependency {
                        carrier: None,
                        lent: None,
                        origin: BackingOrigin::Temporary(borrower, expr.span),
                        loan: None,
                        component: vec![],
                        role: DependencyRole::Provenance,
                        via: None,
                    }]
                    .into(),
                });
            }
        }
    }

    fn read_index(&mut self, source: &CheckedExpr, span: Span, part: Part) {
        self.emit(Event::ReadIndex {
            source: Slot::Expr(source.id),
            single_descriptor: loans::single_exclusive_descriptor(
                self.program,
                self.env(),
                &source.ty,
            ),
            span,
            part,
        });
    }

    pub(super) fn expr(&mut self, expr: &mut CheckedExpr) {
        self.expr_with_failure(expr, None);
    }

    // A fallible projection already branches before its body. Do not join
    // those paths and then invent a successful path that skipped the body.
    fn sum_paths(&mut self, value: &mut CheckedExpr, ok: Node, err: Node) {
        if matches!(value.kind, CheckedExprKind::WithProjection { .. }) {
            self.expr_with_failure(value, Some(err));
            self.jump(ok);
        } else {
            self.expr(value);
            self.emit(Event::Use(vec![Slot::Expr(value.id)]));
            self.fork(ok, err);
        }
    }

    fn expr_with_failure(&mut self, expr: &mut CheckedExpr, failure_edge: Option<Node>) {
        use CheckedExprKind::*;
        let id = expr.id;
        let span = expr.span;
        let out = Slot::Expr(id);
        if !matches!(expr.kind, Place(_)) {
            self.inspect(expr, expr.acquisition);
        }
        let carries = expr.ty.may_carry_view(self.program, self.env());
        match &mut expr.kind {
            Place(_) => {
                let acquisition = expr.acquisition.unwrap_or(Acquisition::Read);
                self.acquire(expr, acquisition, acquisition == Acquisition::MatchRead);
            }
            FunctionAddress(..) => self.set(out, vec![]),
            Closure(captures) => {
                let adapter =
                    matches!(&expr.ty, Type::Opaque(id, _) if self.program.opaques[id.0].dependent);
                let frame = if adapter {
                    Self::adapter_frame(captures)
                } else {
                    None
                };
                let named = matches!(&expr.ty, Type::Closure(shape) if shape.named_captures);
                self.prepare_environment(out, captures, adapter || named, frame);
            }
            Scope {
                registrar,
                deadline,
                body,
            } => self.scope_block(id, *registrar, deadline, body),
            Spawn {
                registrar,
                task,
                direct,
            } => self.spawn(out, registrar, task, *direct),
            Literal(_) | Const(_) | ConstParam(_) | ConstValue(_) => {
                let fixed = if carries {
                    [Dependency {
                        carrier: None,
                        lent: None,
                        origin: BackingOrigin::Known(Origin::Static),
                        loan: None,
                        component: vec![],
                        role: DependencyRole::Provenance,
                        via: None,
                    }]
                    .into()
                } else {
                    Dependencies::new()
                };
                self.emit(Event::Value {
                    out,
                    inputs: vec![],
                    fixed,
                });
            }
            Block(block) | Traversal(block) => self.block(block, Some(out), None),
            Tuple(items) | Array(items) => {
                let array = matches!(expr.ty, Type::Array { .. });
                let mut inputs = Vec::new();
                self.cleanup.push(Vec::new());
                for (i, item) in items.iter_mut().enumerate() {
                    self.expr(item);
                    self.current_scope().push(Cleanup::Argument(item.id));
                    let part = if array {
                        Part::Index(Some(i as i128))
                    } else {
                        Part::Field(i)
                    };
                    inputs.push((vec![part], Slot::Expr(item.id), vec![]));
                }
                self.cleanup.pop();
                self.finish_value(out, carries, inputs);
            }
            Record(_, values) | Variant(_, values) => {
                let mut inputs = Vec::new();
                self.cleanup.push(Vec::new());
                for (field, item) in values {
                    self.expr(item);
                    self.current_scope().push(Cleanup::Argument(item.id));
                    inputs.push((vec![Part::Field(*field)], Slot::Expr(item.id), vec![]));
                }
                self.cleanup.pop();
                if let Variant(tag, _) = expr.kind {
                    for (path, _, _) in &mut inputs {
                        path.insert(0, Part::Variant(tag));
                    }
                }
                self.finish_value(out, carries, inputs);
            }
            Repeat(item, len) => {
                self.expr(item);
                self.finish_value(
                    out,
                    carries && len.as_const_integer() != Some(0),
                    vec![(vec![Part::Index(None)], Slot::Expr(item.id), vec![])],
                );
            }
            Project(_, Projection::Column(..)) => {
                self.acquire(expr, expr.acquisition.unwrap_or(Acquisition::Read), true);
            }
            Project(source, projection) => {
                if matches!(projection, Projection::Index(_)) && source.projects_through_pool_view()
                {
                    // Lowering keeps the field address, not a copy of its array,
                    // while evaluating the index. Preserve the backing over it.
                    self.acquire(source, Acquisition::Read, true);
                } else {
                    self.expr(source);
                    self.extend_temporary(source);
                }
                let part = self.part(projection);
                if matches!(part, Part::Index(_))
                    && matches!(source.ty, Type::Span(_) | Type::MutSpan(_))
                {
                    self.read_index(source, span, part);
                }
                self.finish_value(
                    out,
                    carries,
                    vec![(vec![], Slot::Expr(source.id), vec![part])],
                );
            }
            Call(CallTarget::Builtin(BuiltinOp::TaskJoin), args) => {
                let handle = &mut args[0].value;
                self.acquire(handle, Acquisition::Move, false);
                self.emit(Event::JoinTask {
                    out,
                    handle: Slot::Expr(handle.id),
                });
            }
            Call(
                CallTarget::Builtin(BuiltinOp::Gpu(
                    op @ (super::super::gpu::GpuOp::Download | super::super::gpu::GpuOp::Wait),
                )),
                args,
            ) => self.gpu_call(out, *op, args, span),
            Call(CallTarget::Builtin(BuiltinOp::GpuSubmit(id, _)), args) => {
                self.gpu_call(out, super::super::gpu::GpuOp::Submit(*id), args, span)
            }
            Call(target, args) => {
                self.cleanup.push(Vec::new());
                let carriers = loans::result_carriers(self.program, self.env(), &expr.ty);
                let mut all = Vec::new();
                let mut deps = Vec::new();
                if let CallTarget::Callable {
                    callee,
                    acquisition,
                    signature,
                    ..
                } = target
                {
                    self.acquire(
                        callee,
                        *acquisition,
                        matches!(acquisition, Acquisition::Read | Acquisition::Mut),
                    );
                    {
                        for source in signature
                            .effects
                            .from
                            .iter()
                            .filter(|s| s.param == signature.params.len())
                        {
                            deps.push(super::Transfer {
                                slot: Slot::Expr(callee.id),
                                component: source.component.clone(),
                                mode: TransferMode::Project(
                                    lending::Key {
                                        operation: LendingOperation::Invocation,
                                        path: lending::key("call", &source.component),
                                    },
                                    Box::new(Self::mode_for_source(source)),
                                ),
                                place: self.places.get(&callee.id).cloned(),
                                window: None,
                                coerced: false,
                            });
                        }
                    }
                    all.push(Slot::Expr(callee.id));
                    self.current_scope().push(Cleanup::Argument(callee.id));
                }
                let writeback_sources: BTreeSet<_> = args
                    .iter()
                    .flat_map(|arg| {
                        let (common, grants) =
                            regions::call_writebacks(self.program, target, arg.parameter);
                        common
                            .iter()
                            .chain(grants.iter().flat_map(|g| &g.writeback_from))
                    })
                    .map(|s| s.param)
                    .collect();
                let slice_window = self.slice_window(args);
                for arg in &mut *args {
                    // A generic `from` has no result loan when the substituted
                    // result cannot carry a view.
                    let backs = !carriers.is_empty() && self.arg_backs(target, arg);
                    // `from` on a by-value input forwards its payload, not
                    // a borrow of the caller's place or temporary descriptor.
                    let borrow = match arg.acquisition {
                        Acquisition::Copy | Acquisition::Move => false,
                        Acquisition::Mut => backs || writeback_sources.contains(&arg.parameter),
                        _ => true,
                    };
                    let param = regions::call_parameter(self.program, target, arg.parameter);
                    self.acquire_argument(arg, borrow, param);
                    let slot = Slot::Expr(arg.value.id);
                    all.push(slot);
                    self.current_scope().push(Cleanup::Argument(arg.value.id));
                }
                for arg in args.iter() {
                    if !carriers.is_empty() && self.arg_backs(target, arg) {
                        let slot = Slot::Expr(arg.value.id);
                        let place = self
                            .places
                            .get(&Self::receiver_value(&arg.value).id)
                            .cloned();
                        let transfers =
                            self.source_transfers(target, arg, slot, place, slice_window);
                        for mut transfer in transfers {
                            self.record_application(target, args, arg, &mut transfer);
                            deps.push(transfer);
                        }
                    }
                }
                self.require_arguments(args, target);
                self.cleanup.pop();
                self.emit(Event::Use(all));
                // Only the prelude exchange guarantees an exact transfer. Keep
                // the argument loans through evaluation, then use the same
                // strong/weak store and publication checks as assignment.
                if carries
                    && matches!(target, CallTarget::Function(f, _) if *f == self.program.builtins.replace)
                    && let Some(dst) = args.iter().find(|a| a.parameter == 0)
                    && let Some(place) = dst.value.place()
                    && let Some(footprint) = self.places.get(&dst.value.id)
                {
                    let value = args.iter().find(|a| a.parameter == 1).unwrap();
                    self.emit(Event::Assign {
                        place: footprint.clone(),
                        deref_projections: self.deref_projections(place),
                        value: Slot::Expr(value.value.id),
                        value_span: value.value.span,
                        span: dst.value.span,
                        requires_live: true,
                        identity_store: false,
                        alias: self.locals[place.root.0].borrowed,
                        replaced: Some(out),
                    });
                    return;
                }
                // Raw intrinsics may borrow a descriptor or an owner, but do
                // not write back through those checked borrows.
                if !matches!(
                    target,
                    CallTarget::Builtin(BuiltinOp::Raw(_) | BuiltinOp::Gpu(_))
                ) {
                    self.mutate_arguments(args, target);
                }
                if matches!(
                    target,
                    CallTarget::Builtin(BuiltinOp::SplitAt | BuiltinOp::Table(TableOp::SplitAt))
                ) && let Some(source) = deps.first().map(|t| t.slot)
                {
                    let at = args
                        .iter()
                        .find(|a| a.parameter == 1)
                        .and_then(|a| self.const_int(&a.value));
                    self.emit(Event::Split {
                        out,
                        source,
                        id,
                        at,
                    });
                } else if matches!(
                    target,
                    CallTarget::Builtin(BuiltinOp::Raw(RawOp::FromStaticRawParts))
                ) {
                    self.emit(Event::Value {
                        out,
                        inputs: vec![],
                        fixed: [Dependency {
                            carrier: None,
                            lent: None,
                            origin: BackingOrigin::Known(Origin::Static),
                            loan: None,
                            component: vec![],
                            role: DependencyRole::Provenance,
                            via: None,
                        }]
                        .into(),
                    });
                } else {
                    deps.extend(self.publications(
                        args,
                        lending::call_bounds(self.program, target, None),
                        false,
                    ));
                    self.emit(Event::CallResult {
                        out,
                        sources: deps,
                        carriers,
                    });
                }
            }
            Unary(_, inner) => {
                self.expr(inner);
                self.finish_value(out, carries, vec![(vec![], Slot::Expr(inner.id), vec![])]);
            }
            Binary(op, left, right) => {
                self.expr(left);
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    let rhs = self.label();
                    let short = self.label();
                    let join = self.label();
                    self.emit(Event::Use(vec![Slot::Expr(left.id)]));
                    self.fork(rhs, short);
                    self.current = Some(short);
                    self.set(out, vec![]);
                    self.jump(join);
                    self.current = Some(rhs);
                    self.expr(right);
                    self.emit(Event::Use(vec![Slot::Expr(right.id)]));
                    self.set(out, vec![]);
                    self.jump(join);
                    self.current = Some(join);
                } else {
                    self.extend_temporary(left);
                    self.expr(right);
                    self.finish_value(
                        out,
                        carries,
                        vec![
                            (vec![], Slot::Expr(left.id), vec![]),
                            (vec![], Slot::Expr(right.id), vec![]),
                        ],
                    );
                }
            }
            Range { start, end, .. } => {
                let mut slots = Vec::new();
                for bound in start.iter_mut().chain(end.iter_mut()) {
                    self.expr(bound);
                    slots.push(Slot::Expr(bound.id));
                }
                self.emit(Event::Use(slots));
                self.set(out, vec![]);
            }
            Propagate {
                value,
                failure,
                cleanup,
            } => {
                let source = Slot::Expr(value.id);
                if let Some(failure) = failure {
                    let ok = self.label();
                    let err = self.label();
                    self.sum_paths(value, ok, err);
                    self.current = Some(err);
                    let failure_tag = if *failure == Exit::ReturnNone {
                        VariantId::None
                    } else {
                        VariantId::Err
                    };
                    self.refine(value, failure_tag, true);
                    let payload = if *failure == Exit::Fail {
                        self.project(out, source, payload_path(VariantId::Err));
                        Some(out)
                    } else {
                        None
                    };
                    self.emit(Event::Exit {
                        exit: *failure,
                        payload,
                        span,
                    });
                    *cleanup = self.run_cleanup(0, payload.is_some());
                    self.protect_exit(payload);
                    self.current = Some(ok);
                } else {
                    self.expr(value);
                    self.emit(Event::Use(vec![source]));
                }
                let tag = if matches!(value.ty, Type::Option(_)) {
                    VariantId::Some
                } else {
                    VariantId::Ok
                };
                self.refine(value, tag, true);
                if carries {
                    self.project(out, source, payload_path(tag));
                } else {
                    self.set(out, vec![]);
                }
            }
            Catch(value, handler) => {
                let source = Slot::Expr(value.id);
                let ok = self.label();
                let err = self.label();
                let join = self.label();
                self.sum_paths(value, ok, err);
                self.current = Some(ok);
                self.refine(value, VariantId::Ok, true);
                self.finish_value(
                    out,
                    carries,
                    vec![(vec![], source, payload_path(VariantId::Ok))],
                );
                self.jump(join);
                self.current = Some(err);
                self.refine(value, VariantId::Err, true);
                handler.cleanup =
                    self.enter_arm(handler, source, payload_path(VariantId::Err), join, out);
                self.jump(join);
                self.current = Some(join);
            }
            Coalesce(left, right) | ReportOrReturn(left, right) => {
                let (present, absent) = if matches!(left.ty, Type::Option(_)) {
                    (VariantId::Some, VariantId::None)
                } else {
                    (VariantId::Ok, VariantId::Err)
                };
                let source = Slot::Expr(left.id);
                let some = self.label();
                let none = self.label();
                let join = self.label();
                self.sum_paths(left, some, none);
                self.current = Some(some);
                self.refine(left, present, true);
                self.finish_value(out, carries, vec![(vec![], source, payload_path(present))]);
                self.jump(join);
                self.current = Some(none);
                self.refine(left, absent, true);
                self.expr(right);
                self.project(out, Slot::Expr(right.id), vec![]);
                self.jump(join);
                self.current = Some(join);
            }
            If(condition, body, otherwise, cleanup) => {
                let yes = self.label();
                let no = self.label();
                let join = self.label();
                self.cleanup.push(Vec::new());
                self.condition(condition, yes, no);
                let refined =
                    if let CheckedCondition::Comptime(ComptimePredicate::Capability(ty, witness)) =
                        condition.as_ref()
                    {
                        let mut env = self.env().clone();
                        env.assume_trait(ty, witness);
                        self.refinements.push(env);
                        true
                    } else {
                        false
                    };
                self.block(body, Some(out), None);
                *cleanup = self.run_cleanup(self.cleanup.len() - 1, true);
                self.cleanup.pop();
                if refined {
                    self.refinements.pop();
                }
                self.jump(join);
                self.current = Some(no);
                if let Some(otherwise) = otherwise {
                    self.expr(otherwise);
                    self.project(out, Slot::Expr(otherwise.id), vec![]);
                } else {
                    self.set(out, vec![]);
                }
                self.jump(join);
                self.current = Some(join);
            }
            WithProjection {
                accessor,
                args,
                binding,
                body,
                otherwise,
                ..
            } => {
                self.cleanup.push(Vec::new());
                let mut arguments = Vec::new();
                for arg in &mut *args {
                    let borrow = arg.parameter == 0
                        || (arg.acquisition == Acquisition::Mut
                            && self.program.functions[accessor.0]
                                .params
                                .iter()
                                .any(|p| p.writeback_sources().any(|s| s.param == arg.parameter)))
                        || !matches!(
                            arg.acquisition,
                            Acquisition::Copy | Acquisition::Move | Acquisition::Mut
                        );
                    let param = &self.program.functions[accessor.0].params[arg.parameter];
                    self.acquire_argument(arg, borrow, Some(param));
                    arguments.push(Slot::Expr(arg.value.id));
                    self.current_scope().push(Cleanup::Argument(arg.value.id));
                }
                let target = CallTarget::Function(*accessor, Vec::new());
                self.require_arguments(args, &target);
                self.cleanup.pop();
                self.mutate_arguments(args, &target);
                let source = arguments[0];
                let yes = self.label();
                let no = self.label();
                let join = self.label();
                if self.program.functions[accessor.0].guaranteed_yield() {
                    self.jump(yes);
                } else {
                    self.fork(yes, no);
                }
                self.current = Some(yes);
                // A map lends a slot, not the bytes referenced by its value.
                // Publish the final value on every exit, including failure.
                let receiver = &args[0];
                let map = (matches!(receiver.value.ty, Type::Map { .. })
                    && receiver.value.ty.may_carry_view(self.program, self.env()))
                .then(|| self.places[&receiver.value.id].clone());
                let contract = self.program.functions[accessor.0]
                    .accessor
                    .as_ref()
                    .unwrap();
                let destination = if contract.publish_receiver {
                    Some(&self.places[&receiver.value.id])
                } else {
                    map.as_ref()
                };
                let publish = destination
                    .filter(|_| receiver.acquisition == Acquisition::Mut)
                    .and_then(|place| {
                        self.writeback_event(
                            place.clone(),
                            &receiver.value,
                            &regions::receiver_accesses(
                                &self.program.functions[accessor.0].params[0].regions,
                                receiver.value.span,
                            ),
                            vec![super::Transfer {
                                slot: Slot::Local(*binding),
                                component: vec![],
                                mode: if contract.publish_receiver {
                                    TransferMode::ReplacedValue(*binding)
                                } else {
                                    TransferMode::WholeValue
                                },
                                place: None,
                                window: None,
                                coerced: false,
                            }],
                            false,
                        )
                    })
                    .map(Box::new);
                self.emit(Event::BindProjection {
                    local: *binding,
                    receiver: source,
                    map: map.map(|place| {
                        (
                            place,
                            self.deref_projections(receiver.value.place().unwrap()),
                        )
                    }),
                });
                self.cleanup.push(vec![Cleanup::Projection(
                    *binding,
                    arguments.clone(),
                    publish,
                )]);
                self.block(body, None, None);
                self.run_cleanup(self.cleanup.len() - 1, false);
                self.cleanup.pop();
                self.jump(join);
                self.current = Some(no);
                self.emit(Event::Use(arguments));
                if let Some(otherwise) = otherwise {
                    self.expr(otherwise);
                    self.emit(Event::Use(vec![Slot::Expr(otherwise.id)]));
                }
                if failure_edge.is_some() {
                    self.set(out, vec![]);
                }
                self.jump(failure_edge.unwrap_or(join));
                self.current = Some(join);
                self.set(out, vec![]);
            }
            Match(value, arms) => {
                self.expr(value);
                if arms.iter().any(|arm| arm.guard.is_some()) {
                    // A guard can change a copied scrutinee's source before the
                    // following arm. Only the evaluated value remains frozen.
                    self.places.remove(&value.id);
                }
                let source = Slot::Expr(value.id);
                let join = self.label();
                for arm in arms {
                    let yes = self.label();
                    let no = self.label();
                    self.emit(Event::Use(vec![source]));
                    self.test_pattern(&arm.pattern, value, yes, no);
                    self.current = Some(yes);
                    arm.cleanup = self.enter_arm(arm, source, vec![], no, out);
                    self.jump(join);
                    self.current = Some(no);
                }
                self.current = Some(join);
            }
            Loop(id, head, body, cleanup) => {
                let iterate = self.label();
                let enter = self.label();
                let end = self.label();
                let (entry, latch) = if matches!(head.as_ref(), CheckedLoopHead::ComptimeFor(..)) {
                    let entry = self.label();
                    (entry, self.node(Event::ComptimeBackEdge { entry }))
                } else {
                    (iterate, iterate)
                };
                self.loops.insert(
                    *id,
                    LoopTargets {
                        scope: self.cleanup.len(),
                        head: latch,
                        end,
                        output: out,
                    },
                );
                self.cleanup.push(Vec::new());
                match head.as_mut() {
                    CheckedLoopHead::Loop => {
                        self.jump(iterate);
                        self.current = Some(iterate);
                    }
                    CheckedLoopHead::While(condition) => {
                        self.jump(iterate);
                        self.current = Some(iterate);
                        self.condition(condition, enter, end);
                    }
                    CheckedLoopHead::For(pattern, range) => {
                        self.full_expression(|this| this.expr(range));
                        self.jump(iterate);
                        self.current = Some(iterate);
                        self.emit(Event::Use(vec![Slot::Expr(range.id)]));
                        self.fork(enter, end);
                        self.current = Some(enter);
                        self.bind(pattern, Slot::Expr(range.id), vec![]);
                    }
                    CheckedLoopHead::ComptimeFor(pattern, range) => {
                        self.jump(entry);
                        self.current = Some(entry);
                        self.jump(iterate);
                        self.current = Some(iterate);
                        self.fork(enter, end);
                        self.current = Some(enter);
                        let source = Slot::Expr(range.id);
                        if self.program.pack_uses.contains(&range.id) {
                            // A visit lends an input, including its backing, not
                            // a fresh owner to be dropped on the loop back edge.
                            self.acquire(range, Acquisition::MatchRead, true);
                        } else {
                            self.set(source, vec![]);
                        }
                        self.bind(pattern, source, vec![]);
                    }
                    CheckedLoopHead::Expanded(_) => unreachable!("expansion follows checking"),
                }
                self.block(body, None, None);
                *cleanup = self.run_cleanup(self.cleanup.len() - 1, false);
                self.cleanup.pop();
                self.jump(latch);
                if latch != iterate {
                    self.current = Some(latch);
                    self.jump(iterate);
                }
                self.loops.remove(id);
                self.current = Some(end);
                if !matches!(head.as_ref(), CheckedLoopHead::Loop) {
                    self.set(out, vec![]);
                }
            }
            Transfer {
                exit,
                value,
                cleanup,
            } => {
                let payload = value.as_mut().map(|value| {
                    self.expr(value);
                    Slot::Expr(value.id)
                });
                let target = match exit {
                    Exit::Break(id) => Some((self.loops[id].scope, self.loops[id].end)),
                    Exit::Continue(id) => Some((self.loops[id].scope, self.loops[id].head)),
                    _ => None,
                };
                if let Exit::Break(id) = exit {
                    let output = self.loops[id].output;
                    if let Some(payload) = payload {
                        self.project(output, payload, vec![]);
                    } else {
                        self.set(output, vec![]);
                    }
                }
                if target.is_none() {
                    self.emit(Event::Exit {
                        exit: *exit,
                        payload,
                        span,
                    });
                }
                *cleanup =
                    self.run_cleanup(target.map_or(0, |(scope, _)| scope), payload.is_some());
                if let Some((_, target)) = target {
                    if let Some(value) = payload {
                        self.emit(Event::Use(vec![value]));
                    }
                    self.jump(target);
                } else {
                    self.protect_exit(payload);
                }
                self.current = None;
            }
        }
    }

    // A fresh Pull adapter can forward views into a borrowed cursor, but
    // not into a producer owned by the temporary. Returning the root cursor
    // expression keeps callback captures (which cannot escape via bool or
    // `from value item`) off the returned item's loan.
    fn borrowed_cursor_root(expr: &CheckedExpr) -> Option<ExprId> {
        let CheckedExprKind::Closure(captures) = &expr.kind else {
            return None;
        };
        let source = captures.first()?;
        if source.formation == Acquisition::Mut {
            Some(source.value.id)
        } else if source.formation == Acquisition::Move
            && matches!(source.value.ty, Type::Opaque(..))
        {
            Self::borrowed_cursor_root(&source.value)
        } else {
            None
        }
    }

    pub(super) fn mode_for_source(source: &DependencySource) -> TransferMode {
        if !source.operation.is_empty() {
            TransferMode::Project(lending::Key::source(source), Box::new(TransferMode::Whole))
        } else if !source.inherited {
            TransferMode::Whole
        } else if source.selector.is_empty() {
            TransferMode::WholeValue
        } else {
            TransferMode::Selector(source.selector.clone())
        }
    }

    fn const_int(&self, expr: &CheckedExpr) -> Option<i128> {
        match &expr.kind {
            CheckedExprKind::Literal(Constant::Integer(n)) => Some(*n),
            CheckedExprKind::Const(id) => match self.program.consts[id.0].value {
                Constant::Integer(n) => Some(n),
                _ => None,
            },
            CheckedExprKind::Unary(UnaryOp::Negate, inner) => self.const_int(inner).map(|n| -n),
            _ => None,
        }
    }

    fn slice_window(&self, args: &[CheckedArgument]) -> Option<(Option<i128>, Option<i128>)> {
        let range_arg = args.iter().find(|a| a.parameter == 1)?;
        match &range_arg.value.kind {
            CheckedExprKind::Range {
                start,
                end,
                inclusive,
            } => {
                let rel_start = match start {
                    Some(expr) => self.const_int(expr),
                    None => Some(0),
                };
                let rel_len = match (rel_start, end) {
                    (Some(s), Some(expr)) => {
                        self.const_int(expr).map(|e| e - s + i128::from(*inclusive))
                    }
                    _ => None,
                };
                Some((rel_start, rel_len))
            }
            _ => None,
        }
    }

    fn arg_backs(&self, target: &CallTarget, arg: &CheckedArgument) -> bool {
        match target {
            CallTarget::Callable { signature, .. } => signature
                .effects
                .from
                .iter()
                .any(|s| s.param == arg.parameter),
            CallTarget::Erase(_) => arg.parameter == 0,
            CallTarget::Function(id, _) => self.program.functions[id.0]
                .from_sources
                .iter()
                .any(|s| s.param == arg.parameter),
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            }
            | CallTarget::DynMethod {
                trait_id,
                method_index,
                ..
            } => self.program.traits[trait_id.0].methods[*method_index]
                .from_sources
                .iter()
                .any(|s| s.param == arg.parameter),
            CallTarget::Builtin(BuiltinOp::Gpu(op)) => match op {
                super::super::gpu::GpuOp::Span
                | super::super::gpu::GpuOp::SpanMut
                | super::super::gpu::GpuOp::AsSpan
                | super::super::gpu::GpuOp::Tabulate(_) => arg.parameter == 0,
                super::super::gpu::GpuOp::Partition => arg.parameter == 1,
                _ => false,
            },
            CallTarget::Builtin(op) => {
                arg.parameter == 0
                    && matches!(
                        op,
                        BuiltinOp::Span
                            | BuiltinOp::SpanMut
                            | BuiltinOp::MutView
                            | BuiltinOp::Slice { .. }
                            | BuiltinOp::SplitAt
                            | BuiltinOp::BytesView
                            | BuiltinOp::Raw(RawOp::FromRawParts)
                            | BuiltinOp::Get
                            | BuiltinOp::Table(TableOp::Span | TableOp::SpanMut | TableOp::SplitAt)
                    )
            }
        }
    }

    /// Whether this argument's view was synthesized by a call-site
    /// coercion (`Array`/`List` to `Span`/`MutSpan`) rather than being a
    /// descriptor value in its own right. The checked argument keeps the
    /// owner's type with a `Span`/`MutSpan` acquisition.
    fn coerced_view(arg: &CheckedArgument) -> bool {
        matches!(arg.acquisition, Acquisition::Span | Acquisition::MutSpan)
            && matches!(arg.value.ty, Type::Array { .. } | Type::List(_))
    }

    #[allow(clippy::too_many_arguments)]
    fn source_transfers(
        &self,
        target: &CallTarget,
        arg: &CheckedArgument,
        slot: Slot,
        place: Option<Footprint>,
        slice_window: Option<(Option<i128>, Option<i128>)>,
    ) -> Vec<Transfer> {
        let window = match target {
            // `from` identifies possible sources, never an identity mapping.
            // Only builtins with a specified mapping may preserve coordinates.
            CallTarget::Function(..)
            | CallTarget::Callable { .. }
            | CallTarget::TraitMethod { .. }
            | CallTarget::DynMethod { .. }
            | CallTarget::Builtin(BuiltinOp::Raw(RawOp::FromRawParts)) => Some((None, None)),
            CallTarget::Builtin(BuiltinOp::Slice { .. }) => Some(slice_window.unwrap_or_default()),
            _ => None,
        };
        let coerced = Self::coerced_view(arg);
        let make = |mode: TransferMode| Transfer {
            slot,
            component: Vec::new(),
            mode,
            place: place.clone(),
            window,
            coerced,
        };
        let declared = |source: &DependencySource| {
            let mut mode = Self::mode_for_source(source);
            if source.param == 0 {
                if !matches!(target, CallTarget::Callable { .. })
                    && let Some(key) = lending::Key::call(self.program, target, &source.component)
                {
                    mode = TransferMode::Project(key, Box::new(mode));
                }
                if let Some(p) = regions::call_parameter(self.program, target, arg.parameter)
                    && matches!(p.ty, Type::Dyn(_))
                    && lending::call_bounds(self.program, target, Some(arg.parameter)).is_empty()
                    && !source.operation.is_empty()
                {
                    mode = TransferMode::Whole;
                }
            }
            Transfer {
                component: source.component.clone(),
                ..make(mode)
            }
        };
        match target {
            CallTarget::Callable { signature, .. } => signature
                .effects
                .from
                .iter()
                .filter(|source| source.param == arg.parameter)
                .map(declared)
                .collect(),
            CallTarget::Function(id, _) => self.program.functions[id.0]
                .from_sources
                .iter()
                .filter(|source| source.param == arg.parameter)
                .map(declared)
                .collect(),
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            }
            | CallTarget::DynMethod {
                trait_id,
                method_index,
                ..
            } => {
                let method = &self.program.traits[trait_id.0].methods[*method_index];
                // Component paths are declared against Result, but ! never
                // exposes the success payload directly, including its loans.
                // On DynMethod, `strip_never_error` is `error != Type::Never`.
                let infallible = *trait_id == self.program.builtins.pull_trait
                    && (matches!(target, CallTarget::TraitMethod { trait_args, .. }
                        if trait_args.last() == Some(&Type::Never))
                        || matches!(
                            target,
                            CallTarget::DynMethod {
                                strip_never_error: false,
                                ..
                            }
                        ));
                let cursor_root = (*trait_id == self.program.builtins.pull_trait
                    && arg.parameter == 0)
                    .then(|| Self::borrowed_cursor_root(&arg.value))
                    .flatten();
                method
                    .from_sources
                    .iter()
                    .filter(|s| s.param == arg.parameter)
                    .filter_map(|source| {
                        let mut transfer = declared(source);
                        if let Some(root) = cursor_root {
                            transfer.slot = Slot::Expr(root);
                            transfer.place = self.places.get(&root).cloned();
                        }
                        if infallible && !transfer.component.is_empty() {
                            transfer.component = transfer
                                .component
                                .strip_prefix(payload_path(VariantId::Ok).as_slice())?
                                .to_vec();
                        }
                        Some(transfer)
                    })
                    .collect()
            }
            CallTarget::Builtin(BuiltinOp::Span | BuiltinOp::SpanMut)
                if arg.parameter == 0 && matches!(arg.value.ty, Type::Array { .. }) =>
            {
                vec![make(TransferMode::ArrayStorage)]
            }
            CallTarget::Builtin(BuiltinOp::Get) if arg.parameter == 0 => {
                vec![make(TransferMode::Selector(vec![Part::Index(None)]))]
            }
            CallTarget::Erase(_) if arg.parameter == 0 => vec![make(TransferMode::EraseBorrow)],
            CallTarget::Builtin(BuiltinOp::Gpu(op)) => match op {
                super::super::gpu::GpuOp::Span
                | super::super::gpu::GpuOp::SpanMut
                | super::super::gpu::GpuOp::AsSpan
                | super::super::gpu::GpuOp::Tabulate(_)
                    if arg.parameter == 0 =>
                {
                    vec![make(TransferMode::Whole)]
                }
                super::super::gpu::GpuOp::Partition if arg.parameter == 1 => {
                    vec![make(TransferMode::Whole)]
                }
                _ => vec![],
            },
            CallTarget::Builtin(op) => {
                if arg.parameter == 0
                    && matches!(
                        op,
                        BuiltinOp::Span
                            | BuiltinOp::SpanMut
                            | BuiltinOp::MutView
                            | BuiltinOp::Slice { .. }
                            | BuiltinOp::SplitAt
                            | BuiltinOp::BytesView
                            | BuiltinOp::Raw(RawOp::FromRawParts)
                            | BuiltinOp::Table(TableOp::Span | TableOp::SpanMut | TableOp::SplitAt)
                    )
                {
                    vec![make(TransferMode::Whole)]
                } else {
                    vec![]
                }
            }
            _ => vec![],
        }
    }

    // An implicit dyn coercion changes dispatch, not the receiver place.
    fn receiver_value(value: &CheckedExpr) -> &CheckedExpr {
        match &value.kind {
            CheckedExprKind::Call(CallTarget::Erase(_), args) => &args[0].value,
            _ => value,
        }
    }

    fn writeback_transfers(
        &self,
        args: &[CheckedArgument],
        sources: &[DependencySource],
    ) -> Vec<Transfer> {
        sources
            .iter()
            .filter_map(|source| {
                let arg = args.iter().find(|a| a.parameter == source.param)?;
                Some(Transfer {
                    component: Vec::new(),
                    slot: Slot::Expr(arg.value.id),
                    mode: Self::mode_for_source(source),
                    place: self
                        .places
                        .get(&Self::receiver_value(&arg.value).id)
                        .cloned(),
                    window: Some((None, None)),
                    coerced: Self::coerced_view(arg),
                })
            })
            .collect()
    }

    // Requirements are simultaneous, including references to later named
    // arguments. Check acquired snapshots before mutate_arguments adds growth.
    fn require_arguments(&mut self, args: &[CheckedArgument], target: &CallTarget) {
        let projection = matches!(target, CallTarget::Function(f, _) if self.program.functions[f.0].accessor.is_some());
        for arg in args {
            for bound in lending::call_bounds(self.program, target, Some(arg.parameter))
                .iter()
                .filter(|b| !b.growth)
            {
                self.emit(Event::Require {
                    allowed: self.writeback_transfers(args, &bound.sources),
                    argument: Slot::Expr(arg.value.id),
                    span: arg.value.span,
                    bound: bound.clone(),
                    projection,
                });
            }
        }
    }

    fn mutate_arguments(&mut self, args: &[CheckedArgument], target: &CallTarget) {
        for arg in args {
            let opaque = !matches!(target, CallTarget::Builtin(_));
            let reorder = matches!(target, CallTarget::Builtin(BuiltinOp::SequenceReorder(_)));
            let (sources, grants) = regions::call_writebacks(self.program, target, arg.parameter);
            let accesses = || regions::receiver_accesses(grants, arg.value.span);
            let receiver = Self::receiver_value(&arg.value);
            let incoming = || {
                let mut incoming = self.writeback_transfers(args, sources);
                incoming.extend(self.publications(
                    args,
                    lending::call_bounds(self.program, target, Some(arg.parameter)),
                    true,
                ));
                incoming
            };
            // A writable view can move an array's dependencies between
            // indices. Widen at acquisition, before the span can cross an
            // interface or be stored in a view aggregate.
            if arg.acquisition == Acquisition::MutSpan
                && matches!(arg.value.ty, Type::Array { .. })
                && let Some(place) = self.places.get(&arg.value.id).cloned()
            {
                self.writeback(place, &arg.value, &[], Vec::new(), opaque || reorder);
            } else if arg.acquisition == Acquisition::Mut
                && let Some(place) = self.places.get(&receiver.id).cloned()
                && !matches!(arg.value.ty, Type::Callable(_) | Type::Closure(_))
                && !matches!(place.path.last(), Some(Part::Column(_)))
            {
                let mut access = accesses();
                // Unbounded destinations may read all incoming regions. Widen
                // them before any grant-local source becomes visible. Bounded
                // grants then read and write only their own disjoint fields.
                let mut bounded = Vec::new();
                for (a, grant) in access.iter_mut().zip(grants) {
                    if !grant.writeback_from.is_empty() {
                        bounded.push((a.clone(), &grant.writeback_from));
                        a.acquisition = Acquisition::Read;
                    }
                }
                if bounded.is_empty() || access.iter().any(|a| a.acquisition == Acquisition::Mut) {
                    self.writeback(place.clone(), receiver, &access, incoming(), opaque);
                }
                for (destination, terms) in bounded {
                    let incoming = self.writeback_transfers(args, terms);
                    self.writeback(place.clone(), receiver, &[destination], incoming, opaque);
                }
            } else if matches!(
                arg.acquisition,
                Acquisition::Move | Acquisition::Copy | Acquisition::Mut
            ) && arg.value.place().is_none()
                && !sources.is_empty()
            {
                // Temporary descriptor: publication is resolved from the
                // acquired argument snapshot into its referent cells.
                let incoming = incoming();
                let carriers = carrier_paths(self.program, self.generics, &arg.value.ty);
                if !carriers.is_empty() {
                    self.emit(Event::MutateArg {
                        captured_assignment: None,
                        place: None,
                        rebind: None,
                        argument: Slot::Expr(arg.value.id),
                        deref_projections: Vec::new(),
                        carriers,
                        sources: Vec::new(),
                        incoming,
                        descriptor: true,
                        span: arg.value.span,
                    });
                }
            } else if matches!(arg.acquisition, Acquisition::Move | Acquisition::Copy)
                && let Some(place) = self.places.get(&arg.value.id).cloned()
                && !matches!(place.path.last(), Some(Part::Column(_)))
                && !sources.is_empty()
            {
                // A take descriptor transfers ownership of the descriptor,
                // not its referent: publication through it is a writeback
                // into the surviving referent cells.
                self.writeback(place, &arg.value, &accesses(), incoming(), false);
            }
            // Run element rebinding after declared writebacks so nested
            // descriptors keep their pre-call slice bounds during writeback
            // resolution. Sequence reorders permute one level of elements
            // without mutating any nested descriptor's referent.
            if opaque {
                self.rebind_elements(&arg.value, arg.acquisition, grants);
            } else if reorder
                && arg.acquisition == Acquisition::MutSpan
                && let Type::MutSpan(elem) = arg.value.ty.normalize(self.program, self.generics)
                && elem.may_carry_view(self.program, self.generics)
            {
                self.emit(Event::RebindElements {
                    sources: Vec::new(),
                    argument: arg.value.id,
                    path: Vec::new(),
                    elem,
                    span: arg.value.span,
                    recurse: false,
                });
            }
        }
    }

    fn finish_value(&mut self, out: Slot, carries: bool, inputs: Vec<(Path, Slot, Path)>) {
        if carries {
            self.set(out, inputs);
        } else {
            self.emit(Event::Use(
                inputs.into_iter().map(|(_, source, _)| source).collect(),
            ));
            self.set(out, vec![]);
        }
    }

    pub(super) fn projects_owned_storage(&self, place: &CheckedPlace) -> bool {
        self.projection_bases(place).any(|(part, ty)| {
            matches!(ty, Type::ArenaVal(_)) || matches!(part, Projection::BoxPayload)
        })
    }

    pub(super) fn deref_projections(&self, place: &CheckedPlace) -> Vec<usize> {
        // A provenance loan carried by an aggregate is not an indirection.
        // Only typed span indices and table-view columns dereference backing.
        self.projection_bases(place)
            .enumerate()
            .filter_map(|(i, (part, ty))| {
                matches!(
                    (part, ty),
                    (Projection::Index(_), Type::Span(_) | Type::MutSpan(_))
                        | (
                            Projection::Column(..),
                            Type::Table(TableKind::Shared | TableKind::Exclusive, _)
                        )
                )
                .then_some(i)
            })
            .collect()
    }

    fn projection_bases<'a>(
        &'a self,
        place: &'a CheckedPlace,
    ) -> impl Iterator<Item = (&'a Projection, Type)> {
        place
            .projections
            .iter()
            .scan(self.locals[place.root.0].ty.clone(), |ty, part| {
                let base = ty.normalize(self.program, self.env());
                *ty = match part {
                    Projection::BoxPayload => match &base {
                        Type::Box(elem) => (**elem).clone(),
                        _ => unreachable!("checked Box projection"),
                    },
                    Projection::Field(i) => base.project_field(self.program, self.env(), *i),
                    Projection::Index(_) => base.element().cloned().unwrap_or(Type::Void),
                    Projection::Column(_, col) => col.clone(),
                };
                Some((part, base))
            })
    }
}
