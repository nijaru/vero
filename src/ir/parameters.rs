use super::{
    Ty,
    origins::{Origin, Owner},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TypeParameter {
    pub owner: Owner,
    pub index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Parameter {
    Type(usize),
    Origin(usize),
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Parameters {
    pub types: Vec<String>,
    pub origins: Vec<String>,
    pub order: Vec<Parameter>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Argument {
    Type(Ty),
    Origin(Origin),
}

impl Parameters {
    pub fn rigid_arguments(&self, owner: Owner) -> Vec<Argument> {
        self.order
            .iter()
            .map(|parameter| match parameter {
                Parameter::Type(index) => Argument::Type(Ty::Parameter(TypeParameter {
                    owner,
                    index: *index,
                })),
                Parameter::Origin(index) => Argument::Origin(Origin::Parameter {
                    owner,
                    index: *index,
                }),
            })
            .collect()
    }
}

// Elaborated arguments always follow declaration order, even when source
// applications omit origin slots. Indices address separate rigid namespaces;
// an origin is never fabricated to stand in for a type parameter.
pub(crate) struct Substitution<'a> {
    owner: Owner,
    types: Vec<&'a Ty>,
    origins: Vec<Origin>,
}

impl<'a> Substitution<'a> {
    pub fn new(owner: Owner, parameters: &Parameters, arguments: &'a [Argument]) -> Self {
        assert_eq!(
            parameters.order.len(),
            arguments.len(),
            "checked argument arity"
        );
        let mut types = Vec::new();
        let mut origins = Vec::new();
        for (parameter, argument) in parameters.order.iter().zip(arguments) {
            match (parameter, argument) {
                (Parameter::Type(index), Argument::Type(ty)) => {
                    assert_eq!(*index, types.len());
                    types.push(ty);
                }
                (Parameter::Origin(index), Argument::Origin(origin)) => {
                    assert_eq!(*index, origins.len());
                    origins.push(*origin);
                }
                _ => unreachable!("checked argument kind"),
            }
        }
        Self {
            owner,
            types,
            origins,
        }
    }

    pub fn function(function: usize, types: &'a [Ty], origins: &[Origin]) -> Self {
        Self::for_owner(Owner::Function(function), types, origins)
    }

    pub fn for_owner(owner: Owner, types: &'a [Ty], origins: &[Origin]) -> Self {
        Self {
            owner,
            types: types.iter().collect(),
            origins: origins.to_vec(),
        }
    }

    // Check the substituted tree before cloning any argument occurrences.
    // Arguments are simultaneous substitutions, not recursively substituted.
    pub fn node_count(&self, ty: &Ty, limit: usize) -> Option<usize> {
        let mut pending = vec![(ty, true)];
        let mut count = 0;
        while let Some((ty, replace)) = pending.pop() {
            if replace
                && let Ty::Parameter(parameter) = ty
                && parameter.owner == self.owner
            {
                pending.push((self.types[parameter.index], false));
                continue;
            }
            count += 1;
            if count > limit {
                return None;
            }
            match ty {
                Ty::Reference { referent, .. } | Ty::List(referent) | Ty::Slice(referent) => {
                    pending.push((referent, replace))
                }
                Ty::Result(ok, error) => {
                    pending.extend([(ok.as_ref(), replace), (error.as_ref(), replace)])
                }
                _ => pending.extend(ty.terms().map(|child| (child, replace))),
            }
        }
        Some(count)
    }

    pub fn origin(&self, origin: Origin) -> Origin {
        match origin {
            Origin::Parameter { owner, index } if owner == self.owner => self.origins[index],
            other => other,
        }
    }

    pub fn ty(&self, ty: &Ty) -> Ty {
        ty.substitute_parameters(&|origin| self.origin(origin), &|parameter| {
            if parameter.owner == self.owner {
                self.types[parameter.index].clone()
            } else {
                Ty::Parameter(parameter)
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum TypeRequirement {
    Outlives { ty: Ty, origin: Origin },
    Copy(Ty),
    Sized(Ty),
    Trait { ty: Ty, trait_id: usize },
}

impl TypeRequirement {
    pub fn ty(&self) -> &Ty {
        match self {
            Self::Outlives { ty, .. }
            | Self::Trait { ty, .. }
            | Self::Copy(ty)
            | Self::Sized(ty) => ty,
        }
    }

    pub fn substitute(&self, substitution: &Substitution<'_>) -> Self {
        self.map(
            |ty| substitution.ty(ty),
            |origin| substitution.origin(origin),
        )
    }

    pub fn map(
        &self,
        types: impl FnOnce(&Ty) -> Ty,
        origins: impl FnOnce(Origin) -> Origin,
    ) -> Self {
        match self {
            Self::Outlives { ty, origin } => Self::Outlives {
                ty: types(ty),
                origin: origins(*origin),
            },
            Self::Copy(ty) => Self::Copy(types(ty)),
            Self::Sized(ty) => Self::Sized(types(ty)),
            Self::Trait { ty, trait_id } => Self::Trait {
                ty: types(ty),
                trait_id: *trait_id,
            },
        }
    }
}
