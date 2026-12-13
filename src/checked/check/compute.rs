//! The portable compute surface. Tensor owns a private List; no backend or caller
//! can substitute a borrowed span for that owner.
use super::*;

pub(super) struct Callback {
    pub function: FnId,
    pub preparation_calls: BTreeSet<FnId>,
    span: Span,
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
        mode: CallableMode::Serial,
        params: params
            .into_iter()
            .map(|ty| (ParamIntent::Read, ty))
            .collect(),
        result,
    }))
}

impl Checker<'_> {
    pub(super) fn register_compute(&mut self) {
        use ComputeOp::*;
        use ParamIntent::{Read, Take};
        let b = self.checked.builtins;
        let binder = |name: &str, copy: bool| GenericParam {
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
            predicates: vec![],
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
            vec![("input", Read, span_of(t.clone()))],
            tensor_ty.clone(),
            err(),
            vec![],
            BuiltinOp::Compute(FromSpan),
        );
        let accelerators = self.register_intrinsic(
            "accelerators",
            None,
            0,
            generic(vec![]),
            vec![],
            list(target_ty.clone()),
            None,
            vec![],
            BuiltinOp::Compute(Accelerators),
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
                ("input", Read, span_of(Type::U8)),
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
            accelerators,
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

    pub(super) fn resolve_compute(&self, name: &str) -> Option<Declaration> {
        let b = self.checked.builtins.compute;
        Some(match name {
            "Index" => Declaration::Index,
            "DeviceSpan" | "DeviceMutSpan" | "Tile" => return self.resolve_gpu(name),
            "Tensor" => Declaration::Struct(b.tensor),
            "Target" => Declaration::Enum(b.target),
            "GpuTarget" => Declaration::Struct(b.gpu_target),
            "TensorTarget" => Declaration::Struct(b.tensor_target),
            "ReducePolicy" => Declaration::Enum(b.policy),
            "Error" => Declaration::Enum(b.error),
            "accelerators" => Declaration::Function(b.accelerators),
            "map_reduce" => Declaration::Function(b.map_reduce),
            "map_to_host" => Declaration::Function(b.map_to_host),
            "histogram_u8" => Declaration::Function(b.histogram),
            _ => return None,
        })
    }

    pub(super) fn check_compute_call(
        &mut self,
        id: FnId,
        types: &[Type],
        args: &[CheckedArgument],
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
            let value = arg(index);
            let (function, preparation_calls) = portable::callback(&self.checked, env, value)?;
            self.compute_callbacks.push(Callback {
                function,
                preparation_calls,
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
) -> Result<()> {
    for callback in callbacks.iter().filter(|c| c.wrapping) {
        if !wrapping_reducer(program, callback.function) {
            return Err(invalid(
                callback.span,
                "WrappingSum requires a reducer that adds its two arguments with wrapping_add",
            ));
        }
    }
    Ok(())
}

fn wrapping_reducer(program: &CheckedProgram, mut id: FnId) -> bool {
    // Inspect checked operations, not the reducer's spelling. Only elide a
    // reducer when its entire effect is addition of exactly its two inputs.
    loop {
        let f = &program.functions[id.0];
        let [left, right] = f.params.as_slice() else {
            return false;
        };
        let mut block = &f.body;
        let value = loop {
            let value: &CheckedExpr = match (block.statements.as_slice(), block.tail.as_deref()) {
                ([], Some(value)) => value,
                ([CheckedStmt::Expression(value)], None) => value,
                _ => return false,
            };
            match &value.kind {
                CheckedExprKind::Block(nested) => block = nested,
                CheckedExprKind::Transfer {
                    exit: Exit::Return,
                    value: Some(value),
                    ..
                } => break value.as_ref(),
                _ => break value,
            }
        };
        let CheckedExprKind::Call(target, args) = &value.kind else {
            return false;
        };
        let [a, b] = args.as_slice() else {
            return false;
        };
        let is = |a: &CheckedArgument, p: &CheckedParam| {
            a.value
                .place()
                .is_some_and(|place| place.root == p.local && place.projections.is_empty())
        };
        if !(is(a, left) && is(b, right) || is(a, right) && is(b, left)) {
            return false;
        }
        match target {
            CallTarget::Builtin(BuiltinOp::Integer(IntegerOp::WrappingAdd)) => return true,
            CallTarget::Function(callee, _) => id = *callee,
            _ => return false,
        }
    }
}
