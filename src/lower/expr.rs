use super::*;
use crate::checked::types::stable_traversal;

// Zero-capacity construction needs no allocator, even in unoptimized builds.
// Fold only a checked literal: a capacity expression may have side effects.
fn empty_collection(f: &CheckedFunction, args: &[CheckedArgument]) -> bool {
    use crate::checked::{Constant, ListOp, TextOp};
    f.is_builtin
        && f.result_header_err.is_none()
        && matches!(args, [capacity] if matches!(capacity.value.kind, CheckedExprKind::Literal(Constant::Integer(0))))
        && matches!(
            f.body.tail.as_deref().map(|tail| &tail.kind),
            Some(CheckedExprKind::Call(
                CallTarget::Builtin(
                    BuiltinOp::List(ListOp::WithCapacity)
                        | BuiltinOp::Text(TextOp::BuilderCapacity)
                ),
                _
            ))
        )
}

impl Specializer<'_> {
    pub(super) fn lower_block(&mut self, block: &CheckedBlock, src_subst: &[Type]) -> CheckedBlock {
        let statements = block
            .statements
            .iter()
            .map(|s| self.lower_stmt(s, src_subst))
            .collect();
        let tail = block
            .tail
            .as_ref()
            .map(|e| Box::new(self.lower_expr(e, src_subst)));
        if self.comptime_error.is_some() {
            return block.clone();
        }
        let ty_c = self.concrete(&block.ty, src_subst);
        CheckedBlock {
            span: block.span,
            statements,
            tail,
            ty: self.mono_type(&ty_c),
            cleanup: self.lower_cleanup(&block.cleanup),
            exit: block.exit,
        }
    }

    pub(super) fn lower_cleanup(
        &self,
        steps: &[crate::checked::CleanupStep],
    ) -> Vec<crate::checked::CleanupStep> {
        use crate::checked::CleanupStep::*;
        steps
            .iter()
            .map(|step| match step {
                DropInitialized(id) => DropInitialized(self.local(*id)),
                ResumeAccessor(id) => ResumeAccessor(self.local(*id)),
                DrainScope(id) => DrainScope(self.local(*id)),
                DrainGpu(id) => DrainGpu(*id),
                _ => step.clone(),
            })
            .collect()
    }

    fn lower_stmt(&mut self, stmt: &CheckedStmt, src_subst: &[Type]) -> CheckedStmt {
        match stmt {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => {
                // A local closure may close over a scoped parameter whose
                // representation is supplied by this particular caller.
                if let CheckedPatternKind::Bind(id) = pattern.kind
                    && matches!(value.kind, CheckedExprKind::Closure(_))
                {
                    let shape = self.expression_type(value, src_subst);
                    self.active_shapes.insert(id, shape);
                }
                CheckedStmt::Bind {
                    pattern: self.lower_pattern(pattern, src_subst),
                    value: self.lower_expr(value, src_subst),
                    otherwise: otherwise.as_ref().map(|b| self.lower_block(b, src_subst)),
                }
            }
            CheckedStmt::Assign { place, op, value } => {
                if self.src.partial_initializations.contains(&value.id) {
                    self.record_drop_path(place);
                }
                CheckedStmt::Assign {
                    place: self.lower_place(place, src_subst),
                    op: *op,
                    value: self.lower_expr(value, src_subst),
                }
            }
            CheckedStmt::Defer(id, expr) => {
                CheckedStmt::Defer(*id, self.lower_expr(expr, src_subst))
            }
            CheckedStmt::Expression(expr) => {
                CheckedStmt::Expression(self.lower_expr(expr, src_subst))
            }
            CheckedStmt::Yield(place) => CheckedStmt::Yield(self.lower_expr(place, src_subst)),
            CheckedStmt::YieldIfPresent(place) => {
                CheckedStmt::YieldIfPresent(self.lower_expr(place, src_subst))
            }
        }
    }

    fn record_drop_path(&mut self, place: &CheckedPlace) {
        if !place.projections.is_empty()
            && let Some(path) = place
                .projections
                .iter()
                .map(|part| match part {
                    Projection::Field(index) => Some(*index),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
        {
            self.pending_drop_paths
                .entry(self.local(place.root))
                .or_default()
                .insert(path);
        }
    }

    pub(super) fn finish_drop_paths(&mut self, body: DropBody) {
        if !self.pending_drop_paths.is_empty() {
            self.drop_paths
                .insert(body, std::mem::take(&mut self.pending_drop_paths));
        }
    }

    fn lower_place(&mut self, place: &CheckedPlace, src_subst: &[Type]) -> CheckedPlace {
        let root = self.local(place.root);
        self.used_locals.insert(root);
        let ty_c = if place.projections.is_empty()
            && let Some(shape) = self.active_shapes.get(&place.root)
        {
            shape.clone()
        } else {
            self.concrete(&place.ty, src_subst)
        };
        CheckedPlace {
            root,
            projections: place
                .projections
                .iter()
                .map(|p| self.lower_projection(p, src_subst))
                .collect(),
            ty: self.mono_type(&ty_c),
            span: place.span,
        }
    }

    fn lower_projection(&mut self, proj: &Projection, src_subst: &[Type]) -> Projection {
        match proj {
            Projection::BoxPayload => Projection::BoxPayload,
            Projection::Field(i) => Projection::Field(*i),
            Projection::Column(i, ty) => {
                Projection::Column(*i, self.mono_type(&self.concrete(ty, src_subst)))
            }
            Projection::Index(idx) => Projection::Index(Box::new(self.lower_expr(idx, src_subst))),
        }
    }

    pub(super) fn lower_pattern(
        &mut self,
        pattern: &CheckedPattern,
        src_subst: &[Type],
    ) -> CheckedPattern {
        let ty_c = if let CheckedPatternKind::Bind(id) = pattern.kind
            && let Some(shape) = self.active_shapes.get(&id)
        {
            shape.clone()
        } else {
            self.concrete(&pattern.ty, src_subst)
        };
        let mono_ty = self.mono_type(&ty_c);
        let kind = match &pattern.kind {
            CheckedPatternKind::Wildcard => CheckedPatternKind::Wildcard,
            CheckedPatternKind::Bind(id) => {
                let id = self.local(*id);
                self.used_locals.insert(id);
                CheckedPatternKind::Bind(id)
            }
            CheckedPatternKind::Literal(c) => CheckedPatternKind::Literal(c.clone()),
            CheckedPatternKind::IntegerRange(lo, hi) => CheckedPatternKind::IntegerRange(*lo, *hi),
            CheckedPatternKind::Tuple(parts) => CheckedPatternKind::Tuple(
                parts
                    .iter()
                    .map(|p| self.lower_pattern(p, src_subst))
                    .collect(),
            ),
            CheckedPatternKind::Record(_, fields) => {
                let Type::Struct(mono_id, _) = &mono_ty else {
                    unreachable!("record pattern must have struct type")
                };
                CheckedPatternKind::Record(
                    *mono_id,
                    fields
                        .iter()
                        .map(|(i, p)| (*i, self.lower_pattern(p, src_subst)))
                        .collect(),
                )
            }
            CheckedPatternKind::Variant(vid, fields) => {
                let mono_vid = match vid {
                    VariantId::Enum(_, vidx) => {
                        let Type::Enum(mono_id, _) = &mono_ty else {
                            unreachable!("enum variant pattern must have enum type")
                        };
                        VariantId::Enum(*mono_id, *vidx)
                    }
                    other => *other,
                };
                CheckedPatternKind::Variant(
                    mono_vid,
                    fields
                        .iter()
                        .map(|(i, p)| (*i, self.lower_pattern(p, src_subst)))
                        .collect(),
                )
            }
        };
        CheckedPattern {
            ty: mono_ty,
            span: pattern.span,
            kind,
        }
    }

    fn lower_condition(&mut self, cond: &CheckedCondition, src_subst: &[Type]) -> CheckedCondition {
        match cond {
            CheckedCondition::Value(e) => CheckedCondition::Value(self.lower_expr(e, src_subst)),
            CheckedCondition::Let(p, e) => CheckedCondition::Let(
                self.lower_pattern(p, src_subst),
                self.lower_expr(e, src_subst),
            ),
            CheckedCondition::Comptime(_) => {
                unreachable!("comptime conditions specialize before runtime lowering")
            }
        }
    }

    fn lower_arm(&mut self, arm: &CheckedArm, src_subst: &[Type]) -> CheckedArm {
        CheckedArm {
            pattern: self.lower_pattern(&arm.pattern, src_subst),
            guard: arm.guard.as_ref().map(|g| self.lower_expr(g, src_subst)),
            body: self.lower_expr(&arm.body, src_subst),
            cleanup: self.lower_cleanup(&arm.cleanup),
        }
    }

    fn request_call_instance(
        &mut self,
        function: FnId,
        type_args: Vec<Type>,
        args: &[CheckedArgument],
        src_subst: &[Type],
    ) -> FnId {
        let f = &self.src.functions[function.0];
        let shapes = args
            .iter()
            .filter_map(|arg| {
                let p = &f.params[arg.parameter];
                matches!(p.ty, Type::Callable(_))
                    .then(|| (p.local, self.expression_type(&arg.value, src_subst)))
            })
            .collect();
        let compute = self.src.builtins.compute;
        let mut callbacks = BTreeMap::new();
        if function == compute.map_to_host || function == compute.map_reduce {
            for arg in args.iter().filter(|arg| matches!(arg.parameter, 2 | 3)) {
                if let CheckedExprKind::FunctionAddress(id, types) = &arg.value.kind {
                    let types = types.iter().map(|t| self.concrete(t, src_subst)).collect();
                    callbacks.insert(LocalId(arg.parameter), self.request_fn(*id, types));
                }
            }
        }
        self.request_shaped_fn(function, type_args, shapes, callbacks)
    }

    fn expand_spreads<'a>(
        &mut self,
        args: &'a [CheckedArgument],
    ) -> std::borrow::Cow<'a, [CheckedArgument]> {
        if !args
            .iter()
            .any(|a| self.src.pack_uses.contains(&a.value.id))
        {
            return std::borrow::Cow::Borrowed(args);
        }
        let mut expanded = Vec::new();
        for arg in args {
            if !self.src.pack_uses.contains(&arg.value.id) {
                expanded.push(arg.clone());
                continue;
            }
            for i in 0..self.pack_elements.len() {
                let (root, ty) = self.pack_elements[i].clone();
                let mut element = arg.clone();
                element.value.id = self.fresh_expr_id();
                element.value.ty = ty.clone();
                let CheckedExprKind::Place(place) = &mut element.value.kind else {
                    unreachable!()
                };
                place.root = root;
                place.ty = ty;
                expanded.push(element);
            }
        }
        std::borrow::Cow::Owned(expanded)
    }

    fn lower_arguments(
        &mut self,
        args: &[CheckedArgument],
        src_subst: &[Type],
    ) -> Vec<CheckedArgument> {
        args.iter()
            .map(|a| CheckedArgument {
                parameter: a.parameter,
                acquisition: a.acquisition,
                value: self.lower_expr(&a.value, src_subst),
            })
            .collect()
    }

    pub(super) fn request_closure(&mut self, shape: crate::checked::ClosureShape) -> FnId {
        let f = &self.src.functions[shape.function.0];
        let shapes = shape
            .fields
            .iter()
            .zip(&f.params)
            .filter(|(_, param)| matches!(param.ty, Type::Callable(_) | Type::Closure(_)))
            .map(|((_, ty), param)| (param.local, ty.clone()))
            .collect();
        self.request_shaped_fn(shape.function, shape.type_args, shapes, BTreeMap::new())
    }

    fn expression_type(&self, expr: &CheckedExpr, src_subst: &[Type]) -> Type {
        if let CheckedExprKind::Place(place) = &expr.kind
            && place.projections.is_empty()
            && let Some(shape) = self.active_shapes.get(&place.root)
        {
            return shape.clone();
        }
        if let CheckedExprKind::Closure(captures) = &expr.kind
            && let Type::Closure(mut shape) = self.concrete(&expr.ty, src_subst)
        {
            for ((_, ty), capture) in shape.fields.iter_mut().zip(captures) {
                if matches!(ty, Type::Callable(_) | Type::Closure(_)) {
                    *ty = self.expression_type(&capture.value, src_subst);
                }
            }
            return Type::Closure(shape);
        }
        self.concrete(&expr.ty, src_subst)
    }

    pub(super) fn lower_expr(&mut self, expr: &CheckedExpr, src_subst: &[Type]) -> CheckedExpr {
        if self.comptime_error.is_some() {
            return expr.clone();
        }
        let ty_c = self.expression_type(expr, src_subst);
        if let (CheckedExprKind::Closure(_), Type::Opaque(id, _)) = (&expr.kind, &expr.ty) {
            self.adapter_shapes.insert(*id, ty_c.clone());
        }
        let mono_ty = self.mono_type(&ty_c);
        let kind = match &expr.kind {
            CheckedExprKind::Literal(c) => CheckedExprKind::Literal(c.clone()),
            CheckedExprKind::Const(id) => CheckedExprKind::Const(*id),
            CheckedExprKind::ConstParam(_) | CheckedExprKind::ConstValue(_) => {
                match self.src.eval_scalar(expr, src_subst) {
                    Ok(value) => CheckedExprKind::Literal(value),
                    Err(error) => {
                        self.const_error.borrow_mut().get_or_insert(error);
                        expr.kind.clone() // The specialization is discarded on error.
                    }
                }
            }
            CheckedExprKind::Place(place) => {
                if expr.acquisition == Some(Acquisition::Move) {
                    self.record_drop_path(place);
                }
                CheckedExprKind::Place(self.lower_place(place, src_subst))
            }
            CheckedExprKind::Closure(captures) => CheckedExprKind::Closure(
                captures
                    .iter()
                    .map(|c| Capture {
                        requirements: c.requirements.clone(),
                        name: c.name.clone(),
                        intent: c.intent,
                        formation: c.formation,
                        value: self.lower_expr(&c.value, src_subst),
                        accesses: c.accesses.clone(),
                        exit_sources: c.exit_sources.clone(),
                        writebacks: c.writebacks.clone(),
                    })
                    .collect(),
            ),
            CheckedExprKind::FunctionAddress(id, args) => {
                let args = args.iter().map(|t| self.concrete(t, src_subst)).collect();
                let prev = self.call_site.replace(expr.span);
                let mono = self.request_fn(*id, args);
                self.call_site = prev;
                CheckedExprKind::FunctionAddress(mono, vec![])
            }
            CheckedExprKind::Block(b) | CheckedExprKind::Traversal(b) => {
                CheckedExprKind::Block(self.lower_block(b, src_subst))
            }
            CheckedExprKind::Scope {
                registrar,
                deadline,
                body,
            } => {
                let registrar = registrar.map(|id| self.local(id));
                self.used_locals.extend(registrar);
                CheckedExprKind::Scope {
                    registrar,
                    deadline: deadline
                        .as_ref()
                        .map(|e| Box::new(self.lower_expr(e, src_subst))),
                    body: self.lower_block(body, src_subst),
                }
            }
            CheckedExprKind::Spawn {
                registrar,
                task,
                direct,
            } => {
                let Type::Closure(shape) = self.expression_type(task, src_subst) else {
                    unreachable!("checked task must have a concrete closure environment")
                };
                debug_assert_eq!(shape.function, *direct);
                let prev = self.call_site.replace(expr.span);
                let direct = self.request_closure(*shape);
                self.call_site = prev;
                CheckedExprKind::Spawn {
                    registrar: Box::new(self.lower_expr(registrar, src_subst)),
                    task: Box::new(self.lower_expr(task, src_subst)),
                    direct,
                }
            }
            CheckedExprKind::Tuple(items) => CheckedExprKind::Tuple(
                items
                    .iter()
                    .map(|e| self.lower_expr(e, src_subst))
                    .collect(),
            ),
            CheckedExprKind::Array(items) => CheckedExprKind::Array(
                items
                    .iter()
                    .map(|e| self.lower_expr(e, src_subst))
                    .collect(),
            ),
            CheckedExprKind::Repeat(item, len) => CheckedExprKind::Repeat(
                Box::new(self.lower_expr(item, src_subst)),
                Box::new(self.concrete(len, src_subst)),
            ),
            CheckedExprKind::Record(_, fields) => {
                let Type::Struct(mono_id, _) = &mono_ty else {
                    unreachable!("record expr must have struct type")
                };
                CheckedExprKind::Record(
                    *mono_id,
                    fields
                        .iter()
                        .map(|(i, e)| (*i, self.lower_expr(e, src_subst)))
                        .collect(),
                )
            }
            CheckedExprKind::Variant(vid, fields) => {
                let mono_vid = match vid {
                    VariantId::Enum(_, vidx) => {
                        let Type::Enum(mono_id, _) = &mono_ty else {
                            unreachable!("enum variant expr must have enum type")
                        };
                        VariantId::Enum(*mono_id, *vidx)
                    }
                    other => *other,
                };
                CheckedExprKind::Variant(
                    mono_vid,
                    fields
                        .iter()
                        .map(|(i, e)| (*i, self.lower_expr(e, src_subst)))
                        .collect(),
                )
            }
            CheckedExprKind::Project(base, proj) => CheckedExprKind::Project(
                Box::new(self.lower_expr(base, src_subst)),
                self.lower_projection(proj, src_subst),
            ),
            CheckedExprKind::Call(target, args) => {
                let expanded = self.expand_spreads(args);
                let args = expanded.as_ref();
                let mut lowered_args = self.lower_arguments(args, src_subst);
                let prev = self.call_site.replace(expr.span);
                let mono_target = match target {
                    CallTarget::Function(id, _)
                        if empty_collection(&self.src.functions[id.0], args) =>
                    {
                        lowered_args.clear();
                        CallTarget::Builtin(BuiltinOp::EmptyCollection)
                    }
                    CallTarget::Function(fn_id, call_args) => {
                        let mut concrete_args: Vec<Type> = call_args
                            .iter()
                            .map(|t| self.concrete(t, src_subst))
                            .collect();
                        if let Some((param, slot)) =
                            self.src.pack(&self.src.functions[fn_id.0].params)
                        {
                            let elements: Vec<_> = args
                                .iter()
                                .filter(|a| a.parameter == param)
                                .map(|a| self.expression_type(&a.value, src_subst))
                                .collect();
                            // Preserve evaluation order. Shift only the ABI slots
                            // for the named tail and number repeated pack inputs.
                            let mut next = param;
                            for a in &mut lowered_args {
                                if a.parameter == param {
                                    a.parameter = next;
                                    next += 1;
                                } else if a.parameter > param {
                                    a.parameter = a.parameter - 1 + elements.len();
                                }
                            }
                            concrete_args[slot] = Type::Tuple(elements);
                        }
                        let mono_fn =
                            self.request_call_instance(*fn_id, concrete_args, args, src_subst);
                        CallTarget::Function(mono_fn, Vec::new())
                    }
                    CallTarget::Callable {
                        callee,
                        acquisition,
                        signature,
                        ..
                    } => {
                        let direct = match self.expression_type(callee, src_subst) {
                            Type::Closure(shape) => Some(self.request_closure(*shape)),
                            Type::FnPointer(_) | Type::Box(_) => None,
                            _ => unreachable!("invocation needs a concrete callable"),
                        };
                        CallTarget::Callable {
                            callee: Box::new(self.lower_expr(callee, src_subst)),
                            acquisition: *acquisition,
                            signature: signature.map_types(|t| {
                                let t = self.concrete(t, src_subst);
                                self.mono_type(&t)
                            }),
                            direct,
                        }
                    }
                    CallTarget::TraitMethod {
                        trait_id,
                        method_index,
                        receiver_ty,
                        trait_args,
                        fn_args,
                    } => {
                        let concrete_recv = self.concrete(receiver_ty, src_subst);
                        let concrete_trait_args: Vec<Type> = trait_args
                            .iter()
                            .map(|t| self.concrete(t, src_subst))
                            .collect();
                        let concrete_fn_args: Vec<Type> = fn_args
                            .iter()
                            .map(|t| self.concrete(t, src_subst))
                            .collect();
                        if *method_index == 0
                            && self.src.builtins.is_search_trait(*trait_id)
                            && let Type::Closure(shape) = &concrete_recv
                        {
                            let mut types = vec![shape.fields[0].1.clone()];
                            types.extend_from_slice(&shape.type_args);
                            let mut shapes =
                                BTreeMap::from([(LocalId(1), shape.fields[1].1.clone())]);
                            if let Some(visitor) = args.iter().find(|arg| arg.parameter == 1) {
                                shapes.insert(
                                    LocalId(2),
                                    self.expression_type(&visitor.value, src_subst),
                                );
                            }
                            let id = self.request_shaped_fn(
                                shape.function,
                                types,
                                shapes,
                                BTreeMap::new(),
                            );
                            CallTarget::Builtin(BuiltinOp::TraverseAdapter(id))
                        } else if *method_index == 0
                            && stable_traversal(self.src, &concrete_recv, *trait_id)
                                .is_some_and(|tr| tr.args == concrete_trait_args)
                        {
                            let item_intent = if *trait_id == self.src.builtins.each_mut_trait {
                                ParamIntent::Mut
                            } else if *trait_id == self.src.builtins.each_take_trait {
                                ParamIntent::Take
                            } else {
                                ParamIntent::Read
                            };
                            let visitor =
                                &args.iter().find(|arg| arg.parameter == 1).unwrap().value;
                            let visit = match self.expression_type(visitor, src_subst) {
                                Type::Closure(shape) => Some(self.request_closure(*shape)),
                                Type::FnPointer(_) | Type::Box(_) => None,
                                _ => unreachable!("checked traversal callback"),
                            };
                            CallTarget::Builtin(crate::checked::BuiltinOp::Traverse {
                                intent: item_intent,
                                visit,
                            })
                        } else {
                            let mono_fn = self.resolve_trait_dispatch(
                                *trait_id,
                                *method_index,
                                &concrete_recv,
                                &concrete_trait_args,
                                &concrete_fn_args,
                                |spec, function, type_args| {
                                    spec.request_call_instance(function, type_args, args, src_subst)
                                },
                            );
                            CallTarget::Function(mono_fn, Vec::new())
                        }
                    }
                    CallTarget::DynMethod { .. } | CallTarget::Erase(_) => {
                        self.lower_erasure(target, args, src_subst)
                    }
                    CallTarget::Builtin(op) => CallTarget::Builtin(match op {
                        BuiltinOp::GpuSubmit(id, types) => {
                            let types = types.iter().map(|t| self.concrete(t, src_subst)).collect();
                            BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Submit(
                                self.request_fn(*id, types),
                            ))
                        }
                        BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Tabulate(_)) => {
                            let Type::Closure(shape) =
                                self.expression_type(&args[1].value, src_subst)
                            else {
                                unreachable!()
                            };
                            BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Tabulate(Some(
                                self.request_closure(*shape),
                            )))
                        }
                        crate::checked::BuiltinOp::Compute(op) => {
                            use crate::checked::{BuiltinOp, ComputeOp};
                            self.out.gpu.compute_runtime |= !matches!(op, ComputeOp::FromSpan);
                            let mut callback = |index: usize| match self.expression_type(
                                &args.iter().find(|a| a.parameter == index).unwrap().value,
                                src_subst,
                            ) {
                                Type::Closure(shape) => Some(self.request_closure(*shape)),
                                Type::FnPointer(_) => {
                                    self.active_compute_callbacks.get(&LocalId(index)).copied()
                                }
                                _ => unreachable!("checked compute callback"),
                            };
                            BuiltinOp::Compute(match op {
                                ComputeOp::MapToHost { .. } => {
                                    ComputeOp::MapToHost { map: callback(2) }
                                }
                                ComputeOp::MapReduce { .. } => ComputeOp::MapReduce {
                                    map: callback(2),
                                    reduce: callback(3),
                                },
                                _ => *op,
                            })
                        }
                        crate::checked::BuiltinOp::DisplayScalar(_) => {
                            let sink = self.concrete(&args[1].value.ty, src_subst);
                            let write = self.resolve_trait_dispatch(
                                self.src.builtins.text_sink_trait,
                                0,
                                &sink,
                                &[],
                                &[],
                                Self::request_fn,
                            );
                            if args.len() == 3 {
                                let receiver = self.concrete(&args[0].value.ty, src_subst);
                                self.register_debug(&receiver, &sink, Some(write));
                            }
                            crate::checked::BuiltinOp::DisplayScalar(Some(write))
                        }
                        crate::checked::BuiltinOp::WriteSink(_) => {
                            let writer = self.concrete(&Type::Param(0), src_subst);
                            let write = self.resolve_trait_dispatch(
                                self.src.builtins.write_trait,
                                0,
                                &writer,
                                &[],
                                &[],
                                Self::request_fn,
                            );
                            crate::checked::BuiltinOp::WriteSink(Some(write))
                        }
                        crate::checked::BuiltinOp::Print { .. } => {
                            let b = self.src.builtins;
                            use crate::checked::print_slot::{SINK, WRITER};
                            let sink = args
                                .iter()
                                .find_map(|a| match a.parameter {
                                    SINK => Some(self.concrete(&a.value.ty, src_subst)),
                                    WRITER => Some(Type::Struct(
                                        b.writer_sink,
                                        vec![self.concrete(&a.value.ty, src_subst)],
                                    )),
                                    _ => None,
                                })
                                .unwrap_or_else(|| Type::Struct(b.streams[1].ty, vec![]));
                            let write = self.resolve_trait_dispatch(
                                b.text_sink_trait,
                                0,
                                &sink,
                                &[],
                                &[],
                                Self::request_fn,
                            );
                            let renders = self.render_pack(
                                args.iter().filter(|arg| {
                                    crate::checked::print_slot::renders(arg.parameter)
                                }),
                                src_subst,
                                &sink,
                            );
                            crate::checked::BuiltinOp::Print {
                                sink: Some(self.mono_type(&sink)),
                                write: Some(write),
                                renders,
                            }
                        }
                        crate::checked::BuiltinOp::HashTraverse { item, intent, .. } => {
                            let visit = match self.expression_type(&args[1].value, src_subst) {
                                Type::Closure(shape) => Some(self.request_closure(*shape)),
                                Type::FnPointer(_) | Type::Box(_) => None,
                                _ => unreachable!("checked traversal callback"),
                            };
                            crate::checked::BuiltinOp::HashTraverse {
                                item: *item,
                                intent: *intent,
                                visit,
                            }
                        }
                        crate::checked::BuiltinOp::SimdPreferredWidth(_) => {
                            let elem = self.concrete(&Type::Param(0), src_subst);
                            let (_, bytes) = crate::checked::representation::scalar(&elem)
                                .expect("specialized SimdLane");
                            crate::checked::BuiltinOp::SimdPreferredWidth(Some(16 / bytes.size))
                        }
                        crate::checked::BuiltinOp::SimdChunks { mutable, .. } => {
                            let width = self.concrete(&src_subst[1], &[]).array_length();
                            crate::checked::BuiltinOp::SimdChunks {
                                mutable: *mutable,
                                width,
                            }
                        }
                        crate::checked::BuiltinOp::SimdChunksVisit { mutable, .. } => {
                            let width = self.concrete(&src_subst[1], &[]).array_length();
                            let visit = match self.expression_type(&args[1].value, src_subst) {
                                Type::Closure(shape) => Some(self.request_closure(*shape)),
                                Type::FnPointer(_) | Type::Box(_) => None,
                                _ => unreachable!("checked SIMD chunks callback"),
                            };
                            crate::checked::BuiltinOp::SimdChunksVisit {
                                mutable: *mutable,
                                width,
                                visit,
                            }
                        }
                        crate::checked::BuiltinOp::HashTableEqual(None) => {
                            let owner = self.concrete(&args[0].value.ty, src_subst);
                            let mut equal = |ty: &Type| {
                                self.resolve_trait_dispatch(
                                    self.src.builtins.equal_trait,
                                    0,
                                    ty,
                                    &[],
                                    &[],
                                    Self::request_fn,
                                )
                            };
                            let key = equal(owner.hash_table_key());
                            let value = match &owner {
                                Type::Map { value, .. } => Some(equal(value)),
                                _ => None,
                            };
                            crate::checked::BuiltinOp::HashTableEqual(Some((key, value)))
                        }
                        crate::checked::BuiltinOp::Set(op, None) => {
                            let key = self.concrete(args[0].value.ty.hash_table_key(), src_subst);
                            crate::checked::BuiltinOp::Set(*op, Some(self.map_dispatch(&key)))
                        }
                        crate::checked::BuiltinOp::SequenceReorder(op) => {
                            use crate::checked::{BuiltinOp, ReorderOp};
                            BuiltinOp::SequenceReorder(match op {
                                ReorderOp::Reverse | ReorderOp::Swap => *op,
                                ReorderOp::Sort(kind, _) => {
                                    let sequence = self.concrete(&args[0].value.ty, src_subst);
                                    let cmp = self.resolve_trait_dispatch(
                                        self.src.builtins.order_trait,
                                        0,
                                        sequence.element().unwrap(),
                                        &[],
                                        &[],
                                        Self::request_fn,
                                    );
                                    ReorderOp::Sort(*kind, Some(cmp))
                                }
                                ReorderOp::SortBy(kind, _) => {
                                    let cmp = match self.expression_type(&args[1].value, src_subst)
                                    {
                                        Type::Closure(shape) => Some(self.request_closure(*shape)),
                                        Type::FnPointer(_) | Type::Box(_) => None,
                                        _ => unreachable!("checked sort comparator"),
                                    };
                                    ReorderOp::SortBy(*kind, cmp)
                                }
                            })
                        }
                        crate::checked::BuiltinOp::Map(op, None) => {
                            let key = self.concrete(args[0].value.ty.hash_table_key(), src_subst);
                            crate::checked::BuiltinOp::Map(*op, Some(self.map_dispatch(&key)))
                        }
                        crate::checked::BuiltinOp::Raw(crate::checked::RawOp::Offset(elem)) => {
                            let concrete = self.concrete(elem, src_subst);
                            crate::checked::BuiltinOp::Raw(crate::checked::RawOp::Offset(
                                self.mono_type(&concrete),
                            ))
                        }
                        other => other.clone(),
                    }),
                };
                self.call_site = prev;
                CheckedExprKind::Call(mono_target, lowered_args)
            }
            CheckedExprKind::Unary(op, inner) => {
                CheckedExprKind::Unary(*op, Box::new(self.lower_expr(inner, src_subst)))
            }
            CheckedExprKind::Binary(op, left, right) => CheckedExprKind::Binary(
                *op,
                Box::new(self.lower_expr(left, src_subst)),
                Box::new(self.lower_expr(right, src_subst)),
            ),
            CheckedExprKind::Range {
                inclusive,
                start,
                end,
            } => CheckedExprKind::Range {
                inclusive: *inclusive,
                start: start
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
                end: end
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
            },
            CheckedExprKind::Propagate {
                value,
                failure,
                cleanup,
            } => CheckedExprKind::Propagate {
                value: Box::new(self.lower_expr(value, src_subst)),
                failure: *failure,
                cleanup: self.lower_cleanup(cleanup),
            },
            CheckedExprKind::Catch(val, arm) => CheckedExprKind::Catch(
                Box::new(self.lower_expr(val, src_subst)),
                Box::new(self.lower_arm(arm, src_subst)),
            ),
            CheckedExprKind::ReportOrReturn(value, exit) => CheckedExprKind::ReportOrReturn(
                Box::new(self.lower_expr(value, src_subst)),
                Box::new(self.lower_expr(exit, src_subst)),
            ),
            CheckedExprKind::Coalesce(l, r) => CheckedExprKind::Coalesce(
                Box::new(self.lower_expr(l, src_subst)),
                Box::new(self.lower_expr(r, src_subst)),
            ),
            CheckedExprKind::If(cond, body, otherwise, cleanup) => {
                if let CheckedCondition::Comptime(predicate) = cond.as_ref() {
                    match self.lower_comptime_if(
                        predicate,
                        body,
                        otherwise.as_deref(),
                        src_subst,
                        expr.span,
                    ) {
                        Ok(kind) => kind,
                        Err(error) => {
                            self.comptime_error = Some(error);
                            return expr.clone();
                        }
                    }
                } else {
                    CheckedExprKind::If(
                        Box::new(self.lower_condition(cond, src_subst)),
                        self.lower_block(body, src_subst),
                        otherwise
                            .as_ref()
                            .map(|e| Box::new(self.lower_expr(e, src_subst))),
                        self.lower_cleanup(cleanup),
                    )
                }
            }
            CheckedExprKind::WithProjection {
                accessor,
                type_args,
                args,
                binding,
                body,
                otherwise,
            } => {
                let binding = self.local(*binding);
                self.used_locals.insert(binding);
                let lowered_args = self.lower_arguments(args, src_subst);
                let prev = self.call_site.replace(expr.span);
                let type_args = type_args
                    .iter()
                    .map(|t| self.concrete(t, src_subst))
                    .collect();
                let accessor = self.request_call_instance(*accessor, type_args, args, src_subst);
                self.call_site = prev;
                CheckedExprKind::WithProjection {
                    accessor,
                    type_args: Vec::new(),
                    args: lowered_args,
                    binding,
                    body: self.lower_block(body, src_subst),
                    otherwise: otherwise
                        .as_ref()
                        .map(|e| Box::new(self.lower_expr(e, src_subst))),
                }
            }
            CheckedExprKind::Match(scrutinee, arms) => CheckedExprKind::Match(
                Box::new(self.lower_expr(scrutinee, src_subst)),
                arms.iter().map(|a| self.lower_arm(a, src_subst)).collect(),
            ),
            CheckedExprKind::Loop(id, head, body, cleanup)
                if matches!(head.as_ref(), CheckedLoopHead::ComptimeFor(..)) =>
            {
                let CheckedLoopHead::ComptimeFor(pattern, range) = head.as_ref() else {
                    unreachable!()
                };
                match self.lower_comptime_for(*id, pattern, range, body, cleanup, src_subst) {
                    Ok(kind) => kind,
                    Err(error) => {
                        self.comptime_error = Some(error);
                        return expr.clone();
                    }
                }
            }
            CheckedExprKind::Loop(id, head, body, cleanup) => {
                let lowered_head = match head.as_ref() {
                    CheckedLoopHead::Loop => CheckedLoopHead::Loop,
                    CheckedLoopHead::While(c) => {
                        CheckedLoopHead::While(self.lower_condition(c, src_subst))
                    }
                    CheckedLoopHead::For(p, r) => CheckedLoopHead::For(
                        self.lower_pattern(p, src_subst),
                        self.lower_expr(r, src_subst),
                    ),
                    CheckedLoopHead::ComptimeFor(..) | CheckedLoopHead::Expanded(_) => {
                        unreachable!("only checked runtime loops use this path")
                    }
                };
                CheckedExprKind::Loop(
                    *id,
                    Box::new(lowered_head),
                    self.lower_block(body, src_subst),
                    self.lower_cleanup(cleanup),
                )
            }
            CheckedExprKind::Transfer {
                exit,
                value,
                cleanup,
            } => CheckedExprKind::Transfer {
                exit: *exit,
                value: value
                    .as_ref()
                    .map(|e| Box::new(self.lower_expr(e, src_subst))),
                cleanup: self.lower_cleanup(cleanup),
            },
        };
        let loans = expr
            .loans
            .iter()
            .map(|loan| crate::checked::CheckedLoan {
                root: self.local(loan.root),
                path: loan
                    .path
                    .iter()
                    .map(|p| match p {
                        LoanProjection::Variant(VariantId::Enum(eid, vidx)) => {
                            if let Some(&mono_eid) = self.enum_map.get(&(*eid, Vec::new())) {
                                LoanProjection::Variant(VariantId::Enum(mono_eid, *vidx))
                            } else {
                                *p
                            }
                        }
                        other => *other,
                    })
                    .collect(),
                exclusive: loan.exclusive,
            })
            .collect();
        CheckedExpr {
            id: expr.id,
            span: expr.span,
            ty: mono_ty,
            origins: expr.origins.clone(),
            loans,
            acquisition: expr.acquisition,
            kind,
        }
    }

    fn render_pack<'a>(
        &mut self,
        args: impl Iterator<Item = &'a CheckedArgument>,
        subst: &[Type],
        sink: &Type,
    ) -> Vec<FnId> {
        args.map(|arg| {
            let ty = self.concrete(&arg.value.ty, subst);
            self.resolve_trait_dispatch(
                self.src.builtins.display_trait,
                0,
                &ty,
                &[],
                std::slice::from_ref(sink),
                Self::request_fn,
            )
        })
        .collect()
    }

    pub(super) fn resolve_trait_dispatch(
        &mut self,
        trait_id: TraitId,
        method_index: usize,
        concrete_recv: &Type,
        concrete_trait_args: &[Type],
        concrete_fn_args: &[Type],
        instantiate: impl FnOnce(&mut Self, FnId, Vec<Type>) -> FnId,
    ) -> FnId {
        let empty = GenericParams::default();
        let tr = &self.src.traits[trait_id.0];
        let method = &tr.methods[method_index];

        // 1. Check explicit CheckedImpl blocks in `self.src.impls`.
        if let Some((impl_id, impl_subst)) = find_matching_impl(
            self.src,
            &empty,
            trait_id,
            concrete_recv,
            concrete_trait_args,
        ) {
            let imp = &self.src.impls[impl_id.0];
            if let Some((_, fn_id)) = imp.methods.iter().find(|(n, _)| *n == method.name) {
                let mut full_subst = impl_subst;
                full_subst.extend(concrete_fn_args.iter().cloned());
                return instantiate(self, *fn_id, full_subst);
            }
            if let Some(default_fn) = method.default_function() {
                let mut full_subst = vec![concrete_recv.clone()];
                full_subst.extend(concrete_trait_args.iter().cloned());
                full_subst.extend(concrete_fn_args.iter().cloned());
                return instantiate(self, default_fn, full_subst);
            }
            unreachable!("checked impl missing required method {}", method.name);
        }

        if let Some(default_fn) = method.default_function()
            && ((self.src.builtins.is_search_trait(trait_id)
                && matches!(concrete_recv, Type::Closure(_)))
                || stable_traversal(self.src, concrete_recv, trait_id)
                    .is_some_and(|tr| tr.args == concrete_trait_args))
        {
            let mut full_subst = vec![concrete_recv.clone()];
            full_subst.extend_from_slice(concrete_trait_args);
            full_subst.extend_from_slice(concrete_fn_args);
            return instantiate(self, default_fn, full_subst);
        }

        // 2. Built-in / `@derive` implementations of Equal, Order, Clone.
        let b = self.src.builtins;
        if trait_id == b.partial_order_trait || b.operator(trait_id).is_some() {
            return self.builtin_operator(trait_id, concrete_recv);
        }
        if trait_id == b.equal_trait && method_index == 0 {
            return self.request_derive_eq(concrete_recv);
        }
        if trait_id == b.order_trait && method_index == 0 {
            return self.request_derive_cmp(concrete_recv);
        }
        if trait_id == b.clone_trait && method_index == 0 {
            return self.request_derive_clone(concrete_recv);
        }
        if trait_id == b.hash_trait && method_index == 0 {
            return self.request_derive_hash(concrete_recv, &concrete_fn_args[0]);
        }
        if trait_id == b.hasher_trait && *concrete_recv == Type::NativeHasher {
            return self.request_native_hasher_write();
        }

        unreachable!(
            "checked trait method {}.{} has no concrete impl for {:?}",
            tr.name, method.name, concrete_recv
        );
    }
}
