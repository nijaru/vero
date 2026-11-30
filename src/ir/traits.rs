//! Coherent nominal-wide trait witnesses. Each entry identifies an already
//! registered implementation and its checked method identities.
use super::{CheckedProgram, Ty, origins::Origin, parameters::Substitution};
use crate::source::Span;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Nominal {
    Record(usize),
    Enum(usize),
}

impl Nominal {
    fn of(ty: &Ty) -> Option<Self> {
        match ty {
            Ty::Record(id, _) => Some(Self::Record(*id)),
            Ty::Enum(id, _) => Some(Self::Enum(*id)),
            _ => None,
        }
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
        let (types, origins) = Substitution::nominal_implementation(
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
    pub by_nominal: BTreeMap<Nominal, BTreeMap<usize, TraitWitness>>,
    // A public signature selects the route. Every selected body must prove
    // the exact relay before the checked program can be published.
    pub bound_relays: BTreeMap<usize, BoundRelay>,
}

impl Traits {
    pub fn for_type(&self, ty: &Ty) -> Option<&BTreeMap<usize, TraitWitness>> {
        self.by_nominal.get(&Nominal::of(ty)?)
    }

    pub fn implementation(&self, ty: &Ty, trait_id: usize) -> Option<usize> {
        Some(self.for_type(ty)?.get(&trait_id)?.implementation)
    }
}
