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
    }

    pub(in crate::checked) fn simd_type(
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
        Ok(ty)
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
