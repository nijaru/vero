use super::*;

impl Specializer<'_> {
    fn ordering_mono(&mut self) -> (EnumId, Type) {
        let id = self.mono_enum(self.src.builtins.ordering_enum, &[]);
        (id, Type::Enum(id, Vec::new()))
    }

    fn synth_ordering(&mut self, ord_id: EnumId, variant: usize) -> CheckedExpr {
        self.synth_node(
            Type::Enum(ord_id, Vec::new()),
            CheckedExprKind::Variant(VariantId::Enum(ord_id, variant), Vec::new()),
        )
    }

    pub(super) fn partial_order_body(&mut self, src_ty: &Type, mono: &Type) -> CheckedExpr {
        let (ord, ty) = self.ordering_mono();
        let result = Type::Option(Box::new(ty));
        let local = |this: &mut Self, i| this.synth_local_place(LocalId(i), mono.clone());
        if !matches!(src_ty, Type::F32 | Type::F64) {
            let lhs = local(self, 0);
            let rhs = local(self, 1);
            let cmp = self.emit_cmp_expr(src_ty, lhs, rhs);
            return self.synth_node(
                result,
                CheckedExprKind::Variant(VariantId::Some, vec![(0, cmp)]),
            );
        }
        // IEEE unordered pairs satisfy none of the three ordered predicates.
        let mut fallback = self.synth_node(
            result.clone(),
            CheckedExprKind::Variant(VariantId::None, vec![]),
        );
        for (op, tag) in [(BinaryOp::Eq, 1), (BinaryOp::Gt, 2), (BinaryOp::Lt, 0)] {
            let kind =
                CheckedExprKind::Binary(op, Box::new(local(self, 0)), Box::new(local(self, 1)));
            let test = self.synth_node(Type::Bool, kind);
            let cmp = self.synth_ordering(ord, tag);
            let some = self.synth_node(
                result.clone(),
                CheckedExprKind::Variant(VariantId::Some, vec![(0, cmp)]),
            );
            fallback = self.synth_node(
                result.clone(),
                CheckedExprKind::If(
                    Box::new(CheckedCondition::Value(test)),
                    CheckedBlock {
                        span: Self::synth_span(),
                        statements: vec![],
                        tail: Some(Box::new(some)),
                        ty: result.clone(),
                        cleanup: vec![],
                        exit: None,
                    },
                    Some(Box::new(fallback)),
                    vec![],
                ),
            );
        }
        fallback
    }

    pub(in crate::lower) fn emit_cmp_expr(
        &mut self,
        src_ty: &Type,
        lhs: CheckedExpr,
        rhs: CheckedExpr,
    ) -> CheckedExpr {
        let (_, ord_ty) = self.ordering_mono();
        let b = self.src.builtins;
        let empty = GenericParams::default();
        let fn_id = if find_matching_impl(self.src, &empty, b.order_trait, src_ty, &[]).is_some() {
            self.resolve_trait_dispatch(b.order_trait, 0, src_ty, &[], &[], Self::request_fn)
        } else {
            self.request_derive_cmp(src_ty)
        };
        self.synth_node(
            ord_ty,
            CheckedExprKind::Call(
                CallTarget::Function(fn_id, Vec::new()),
                vec![
                    CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value: lhs,
                    },
                    CheckedArgument {
                        parameter: 1,
                        acquisition: Acquisition::Read,
                        value: rhs,
                    },
                ],
            ),
        )
    }

    pub(in crate::lower) fn request_derive_cmp(&mut self, src_ty: &Type) -> FnId {
        if let Some(&id) = self.derive_cmp_map.get(src_ty) {
            return id;
        }
        let mono_ty = self.mono_type(src_ty);
        let (ord_id, ord_ty) = self.ordering_mono();
        let span = Self::synth_span();
        let fn_id = self.reserve_fn();
        self.derive_cmp_map.insert(src_ty.clone(), fn_id);
        let params = vec![
            CheckedParam {
                local: LocalId(0),
                name: "self".into(),
                intent: ParamIntent::Read,
                regions: Vec::new(),
                writeback_from: Vec::new(),
                ty: mono_ty.clone(),
                span,
            },
            CheckedParam {
                local: LocalId(1),
                name: "other".into(),
                intent: ParamIntent::Read,
                regions: Vec::new(),
                writeback_from: Vec::new(),
                ty: mono_ty.clone(),
                span,
            },
        ];
        let mut locals = vec![
            CheckedLocal {
                name: "self".into(),
                ty: mono_ty.clone(),
                mutable: false,
                borrowed: false,
                span,
            },
            CheckedLocal {
                name: "other".into(),
                ty: mono_ty.clone(),
                mutable: false,
                borrowed: false,
                span,
            },
        ];
        self.functions[fn_id.0] = Some(CheckedFunction {
            lending: Default::default(),
            name: format!("__derive_cmp_{}", fn_id.0),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params,
            return_ty: ord_ty.clone(),
            result_header_err: None,
            from_sources: Vec::new(),
            locals: Vec::new(),
            body: CheckedBlock {
                span,
                statements: Vec::new(),
                tail: None,
                ty: ord_ty.clone(),
                cleanup: Vec::new(),
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });

        let body_expr = match src_ty {
            Type::Box(elem) => self.synth_box_compare(elem, true),
            Type::Void | Type::NumericError | Type::SliceError | Type::Never => {
                self.synth_ordering(ord_id, 1)
            }
            Type::Bool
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
            | Type::Index(_)
            | Type::RawPtr(..)
            | Type::Str
            | Type::Text => {
                let a1 = self.synth_local_place(LocalId(0), mono_ty.clone());
                let b1 = self.synth_local_place(LocalId(1), mono_ty.clone());
                let lt = self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::Lt, Box::new(a1), Box::new(b1)),
                );
                let a2 = self.synth_local_place(LocalId(0), mono_ty.clone());
                let b2 = self.synth_local_place(LocalId(1), mono_ty.clone());
                let gt = self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::Gt, Box::new(a2), Box::new(b2)),
                );
                let less = self.synth_ordering(ord_id, 0);
                let equal = self.synth_ordering(ord_id, 1);
                let greater = self.synth_ordering(ord_id, 2);
                let inner_if = self.synth_node(
                    ord_ty.clone(),
                    CheckedExprKind::If(
                        Box::new(CheckedCondition::Value(gt)),
                        CheckedBlock {
                            span,
                            statements: Vec::new(),
                            tail: Some(Box::new(greater)),
                            ty: ord_ty.clone(),
                            cleanup: Vec::new(),
                            exit: None,
                        },
                        Some(Box::new(equal)),
                        Vec::new(),
                    ),
                );
                self.synth_node(
                    ord_ty.clone(),
                    CheckedExprKind::If(
                        Box::new(CheckedCondition::Value(lt)),
                        CheckedBlock {
                            span,
                            statements: Vec::new(),
                            tail: Some(Box::new(less)),
                            ty: ord_ty.clone(),
                            cleanup: Vec::new(),
                            exit: None,
                        },
                        Some(Box::new(inner_if)),
                        Vec::new(),
                    ),
                )
            }
            Type::Struct(id, args) => {
                let field_src_types: Vec<Type> = self.src.structs[id.0]
                    .fields
                    .iter()
                    .map(|f| self.concrete(&f.ty, args))
                    .collect();
                self.synth_product_cmp(ord_id, &field_src_types)
            }
            Type::Tuple(types) => self.synth_product_cmp(ord_id, types),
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
                self.synth_sum_cmp(ord_id, &mono_ty, &variants, &mut locals)
            }
            Type::Option(elem) => {
                let variants = vec![
                    (VariantId::None, Vec::new()),
                    (VariantId::Some, vec![(**elem).clone()]),
                ];
                self.synth_sum_cmp(ord_id, &mono_ty, &variants, &mut locals)
            }
            Type::Result { ok, err } => {
                let variants = vec![
                    (VariantId::Ok, vec![(**ok).clone()]),
                    (VariantId::Err, vec![(**err).clone()]),
                ];
                self.synth_sum_cmp(ord_id, &mono_ty, &variants, &mut locals)
            }
            _ => unreachable!("unsupported Order type in derive_cmp: {src_ty:?}"),
        };

        let function = self.functions[fn_id.0].as_mut().unwrap();
        function.locals = locals;
        function.body = CheckedBlock {
            span,
            statements: Vec::new(),
            tail: Some(Box::new(body_expr)),
            ty: ord_ty,
            cleanup: Vec::new(),
            exit: Some(Exit::Return),
        };
        fn_id
    }

    fn synth_chain_cmp(&mut self, ord_id: EnumId, comparisons: Vec<CheckedExpr>) -> CheckedExpr {
        let ord_ty = Type::Enum(ord_id, Vec::new());
        let span = Self::synth_span();
        let mut acc = self.synth_ordering(ord_id, 1); // Equal
        for cmp in comparisons.into_iter().rev() {
            let less = self.synth_ordering(ord_id, 0);
            let greater = self.synth_ordering(ord_id, 2);
            acc = self.synth_node(
                ord_ty.clone(),
                CheckedExprKind::Match(
                    Box::new(cmp),
                    vec![
                        CheckedArm {
                            pattern: CheckedPattern {
                                ty: ord_ty.clone(),
                                span,
                                kind: CheckedPatternKind::Variant(
                                    VariantId::Enum(ord_id, 0),
                                    Vec::new(),
                                ),
                            },
                            guard: None,
                            body: less,
                            cleanup: Vec::new(),
                        },
                        CheckedArm {
                            pattern: CheckedPattern {
                                ty: ord_ty.clone(),
                                span,
                                kind: CheckedPatternKind::Variant(
                                    VariantId::Enum(ord_id, 1),
                                    Vec::new(),
                                ),
                            },
                            guard: None,
                            body: acc,
                            cleanup: Vec::new(),
                        },
                        CheckedArm {
                            pattern: CheckedPattern {
                                ty: ord_ty.clone(),
                                span,
                                kind: CheckedPatternKind::Variant(
                                    VariantId::Enum(ord_id, 2),
                                    Vec::new(),
                                ),
                            },
                            guard: None,
                            body: greater,
                            cleanup: Vec::new(),
                        },
                    ],
                ),
            );
        }
        acc
    }

    fn synth_product_cmp(&mut self, ord_id: EnumId, field_src_types: &[Type]) -> CheckedExpr {
        let mut cmps = Vec::with_capacity(field_src_types.len());
        for (i, f_src) in field_src_types.iter().enumerate() {
            let f_mono = self.mono_type(f_src);
            let a = self.synth_field_place(LocalId(0), i, f_mono.clone());
            let b = self.synth_field_place(LocalId(1), i, f_mono);
            cmps.push(self.emit_cmp_expr(f_src, a, b));
        }
        self.synth_chain_cmp(ord_id, cmps)
    }

    fn synth_sum_cmp(
        &mut self,
        ord_id: EnumId,
        mono_ty: &Type,
        variants: &[(VariantId, Vec<Type>)],
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let ord_ty = Type::Enum(ord_id, Vec::new());
        let span = Self::synth_span();
        let mut outer_arms = Vec::with_capacity(variants.len());
        for (i_idx, (vid_a, fields_a)) in variants.iter().enumerate() {
            let mut a_bindings = Vec::with_capacity(fields_a.len());
            let mut a_pats = Vec::with_capacity(fields_a.len());
            for (i, f_src) in fields_a.iter().enumerate() {
                let f_mono = self.mono_type(f_src);
                let aid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("a{i_idx}_{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                a_bindings.push((aid, f_src.clone(), f_mono.clone()));
                a_pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono,
                        span,
                        kind: CheckedPatternKind::Bind(aid),
                    },
                ));
            }
            let mut inner_arms = Vec::with_capacity(variants.len());
            for (j_idx, (vid_b, fields_b)) in variants.iter().enumerate() {
                if i_idx == j_idx {
                    let mut b_pats = Vec::with_capacity(fields_b.len());
                    let mut cmps = Vec::with_capacity(fields_b.len());
                    for (i, (aid, f_src, f_mono)) in a_bindings.iter().enumerate() {
                        let bid = LocalId(locals.len());
                        locals.push(CheckedLocal {
                            name: format!("b{j_idx}_{i}"),
                            ty: f_mono.clone(),
                            mutable: false,
                            borrowed: false,
                            span,
                        });
                        b_pats.push((
                            i,
                            CheckedPattern {
                                ty: f_mono.clone(),
                                span,
                                kind: CheckedPatternKind::Bind(bid),
                            },
                        ));
                        let a = self.synth_local_place(*aid, f_mono.clone());
                        let b = self.synth_local_place(bid, f_mono.clone());
                        cmps.push(self.emit_cmp_expr(f_src, a, b));
                    }
                    let body = self.synth_chain_cmp(ord_id, cmps);
                    inner_arms.push(CheckedArm {
                        pattern: CheckedPattern {
                            ty: mono_ty.clone(),
                            span,
                            kind: CheckedPatternKind::Variant(*vid_b, b_pats),
                        },
                        guard: None,
                        body,
                        cleanup: Vec::new(),
                    });
                } else {
                    let ord_variant = if i_idx < j_idx { 0 } else { 2 };
                    let wild_pats: Vec<_> = fields_b
                        .iter()
                        .enumerate()
                        .map(|(i, f_src)| {
                            (
                                i,
                                CheckedPattern {
                                    ty: self.mono_type(f_src),
                                    span,
                                    kind: CheckedPatternKind::Wildcard,
                                },
                            )
                        })
                        .collect();
                    inner_arms.push(CheckedArm {
                        pattern: CheckedPattern {
                            ty: mono_ty.clone(),
                            span,
                            kind: CheckedPatternKind::Variant(*vid_b, wild_pats),
                        },
                        guard: None,
                        body: self.synth_ordering(ord_id, ord_variant),
                        cleanup: Vec::new(),
                    });
                }
            }
            let other_scrut = self.synth_local_place(LocalId(1), mono_ty.clone());
            let inner_match = self.synth_node(
                ord_ty.clone(),
                CheckedExprKind::Match(Box::new(other_scrut), inner_arms),
            );
            outer_arms.push(CheckedArm {
                pattern: CheckedPattern {
                    ty: mono_ty.clone(),
                    span,
                    kind: CheckedPatternKind::Variant(*vid_a, a_pats),
                },
                guard: None,
                body: inner_match,
                cleanup: Vec::new(),
            });
        }
        let self_scrut = self.synth_local_place(LocalId(0), mono_ty.clone());
        self.synth_node(
            ord_ty,
            CheckedExprKind::Match(Box::new(self_scrut), outer_arms),
        )
    }
}
