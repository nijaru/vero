use super::*;
use crate::mir::CallArg;

impl Specializer<'_> {
    pub(super) fn request_closure(&mut self, shape: crate::checked::ClosureShape) -> FnId {
        let key = self.closure_instance(shape);
        self.request_instance(key)
    }

    pub(super) fn closure_instance(&self, shape: crate::checked::ClosureShape) -> FunctionInstance {
        let f = &self.src.functions[shape.function.0];
        let shapes = shape
            .fields
            .iter()
            .zip(&f.params)
            .filter(|(_, param)| matches!(param.ty, Type::Callable(_) | Type::Closure(_)))
            .map(|((_, ty), param)| (param.local, ty.clone()))
            .collect();
        FunctionInstance {
            function: shape.function,
            type_args: shape.type_args,
            shapes,
            compute_callbacks: BTreeMap::new(),
        }
    }

    fn render_pack<'a>(&mut self, args: impl Iterator<Item = &'a Type>, sink: &Type) -> Vec<FnId> {
        args.map(|ty| {
            self.resolve_trait_dispatch(
                self.src.builtins.display_trait,
                0,
                ty,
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

        // A matching impl takes precedence over synthesized helpers, even
        // when it inherits the trait's default method.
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
            if let Some(default_fn) = method.default_body {
                let mut full_subst = vec![concrete_recv.clone()];
                full_subst.extend(concrete_trait_args.iter().cloned());
                full_subst.extend(concrete_fn_args.iter().cloned());
                return instantiate(self, default_fn, full_subst);
            }
            unreachable!("checked impl missing required method {}", method.name);
        }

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
    pub(super) fn builtin(
        &mut self,
        op: &BuiltinOp,
        args: &[CallArg],
        types: &[Type],
        src_subst: &[Type],
    ) -> Result<BuiltinOp> {
        let span = self.call_site.unwrap_or_else(|| self.src.const_span());
        Ok(match op {
            BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Tabulate(_)) => {
                let Type::Closure(shape) = types[1].clone() else {
                    unreachable!()
                };
                BuiltinOp::Gpu(crate::checked::gpu::GpuOp::Tabulate(Some(
                    self.request_closure(*shape),
                )))
            }
            crate::checked::BuiltinOp::Compute(op) => {
                use crate::checked::{BuiltinOp, ComputeOp};
                self.out.gpu.compute_runtime |= !matches!(op, ComputeOp::FromSpan);
                let mut callback = |index: usize| match types
                    [args.iter().position(|a| a.parameter == index).unwrap()]
                .clone()
                {
                    Type::Closure(shape) => Some(self.request_closure(*shape)),
                    Type::FnPointer(_) => {
                        self.active_compute_callbacks.get(&LocalId(index)).copied()
                    }
                    _ => unreachable!("checked compute callback"),
                };
                BuiltinOp::Compute(match op {
                    ComputeOp::MapToHost { .. } => ComputeOp::MapToHost { map: callback(2) },
                    ComputeOp::MapReduce { .. } => ComputeOp::MapReduce {
                        map: callback(2),
                        reduce: callback(3),
                    },
                    _ => *op,
                })
            }
            crate::checked::BuiltinOp::DisplayScalar(_) => {
                let sink = types[1].clone();
                let write = self.resolve_trait_dispatch(
                    self.src.builtins.text_sink_trait,
                    0,
                    &sink,
                    &[],
                    &[],
                    Self::request_fn,
                );
                if args.len() == 3 {
                    let receiver = types[0].clone();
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
                    .zip(types)
                    .find_map(|(a, t)| match a.parameter {
                        SINK => Some(t.clone()),
                        WRITER => Some(Type::Struct(b.writer_sink, vec![t.clone()])),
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
                    args.iter().zip(types).filter_map(|(arg, t)| {
                        crate::checked::print_slot::renders(arg.parameter).then_some(t)
                    }),
                    &sink,
                );
                crate::checked::BuiltinOp::Print {
                    sink: Some(self.mono_type(&sink)),
                    write: Some(write),
                    renders,
                }
            }
            BuiltinOp::Traverse { intent, .. } => {
                let Type::Closure(shape) = types[1].clone() else {
                    unreachable!()
                };
                BuiltinOp::Traverse {
                    intent: *intent,
                    visit: Some(self.request_closure(*shape)),
                }
            }
            crate::checked::BuiltinOp::HashTraverse { item, intent, .. } => {
                let visit = match types[1].clone() {
                    Type::Closure(shape) => Some(self.request_closure(*shape)),
                    Type::Callable(_) | Type::FnPointer(_) | Type::Box(_) => None,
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
                let (_, bytes) =
                    crate::checked::representation::scalar(&elem).expect("specialized SimdLane");
                crate::checked::BuiltinOp::SimdPreferredWidth(Some(16 / bytes.size))
            }
            crate::checked::BuiltinOp::SimdChunks { mutable, .. } => {
                let width = self.repeat_length(&self.concrete(&src_subst[1], &[]), span)?;
                crate::checked::BuiltinOp::SimdChunks {
                    mutable: *mutable,
                    width,
                }
            }
            crate::checked::BuiltinOp::SimdChunksVisit { mutable, .. } => {
                let Type::Struct(_, element_args) = &types[0] else {
                    unreachable!()
                };
                let width = self.repeat_length(&element_args[1], span)?;
                let visit = match types[1].clone() {
                    Type::Closure(shape) => Some(self.request_closure(*shape)),
                    Type::Callable(_) | Type::FnPointer(_) | Type::Box(_) => None,
                    _ => unreachable!("checked SIMD chunks callback"),
                };
                crate::checked::BuiltinOp::SimdChunksVisit {
                    mutable: *mutable,
                    width,
                    visit,
                }
            }
            crate::checked::BuiltinOp::HashTableEqual(None) => {
                let owner = types[0].clone();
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
                let key = types[0].hash_table_key().clone();
                crate::checked::BuiltinOp::Set(*op, Some(self.map_dispatch(&key)))
            }
            crate::checked::BuiltinOp::SequenceReorder(op) => {
                use crate::checked::{BuiltinOp, ReorderOp};
                BuiltinOp::SequenceReorder(match op {
                    ReorderOp::Reverse | ReorderOp::Swap => *op,
                    ReorderOp::Sort(kind, _) => {
                        let sequence = types[0].clone();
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
                        let cmp = match types[1].clone() {
                            Type::Closure(shape) => Some(self.request_closure(*shape)),
                            Type::Callable(_) | Type::FnPointer(_) | Type::Box(_) => None,
                            _ => unreachable!("checked sort comparator"),
                        };
                        ReorderOp::SortBy(*kind, cmp)
                    }
                })
            }
            crate::checked::BuiltinOp::Map(op, None) => {
                let key = types[0].hash_table_key().clone();
                crate::checked::BuiltinOp::Map(*op, Some(self.map_dispatch(&key)))
            }
            crate::checked::BuiltinOp::Raw(crate::checked::RawOp::Offset(elem)) => {
                let concrete = self.concrete(elem, src_subst);
                crate::checked::BuiltinOp::Raw(crate::checked::RawOp::Offset(
                    self.mono_type(&concrete),
                ))
            }
            other => other.clone(),
        })
    }
}
