use super::*;

impl Specializer<'_> {
    pub(in crate::lower) fn emit_clone_expr(
        &mut self,
        src_ty: &Type,
        value: CheckedExpr,
    ) -> CheckedExpr {
        let b = self.src.builtins;
        let empty = GenericParams::default();
        if find_matching_impl(self.src, &empty, b.clone_trait, src_ty, &[]).is_some() {
            let fn_id =
                self.resolve_trait_dispatch(b.clone_trait, 0, src_ty, &[], &[], Self::request_fn);
            let mono_ty = value.ty.clone();
            return self.synth_node(
                mono_ty,
                CheckedExprKind::Call(
                    CallTarget::Function(fn_id, Vec::new()),
                    vec![CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value,
                    }],
                ),
            );
        }
        match src_ty {
            Type::Void
            | Type::Never
            | Type::Bool
            | Type::Int
            | Type::UInt
            | Type::I8
            | Type::I16
            | Type::I32
            | Type::I64
            | Type::U8
            | Type::U16
            | Type::U32
            | Type::U64
            | Type::F32
            | Type::F64
            | Type::RawPtr(..)
            | Type::Index(_)
            | Type::Simd(..)
            | Type::Mask(_)
            | Type::Str
            | Type::Args
            | Type::Span(_)
            | Type::NumericError
            | Type::SliceError => value,
            _ => {
                let fn_id = self.request_derive_clone(src_ty);
                let mono_ty = value.ty.clone();
                self.synth_node(
                    mono_ty,
                    CheckedExprKind::Call(
                        CallTarget::Function(fn_id, Vec::new()),
                        vec![CheckedArgument {
                            parameter: 0,
                            acquisition: Acquisition::Read,
                            value,
                        }],
                    ),
                )
            }
        }
    }

    pub(in crate::lower) fn request_derive_clone(&mut self, src_ty: &Type) -> FnId {
        if let Some(&id) = self.derive_clone_map.get(src_ty) {
            return id;
        }
        let mono_ty = self.mono_type(src_ty);
        let span = Self::synth_span();
        let fn_id = self.reserve_fn();
        self.derive_clone_map.insert(src_ty.clone(), fn_id);
        let params = vec![CheckedParam {
            local: LocalId(0),
            name: "self".into(),
            intent: ParamIntent::Read,
            regions: Vec::new(),
            writeback_from: Vec::new(),
            ty: mono_ty.clone(),
            span,
        }];
        let mut locals = vec![CheckedLocal {
            name: "self".into(),
            ty: mono_ty.clone(),
            mutable: false,
            borrowed: false,
            span,
        }];
        self.functions[fn_id.0] = Some(CheckedFunction {
            name: format!("__derive_clone_{}", fn_id.0),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params,
            return_ty: mono_ty.clone(),
            result_header_err: None,
            from_sources: Vec::new(),
            locals: Vec::new(),
            body: CheckedBlock {
                span,
                statements: Vec::new(),
                tail: None,
                ty: mono_ty.clone(),
                cleanup: Vec::new(),
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });

        let body_expr = match src_ty {
            Type::Box(elem) => self.synth_box_clone(elem, &mono_ty),
            Type::Struct(id, args) => {
                let Type::Struct(mono_sid, _) = mono_ty else {
                    unreachable!()
                };
                let field_src_types: Vec<Type> = self.src.structs[id.0]
                    .fields
                    .iter()
                    .map(|f| self.concrete(&f.ty, args))
                    .collect();
                let mut fields = Vec::with_capacity(field_src_types.len());
                for (i, f_src) in field_src_types.iter().enumerate() {
                    let f_mono = self.mono_type(f_src);
                    let place = self.synth_field_place(LocalId(0), i, f_mono);
                    let cloned = self.emit_clone_expr(f_src, place);
                    fields.push((i, cloned));
                }
                self.synth_node(mono_ty.clone(), CheckedExprKind::Record(mono_sid, fields))
            }
            Type::Tuple(types) => {
                let mut items = Vec::with_capacity(types.len());
                for (i, f_src) in types.iter().enumerate() {
                    let f_mono = self.mono_type(f_src);
                    let place = self.synth_field_place(LocalId(0), i, f_mono);
                    items.push(self.emit_clone_expr(f_src, place));
                }
                self.synth_node(mono_ty.clone(), CheckedExprKind::Tuple(items))
            }
            Type::Array { elem, len } => {
                let elem_mono = self.mono_type(elem);
                let mut items = Vec::with_capacity(len.array_length() as usize);
                for i in 0..len.array_length() {
                    let idx_expr = self.synth_node(
                        Type::Int,
                        CheckedExprKind::Literal(Constant::Integer(i as i128)),
                    );
                    let place = self.synth_node(
                        elem_mono.clone(),
                        CheckedExprKind::Place(CheckedPlace {
                            root: LocalId(0),
                            projections: vec![Projection::Index(Box::new(idx_expr))],
                            ty: elem_mono.clone(),
                            span,
                        }),
                    );
                    items.push(self.emit_clone_expr(elem, place));
                }
                self.synth_node(mono_ty.clone(), CheckedExprKind::Array(items))
            }
            Type::Enum(id, args) => {
                let Type::Enum(mono_eid, _) = mono_ty else {
                    unreachable!()
                };
                let variants: Vec<(VariantId, Vec<Type>)> = self.src.enums[id.0]
                    .variants
                    .iter()
                    .enumerate()
                    .map(|(vidx, v)| {
                        let pts = match &v.payload {
                            VariantPayload::Unit => Vec::new(),
                            VariantPayload::Tuple(ts) => {
                                ts.iter().map(|t| self.concrete(t, args)).collect()
                            }
                            VariantPayload::Record(fs) => {
                                fs.iter().map(|f| self.concrete(&f.ty, args)).collect()
                            }
                        };
                        (VariantId::Enum(mono_eid, vidx), pts)
                    })
                    .collect();
                self.synth_sum_clone(&mono_ty, &variants, &mut locals)
            }
            Type::Option(elem) => {
                let variants = vec![
                    (VariantId::None, Vec::new()),
                    (VariantId::Some, vec![(**elem).clone()]),
                ];
                self.synth_sum_clone(&mono_ty, &variants, &mut locals)
            }
            Type::Result { ok, err } => {
                let variants = vec![
                    (VariantId::Ok, vec![(**ok).clone()]),
                    (VariantId::Err, vec![(**err).clone()]),
                ];
                self.synth_sum_clone(&mono_ty, &variants, &mut locals)
            }
            _ => self.synth_local_place(LocalId(0), mono_ty.clone()),
        };

        let function = self.functions[fn_id.0].as_mut().unwrap();
        function.locals = locals;
        function.body = CheckedBlock {
            span,
            statements: Vec::new(),
            tail: Some(Box::new(body_expr)),
            ty: mono_ty,
            cleanup: Vec::new(),
            exit: Some(Exit::Return),
        };
        fn_id
    }

    fn synth_sum_clone(
        &mut self,
        mono_ty: &Type,
        variants: &[(VariantId, Vec<Type>)],
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let span = Self::synth_span();
        let mut arms = Vec::with_capacity(variants.len());
        for (vid, field_src_types) in variants {
            let mut pats = Vec::with_capacity(field_src_types.len());
            let mut values = Vec::with_capacity(field_src_types.len());
            for (i, f_src) in field_src_types.iter().enumerate() {
                let f_mono = self.mono_type(f_src);
                let lid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("c{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono.clone(),
                        span,
                        kind: CheckedPatternKind::Bind(lid),
                    },
                ));
                let place = self.synth_local_place(lid, f_mono);
                values.push((i, self.emit_clone_expr(f_src, place)));
            }
            arms.push(CheckedArm {
                pattern: CheckedPattern {
                    ty: mono_ty.clone(),
                    span,
                    kind: CheckedPatternKind::Variant(*vid, pats),
                },
                guard: None,
                body: self.synth_node(mono_ty.clone(), CheckedExprKind::Variant(*vid, values)),
                cleanup: Vec::new(),
            });
        }
        let scrut = self.synth_local_place(LocalId(0), mono_ty.clone());
        self.synth_node(
            mono_ty.clone(),
            CheckedExprKind::Match(Box::new(scrut), arms),
        )
    }
}
