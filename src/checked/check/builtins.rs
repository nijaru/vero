use super::*;

impl Checker<'_> {
    pub(super) fn register_builtins(&mut self) {
        let span = builtin_span();
        let unit_variant = |name: &str| CheckedVariant {
            name: name.into(),
            payload: VariantPayload::Unit,
            span,
        };

        // Built-in enums: Control, Ordering, IoError
        let control_enum = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            is_view: false,
            name: "Control".into(),
            is_pub: true,
            is_builtin: true,
            is_hash: false,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_order: true,
            is_debug: true,
            generics: GenericParams::default(),
            variants: vec![unit_variant("More"), unit_variant("Stop")],
            span,
        });

        let ordering_enum = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            is_view: false,
            name: "Ordering".into(),
            is_pub: true,
            is_builtin: true,
            is_hash: false,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_order: true,
            is_debug: true,
            generics: GenericParams::default(),
            variants: vec![
                unit_variant("Less"),
                unit_variant("Equal"),
                unit_variant("Greater"),
            ],
            span,
        });

        let io_error_enum = self.register_io_error();

        // Built-in traits: Copy, Clone, Equal, Order, Debug, Drop, Write, ProgressWrite
        let copy_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Copy".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: Vec::new(),
            span,
        });

        let real_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Real".into(),
            ..self.checked.traits[copy_trait.0].clone()
        });
        let clone_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Clone".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: vec![CheckedTraitMethod {
                lending: Default::default(),
                name: "clone".into(),
                portable: false,
                generics: GenericParams::default(),
                params: vec![CheckedParam {
                    local: LocalId(0),
                    name: "self".into(),
                    intent: ParamIntent::Read,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty: Type::Param(0),
                    span,
                }],
                return_ty: Type::Param(0),
                result_header_err: None,
                from_sources: vec![DependencySource::broad(0)],
                default_body: None,
                span,
            }],
            span,
        });

        let equal_trait = self.operator_requirement("Equal", "eq", true, Type::Bool, None);
        let ordering = Type::Enum(ordering_enum, vec![]);
        let order_trait =
            self.operator_requirement("Order", "cmp", true, ordering.clone(), Some(equal_trait));
        let partial_order_trait = self.operator_requirement(
            "PartialOrder",
            "partial_cmp",
            true,
            Type::Option(Box::new(ordering)),
            None,
        );

        // A total-order witness also supplies partial_cmp, including for
        // abstract receivers where dot lookup only sees declared bounds.
        self.checked.traits[order_trait.0]
            .supertraits
            .push(io::trait_ref(partial_order_trait));

        let debug_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Debug".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: Vec::new(),
            span,
        });

        // Keep structural method providers separate from source impls. They
        // are selected only after proving eligibility and trying user impls.
        for (id, name) in [
            (debug_trait, "$StructuralDebug"),
            (clone_trait, "TryClone"),
            (clone_trait, "$InfallibleTryClone"),
        ] {
            let mut tr = self.checked.traits[id.0].clone();
            tr.name = name.into();
            tr.is_pub = name == "TryClone";
            self.checked.traits.push(tr);
        }

        let drop_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Drop".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: vec![CheckedTraitMethod {
                lending: Default::default(),
                name: "drop".into(),
                portable: false,
                generics: GenericParams::default(),
                params: vec![CheckedParam {
                    local: LocalId(0),
                    name: "self".into(),
                    intent: ParamIntent::Mut,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty: Type::Param(0),
                    span,
                }],
                return_ty: Type::Void,
                result_header_err: None,
                from_sources: Vec::new(),
                default_body: None,
                span,
            }],
            span,
        });

        let write_trait = TraitId(self.checked.traits.len());
        let write_err = Type::AssocProj {
            base: Box::new(Type::Param(0)),
            trait_ref: TraitRef {
                trait_id: write_trait,
                args: Vec::new(),
            },
            assoc: "Error".into(),
        };
        self.checked.traits.push(CheckedTrait {
            name: "Write".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: vec![CheckedAssocType {
                name: "Error".into(),
                bounds: Vec::new(),
                span,
            }],
            methods: vec![CheckedTraitMethod {
                lending: Default::default(),
                name: "write_all".into(),
                portable: false,
                generics: GenericParams::default(),
                params: vec![
                    CheckedParam {
                        local: LocalId(0),
                        name: "self".into(),
                        intent: ParamIntent::Mut,
                        regions: Vec::new(),
                        writeback_from: Vec::new(),
                        ty: Type::Param(0),
                        span,
                    },
                    CheckedParam {
                        local: LocalId(1),
                        name: "input".into(),
                        intent: ParamIntent::RangeRead,
                        regions: Vec::new(),
                        writeback_from: Vec::new(),
                        ty: Type::Span(Box::new(Type::U8)),
                        span,
                    },
                ],
                return_ty: Type::Void,
                result_header_err: Some(write_err),
                from_sources: Vec::new(),
                default_body: None,
                span,
            }],
            span,
        });

        let progress_write_trait = TraitId(self.checked.traits.len());
        let pw_err = Type::AssocProj {
            base: Box::new(Type::Param(0)),
            trait_ref: TraitRef {
                trait_id: progress_write_trait,
                args: Vec::new(),
            },
            assoc: "Error".into(),
        };
        let pw_default_fn = self.build_write_progress_default(progress_write_trait, &pw_err, span);
        self.checked.traits.push(CheckedTrait {
            name: "ProgressWrite".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: vec![CheckedAssocType {
                name: "Error".into(),
                bounds: Vec::new(),
                span,
            }],
            methods: vec![
                CheckedTraitMethod {
                    lending: Default::default(),
                    name: "write_some".into(),
                    portable: false,
                    generics: GenericParams::default(),
                    params: vec![
                        CheckedParam {
                            local: LocalId(0),
                            name: "self".into(),
                            intent: ParamIntent::Mut,
                            regions: Vec::new(),
                            writeback_from: Vec::new(),
                            ty: Type::Param(0),
                            span,
                        },
                        CheckedParam {
                            local: LocalId(1),
                            name: "input".into(),
                            intent: ParamIntent::RangeRead,
                            regions: Vec::new(),
                            writeback_from: Vec::new(),
                            ty: Type::Span(Box::new(Type::U8)),
                            span,
                        },
                    ],
                    return_ty: Type::Tuple(vec![
                        Type::Int,
                        Type::result(Type::Void, pw_err.clone()),
                    ]),
                    result_header_err: None,
                    from_sources: Vec::new(),
                    default_body: None,
                    span,
                },
                CheckedTraitMethod {
                    lending: Default::default(),
                    name: "write_progress".into(),
                    portable: false,
                    generics: GenericParams::default(),
                    params: vec![
                        CheckedParam {
                            local: LocalId(0),
                            name: "self".into(),
                            intent: ParamIntent::Mut,
                            regions: Vec::new(),
                            writeback_from: Vec::new(),
                            ty: Type::Param(0),
                            span,
                        },
                        CheckedParam {
                            local: LocalId(1),
                            name: "bytes".into(),
                            intent: ParamIntent::RangeRead,
                            regions: Vec::new(),
                            writeback_from: Vec::new(),
                            ty: Type::Span(Box::new(Type::U8)),
                            span,
                        },
                    ],
                    return_ty: Type::Int,
                    result_header_err: Some(pw_err),
                    from_sources: Vec::new(),
                    default_body: Some(MethodDefault::Function(pw_default_fn)),
                    span,
                },
            ],
            span,
        });

        let mut traversal = |name: &str, method: &str, receiver, visit_item| {
            let id = TraitId(self.checked.traits.len());
            let mut inputs = vec![("self", receiver, Type::Param(0))];
            let (return_ty, from_sources) = if let Some(intent) = visit_item {
                let visit = search::callback(
                    vec![(intent, Type::Param(1))],
                    Type::Enum(control_enum, vec![]),
                );
                inputs.push(("visit", Read, visit));
                (Type::Void, vec![])
            } else {
                (
                    Type::Option(Box::new(Type::Param(1))),
                    vec![DependencySource::broad(0)],
                )
            };
            self.checked.traits.push(CheckedTrait {
                name: name.into(),
                is_pub: true,
                is_builtin: true,
                generics: GenericParams {
                    params: ["Item", "E"]
                        .into_iter()
                        .map(|name| GenericParam {
                            callable: None,
                            name: name.into(),
                            bounds: Vec::new(),
                            implicit: false,
                            const_ty: None,
                            default: None,
                        })
                        .collect(),
                    predicates: Vec::new(),
                },
                defaults: vec![None, Some(Type::Never)],
                supertraits: Vec::new(),
                assoc_types: Vec::new(),
                methods: vec![CheckedTraitMethod {
                    lending: Default::default(),
                    name: method.into(),
                    portable: false,
                    generics: GenericParams::default(),
                    params: io::params(&inputs),
                    return_ty,
                    result_header_err: Some(Type::Param(2)),
                    from_sources,
                    default_body: None,
                    span,
                }],
                span,
            });
            id
        };
        use ParamIntent::{Mut, Read, Take};
        let each_trait = traversal("Each", "each", Read, Some(Read));
        let pull_trait = traversal("Pull", "next", Mut, None);
        let each_mut_trait = traversal("EachMut", "each_mut", Mut, Some(Mut));
        let each_take_trait = traversal("EachTake", "each_take", Take, Some(Take));

        let (hash_trait, hasher_trait, allocation_error_enum) = self.register_hash(equal_trait);
        let pool_error_enum = self.register_pool_error();
        self.checked.builtins = Builtins {
            pool_error_enum,
            copy_trait,
            real_trait,
            clone_trait,
            equal_trait,
            hash_trait,
            hasher_trait,
            allocation_error_enum,
            order_trait,
            partial_order_trait,
            debug_trait,
            drop_trait,
            write_trait,
            progress_write_trait,
            control_enum,
            each_trait,
            pull_trait,
            each_mut_trait,
            each_take_trait,
            ordering_enum,
            io_error_enum,
            math_constants: math::MathConstants::register(&mut self.checked.consts, span),
            ..Builtins::default()
        };
        let b = self.checked.builtins;
        assert_eq!(
            self.checked.traits[b.structural_debug().0].name,
            "$StructuralDebug"
        );
        for (id, name) in [
            (b.try_clone_trait(), "TryClone"),
            (b.infallible_try_clone(), "$InfallibleTryClone"),
        ] {
            let tr = &mut self.checked.traits[id.0];
            assert_eq!(tr.name, name);
            tr.assoc_types.push(CheckedAssocType {
                name: "Error".into(),
                bounds: vec![],
                span,
            });
            let method = &mut tr.methods[0];
            method.name = "try_clone".into();
            method.result_header_err = Some(Type::AssocProj {
                base: Box::new(Type::Param(0)),
                trait_ref: io::trait_ref(id),
                assoc: "Error".into(),
            });
        }
        self.register_transfer_markers();
        for (index, (name, method, op)) in operators::OPERATORS.into_iter().enumerate() {
            let id = self.operator_requirement(
                name,
                method,
                matches!(op, Operator::Binary(_)),
                Type::Param(0),
                Some(self.checked.builtins.storable_trait),
            );
            self.checked.builtins.operator_traits[index] = id;
            if matches!(op, Operator::Binary(_)) {
                self.checked.builtins.compound_updates[index] =
                    Some(self.build_compound_update(id));
            }
        }
        for id in [
            write_trait,
            progress_write_trait,
            b.try_clone_trait(),
            b.infallible_try_clone(),
        ] {
            self.checked.traits[id.0].assoc_types[0]
                .bounds
                .push(TraitRef {
                    trait_id: self.checked.builtins.storable_trait,
                    args: vec![],
                });
        }
        self.register_compute();
        self.register_simd_traits();
        self.register_gpu();
        self.register_sync();
        self.register_hosted_sync();
        self.register_scope();
        self.register_time();
        self.register_map();
        self.register_pool();
        self.register_arena();
        self.register_list();
        self.register_span_accessors();
        self.register_deque();
        self.register_push_methods();
        self.register_box();
        self.register_search_defaults();
        self.register_sum_methods();
        self.register_mut_methods();
        self.register_integer_arithmetic();
    }

    fn register_integer_arithmetic(&mut self) {
        use IntegerOp::{WrappingAdd, WrappingMul, WrappingSub};
        use ParamIntent::Read;
        for ty in [
            Type::Int,
            Type::UInt,
            Type::I8,
            Type::I16,
            Type::I32,
            Type::I64,
            Type::U8,
            Type::U16,
            Type::U32,
            Type::U64,
        ] {
            let name = ty.display_name(&self.checked);
            let (signed, bits) = ty.integer_layout().unwrap();
            self.register_integer_bits(&ty, bits);
            let ps = io::params(&[("self", Read, ty.clone()), ("other", Read, ty.clone())]);
            for (suffix, op) in [
                ("add", WrappingAdd),
                ("sub", WrappingSub),
                ("mul", WrappingMul),
            ] {
                // The Result form of the integer intrinsic retains the overflow
                // flag alongside the low bits instead of discarding it.
                let checked = io::io_function(
                    &format!("try_{suffix}"),
                    ps.clone(),
                    ty.clone(),
                    Some(Type::NumericError),
                );
                let checked =
                    self.primitive(BuiltinOp::Integer(op), Some(ty.clone()), checked, None);
                self.checked.portable_functions.insert(checked);
                let limit = if !signed {
                    if op == WrappingSub {
                        format!("{name}.min")
                    } else {
                        format!("{name}.max")
                    }
                } else {
                    let negative = if op == WrappingMul {
                        "(self < 0) != (other < 0)"
                    } else {
                        "self < 0"
                    };
                    format!("if {negative} {{ {name}.min }} else {{ {name}.max }}")
                };
                let mut sat = io::io_function(
                    &format!("saturating_{suffix}"),
                    ps.clone(),
                    ty.clone(),
                    None,
                );
                sat.inherent_on = Some(ty.clone());
                let body = format!(
                    "fn body() {{
                    return match self.try_{suffix}(other) {{
                        Ok(x) => x,
                        Err(_) => {limit},
                    }}
                }}"
                );
                self.check_io_body(&mut sat, &body);
                let sat = self.push_io_function(sat);
                self.checked.portable_functions.insert(sat);
            }
        }
    }

    fn register_integer_bits(&mut self, ty: &Type, bits: u32) {
        use ParamIntent::Read;
        let scalar = ty.display_name(&self.checked);
        let mut method = |name: &str, count: bool, body: &str| {
            let mut ps = vec![("self", Read, ty.clone())];
            if count {
                ps.push(("count", Read, ty.clone()));
            }
            let mut f = io::io_function(name, io::params(&ps), ty.clone(), None);
            f.inherent_on = Some(ty.clone());
            self.check_io_body(&mut f, &format!("fn body() {{ {body} }}"));
            let id = self.push_io_function(f);
            self.checked.portable_functions.insert(id);
        };
        method(
            "trailing_zeros",
            false,
            "return (~self & self.wrapping_sub(1)).count_ones()",
        );
        // Smear the highest set bit downwards. Sign extension changes no
        // bits above that bit, even for a negative input.
        let mut leading = String::from("var x = self; ");
        for shift in (0..bits.ilog2()).map(|n| 1 << n) {
            leading.push_str(&format!("x = x | x.wrapping_shr({shift}); "));
        }
        leading.push_str("return (~x).count_ones()");
        method("leading_zeros", false, &leading);
        let swap = if bits == 8 {
            "self".into()
        } else {
            (0..bits)
                .step_by(8)
                .map(|shift| {
                    format!(
                        "(self.wrapping_shr({shift}) & 255).wrapping_shl({})",
                        bits - 8 - shift
                    )
                })
                .collect::<Vec<_>>()
                .join(" | ")
        };
        method("swap_bytes", false, &format!("return {swap}"));
        // Clear the sign extension from the right-shifted half. Both
        // wrapping shifts mask their counts, including zero and T.min.
        method(
            "rotate_left",
            true,
            &format!(
                "let zero: {scalar} = 0
            let right = zero.wrapping_sub(count)
            return self.wrapping_shl(count) | (self.wrapping_shr(right) & ~(~zero).wrapping_shl(count))"
            ),
        );
        method(
            "rotate_right",
            true,
            &format!("let zero: {scalar} = 0; return self.rotate_left(zero.wrapping_sub(count))"),
        );
    }

    fn register_mut_methods(&mut self) {
        let elem = Type::Param(0);
        let mut_view = Type::Mut(Box::new(elem.clone()));
        for (name, intent) in [("access", ParamIntent::Mut), ("inspect", ParamIntent::Read)] {
            let id = self.register_container_intrinsic(
                name,
                mut_view.clone(),
                Some("T"),
                vec![("self", intent, mut_view.clone())],
                Type::CaptureAddress,
                None,
                vec![],
                BuiltinOp::MutTarget,
            );
            self.checked.functions[id.0].project_item(elem.clone(), true);
        }
    }

    // Check the generic bodies once. Ordinary match, call and cleanup lowering
    // then transfer only the active payload, including through scoped closures.
    fn register_sum_methods(&mut self) {
        use ParamIntent::{Read, Take};
        let t = Type::Param(0);
        let e = Type::Param(1);
        let u = Type::Param(2);
        let option = Type::Option(Box::new(t.clone()));
        let result = Type::result(t.clone(), e.clone());
        let mapped = Type::result(u.clone(), e.clone());
        let mapped_option = Type::Option(Box::new(e.clone()));
        let inherited = |index| DependencySource::inherited(index, vec![]);
        let callback = |input: Type, output: Type| {
            Type::Callable(Box::new(CallableSignature {
                effects: CallableEffects {
                    from: vec![inherited(0)],
                    ..Default::default()
                },
                abi: CallableAbi::Native,
                owned: false,
                send: false,
                share: false,
                mode: CallableMode::Serial,
                params: vec![(Take, input)],
                result: output,
            }))
        };
        let mut method = |owner: &Type, name: &str, arg: Option<Type>, ret, body: &str| {
            let consumes = arg.is_some();
            let mut ps = vec![("self", if consumes { Take } else { Read }, owner.clone())];
            if let Some(arg) = arg {
                ps.push(if name == "ok_or" {
                    ("err", Take, arg)
                } else {
                    ("f", Read, arg)
                });
            }
            let mut f = io::io_function(name, io::params(&ps), ret, None);
            f.inherent_on = Some(owner.clone());
            let owner_params: &[&str] = if matches!(owner, Type::Option(_)) {
                &["T"]
            } else {
                &["T", "E"]
            };
            f.impl_generic_count = owner_params.len();
            let output = match name {
                "ok_or" => "E",
                "map_err" => "F",
                _ => "U",
            };
            f.generics.params = owner_params
                .iter()
                .copied()
                .chain(consumes.then_some(output))
                .map(|name| GenericParam {
                    callable: None,
                    name: name.into(),
                    bounds: vec![],
                    implicit: false,
                    const_ty: None,
                    default: None,
                })
                .collect();
            if consumes {
                f.from_sources.push(inherited(0));
                if name == "ok_or" {
                    f.from_sources.push(inherited(1));
                }
            }
            self.check_io_body(&mut f, &format!("fn body() {{ {body} }}"));
            self.push_io_function(f);
        };
        method(
            &option,
            "is_some",
            None,
            Type::Bool,
            "return match self { Some(_) => true, None => false }",
        );
        method(
            &option,
            "is_none",
            None,
            Type::Bool,
            "return match self { Some(_) => false, None => true }",
        );
        method(
            &result,
            "is_ok",
            None,
            Type::Bool,
            "return match self { Ok(_) => true, Err(_) => false }",
        );
        method(
            &result,
            "is_err",
            None,
            Type::Bool,
            "return match self { Ok(_) => false, Err(_) => true }",
        );
        method(
            &option,
            "map",
            Some(callback(t.clone(), e.clone())),
            mapped_option.clone(),
            "return match take self { Some(x) => Some(f(take x)), None => None }",
        );
        method(
            &option,
            "and_then",
            Some(callback(t.clone(), mapped_option.clone())),
            mapped_option,
            "return match take self { Some(x) => f(take x), None => None }",
        );
        method(
            &option,
            "ok_or",
            Some(e.clone()),
            result.clone(),
            "return match take self { Some(x) => Ok(take x), None => Err(take err) }",
        );
        method(
            &result,
            "map",
            Some(callback(t.clone(), u.clone())),
            mapped.clone(),
            "return match take self { Ok(x) => Ok(f(take x)), Err(e) => Err(take e) }",
        );
        method(
            &result,
            "map_err",
            Some(callback(e, u.clone())),
            Type::result(t.clone(), u),
            "return match take self { Ok(x) => Ok(take x), Err(e) => Err(f(take e)) }",
        );
        method(
            &result,
            "and_then",
            Some(callback(t, mapped.clone())),
            mapped,
            "return match take self { Ok(x) => f(take x), Err(e) => Err(take e) }",
        );
    }

    fn register_span_accessors(&mut self) {
        let elem = Type::Param(0);
        let span = Type::Span(Box::new(elem.clone()));
        let mut_span = Type::MutSpan(Box::new(elem.clone()));
        for (name, owner, self_intent) in [
            ("inspect", span, ParamIntent::Read),
            ("inspect", mut_span.clone(), ParamIntent::Read),
            ("entry", mut_span, ParamIntent::Mut),
        ] {
            let id = self.register_container_intrinsic(
                name,
                owner.clone(),
                Some("T"),
                vec![
                    ("self", self_intent, owner),
                    ("index", ParamIntent::Read, Type::Int),
                ],
                Type::CaptureAddress,
                None,
                vec![],
                BuiltinOp::SpanInspect,
            );
            self.checked.functions[id.0].project_item(elem.clone(), false);
        }
    }

    fn operator_requirement(
        &mut self,
        name: &str,
        method: &str,
        binary: bool,
        return_ty: Type,
        supertrait: Option<TraitId>,
    ) -> TraitId {
        let span = builtin_span();
        let id = TraitId(self.checked.traits.len());
        let mut params = vec![("self", ParamIntent::Read, Type::Param(0))];
        if binary {
            params.push(("other", ParamIntent::Read, Type::Param(0)));
        }
        self.checked.traits.push(CheckedTrait {
            name: name.into(),
            is_pub: true,
            is_builtin: true,
            generics: GenericParams::default(),
            defaults: vec![],
            assoc_types: vec![],
            supertraits: supertrait.into_iter().map(io::trait_ref).collect(),
            methods: vec![CheckedTraitMethod {
                lending: Default::default(),
                name: method.into(),
                portable: false,
                generics: GenericParams::default(),
                params: io::params(&params),
                return_ty,
                result_header_err: None,
                from_sources: vec![],
                default_body: None,
                span,
            }],
            span,
        });
        id
    }

    // A mut argument evaluates the destination once, before the read operand.
    // Normal assignment drops the previous value only after the witness returns.
    fn build_compound_update(&mut self, trait_id: TraitId) -> FnId {
        let span = builtin_span();
        let ty = Type::Param(0);
        let params = io::params(&[
            ("dst", ParamIntent::Mut, ty.clone()),
            ("rhs", ParamIntent::Read, ty.clone()),
        ]);
        let mut f = io::io_function(
            &format!("__update_{}", trait_id.0),
            params,
            Type::Void,
            None,
        );
        f.is_pub = false;
        f.generics.params.push(GenericParam {
            callable: None,
            name: "T".into(),
            bounds: vec![io::trait_ref(trait_id)],
            implicit: false,
            const_ty: None,
            default: None,
        });
        f.locals = f
            .params
            .iter()
            .map(|p| CheckedLocal {
                name: p.name.clone(),
                ty: ty.clone(),
                mutable: p.intent.access() == ParamIntent::Mut,
                borrowed: false,
                span,
            })
            .collect();
        let mut node = |kind, acquisition| {
            let id = ExprId(self.next_expr);
            self.next_expr += 1;
            CheckedExpr {
                id,
                span,
                ty: ty.clone(),
                origins: OriginSet::new(),
                loans: vec![],
                acquisition,
                kind,
            }
        };
        let place = |index| CheckedPlace {
            root: LocalId(index),
            projections: vec![],
            ty: ty.clone(),
            span,
        };
        let args = (0..2)
            .map(|parameter| CheckedArgument {
                parameter,
                acquisition: Acquisition::Read,
                value: node(
                    CheckedExprKind::Place(place(parameter)),
                    Some(Acquisition::Read),
                ),
            })
            .collect();
        let call = CallTarget::TraitMethod {
            trait_id,
            method_index: 0,
            receiver_ty: ty.clone(),
            trait_args: vec![],
            fn_args: vec![],
        };
        let value = node(CheckedExprKind::Call(call, args), None);
        f.body.statements.push(CheckedStmt::Assign {
            place: place(0),
            op: None,
            value,
        });
        f.body.exit = Some(Exit::Return);
        self.push_io_function(f)
    }

    fn build_write_progress_default(
        &mut self,
        progress_write_trait: TraitId,
        pw_err: &Type,
        span: Span,
    ) -> FnId {
        let mut next_id = || {
            let id = ExprId(self.next_expr);
            self.next_expr += 1;
            id
        };
        let bytes_ty = Type::Span(Box::new(Type::U8));
        let outcome_ty = Type::result(Type::Void, pw_err.clone());
        let pair_ty = Type::Tuple(vec![Type::Int, outcome_ty.clone()]);
        let make_expr =
            |id: ExprId, ty: Type, acq: Option<Acquisition>, kind: CheckedExprKind| CheckedExpr {
                id,
                span,
                ty,
                origins: OriginSet::new(),
                loans: Vec::new(),
                acquisition: acq,
                kind,
            };
        let self_arg = make_expr(
            next_id(),
            Type::Param(0),
            Some(Acquisition::Mut),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(0),
                projections: Vec::new(),
                ty: Type::Param(0),
                span,
            }),
        );
        let bytes_arg = make_expr(
            next_id(),
            bytes_ty.clone(),
            Some(Acquisition::Read),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(1),
                projections: Vec::new(),
                ty: bytes_ty.clone(),
                span,
            }),
        );
        let call_write_some = make_expr(
            next_id(),
            pair_ty.clone(),
            None,
            CheckedExprKind::Call(
                CallTarget::TraitMethod {
                    trait_id: progress_write_trait,
                    method_index: 0,
                    receiver_ty: Type::Param(0),
                    trait_args: Vec::new(),
                    fn_args: Vec::new(),
                },
                vec![
                    CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Mut,
                        value: self_arg,
                    },
                    CheckedArgument {
                        parameter: 1,
                        acquisition: Acquisition::Read,
                        value: bytes_arg,
                    },
                ],
            ),
        );
        let bind_stmt = CheckedStmt::Bind {
            pattern: CheckedPattern {
                ty: pair_ty,
                span,
                kind: CheckedPatternKind::Tuple(vec![
                    CheckedPattern {
                        ty: Type::Int,
                        span,
                        kind: CheckedPatternKind::Bind(LocalId(2)),
                    },
                    CheckedPattern {
                        ty: outcome_ty.clone(),
                        span,
                        kind: CheckedPatternKind::Bind(LocalId(3)),
                    },
                ]),
            },
            value: call_write_some,
            otherwise: None,
        };
        let outcome_place = make_expr(
            next_id(),
            outcome_ty,
            Some(Acquisition::Move),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(3),
                projections: Vec::new(),
                ty: Type::result(Type::Void, pw_err.clone()),
                span,
            }),
        );
        let prop_expr = make_expr(
            next_id(),
            Type::Void,
            None,
            CheckedExprKind::Propagate {
                value: Box::new(outcome_place),
                failure: Some(Exit::Fail),
                cleanup: Vec::new(),
            },
        );
        let accepted_tail = make_expr(
            next_id(),
            Type::Int,
            Some(Acquisition::Copy),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(2),
                projections: Vec::new(),
                ty: Type::Int,
                span,
            }),
        );
        let id = FnId(self.checked.functions.len());
        self.checked.functions.push(CheckedFunction {
            lending: Default::default(),
            name: "write_progress".into(),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 1,
            is_pub: true,
            is_builtin: true,
            generics: GenericParams {
                params: vec![GenericParam {
                    callable: None,
                    name: "Self".into(),
                    bounds: vec![TraitRef {
                        trait_id: progress_write_trait,
                        args: Vec::new(),
                    }],
                    implicit: false,
                    const_ty: None,
                    default: None,
                }],
                predicates: Vec::new(),
            },
            params: vec![
                CheckedParam {
                    local: LocalId(0),
                    name: "self".into(),
                    intent: ParamIntent::Mut,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty: Type::Param(0),
                    span,
                },
                CheckedParam {
                    local: LocalId(1),
                    name: "bytes".into(),
                    intent: ParamIntent::Read,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty: bytes_ty.clone(),
                    span,
                },
            ],
            return_ty: Type::Int,
            result_header_err: Some(pw_err.clone()),
            from_sources: Vec::new(),
            locals: vec![
                CheckedLocal {
                    name: "self".into(),
                    ty: Type::Param(0),
                    mutable: true,
                    borrowed: false,
                    span,
                },
                CheckedLocal {
                    name: "bytes".into(),
                    ty: bytes_ty,
                    mutable: false,
                    borrowed: false,
                    span,
                },
                CheckedLocal {
                    name: "accepted".into(),
                    ty: Type::Int,
                    mutable: false,
                    borrowed: false,
                    span,
                },
                CheckedLocal {
                    name: "outcome".into(),
                    ty: Type::result(Type::Void, pw_err.clone()),
                    mutable: false,
                    borrowed: false,
                    span,
                },
            ],
            body: CheckedBlock {
                span,
                statements: vec![bind_stmt, CheckedStmt::Expression(prop_expr)],
                tail: Some(Box::new(accepted_tail)),
                ty: Type::Int,
                cleanup: Vec::new(),
                exit: Some(Exit::ReturnOk),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });
        id
    }
}
