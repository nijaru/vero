//! The portable compute surface. Tensor owns a private List; no backend or caller
//! can substitute a borrowed span for that owner.
use super::*;

#[derive(Clone)]
pub(super) struct Callback {
    pub function: FnId,
    pub preparation_calls: BTreeSet<FnId>,
    pub preparation: capabilities::Preparation,
    pub span: Span,
    wrapping: bool,
}

fn list(elem: Type) -> Type {
    Type::List(Box::new(elem))
}

fn span_of(elem: Type) -> Type {
    Type::Span(Box::new(elem))
}

fn callback(params: Vec<Type>, result: Type) -> Type {
    Type::Callable(Box::new(CallableSignature {
        effects: CallableEffects::default(),
        abi: CallableAbi::Native,
        owned: false,
        send: false,
        share: false,
        mode: CallableMode::Serial,
        params: params
            .into_iter()
            .map(|ty| (ParamIntent::Read, ty))
            .collect(),
        result,
    }))
}

pub(super) const MEMBERS: &[super::Intrinsic] = {
    use Declaration::*;
    &[
        ("Index", |_| Index),
        ("Tensor", |b| Struct(b.compute.tensor)),
        ("Target", |b| Enum(b.compute.target)),
        ("GpuTarget", |b| Struct(b.compute.gpu_target)),
        ("TensorTarget", |b| Struct(b.compute.tensor_target)),
        ("ReducePolicy", |b| Enum(b.compute.policy)),
        ("Error", |b| Enum(b.compute.error)),
        ("accelerator", |b| Function(b.compute.accelerator)),
        ("map_reduce", |b| Function(b.compute.map_reduce)),
        ("map_to_host", |b| Function(b.compute.map_to_host)),
        ("histogram_u8", |b| Function(b.compute.histogram)),
    ]
};

pub(super) const SHARED_NAMES: &[&str] = &["DeviceSpan", "DeviceMutSpan", "Tile"];

impl Checker<'_> {
    pub(super) fn register_compute(&mut self) {
        use ComputeOp::*;
        use ParamIntent::{Read, Take};
        let b = self.checked.builtins;
        let binder = |name: &str, copy: bool| GenericParam {
            callable: None,
            name: name.into(),
            bounds: [Some(b.transfer_trait), copy.then_some(b.copy_trait)]
                .into_iter()
                .flatten()
                .map(io::trait_ref)
                .collect(),
            implicit: false,
            const_ty: None,
            default: None,
        };
        let generic = |params| GenericParams {
            params,
            ..Default::default()
        };
        let t = Type::Param(0);
        let u = Type::Param(1);
        let tensor = self.compute_struct(
            "Tensor",
            generic(vec![binder("T", false)]),
            "storage",
            list(t.clone()),
        );
        // No public constructor: these selectors can only come from discovery.
        let gpu_target = self.compute_struct("GpuTarget", generic(vec![]), "selector", Type::U64);
        let tensor_target =
            self.compute_struct("TensorTarget", generic(vec![]), "selector", Type::U64);
        let target = self.register_sync_enum("Target", &["Cpu", "Gpu", "Tensor"]);
        let variants = &mut self.checked.enums[target.0].variants;
        variants[1].payload = VariantPayload::Tuple(vec![Type::Struct(gpu_target, vec![])]);
        variants[2].payload = VariantPayload::Tuple(vec![Type::Struct(tensor_target, vec![])]);
        let policy = self.register_sync_enum("ReducePolicy", &["FixedTree", "WrappingSum"]);
        let error = self.register_sync_enum("Error", &["Allocation", "Unavailable", "Execution"]);
        let target_ty = Type::Enum(target, vec![]);
        let err = || Some(Type::Enum(error, vec![]));
        let tensor_ty = Type::Struct(tensor, vec![t.clone()]);
        self.register_intrinsic(
            "from_span",
            Some(tensor_ty.clone()),
            1,
            generic(vec![binder("T", true)]),
            vec![("input", ParamIntent::RangeRead, span_of(t.clone()))],
            tensor_ty.clone(),
            err(),
            vec![],
            BuiltinOp::Compute(FromSpan),
        );
        let accelerator = self.register_intrinsic(
            "accelerator",
            None,
            0,
            generic(vec![]),
            vec![],
            Type::Option(Box::new(target_ty.clone())),
            None,
            vec![],
            BuiltinOp::Compute(Accelerator),
        );
        let mut mapping = vec![
            ("target", Read, target_ty.clone()),
            ("input", Read, tensor_ty),
            ("map", Read, callback(vec![t], u.clone())),
        ];
        let map_generics = generic(vec![binder("T", false), binder("U", false)]);
        let map_to_host = self.register_intrinsic(
            "map_to_host",
            None,
            0,
            map_generics.clone(),
            mapping.clone(),
            list(u.clone()),
            err(),
            vec![],
            BuiltinOp::Compute(MapToHost { map: None }),
        );
        mapping.extend([
            (
                "reduce",
                Read,
                callback(vec![u.clone(), u.clone()], u.clone()),
            ),
            ("seed", Take, u.clone()),
            ("policy", Read, Type::Enum(policy, vec![])),
        ]);
        let map_reduce = self.register_intrinsic(
            "map_reduce",
            None,
            0,
            map_generics,
            mapping,
            u,
            err(),
            vec![],
            BuiltinOp::Compute(MapReduce {
                map: None,
                reduce: None,
            }),
        );
        let histogram = self.register_intrinsic(
            "histogram_u8",
            None,
            0,
            generic(vec![]),
            vec![
                ("target", Read, target_ty),
                ("input", ParamIntent::RangeRead, span_of(Type::U8)),
            ],
            Type::Array {
                elem: Box::new(Type::U64),
                len: Box::new(Type::const_integer(256)),
            },
            err(),
            vec![],
            BuiltinOp::Compute(HistogramU8),
        );
        self.checked.builtins.compute = ComputeBuiltins {
            tensor,
            gpu_target,
            tensor_target,
            target,
            policy,
            error,
            accelerator,
            map_reduce,
            map_to_host,
            histogram,
        };
    }

    fn compute_struct(
        &mut self,
        name: &str,
        generics: GenericParams,
        field: &str,
        ty: Type,
    ) -> StructId {
        let id = StructId(self.checked.structs.len());
        let span = builtin_span();
        let selector = generics.params.is_empty();
        self.checked.structs.push(CheckedStruct {
            name: name.into(),
            is_pub: true,
            is_view: false,
            repr_c: false,
            is_hash: false,
            is_copy: selector,
            is_clone: selector,
            is_equal: selector,
            is_order: false,
            is_debug: selector,
            generics,
            regions: vec![],
            fields: vec![CheckedField {
                name: field.into(),
                is_pub: false,
                ty,
                span,
            }],
            span,
        });
        id
    }

    pub(super) fn check_compute_call(
        &mut self,
        id: FnId,
        types: &[Type],
        args: &mut [CheckedArgument],
        env: &GenericParams,
    ) -> Result<()> {
        let b = self.checked.builtins.compute;
        if id != b.map_reduce && id != b.map_to_host {
            return Ok(());
        }
        let arg = |n| &args.iter().find(|a| a.parameter == n).unwrap().value;
        let mut wrapping = false;
        if id == b.map_reduce {
            // A policy not proven to be FixedTree may select WrappingSum.
            wrapping = !matches!(arg(5).kind,
                CheckedExprKind::Variant(VariantId::Enum(e, ComputeOp::FIXED_TREE), _) if e == b.policy);
            if wrapping && types[1].integer_bounds().is_none() {
                return Err(invalid(
                    arg(5).span,
                    "WrappingSum requires a fixed-width integer accumulator",
                ));
            }
        }
        for index in 2..if id == b.map_reduce { 4 } else { 3 } {
            let value = &mut args
                .iter_mut()
                .find(|a| a.parameter == index)
                .unwrap()
                .value;
            let (function, preparation_calls) =
                restrictions::portable_callback(&self.checked, env, value)?;
            self.compute_callbacks.push(Callback {
                function,
                preparation_calls,
                preparation: capabilities::Preparation::new(value, env),
                span: value.span,
                wrapping: index == 3 && wrapping,
            });
        }
        Ok(())
    }
}

