use super::*;

impl Specializer<'_> {
    pub(in crate::lower) fn emit_eq_expr(
        &mut self,
        src_ty: &Type,
        lhs: CheckedExpr,
        rhs: CheckedExpr,
    ) -> CheckedExpr {
        let b = self.src.builtins;
        let empty = GenericParams::default();
        // Explicit impl always wins over structural/primitive.
        if find_matching_impl(self.src, &empty, b.equal_trait, src_ty, &[]).is_some() {
            let fn_id =
                self.resolve_trait_dispatch(b.equal_trait, 0, src_ty, &[], &[], Self::request_fn);
            return self.synth_node(
                Type::Bool,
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
            );
        }
        match src_ty {
            Type::Void | Type::NumericError | Type::SliceError => {
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)))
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
            | Type::RawPtr(..)
            | Type::Index(_)
            | Type::Str
            | Type::Text => self.synth_node(
                Type::Bool,
                CheckedExprKind::Binary(BinaryOp::Eq, Box::new(lhs), Box::new(rhs)),
            ),
            _ => {
                let fn_id = self.request_derive_eq(src_ty);
                self.synth_node(
                    Type::Bool,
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
        }
    }

    pub(in crate::lower) fn request_derive_eq(&mut self, src_ty: &Type) -> FnId {
        if let Some(&id) = self.derive_eq_map.get(src_ty) {
            return id;
        }
        let mono_ty = self.mono_type(src_ty);
        let span = Self::synth_span();
        let fn_id = self.reserve_fn();
        self.derive_eq_map.insert(src_ty.clone(), fn_id);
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
            name: format!("__derive_eq_{}", fn_id.0),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params: params.clone(),
            return_ty: Type::Bool,
            result_header_err: None,
            from_sources: Vec::new(),
            locals: Vec::new(),
            body: CheckedBlock {
                span,
                statements: Vec::new(),
                tail: None,
                ty: Type::Bool,
                cleanup: Vec::new(),
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });

        let body_expr = match src_ty {
            Type::Box(elem) => self.synth_box_compare(elem, false),
            Type::Void | Type::NumericError | Type::SliceError | Type::Never => {
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)))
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
            | Type::Str
            | Type::Text
            | Type::RawPtr(..)
            | Type::Pool(PoolKind::Id, _) => {
                let a = self.synth_local_place(LocalId(0), mono_ty.clone());
                let b = self.synth_local_place(LocalId(1), mono_ty.clone());
                self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::Eq, Box::new(a), Box::new(b)),
                )
            }
            Type::Struct(id, args) => {
                let field_src_types: Vec<Type> = self.src.structs[id.0]
                    .fields
                    .iter()
                    .map(|f| self.concrete(&f.ty, args))
                    .collect();
                self.synth_product_eq(&field_src_types)
            }
            Type::Tuple(types) => self.synth_product_eq(types),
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
                self.synth_sum_eq(&mono_ty, &variants, &mut locals)
            }
            Type::Option(elem) => {
                let variants = vec![
                    (VariantId::None, Vec::new()),
                    (VariantId::Some, vec![(**elem).clone()]),
                ];
                self.synth_sum_eq(&mono_ty, &variants, &mut locals)
            }
            Type::Result { ok, err } => {
                let variants = vec![
                    (VariantId::Ok, vec![(**ok).clone()]),
                    (VariantId::Err, vec![(**err).clone()]),
                ];
                self.synth_sum_eq(&mono_ty, &variants, &mut locals)
            }
            Type::Array { elem, len } => {
                self.synth_seq_eq(elem, Some(len.array_length()), &mono_ty, &mut locals)
            }
            Type::Span(elem) | Type::MutSpan(elem) | Type::List(elem) => {
                self.synth_seq_eq(elem, None, &mono_ty, &mut locals)
            }
            _ => unreachable!("non-Equal type in derive_eq: {src_ty:?}"),
        };

        let function = self.functions[fn_id.0].as_mut().unwrap();
        function.locals = locals;
        function.body = CheckedBlock {
            span,
            statements: Vec::new(),
            tail: Some(Box::new(body_expr)),
            ty: Type::Bool,
            cleanup: Vec::new(),
            exit: Some(Exit::Return),
        };
        fn_id
    }

    fn synth_product_eq(&mut self, field_src_types: &[Type]) -> CheckedExpr {
        if field_src_types.is_empty() {
            return self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)));
        }
        let mut acc: Option<CheckedExpr> = None;
        for (i, f_src) in field_src_types.iter().enumerate() {
            let f_mono = self.mono_type(f_src);
            let a = self.synth_field_place(LocalId(0), i, f_mono.clone());
            let b = self.synth_field_place(LocalId(1), i, f_mono);
            let eq = self.emit_eq_expr(f_src, a, b);
            acc = Some(match acc {
                None => eq,
                Some(prev) => self.synth_node(
                    Type::Bool,
                    CheckedExprKind::Binary(BinaryOp::And, Box::new(prev), Box::new(eq)),
                ),
            });
        }
        acc.unwrap()
    }

    fn synth_sum_eq(
        &mut self,
        mono_ty: &Type,
        variants: &[(VariantId, Vec<Type>)],
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let span = Self::synth_span();
        let mut outer_arms = Vec::with_capacity(variants.len());
        for (vid, field_src_types) in variants {
            let mut a_bindings = Vec::with_capacity(field_src_types.len());
            let mut a_pats = Vec::with_capacity(field_src_types.len());
            let mut b_bindings = Vec::with_capacity(field_src_types.len());
            let mut b_pats = Vec::with_capacity(field_src_types.len());
            for (i, f_src) in field_src_types.iter().enumerate() {
                let f_mono = self.mono_type(f_src);
                let aid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("a{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                a_bindings.push((aid, f_src.clone(), f_mono.clone()));
                a_pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono.clone(),
                        span,
                        kind: CheckedPatternKind::Bind(aid),
                    },
                ));
                let bid = LocalId(locals.len());
                locals.push(CheckedLocal {
                    name: format!("b{i}"),
                    ty: f_mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                b_bindings.push((bid, f_src.clone(), f_mono.clone()));
                b_pats.push((
                    i,
                    CheckedPattern {
                        ty: f_mono,
                        span,
                        kind: CheckedPatternKind::Bind(bid),
                    },
                ));
            }
            let same_body = if a_bindings.is_empty() {
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)))
            } else {
                let mut acc: Option<CheckedExpr> = None;
                for ((aid, f_src, f_mono), (bid, _, _)) in a_bindings.iter().zip(&b_bindings) {
                    let a = self.synth_local_place(*aid, f_mono.clone());
                    let b = self.synth_local_place(*bid, f_mono.clone());
                    let eq = self.emit_eq_expr(f_src, a, b);
                    acc = Some(match acc {
                        None => eq,
                        Some(prev) => self.synth_node(
                            Type::Bool,
                            CheckedExprKind::Binary(BinaryOp::And, Box::new(prev), Box::new(eq)),
                        ),
                    });
                }
                acc.unwrap()
            };
            let other_scrut = self.synth_local_place(LocalId(1), mono_ty.clone());
            let inner_arms = vec![
                CheckedArm {
                    pattern: CheckedPattern {
                        ty: mono_ty.clone(),
                        span,
                        kind: CheckedPatternKind::Variant(*vid, b_pats),
                    },
                    guard: None,
                    body: same_body,
                    cleanup: Vec::new(),
                },
                CheckedArm {
                    pattern: CheckedPattern {
                        ty: mono_ty.clone(),
                        span,
                        kind: CheckedPatternKind::Wildcard,
                    },
                    guard: None,
                    body: self
                        .synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(false))),
                    cleanup: Vec::new(),
                },
            ];
            let inner_match = self.synth_node(
                Type::Bool,
                CheckedExprKind::Match(Box::new(other_scrut), inner_arms),
            );
            outer_arms.push(CheckedArm {
                pattern: CheckedPattern {
                    ty: mono_ty.clone(),
                    span,
                    kind: CheckedPatternKind::Variant(*vid, a_pats),
                },
                guard: None,
                body: inner_match,
                cleanup: Vec::new(),
            });
        }
        let self_scrut = self.synth_local_place(LocalId(0), mono_ty.clone());
        self.synth_node(
            Type::Bool,
            CheckedExprKind::Match(Box::new(self_scrut), outer_arms),
        )
    }

    fn synth_seq_eq(
        &mut self,
        elem_src: &Type,
        fixed_len: Option<u64>,
        mono_ty: &Type,
        locals: &mut Vec<CheckedLocal>,
    ) -> CheckedExpr {
        let span = Self::synth_span();
        let elem_mono = self.mono_type(elem_src);
        let idx_local = LocalId(locals.len());
        locals.push(CheckedLocal {
            name: "i".into(),
            ty: Type::Int,
            mutable: false,
            borrowed: false,
            span,
        });
        let mut stmts = Vec::new();
        let len_expr = if let Some(n) = fixed_len {
            self.synth_node(
                Type::Int,
                CheckedExprKind::Literal(Constant::Integer(n as i128)),
            )
        } else {
            let a = self.synth_local_place(LocalId(0), mono_ty.clone());
            let b = self.synth_local_place(LocalId(1), mono_ty.clone());
            let len_a = self.synth_node(
                Type::Int,
                CheckedExprKind::Call(
                    CallTarget::Builtin(crate::checked::BuiltinOp::Len),
                    vec![CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value: a,
                    }],
                ),
            );
            let len_b = self.synth_node(
                Type::Int,
                CheckedExprKind::Call(
                    CallTarget::Builtin(crate::checked::BuiltinOp::Len),
                    vec![CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Read,
                        value: b,
                    }],
                ),
            );
            let ne = self.synth_node(
                Type::Bool,
                CheckedExprKind::Binary(BinaryOp::Ne, Box::new(len_a.clone()), Box::new(len_b)),
            );
            let false_val =
                self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(false)));
            let ret_false = self.synth_node(
                Type::Never,
                CheckedExprKind::Transfer {
                    exit: Exit::Return,
                    value: Some(Box::new(false_val)),
                    cleanup: Vec::new(),
                },
            );
            let if_ne = self.synth_node(
                Type::Void,
                CheckedExprKind::If(
                    Box::new(CheckedCondition::Value(ne)),
                    CheckedBlock {
                        span,
                        statements: vec![CheckedStmt::Expression(ret_false)],
                        tail: None,
                        ty: Type::Never,
                        cleanup: Vec::new(),
                        exit: None,
                    },
                    None,
                    Vec::new(),
                ),
            );
            stmts.push(CheckedStmt::Expression(if_ne));
            len_a
        };

        let idx_a = self.synth_local_place(idx_local, Type::Int);
        let idx_b = self.synth_local_place(idx_local, Type::Int);
        let a_elem = self.synth_node(
            elem_mono.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(0),
                projections: vec![Projection::Index(Box::new(idx_a))],
                ty: elem_mono.clone(),
                span,
            }),
        );
        let b_elem = self.synth_node(
            elem_mono.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(1),
                projections: vec![Projection::Index(Box::new(idx_b))],
                ty: elem_mono,
                span,
            }),
        );
        let eq = self.emit_eq_expr(elem_src, a_elem, b_elem);
        let not_eq = self.synth_node(
            Type::Bool,
            CheckedExprKind::Unary(crate::checked::UnaryOp::Not, Box::new(eq)),
        );
        let false_val =
            self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(false)));
        let ret_false = self.synth_node(
            Type::Never,
            CheckedExprKind::Transfer {
                exit: Exit::Return,
                value: Some(Box::new(false_val)),
                cleanup: Vec::new(),
            },
        );
        let if_not_eq = self.synth_node(
            Type::Void,
            CheckedExprKind::If(
                Box::new(CheckedCondition::Value(not_eq)),
                CheckedBlock {
                    span,
                    statements: vec![CheckedStmt::Expression(ret_false)],
                    tail: None,
                    ty: Type::Never,
                    cleanup: Vec::new(),
                    exit: None,
                },
                None,
                Vec::new(),
            ),
        );
        let zero = self.synth_node(Type::Int, CheckedExprKind::Literal(Constant::Integer(0)));
        let range = self.synth_node(
            Type::Range(Box::new(Type::Int)),
            CheckedExprKind::Range {
                inclusive: false,
                start: Some(Box::new(zero)),
                end: Some(Box::new(len_expr)),
            },
        );
        let loop_expr = self.synth_node(
            Type::Void,
            CheckedExprKind::Loop(
                LoopId(0),
                Box::new(CheckedLoopHead::For(
                    CheckedPattern {
                        ty: Type::Int,
                        span,
                        kind: CheckedPatternKind::Bind(idx_local),
                    },
                    range,
                )),
                CheckedBlock {
                    span,
                    statements: vec![CheckedStmt::Expression(if_not_eq)],
                    tail: None,
                    ty: Type::Void,
                    cleanup: Vec::new(),
                    exit: None,
                },
                Vec::new(),
            ),
        );
        stmts.push(CheckedStmt::Expression(loop_expr));
        let tail = self.synth_node(Type::Bool, CheckedExprKind::Literal(Constant::Bool(true)));
        self.synth_node(
            Type::Bool,
            CheckedExprKind::Block(CheckedBlock {
                span,
                statements: stmts,
                tail: Some(Box::new(tail)),
                ty: Type::Bool,
                cleanup: Vec::new(),
                exit: None,
            }),
        )
    }
}
