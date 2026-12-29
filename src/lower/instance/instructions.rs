use super::*;
impl Instance<'_, '_> {
    fn push(
        &mut self,
        kind: InstKind,
        result: Option<(MirTy<Type>, Option<Type>)>,
    ) -> Option<ValueId> {
        let id = self.out.next_inst_id();
        let origin = self.cx.origin;
        let block = self.cx.block;
        let result = result.map(|(ty, src)| {
            let n = self.out.values.push(ValueDef {
                ty,
                kind: ValueKind::Inst { block, inst: id },
                origin,
            });
            if let Some(t) = src {
                self.src_val_ty.insert(n, t);
            }
            n
        });
        self.out.blocks[block].instructions.push(Inst {
            id,
            kind,
            result,
            origin,
        });
        result
    }
    pub(super) fn emit(&mut self, k: InstKind, t: MirTy<Type>, src: Type) -> ValueId {
        self.push(k, Some((t, Some(src)))).unwrap()
    }
    pub(super) fn root(&mut self, root: LocalId) -> PlaceId {
        self.out.places.push(Place {
            root,
            projections: Box::new([]),
            ty: self.out.locals[root].ty.clone(),
        })
    }
    pub(super) fn store(&mut self, p: PlaceId, value: ValueId) {
        let id = self.out.semantics.stores.push(StorePlan {
            target: StoreTarget::Place(p),
            value,
            op: None,
            partial_init: false,
        });
        self.push(InstKind::Store(id), None);
    }
    pub(super) fn load(&mut self, place: PlaceId, src: Type) -> ValueId {
        let a = self.out.semantics.accesses.push(AccessPlan {
            place,
            acquisition: Acquisition::Read,
        });
        self.emit(
            InstKind::Acquire(a),
            MirTy::Value(self.out.places[place].ty.clone()),
            src,
        )
    }
    pub(super) fn normalize(&mut self, v: ValueId, indirect: bool) -> ValueId {
        let (ty, borrowed) = match &self.out.values[v].ty {
            MirTy::PlaceRef(t) if !indirect => (t.clone(), true),
            MirTy::Value(t) if indirect => (t.clone(), false),
            _ => return v,
        };
        let src = self.src(v);
        if let Some(&p) = self.addresses.get(&v) {
            return self.load(p, src);
        }
        let root = self.out.locals.push(Local {
            name: "__abi".into(),
            ty: ty.clone(),
            kind: LocalKind::Temp,
            checked_local: None,
            mutable: true,
            borrowed,
            origin: self.cx.origin,
        });
        let p = self.root(root);
        self.store(p, v);
        if borrowed {
            // Borrowed slots already dereference their stored pointer on access.
            self.load(p, src)
        } else {
            let n = self.emit(InstKind::AddressOf(p), MirTy::PlaceRef(ty), src);
            self.addresses.insert(n, p);
            n
        }
    }
    pub(super) fn instruction(&mut self, inst: &Inst) -> Result<std::ops::ControlFlow<()>> {
        use InstKind::*;
        if inst.result.is_some_and(|v| {
            self.cx.spread.contains(&v)
                || self
                    .cx
                    .input
                    .semantics
                    .ownership
                    .as_ref()
                    .is_some_and(|facts| facts.snapshots.contains(&v))
        }) {
            return Ok(std::ops::ControlFlow::Continue(()));
        }
        let s = &self.cx.input.semantics;
        let mut k = inst.kind.clone();
        let mut refined = None;
        let mut function = None;
        let mut address = None;
        let mut zero = false;
        match &mut k {
            Constant(id) => {
                let mut c = s.constants[*id].clone();
                c.ty = self.mono(&c.ty);
                let symbolic = match &mut c.value {
                    MirConstantValue::FunctionAddress { id, type_args } => {
                        let args = type_args.iter().map(|t| self.concrete(t)).collect();
                        *id = self.spec.request_fn(*id, args);
                        function = Some(*id);
                        *type_args = Box::new([]);
                        None
                    }
                    MirConstantValue::ConstParam(i) => Some(self.cx.frame.subst[*i].clone()),
                    MirConstantValue::ConstExpr(e) => {
                        Some(Type::Const(e.clone()).substitute(&self.cx.frame.subst))
                    }
                    _ => None,
                };
                if let Some(t) = symbolic {
                    let Type::Const(e) = self
                        .spec
                        .src
                        .eval_const_type(&t, self.cx.input.source.span(inst.origin))?
                    else {
                        unreachable!()
                    };
                    c.value = MirConstantValue::from_checked_typed(&e.literal().unwrap(), &c.ty);
                }
                zero = c.value == MirConstantValue::Int(0);
                *id = self.out.semantics.constants.push(c)
            }
            Unary(_, v) | JoinTask(v) | Project { base: v, .. } => *v = self.val(*v),
            Binary(_, a, b) => {
                *a = self.val(*a);
                *b = self.val(*b)
            }
            Aggregate(kind, values) => {
                for v in values {
                    *v = self.val(*v)
                }
                let t = self.mono(
                    self.cx.input.values[inst.result.unwrap()]
                        .ty
                        .as_value()
                        .unwrap(),
                );
                match kind {
                    AggregateKind::Record(id) => {
                        let Type::Struct(n, _) = t else {
                            unreachable!()
                        };
                        *id = n
                    }
                    AggregateKind::Variant(v) => Self::variant(v, &t),
                    AggregateKind::Repeat(len) => {
                        if let RepeatLen::Symbolic(t) = len {
                            let concrete = self.concrete(t);
                            *len = RepeatLen::Concrete(self.spec.repeat_length(
                                &concrete,
                                self.cx.input.source.span(inst.origin),
                            )?);
                        }
                    }
                    _ => (),
                }
            }
            Acquire(id) => {
                let mut a = s.accesses[*id].clone();
                refined = Some(self.place_src(a.place));
                a.place = self.place(a.place);
                *id = self.out.semantics.accesses.push(a)
            }
            AddressOf(p) => {
                refined = Some(self.place_src(*p));
                *p = self.place(*p);
                address = Some(*p)
            }
            PresentAddress {
                address,
                activation,
            } => {
                *address = self.val(*address);
                *activation = Some(self.cx.inline.as_ref().unwrap().activation)
            }
            Store(id) => {
                let mut p = s.stores[*id].clone();
                p.value = self.val(p.value);
                match &mut p.target {
                    StoreTarget::Address(v) => *v = self.val(*v),
                    StoreTarget::Place(place) => {
                        let old = &self.cx.input.places[*place];
                        if old.projections.is_empty()
                            && let Some(ty @ (Type::Closure(_) | Type::FnPointer(_))) =
                                self.src_val_ty.get(&p.value).cloned()
                        {
                            let n = self.refined_local(old.root, Some(ty.clone()));
                            self.src_local_ty.insert(n, ty);
                        }
                        *place = self.place(*place);
                        let dst = &self.out.places[*place];
                        if !dst.projections.is_empty()
                            || !(self.out.locals[dst.root].borrowed
                                || matches!(
                                    self.out.locals[dst.root].kind,
                                    LocalKind::ProjectionBinding { .. }
                                ))
                        {
                            p.value = self.normalize(p.value, false);
                        }
                    }
                }
                let tentative = s.tentative_stores.contains(id);
                *id = self.out.semantics.stores.push(p);
                if tentative {
                    self.out.semantics.tentative_stores.insert(*id);
                }
            }
            LoadIndex { base, index, .. } => {
                *base = self.place(*base);
                *index = self.val(*index)
            }
            StoreIndex {
                base, index, value, ..
            } => {
                *base = self.val(*base);
                *index = self.val(*index);
                *value = self.val(*value);
                if let MirTy::PlaceRef(t) = &self.out.values[*base].ty
                    && !matches!(
                        t,
                        Type::Array { .. }
                            | Type::Span(_)
                            | Type::MutSpan(_)
                            | Type::List(_)
                            | Type::Deque(_)
                            | Type::Simd(..)
                            | Type::Mask(_)
                    )
                    && self.spec.out.gpu.kind(t).is_none()
                {
                    k = Store(self.out.semantics.stores.push(StorePlan {
                        target: StoreTarget::Address(*base),
                        value: *value,
                        op: None,
                        partial_init: false,
                    }));
                }
            }
            MakeSpan { place, .. } => *place = self.place(*place),
            MakeEnvironment(id) => {
                let mut p = s.environments[*id].clone();
                let mut t = self.concrete(&p.env_ty);
                let Type::Closure(shape) = &mut t else {
                    unreachable!()
                };
                for (cap, (_, field)) in p.captures.iter_mut().zip(&mut shape.fields) {
                    let v = self.val(cap.value);
                    if matches!(field, Type::Callable(_) | Type::Closure(_)) {
                        *field = self.src(v)
                    }
                    cap.value = self.normalize(
                        v,
                        matches!(cap.acquisition, Acquisition::Read | Acquisition::Mut),
                    );
                }
                // Record affinity before erasing the environment to a tuple.
                // Constructing a closure must not instantiate an unused body.
                if let BodyOwner::Function { id: creator, .. } = self.out.owner {
                    let key = self.spec.closure_instance((**shape).clone());
                    self.spec.closure_sites.push((creator, key));
                }
                p.env_ty = self.spec.mono_type(&t);
                refined = Some(t);
                *id = self.out.semantics.environments.push(p)
            }
            Call(id) => {
                let old = self
                    .spec
                    .call_site
                    .replace(self.cx.input.source.span(inst.origin));
                let p = self.call(&s.calls[*id])?;
                self.spec.call_site = old;
                let never = p.return_ty == Type::Never;
                let unit = p.return_ty == Type::Void;
                *id = self.out.semantics.calls.push(p);
                if never {
                    self.push(k, None);
                    self.out.blocks[self.cx.block].terminator = Terminator::Unreachable;
                    return Ok(std::ops::ControlFlow::Break(()));
                }
                if unit && inst.result.is_some() {
                    self.push(k, None);
                    k = Constant(self.out.semantics.constants.push(MirConstant {
                        value: MirConstantValue::Unit,
                        ty: Type::Void,
                    }));
                }
            }
            Spawn {
                registrar,
                task_env,
                direct,
            } => {
                *registrar = self.val(*registrar);
                *task_env = self.val(*task_env);
                let Type::Closure(shape) = self.src(*task_env) else {
                    unreachable!()
                };
                *direct = self.spec.request_closure(*shape)
            }
            BeginExit {
                site,
                spec,
                payload,
                ..
            } => {
                *site = self.cx.exit(*site);
                *spec = self.pending(*spec);
                *payload = self.optional(*payload)
            }
            PrepareCrossing { pending, scope } => {
                *pending = self.val(*pending);
                *scope = self.local(*scope)
            }
            ForwardPending {
                pending,
                from_spec,
                to_spec,
                route_map,
            } => {
                *from_spec = self.pending(*from_spec);
                *to_spec = self.pending(*to_spec);
                if let Some(v) = self.optional(Some(*pending)) {
                    *pending = v;
                } else {
                    // An inner singleton may lose its only payload when the
                    // provider's symbolic exit erases. The outer sum still
                    // needs the destination route, but has no value to forward.
                    let [(0, route_index)] = **route_map else {
                        unreachable!()
                    };
                    let PendingRoute::Exit(exit) =
                        self.out.semantics.pending_specs[*from_spec].routes[0].route
                    else {
                        unreachable!()
                    };
                    let site = self.out.semantics.exit_sites.push(ExitSite {
                        exit,
                        origin: self.cx.origin,
                    });
                    k = BeginExit {
                        site,
                        spec: *to_spec,
                        route_index,
                        payload: None,
                    };
                }
            }
            ExtractPendingPayload { pending, spec, .. } => {
                *pending = self.val(*pending);
                *spec = self.pending(*spec)
            }
            IsVariant { value, variant } | VariantField { value, variant, .. } => {
                *value = self.val(*value);
                Self::variant(variant, self.out.values[*value].ty.as_value().unwrap())
            }
            Effect(op) if op.analysis_only() => return Ok(std::ops::ControlFlow::Continue(())),
            Effect(op) => self.effect(op),
            Device(_) => (),
        }
        let result = inst
            .result
            .map(|id| self.ty(&self.cx.input.values[id].ty, refined));
        if let Some(n) = self.push(k, result) {
            self.cx.frame.values.insert(inst.result.unwrap(), n);
            if let Some(f) = function {
                self.functions.insert(n, f);
            }
            if let Some(p) = address {
                self.addresses.insert(n, p);
            }
            if zero {
                self.zeros.insert(n);
            }
        }
        Ok(std::ops::ControlFlow::Continue(()))
    }
}
