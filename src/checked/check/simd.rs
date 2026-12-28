use super::*;

impl Checker<'_> {
    pub(super) fn register_simd_traits(&mut self) {
        let mut register = |name: &str, is_pub: bool, supertraits| {
            let id = TraitId(self.checked.traits.len());
            self.checked.traits.push(CheckedTrait {
                name: name.into(),
                is_pub,
                is_builtin: true,
                generics: GenericParams::default(),
                defaults: Vec::new(),
                supertraits,
                assoc_types: Vec::new(),
                methods: Vec::new(),
                span: builtin_span(),
            });
            id
        };
        let copy = TraitRef {
            trait_id: self.checked.builtins.copy_trait,
            args: Vec::new(),
        };
        let zeroable = TraitRef {
            trait_id: self.checked.builtins.zeroable_trait,
            args: Vec::new(),
        };
        self.checked.builtins.simd_lane_trait = register("SimdLane", true, vec![copy, zeroable]);
        self.checked.builtins.simd_width_trait = register("SIMD width 1..=64", false, Vec::new());
        self.register_mask_operators();
    }

    pub(super) fn register_simd_helpers(&mut self) {
        use ParamIntent::{Mut, Read};
        let b = self.checked.builtins;
        let span = builtin_span();

        // std.simd.preferred_width[T: SimdLane]() -> int
        let lane_param = GenericParam {
            callable: None,
            name: "T".into(),
            bounds: vec![io::trait_ref(b.simd_lane_trait)],
            implicit: false,
            const_ty: None,
            default: None,
        };
        let mut pw = io::io_function("preferred_width", vec![], Type::Int, None);
        pw.generics.params.push(lane_param.clone());
        let pw_id = self.primitive(BuiltinOp::SimdPreferredWidth(None), None, pw, None);
        self.checked.builtins.simd_preferred_width = pw_id;
        self.checked.const_functions.insert(pw_id);
        self.checked.portable_functions.insert(pw_id);

        // view [T].simd_chunks[const N: int](self) -> (opaque Each[Simd[T, N]], view [T]) from self
        // view mut [T].simd_chunks[const N: int](mut self) -> (opaque EachMut[Simd[T, N]], view mut [T]) from self
        let width_param = GenericParam {
            callable: None,
            name: "N".into(),
            bounds: vec![],
            implicit: false,
            const_ty: Some(Type::Int),
            default: None,
        };
        let width = width_param.argument(1);
        let generics = GenericParams {
            params: vec![lane_param, width_param],
            predicates: vec![(width.clone(), vec![io::trait_ref(b.simd_width_trait)])],
        };
        let args = vec![Type::Param(0), width.clone()];
        let simd_item = Type::Simd(Box::new(Type::Param(0)), Box::new(width));

        for (mutable, struct_name, trait_id, receiver_intent) in [
            (false, "$simd_chunks", b.each_trait, Read),
            (true, "$simd_chunks_mut", b.each_mut_trait, Mut),
        ] {
            let span_ty = if mutable {
                Type::MutSpan(Box::new(Type::Param(0)))
            } else {
                Type::Span(Box::new(Type::Param(0)))
            };
            let wrapper = StructId(self.checked.structs.len());
            self.checked.structs.push(CheckedStruct {
                name: struct_name.into(),
                is_pub: false,
                is_view: true,
                repr_c: false,
                is_hash: false,
                is_copy: false,
                is_clone: false,
                is_equal: false,
                is_order: false,
                is_debug: false,
                generics: generics.clone(),
                regions: vec![],
                span,
                fields: vec![CheckedField {
                    name: "items".into(),
                    ty: span_ty.clone(),
                    is_pub: false,
                    span,
                }],
            });
            let hidden = Type::Struct(wrapper, args.clone());
            let witness = TraitRef {
                trait_id,
                args: vec![simd_item.clone(), Type::Never],
            };
            let opaque = OpaqueId(self.checked.opaques.len());
            self.checked.opaques.push(CheckedOpaque {
                bounds: vec![witness.clone()],
                callable: None,
                dependent: true,
                hidden: Some(hidden.clone()),
                span,
            });
            let ret = Type::Tuple(vec![Type::Opaque(opaque, args.clone()), span_ty.clone()]);
            let mut method = io::io_function(
                "simd_chunks",
                io::params(&[("self", receiver_intent, span_ty.clone())]),
                ret,
                None,
            );
            method.generics = generics.clone();
            method.impl_generic_count = 1;
            self.primitive(
                BuiltinOp::SimdChunks { mutable, width: 0 },
                Some(span_ty),
                method,
                Some(0),
            );

            let trait_method = &self.checked.traits[trait_id.0].methods[0];
            let callback = trait_method.params[1].ty.substitute(&[
                hidden.clone(),
                simd_item.clone(),
                Type::Never,
            ]);
            let mut each_fn = io::io_function(
                &trait_method.name,
                io::params(&[
                    ("self", receiver_intent, hidden.clone()),
                    ("visit", Read, callback),
                ]),
                Type::Void,
                None,
            );
            each_fn.generics = generics.clone();
            each_fn.impl_generic_count = 2;
            let each_id = self.primitive(
                BuiltinOp::SimdChunksVisit {
                    mutable,
                    width: 0,
                    visit: None,
                },
                None,
                each_fn,
                None,
            );
            self.io_impl(hidden, witness, vec![], each_id);
            self.checked.impls.last_mut().unwrap().generics = generics.clone();
        }
    }

    // Mask syntax uses the fixed operator traits. Supply actual portable
    // witnesses so a concrete call has a checked nontrapping implementation.
    fn register_mask_operators(&mut self) {
        use CheckedExprKind as C;
        let width = GenericParam {
            callable: None,
            name: "N".into(),
            bounds: vec![],
            implicit: false,
            const_ty: Some(Type::Int),
            default: None,
        };
        let mask = Type::Mask(Box::new(width.argument(0)));
        let span = builtin_span();
        for (_, name, op) in operators::OPERATORS {
            if !op.mask() {
                continue;
            }
            let id = self.checked.builtins.operator_trait(op).unwrap();
            let mut ps = self.checked.traits[id.0].methods[0].params.clone();
            for p in &mut ps {
                p.ty = mask.clone();
            }
            let mut f = io::io_function(name, ps, mask.clone(), None);
            f.impl_generic_count = 1;
            f.generics.params.push(width.clone());
            f.generics.predicates.push((
                width.argument(0),
                vec![io::trait_ref(self.checked.builtins.simd_width_trait)],
            ));
            let mut node = |kind, acquisition| {
                let id = ExprId(self.next_expr);
                self.next_expr += 1;
                CheckedExpr {
                    id,
                    span,
                    ty: mask.clone(),
                    origins: OriginSet::new(),
                    loans: vec![],
                    acquisition,
                    kind,
                }
            };
            let mut operand = |p: &CheckedParam| {
                f.locals.push(CheckedLocal {
                    name: p.name.clone(),
                    ty: mask.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                });
                Box::new(node(
                    C::Place(CheckedPlace {
                        root: p.local,
                        projections: vec![],
                        ty: mask.clone(),
                        span,
                    }),
                    Some(Acquisition::Read),
                ))
            };
            let lhs = operand(&f.params[0]);
            let kind = match op {
                Operator::Unary(op) => C::Unary(op, lhs),
                Operator::Binary(op) => C::Binary(op, lhs, operand(&f.params[1])),
            };
            f.body.ty = mask.clone();
            f.body.tail = Some(Box::new(node(kind, None)));
            f.body.exit = Some(Exit::Return);
            let generics = f.generics.clone();
            let method = self.push_io_function(f);
            self.io_impl(mask.clone(), io::trait_ref(id), vec![], method);
            self.checked.impls.last_mut().unwrap().generics = generics;
            self.checked.portable_functions.insert(method);
        }
    }

    /// Keep the checked head until associated operations have taken their
    /// arguments. Only a value type collapses to its scalar at width one.
    pub(in crate::checked) fn simd_head(
        &mut self,
        declaration: Declaration,
        args: &[TypeArgument],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Type> {
        let ty = match (declaration, args) {
            (
                Declaration::Simd,
                [
                    TypeArgument::Type(elem) | TypeArgument::PathArg(elem),
                    width,
                ],
            ) => {
                let elem = self.ty_in(elem, env)?;
                let width = self.const_argument(width, &Type::Int, env)?;
                Type::Simd(Box::new(elem), Box::new(width))
            }
            (Declaration::Index, [bound]) => {
                Type::Index(Box::new(self.const_argument(bound, &Type::Int, env)?))
            }
            (Declaration::Mask, [width]) => {
                Type::Mask(Box::new(self.const_argument(width, &Type::Int, env)?))
            }
            (Declaration::Simd, _) => return Err(invalid(span, "expected Simd[lane type, width]")),
            (Declaration::Index, _) => return Err(invalid(span, "expected Index[bound]")),
            (Declaration::Mask, _) => return Err(invalid(span, "expected Mask[width]")),
            _ => unreachable!("SIMD type declaration"),
        };
        self.require_simd_type(&ty, env, span)?;
        Ok(ty.map_children(|t| t.normalize(&self.checked, &env.generics)))
    }

    pub(in crate::checked) fn require_simd_type(
        &self,
        ty: &Type,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        let b = self.checked.builtins;
        let (elem, width) = match ty {
            Type::Simd(elem, width) => (Some(elem.as_ref()), width),
            Type::Mask(width) => (None, width),
            _ => return Ok(()),
        };
        if let Some(elem) = elem {
            self.require_simd_bound(elem, b.simd_lane_trait, env, span)?;
        }
        self.require_simd_bound(width, b.simd_width_trait, env, span)
    }

    pub(super) fn require_nominal_bounds(
        &self,
        declaration: &GenericParams,
        args: &[Type],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        let b = self.checked.builtins;
        for (ty, bounds) in &declaration.predicates {
            for bound in bounds {
                if bound.trait_id == b.storable_trait {
                    self.require_storage("a retaining type", &ty.substitute(args), env, span)?;
                } else if [b.simd_lane_trait, b.simd_width_trait].contains(&bound.trait_id) {
                    self.require_simd_bound(&ty.substitute(args), bound.trait_id, env, span)?;
                }
            }
        }
        Ok(())
    }

    fn require_simd_bound(
        &self,
        ty: &Type,
        trait_id: TraitId,
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<()> {
        let ty = ty.normalize(&self.checked, &env.generics);
        let bound = TraitRef {
            trait_id,
            args: Vec::new(),
        };
        if ty.implements_trait(&self.checked, &env.generics, &bound) {
            return Ok(());
        }
        if env.infer_signature_constraints && ty.has_generic() {
            env.generics.predicates.push((ty, vec![bound]));
            return Ok(());
        }
        Err(invalid(
            span,
            if trait_id == self.checked.builtins.simd_width_trait {
                format!(
                    "SIMD width must be in 1..=64, found {}",
                    ty.display_in(&self.checked, &env.generics)
                )
            } else {
                format!(
                    "{} does not implement SimdLane",
                    ty.display_in(&self.checked, &env.generics)
                )
            },
        ))
    }
}
