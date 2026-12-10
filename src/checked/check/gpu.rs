//! GPU standard declarations and checked kernel interfaces.
use super::super::gpu::{Admission, GpuOp, GpuType, Kernel};
use super::*;

impl Checker<'_> {
    fn gpu_struct(
        &mut self,
        kind: GpuType,
        name: &str,
        generics: GenericParams,
        fields: Vec<(&str, Type)>,
        copy: bool,
        view: bool,
    ) -> StructId {
        let id = StructId(self.checked.structs.len());
        let span = builtin_span();
        self.checked.gpu.types.insert(id, (kind, vec![]));
        self.checked.structs.push(CheckedStruct {
            name: name.into(),
            is_pub: true,
            is_view: view,
            repr_c: false,
            is_copy: copy,
            is_clone: false,
            is_equal: false,
            is_hash: false,
            is_order: false,
            is_debug: false,
            generics,
            regions: vec![],
            span,
            fields: fields
                .into_iter()
                .map(|(name, ty)| CheckedField {
                    name: name.into(),
                    ty,
                    is_pub: false,
                    span,
                })
                .collect(),
        });
        id
    }

    pub(super) fn register_gpu(&mut self) {
        use GpuOp as O;
        use GpuType as K;
        use ParamIntent::{Mut, Read, Take};
        let b = self.checked.builtins;
        let param = |name: &str, bounds: &[TraitId], constant: bool| GenericParam {
            name: name.into(),
            bounds: bounds.iter().copied().map(io::trait_ref).collect(),
            const_ty: constant.then_some(Type::Int),
            implicit: false,
            default: None,
        };
        let generic = |params| GenericParams {
            params,
            predicates: vec![],
        };
        let empty = generic(vec![]);
        let t = Type::Param(0);
        let element = param("T", &[b.transfer_trait], false);
        let elements = generic(vec![element.clone()]);
        let r = param("R", &[], true);
        let c = param("C", &[], true);
        let shape = generic(vec![r.clone(), c.clone()]);
        let tiled = generic(vec![element.clone(), r, c.clone()]);
        let rc = || {
            shape
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| p.argument(i))
                .collect::<Vec<_>>()
        };
        let pair = Type::Tuple(vec![Type::Int, Type::Int]);
        let address = Type::CaptureAddress;
        let descriptor = || vec![("resource", address.clone()), ("length", Type::Int)];
        let device = self.gpu_struct(
            K::Device,
            "Device",
            empty.clone(),
            vec![("resource", address.clone())],
            false,
            false,
        );
        let buffer = self.gpu_struct(
            K::Buffer,
            "DeviceBuffer",
            elements.clone(),
            descriptor(),
            false,
            false,
        );
        let span = self.gpu_struct(
            K::Span,
            "DeviceSpan",
            elements.clone(),
            descriptor(),
            true,
            true,
        );
        let mut_span = self.gpu_struct(
            K::MutSpan,
            "DeviceMutSpan",
            elements.clone(),
            descriptor(),
            false,
            true,
        );
        let completion = self.gpu_struct(
            K::Completion,
            "Completion",
            generic(vec![param("R", &[], false)]),
            vec![("resource", address.clone())],
            false,
            true,
        );
        let launch = self.gpu_struct(
            K::Launch,
            "Launch",
            shape.clone(),
            vec![("groups", pair.clone())],
            true,
            false,
        );
        let grid = self.gpu_struct(
            K::Grid,
            "Grid",
            shape.clone(),
            vec![("groups", pair.clone())],
            true,
            false,
        );
        let block = self.gpu_struct(
            K::Block,
            "Block",
            shape.clone(),
            vec![("execution", address.clone())],
            true,
            false,
        );
        self.gpu_struct(
            K::Tile,
            "Tile",
            tiled.clone(),
            vec![("scratch", address.clone())],
            true,
            true,
        );
        self.gpu_struct(
            K::TileRow,
            "TileRow",
            generic(vec![element.clone(), c]),
            vec![("scratch", address.clone())],
            true,
            true,
        );
        self.gpu_struct(
            K::Partition,
            "DevicePartition",
            elements.clone(),
            descriptor(),
            false,
            true,
        );
        let err = self.register_sync_enum(
            "Error",
            &["Unavailable", "Allocation", "Admission", "Execution"],
        );
        let failure = Some(Type::Enum(err, vec![]));
        let device = Type::Struct(device, vec![]);
        let buffer = Type::Struct(buffer, vec![t.clone()]);
        let span = Type::Struct(span, vec![t.clone()]);
        let mut_span = Type::Struct(mut_span, vec![t.clone()]);
        let done = Type::Struct(completion, vec![Type::Void]);
        let host = Type::Span(Box::new(t.clone()));
        let host_mut = Type::MutSpan(Box::new(t.clone()));
        let transfer_copy = generic(vec![param("T", &[b.transfer_trait, b.copy_trait], false)]);
        let grid = Type::Struct(grid, rc());
        let block = Type::Struct(block, rc());
        self.register_intrinsic(
            "open",
            Some(device.clone()),
            0,
            empty.clone(),
            vec![],
            device.clone(),
            failure.clone(),
            vec![],
            BuiltinOp::Gpu(O::Open),
        );
        let mut method = |name,
                          recv: Type,
                          intent,
                          count,
                          generics,
                          mut args: Vec<(&str, ParamIntent, Type)>,
                          ret,
                          err,
                          from,
                          op| {
            args.insert(0, ("self", intent, recv.clone()));
            self.register_intrinsic(
                name,
                Some(recv),
                count,
                generics,
                args,
                ret,
                err,
                from,
                BuiltinOp::Gpu(op),
            );
        };
        method(
            "upload",
            device.clone(),
            Read,
            0,
            transfer_copy.clone(),
            vec![("input", Read, host)],
            buffer.clone(),
            failure.clone(),
            vec![],
            O::Upload,
        );
        method(
            "allocate_zeroed",
            device.clone(),
            Read,
            0,
            generic(vec![param("T", &[b.zeroable_trait], false)]),
            vec![("n", Read, Type::Int)],
            buffer.clone(),
            failure.clone(),
            vec![],
            O::Zeroed,
        );
        method(
            "allocate_filled",
            device.clone(),
            Read,
            0,
            transfer_copy.clone(),
            vec![("n", Read, Type::Int), ("val", Read, t.clone())],
            buffer.clone(),
            failure.clone(),
            vec![],
            O::Filled,
        );
        method(
            "download_async",
            device,
            Read,
            0,
            transfer_copy,
            vec![("src", Read, span.clone()), ("dst", Mut, host_mut)],
            done,
            failure.clone(),
            vec![DependencySource::broad(1), DependencySource::broad(2)],
            O::Download,
        );
        method(
            "wait",
            Type::Struct(completion, vec![t.clone()]),
            Take,
            1,
            generic(vec![param("R", &[], false)]),
            vec![],
            t.clone(),
            failure.clone(),
            vec![],
            O::Wait,
        );
        method(
            "span",
            buffer.clone(),
            Read,
            1,
            elements.clone(),
            vec![],
            span.clone(),
            None,
            vec![DependencySource::broad(0)],
            O::Span,
        );
        method(
            "span_mut",
            buffer.clone(),
            Mut,
            1,
            elements.clone(),
            vec![],
            mut_span.clone(),
            None,
            vec![DependencySource::broad(0)],
            O::SpanMut,
        );
        method(
            "as_span",
            mut_span.clone(),
            Read,
            1,
            elements.clone(),
            vec![],
            span.clone(),
            None,
            vec![DependencySource::broad(0)],
            O::AsSpan,
        );
        for recv in [span.clone(), mut_span.clone(), buffer] {
            method(
                "len",
                recv,
                Read,
                1,
                elements.clone(),
                vec![],
                Type::Int,
                None,
                vec![],
                O::Len,
            );
        }
        let widths = generic(vec![
            param("T", &[b.transfer_trait, b.simd_lane_trait], false),
            param("N", &[b.simd_width_trait], true),
        ]);
        let width = Box::new(widths.params[1].argument(1));
        let mask = Type::Mask(width.clone());
        let simd = Type::Simd(Box::new(t), width);
        method(
            "masked_load",
            span,
            Read,
            1,
            widths.clone(),
            vec![
                ("base", Read, Type::Int),
                ("mask", Read, mask.clone()),
                ("fallback", Read, simd.clone()),
            ],
            simd.clone(),
            None,
            vec![],
            O::MaskedLoad,
        );
        method(
            "masked_store",
            mut_span,
            Mut,
            1,
            widths,
            vec![
                ("base", Read, Type::Int),
                ("mask", Read, mask),
                ("value", Read, simd),
            ],
            Type::Void,
            None,
            vec![],
            O::MaskedStore,
        );
        method(
            "groups",
            grid.clone(),
            Read,
            2,
            shape.clone(),
            vec![],
            pair.clone(),
            None,
            vec![],
            O::Groups,
        );
        method(
            "block",
            grid,
            Read,
            2,
            shape.clone(),
            vec![],
            block.clone(),
            None,
            vec![],
            O::Block,
        );
        method(
            "index",
            block.clone(),
            Read,
            2,
            shape.clone(),
            vec![],
            pair.clone(),
            None,
            vec![],
            O::Index,
        );
        let [r, c]: [Type; 2] = rc().try_into().unwrap();
        method(
            "lane",
            block.clone(),
            Read,
            2,
            shape.clone(),
            vec![],
            Type::Tuple(vec![Type::Index(Box::new(c)), Type::Index(Box::new(r))]),
            None,
            vec![],
            O::Lane,
        );
        method(
            "sync",
            block,
            Read,
            2,
            shape.clone(),
            vec![],
            Type::Void,
            None,
            vec![],
            O::Sync,
        );
        self.register_intrinsic(
            "linear",
            None,
            0,
            empty,
            vec![("n", Read, Type::Int)],
            Type::Struct(launch, vec![Type::const_integer(1); 2]),
            None,
            vec![],
            BuiltinOp::Gpu(O::Linear),
        );
        self.register_intrinsic(
            "tiled",
            None,
            0,
            shape.clone(),
            vec![("groups", Read, pair)],
            Type::Struct(launch, rc()),
            None,
            vec![],
            BuiltinOp::Gpu(O::Tiled),
        );
    }

    pub(super) fn resolve_gpu(&self, name: &str) -> Option<Declaration> {
        if name == "Error" {
            return self
                .checked
                .functions
                .iter()
                .find(|f| intrinsic(f) == Some(GpuOp::Open))
                .and_then(|f| match f.result_header_err {
                    Some(Type::Enum(id, _)) => Some(Declaration::Enum(id)),
                    _ => None,
                });
        }
        self.checked
            .gpu
            .types
            .keys()
            .find(|id| {
                self.checked.structs[id.0].name == name
                    && !matches!(
                        self.checked.gpu.types[id].0,
                        GpuType::TileRow | GpuType::Partition
                    )
            })
            .copied()
            .map(Declaration::Struct)
            .or_else(|| {
                self.checked
                    .functions
                    .iter()
                    .enumerate()
                    .find(|(_, f)| {
                        f.name == name
                            && matches!(
                                intrinsic(f),
                                Some(GpuOp::Open | GpuOp::Linear | GpuOp::Tiled)
                            )
                    })
                    .map(|(i, _)| Declaration::Function(FnId(i)))
            })
    }

    pub(super) fn gpu_header(&mut self, id: FnId, profile: &str) -> Result<()> {
        let f = &self.checked.functions[id.0];
        if profile != "gpu"
            || f.inherent_on.is_some()
            || f.return_ty != Type::Void
            || f.result_header_err.is_some()
        {
            return Err(invalid(
                f.span,
                "expected a kernel[gpu] function returning void",
            ));
        }
        let Some(first) = f.params.first().filter(|p| p.intent == ParamIntent::Read) else {
            return Err(invalid(
                f.span,
                "GPU kernel needs a Grid[R, C] first parameter",
            ));
        };
        let Some((GpuType::Grid, [r, c])) = self.checked.gpu.descriptor(&first.ty) else {
            return Err(invalid(
                first.span,
                "GPU kernel needs a Grid[R, C] first parameter",
            ));
        };
        for dim in [r, c] {
            if !matches!(dim, Type::Const(value) if value.ty == Type::Int && matches!(value.kind, ConstExprKind::Param(_)))
            {
                dimension(dim, first.span)?;
            }
        }
        let shape = [r.clone(), c.clone()];
        if f.params.len() > 31 {
            return Err(invalid(
                f.span,
                "direct GPU kernels admit at most 30 arguments after Grid",
            ));
        }
        for p in &f.params[1..] {
            let valid = match self.checked.gpu.kind(&p.ty) {
                Some(GpuType::Span) => p.intent == ParamIntent::Read,
                Some(GpuType::MutSpan) => p.intent == ParamIntent::Mut,
                Some(_) => false,
                None => {
                    p.intent == ParamIntent::Read
                        && transfer::facts(&self.checked, &f.generics, &p.ty).transfer
                }
            };
            if !valid {
                return Err(invalid(
                    p.span,
                    "kernel arguments must be Transfer values or device spans with matching intent",
                ));
            }
        }
        self.checked.gpu.kernels.insert(
            id,
            Kernel {
                shape,
                requires: None,
                partitioned: vec![],
            },
        );
        Ok(())
    }
}

