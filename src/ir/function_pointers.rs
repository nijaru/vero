#[cfg(test)]
mod tests;

use super::{
    Ty, TypeVariable,
    origins::{Bounds, Origin, Owner},
    parameters::{Argument, TypeRequirement},
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PointerContract {
    pub origin_count: usize,
    pub bounds: Bounds,
    pub type_requirements: Vec<TypeRequirement>,
    pub params: Vec<Ty>,
    pub result: Ty,
}

impl PointerContract {
    pub fn closed(params: Vec<Ty>, result: Ty) -> Self {
        Self {
            origin_count: 0,
            bounds: Bounds::default(),
            type_requirements: vec![],
            params,
            result,
        }
    }

    // Every pointer introduces one scope, even with zero origin slots. The
    // supplied components live outside that new scope: shift their free bound
    // references while closing this owner's rigid parameters. Nested pointers
    // retain their own slots and can refer to this scope at increasing depths.
    pub fn bind(
        owner: Owner,
        origin_count: usize,
        bounds: Bounds,
        type_requirements: Vec<TypeRequirement>,
        params: Vec<Ty>,
        result: Ty,
    ) -> Self {
        Self {
            origin_count,
            bounds,
            type_requirements,
            params,
            result,
        }
        .rewrite(
            0,
            &|origin, nested| match origin {
                Origin::Parameter { owner: from, index } if from == owner => {
                    assert!(index < origin_count, "checked invocation origin slot");
                    Origin::Bound {
                        depth: nested,
                        index,
                    }
                }
                Origin::Bound { depth, index } if depth >= nested => Origin::Bound {
                    depth: depth + 1,
                    index,
                },
                other => other,
            },
            &|_, _| None,
        )
    }

    // Remove this scope. The returned components (including the domain) live
    // in the caller's scope, not beneath the removed binder. Nested scopes are
    // preserved; references past this scope decrease by one. Opening is a
    // simultaneous substitution: inserted origins are not opened again.
    pub fn open(&self, origins: &[Origin]) -> Self {
        assert_eq!(origins.len(), self.origin_count, "pointer opening arity");
        let mut opened = self.rewrite(
            0,
            &|origin, nested| {
                // The same traversal that opens canonical slots checks every
                // nested type/domain too. Temporary owners belong to elaboration,
                // never to a contract being instantiated by a consumer.
                assert!(
                    !matches!(
                        origin,
                        Origin::Parameter {
                            owner: Owner::Invocation(_),
                            ..
                        }
                    ),
                    "pointer opening requires closed invocation scopes",
                );
                open_origin(origin, nested, origins)
            },
            &|_, _| None,
        );
        opened.origin_count = 0;
        opened
    }

    fn rewrite(
        &self,
        depth: usize,
        origins: &impl Fn(Origin, usize) -> Origin,
        types: &impl Fn(&Ty, usize) -> Option<Ty>,
    ) -> Self {
        let mut bounds = Bounds::default();
        for (longer, shorter) in self.bounds.iter() {
            bounds.require(origins(longer, depth), origins(shorter, depth));
        }
        Self {
            origin_count: self.origin_count,
            bounds,
            type_requirements: self
                .type_requirements
                .iter()
                .map(|required| match required {
                    TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                        ty: ty.rewrite(depth, origins, types),
                        origin: origins(*origin, depth),
                    },
                    TypeRequirement::Copy(ty) => {
                        TypeRequirement::Copy(ty.rewrite(depth, origins, types))
                    }
                    TypeRequirement::Sized(ty) => {
                        TypeRequirement::Sized(ty.rewrite(depth, origins, types))
                    }
                })
                .collect(),
            params: self
                .params
                .iter()
                .map(|ty| ty.rewrite(depth, origins, types))
                .collect(),
            result: self.result.rewrite(depth, origins, types),
        }
    }
}

fn shift_origin(origin: Origin, by: usize) -> Origin {
    match origin {
        Origin::Bound { depth, index } => Origin::Bound {
            depth: depth + by,
            index,
        },
        other => other,
    }
}

fn open_origin(origin: Origin, nested: usize, origins: &[Origin]) -> Origin {
    match origin {
        Origin::Bound { depth, index } if depth == nested => shift_origin(origins[index], nested),
        Origin::Bound { depth, index } if depth > nested => Origin::Bound {
            depth: depth - 1,
            index,
        },
        other => other,
    }
}

fn enter_scopes(ty: Ty, depth: usize) -> Ty {
    if depth == 0 {
        ty
    } else {
        ty.shift_bound_origins(depth)
    }
}

