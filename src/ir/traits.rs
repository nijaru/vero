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
    Bool,
    Integer(super::IntegerType),
    Record(usize),
    Enum(usize),
    Slice(Access),
    List,
}

#[derive(Clone, Copy)]
pub(crate) enum ArgumentRef<'a> {
    Type(&'a Ty),
    Origin(Origin),
}

impl Head {
    pub fn of(ty: &Ty) -> Option<Self> {
        match ty {
            Ty::Bool => Some(Self::Bool),
            Ty::Integer(kind) => Some(Self::Integer(*kind)),
            Ty::Record(id, _) => Some(Self::Record(*id)),
            Ty::Enum(id, _) => Some(Self::Enum(*id)),
            Ty::List(_) => Some(Self::List),
            Ty::Reference {
                access, referent, ..
            } if matches!(referent.as_ref(), Ty::Slice(_)) => Some(Self::Slice(*access)),
            _ => None,
        }
    }

    pub fn arguments(ty: &Ty) -> impl Iterator<Item = ArgumentRef<'_>> {
        let (nominal, special) = match ty {
            Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
                (arguments.as_slice(), [None, None])
            }
            Ty::Bool | Ty::Integer(_) => (&[][..], [None, None]),
            Ty::List(item) => (&[][..], [Some(ArgumentRef::Type(item)), None]),
            Ty::Reference {
                referent, origin, ..
            } => {
                let Ty::Slice(item) = referent.as_ref() else {
                    unreachable!("checked slice trait head");
                };
                (
                    &[][..],
                    [
                        Some(ArgumentRef::Origin(*origin)),
                        Some(ArgumentRef::Type(item)),
                    ],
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
            .chain(special.into_iter().flatten())
    }
}

pub(crate) struct TraitWitness {
    pub implementation: usize,
    // Sorted (nominal argument position, trait id) premises, checked at use sites.
    pub guards: Vec<(usize, usize)>,
    pub methods: BTreeMap<usize, usize>,
    pub span: Span,
}

// The subject is a checked binder of the calling template, not an extra
// source argument. The method identifies a requirement of this exact trait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

    /// Apply checked method-local types after inverting the implementation
    /// head. Projections follow member identity, not override spelling or
    /// the order in which its signature first mentioned the equation.
    pub fn native_target(
        self,
        program: &CheckedProgram,
        subject: &Ty,
        method_types: Vec<Ty>,
    ) -> Option<(usize, Vec<Ty>)> {
        let (function, mut types, _) = self.select(program, subject)?;
        let actual = &program.signatures[function].parameters;
        assert_eq!(
            types.len() + method_types.len(),
            actual.types.len(),
            "checked bound call arity"
        );
        if method_types.is_empty() {
            return Some((function, types));
        }
        let required = &program.trait_signatures[self.requirement].parameters;
        let written = method_types.len() - required.associated.len();
        let required_base = required.types.len() - method_types.len();
        let actual_base = types.len();
        types.extend(method_types[..written].iter().cloned());
        for mapped in &actual.associated {
            let slot = required
                .associated
                .iter()
                .find(|slot| {
                    slot.subject - required_base == mapped.subject - actual_base
                        && slot.trait_id == mapped.trait_id
                        && slot.member == mapped.member
                })
                .expect("checked bound method projection");
            types.push(method_types[slot.index - required_base].clone());
        }
        assert_eq!(types.len(), actual.types.len(), "checked bound call arity");
        Some((function, types))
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WritableReceiver {
    Scalar(super::parameters::TypeParameter),
    Projected(ProjectedReceiver),
}

impl WritableReceiver {
    pub fn parameter(self) -> usize {
        match self {
            Self::Scalar(_) => 0,
            Self::Projected(effect) => effect.parameter,
        }
    }

    pub fn subject(self) -> super::parameters::TypeParameter {
        match self {
            Self::Scalar(subject) => subject,
            Self::Projected(effect) => effect.subject,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ProjectedReceiver {
    // The opaque element of the first shared input, either its referent or
    // the single inherited parameter of a nominal receiver.
    pub independent_shared: Option<super::parameters::TypeParameter>,
    pub parameter: usize,
    pub subject: super::parameters::TypeParameter,
    pub error: super::parameters::TypeParameter,
    pub method: BoundMethod,
}

#[derive(Default)]
pub(crate) struct Traits {
    pub names: Vec<String>,
    pub by_head: BTreeMap<Head, BTreeMap<usize, TraitWitness>>,
    pub callable_methods: BTreeMap<Head, usize>,
    // A public signature selects the route. Every selected body must prove
    // the exact relay before the checked program can be published.
    pub bound_relays: BTreeMap<usize, BoundRelay>,
    // The one opaque receiver and optional independent result are selected
    // from the public signature and requirements, never from the calling body.
    pub writable_receivers: BTreeMap<usize, WritableReceiver>,
}

impl Traits {
    pub fn for_type(&self, ty: &Ty) -> Option<&BTreeMap<usize, TraitWitness>> {
        self.by_head.get(&Head::of(ty)?)
    }

    /// Structural candidate only, not evidence that the witness's guards hold.
    pub fn implementation_for_head(&self, ty: &Ty, trait_id: usize) -> Option<usize> {
        Some(self.for_type(ty)?.get(&trait_id)?.implementation)
    }
}
