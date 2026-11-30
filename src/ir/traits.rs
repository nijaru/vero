//! Coherent trait witnesses. Each head covers a whole family of applications.
//! Each witness names a registered implementation and its checked methods.
use super::{
    CheckedProgram, Ty,
    loans::Access,
    origins::Origin,
    parameters::{Argument, Substitution},
};
use crate::source::Span;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Head {
    Record(usize),
    Enum(usize),
    SharedSlice,
}

#[derive(Clone, Copy)]
pub(crate) enum ArgumentRef<'a> {
    Type(&'a Ty),
    Origin(Origin),
}

impl Head {
    pub fn of(ty: &Ty) -> Option<Self> {
        match ty {
            Ty::Record(id, _) => Some(Self::Record(*id)),
            Ty::Enum(id, _) => Some(Self::Enum(*id)),
            Ty::Reference {
                access: Access::Shared,
                referent,
                ..
            } if matches!(referent.as_ref(), Ty::Slice(_)) => Some(Self::SharedSlice),
            _ => None,
        }
    }

    pub fn arguments(ty: &Ty) -> impl Iterator<Item = ArgumentRef<'_>> {
        let (nominal, shared) = match ty {
            Ty::Record(_, arguments) | Ty::Enum(_, arguments) => (arguments.as_slice(), None),
            Ty::Reference {
                access: Access::Shared,
                referent,
                origin,
            } => {
                let Ty::Slice(item) = referent.as_ref() else {
                    unreachable!("checked shared slice trait head");
                };
                (
                    &[][..],
                    Some([ArgumentRef::Origin(*origin), ArgumentRef::Type(item)]),
                )
            }
            _ => unreachable!("checked trait head"),
        };
        nominal
            .iter()
            .map(|arg| match arg {
                Argument::Type(ty) => ArgumentRef::Type(ty),
                Argument::Origin(origin) => ArgumentRef::Origin(*origin),
            })
            .chain(shared.into_iter().flatten())
    }
}

pub(crate) struct TraitWitness {
    pub implementation: usize,
    pub methods: BTreeMap<usize, usize>,
    pub span: Span,
}

// The subject is a checked binder of the calling template, not an extra
// source argument. The method identifies a requirement of this exact trait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BoundMethod {
    pub trait_id: usize,
    pub requirement: usize,
    pub subject: usize,
}

impl BoundMethod {
    pub fn select(
        self,
        program: &CheckedProgram,
        subject: &Ty,
    ) -> Option<(usize, Vec<Ty>, Vec<Origin>)> {
        let witness = program.traits.for_type(subject)?.get(&self.trait_id)?;
        let function = witness.methods[&self.requirement];
        let (types, origins) = Substitution::trait_implementation(
            witness.implementation,
            &program.implementations[witness.implementation],
            subject,
        )
        .into_arguments();
        Some((function, types, origins))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RelayKind {
    Step,
    Consume,
}

#[derive(Clone, Copy)]
pub(crate) struct BoundRelay {
    pub method: BoundMethod,
    pub kind: RelayKind,
}

#[derive(Default)]
pub(crate) struct Traits {
    pub names: Vec<String>,
    pub by_head: BTreeMap<Head, BTreeMap<usize, TraitWitness>>,
    // A public signature selects the route. Every selected body must prove
    // the exact relay before the checked program can be published.
    pub bound_relays: BTreeMap<usize, BoundRelay>,
}

impl Traits {
    pub fn for_type(&self, ty: &Ty) -> Option<&BTreeMap<usize, TraitWitness>> {
        self.by_head.get(&Head::of(ty)?)
    }

    pub fn implementation(&self, ty: &Ty, trait_id: usize) -> Option<usize> {
        Some(self.for_type(ty)?.get(&trait_id)?.implementation)
    }
}