impl Ty {
    // Open a term from an invocation template, removing its surrounding scope.
    // Unlike a FunctionPointer node, the root term does not introduce a binder.
    // The caller supplies the checked invocation's complete origin vector.
    pub fn open_bound_origins(&self, origins: &[Origin]) -> Self {
        self.rewrite(
            0,
            &|origin, nested| open_origin(origin, nested, origins),
            &|_, _| None,
        )
    }

    // The origin callback sees only free origins, in the scope of the root
    // type. Replacements enter beneath `depth` independent pointer binders.
    // Locally bound origins never reach the callback.
    pub fn substitute_parameters(
        &self,
        origins: &impl Fn(Origin) -> Origin,
        types: &impl Fn(super::parameters::TypeParameter) -> Ty,
    ) -> Self {
        self.rewrite(
            0,
            &|origin, nested| match origin {
                Origin::Bound { depth, .. } if depth < nested => origin,
                Origin::Bound { depth, index } => shift_origin(
                    origins(Origin::Bound {
                        depth: depth - nested,
                        index,
                    }),
                    nested,
                ),
                other => shift_origin(origins(other), nested),
            },
            &|ty, nested| match ty {
                Self::Parameter(parameter) => Some(enter_scopes(types(*parameter), nested)),
                _ => None,
            },
        )
    }

    // Shift only references to scopes outside this type. In particular, an
    // inserted pointer's own bound variables must not shift with its free ones.
    pub fn shift_bound_origins(&self, by: usize) -> Self {
        self.rewrite(
            0,
            &|origin, nested| match origin {
                Origin::Bound { depth, index } if depth >= nested => Origin::Bound {
                    depth: depth + by,
                    index,
                },
                other => other,
            },
            &|_, _| None,
        )
    }

    pub fn substitute_type_variables(&self, types: &impl Fn(TypeVariable) -> Ty) -> Self {
        self.rewrite(0, &|origin, _| origin, &|ty, depth| match ty {
            Self::TypeVariable(variable) => Some(enter_scopes(types(*variable), depth)),
            _ => None,
        })
    }

    pub fn substitute_numeric_variables(&self, types: &impl Fn(crate::source::Span) -> Ty) -> Self {
        self.rewrite(0, &|origin, _| origin, &|ty, depth| match ty {
            Self::NumericVariable(site) => Some(enter_scopes(types(*site), depth)),
            _ => None,
        })
    }

    // One structural walker owns binder depth and includes domain type terms.
    // Overrides are simultaneous substitutions, not recursively rewritten.
    fn rewrite(
        &self,
        depth: usize,
        origins: &impl Fn(Origin, usize) -> Origin,
        types: &impl Fn(&Ty, usize) -> Option<Ty>,
    ) -> Self {
        if let Some(ty) = types(self, depth) {
            return ty;
        }
        let arguments = |args: &[Argument]| {
            args.iter()
                .map(|arg| match arg {
                    Argument::Origin(origin) => Argument::Origin(origins(*origin, depth)),
                    Argument::Type(ty) => Argument::Type(ty.rewrite(depth, origins, types)),
                })
                .collect()
        };
        match self {
            Self::ByteView(origin) => Self::ByteView(origins(*origin, depth)),
            Self::TextView(origin) => Self::TextView(origins(*origin, depth)),
            Self::Reference {
                origin,
                access,
                referent,
            } => Self::Reference {
                origin: origins(*origin, depth),
                access: *access,
                referent: Box::new(referent.rewrite(depth, origins, types)),
            },
            Self::FunctionPointer(contract) => {
                Self::FunctionPointer(Box::new(contract.rewrite(depth + 1, origins, types)))
            }
            Self::Tuple(items) => Self::Tuple(
                items
                    .iter()
                    .map(|item| item.rewrite(depth, origins, types))
                    .collect(),
            ),
            Self::List(item) => Self::List(Box::new(item.rewrite(depth, origins, types))),
            Self::Slice(item) => Self::Slice(Box::new(item.rewrite(depth, origins, types))),
            Self::Result(ok, error) => Self::Result(
                Box::new(ok.rewrite(depth, origins, types)),
                Box::new(error.rewrite(depth, origins, types)),
            ),
            Self::Record(id, args) => Self::Record(*id, arguments(args)),
            Self::Enum(id, args) => Self::Enum(*id, arguments(args)),
            _ => self.clone(),
        }
    }

    // Native specialization keys erase the complete invocation domain as well
    // as descriptor origins. Semantic substitution deliberately cannot do this:
    // it protects bound origins and retains checking-only domain metadata.
    pub fn physical(&self) -> Self {
        self.rewrite(0, &|_, _| Origin::Static, &|ty, _| match ty {
            Self::FunctionPointer(contract) => {
                Some(Self::FunctionPointer(Box::new(PointerContract::closed(
                    contract.params.iter().map(Self::physical).collect(),
                    contract.result.physical(),
                ))))
            }
            _ => None,
        })
    }
}
