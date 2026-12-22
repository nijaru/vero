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

    // Mask syntax uses the fixed operator traits. Supply actual portable
    // witnesses so a concrete call has a checked nontrapping implementation.
    fn register_mask_operators(&mut self) {
        use CheckedExprKind as C;
        let width = GenericParam {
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
            (Declaration::Simd, [TypeArgument::Type(elem), width]) => {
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
