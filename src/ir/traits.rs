//! Coherent nominal-wide trait witnesses. Each entry identifies an already
//! registered implementation and its checked method identities.
use super::Ty;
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
    pub methods: BTreeMap<String, usize>,
    pub span: Span,
}

#[derive(Default)]
pub(crate) struct Traits {
    pub names: Vec<String>,
    pub by_nominal: BTreeMap<Nominal, BTreeMap<usize, TraitWitness>>,
}

impl Traits {
    pub fn for_type(&self, ty: &Ty) -> Option<&BTreeMap<usize, TraitWitness>> {
        self.by_nominal.get(&Nominal::of(ty)?)
    }

    pub fn implementation(&self, ty: &Ty, trait_id: usize) -> Option<usize> {
        Some(self.for_type(ty)?.get(&trait_id)?.implementation)
    }
}