pub(in crate::checked) fn intrinsic(f: &CheckedFunction) -> Option<GpuOp> {
    if !f.is_builtin {
        return None;
    }
    match &f.body.tail.as_deref()?.kind {
        CheckedExprKind::Call(CallTarget::Builtin(BuiltinOp::Gpu(op)), _) => Some(*op),
        _ => None,
    }
}

pub(in crate::checked) fn dimension(ty: &Type, span: Span) -> Result<i64> {
    ty.as_const_integer()
        .and_then(|n| i64::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| invalid(span, "GPU workgroup dimensions must be positive constants"))
}

pub(super) fn admission(
    e: &CheckedExpr,
    params: &[CheckedParam],
    program: &CheckedProgram,
) -> Result<Admission> {
    use CheckedExprKind as C;
    let invalid_expr = || {
        invalid(
            e.span,
            "kernel requires accepts only constants, grid.groups().0/.1, span lengths, and pure integer/boolean arithmetic",
        )
    };
    let param = |e: &CheckedExpr| {
        e.place()
            .filter(|p| p.projections.is_empty())
            .map(|p| p.root.0)
            .filter(|i| *i < params.len())
    };
    if !matches!(e.ty, Type::Int | Type::Bool) {
        return Err(invalid_expr());
    }
    let int = |v| {
        i64::try_from(v)
            .map(Admission::Integer)
            .map_err(|_| invalid_expr())
    };
    match &e.kind {
        C::Const(id) => match program.consts[id.0].value {
            Constant::Integer(v) => int(v),
            Constant::Bool(v) => Ok(Admission::Bool(v)),
            _ => Err(invalid_expr()),
        },
        C::Literal(Constant::Integer(v)) => int(*v),
        C::ConstParam(i) => Ok(Admission::ConstParam(*i)),
        C::Literal(Constant::Bool(v)) => Ok(Admission::Bool(*v)),
        C::Binary(op, left, right)
            if matches!(
                op,
                BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Rem
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge
                    | BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::And
                    | BinaryOp::Or
            ) =>
        {
            Ok(Admission::Binary {
                op: *op,
                left: Box::new(admission(left, params, program)?),
                right: Box::new(admission(right, params, program)?),
            })
        }
        C::Unary(UnaryOp::Not, value) => {
            Ok(Admission::Not(Box::new(admission(value, params, program)?)))
        }
        C::Project(base, Projection::Field(i)) if *i < 2 => match &base.kind {
            C::Call(CallTarget::Builtin(BuiltinOp::Gpu(GpuOp::Groups)), args)
                if param(&args[0].value) == Some(0) =>
            {
                Ok(Admission::Groups(*i))
            }
            _ => Err(invalid_expr()),
        },
        C::Call(CallTarget::Builtin(BuiltinOp::Gpu(GpuOp::Len)), args) => {
            let i = param(&args[0].value).ok_or_else(invalid_expr)?;
            if matches!(
                program.gpu.kind(&params[i].ty),
                Some(GpuType::Span | GpuType::MutSpan)
            ) {
                Ok(Admission::Length(i))
            } else {
                Err(invalid_expr())
            }
        }
        _ => Err(invalid_expr()),
    }
}