pub(super) fn check_wrapping_reducers(
    program: &CheckedProgram,
    callbacks: &[Callback],
) -> Result<BTreeSet<FnId>> {
    let mut reducers = BTreeSet::new();
    for callback in callbacks.iter().filter(|c| c.wrapping) {
        if !wrapping_reducer(program, callback.function, &mut reducers) {
            return Err(invalid(
                callback.span,
                "WrappingSum requires a reducer that adds its two arguments with wrapping_add",
            ));
        }
    }
    Ok(reducers)
}

fn wrapping_reducer(program: &CheckedProgram, mut id: FnId, reducers: &mut BTreeSet<FnId>) -> bool {
    use crate::mir::{InstKind as I, MirBuiltinOp, MirCallTarget, Terminator};
    // Elision must preserve the entire computation, not just the last call.
    let mut seen = BTreeSet::new();
    while seen.insert(id) {
        reducers.insert(id);
        let Some(body) = program.mir.functions.get(&id) else {
            return false;
        };
        let b = &body.0;
        if b.param_count != 2 || !b.semantics.provenance.defers.is_empty() {
            return false;
        }
        let mut result = None;
        let mut bb = b.entry;
        let mut inputs = 0;
        let mut visited = BTreeSet::new();
        let c = loop {
            if !visited.insert(bb) {
                return false;
            }
            let block = &b.blocks[bb];
            for inst in &block.instructions {
                match inst.kind {
                    I::Acquire(_) | I::AddressOf(_) => inputs += 1,
                    I::Effect(ref op) if op.analysis_only() => (),
                    I::Call(c) if result.is_none() => result = Some((inst.result, c)),
                    _ => return false,
                }
            }
            match &block.terminator {
                Terminator::Goto(edge) if edge.arguments.is_empty() => bb = edge.target,
                Terminator::Return(Some(v)) if inputs == 2 => {
                    let Some((Some(r), c)) = result else {
                        return false;
                    };
                    if r != *v {
                        return false;
                    }
                    break c;
                }
                _ => return false,
            }
        };
        let call = &b.semantics.calls[c];
        let [a, b_arg] = &*call.args else {
            return false;
        };
        let param = |arg: &crate::mir::CallArg| {
            let place = b.operand_place(arg.value)?;
            if !place.projections.is_empty() {
                return None;
            }
            match b.locals[place.root].kind {
                crate::mir::LocalKind::Param { index, .. } => Some(index),
                _ => None,
            }
        };
        if !matches!(
            (param(a), param(b_arg)),
            (Some(0), Some(1)) | (Some(1), Some(0))
        ) {
            return false;
        }
        match call.target {
            MirCallTarget::Builtin(MirBuiltinOp::Checked(BuiltinOp::Integer(
                IntegerOp::WrappingAdd,
            ))) => return true,
            MirCallTarget::Function { id: callee, .. } => id = callee,
            _ => return false,
        }
    }
    false
}
