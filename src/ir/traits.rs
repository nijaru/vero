//! Coherent trait witnesses. Each head covers a whole family of applications.
//! Each witness names a registered implementation and its checked methods.
use super::{
    CheckedProgram, Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Argument, AssociatedSlot, TypeParameter, TypeRequirement},
};
use crate::source::Span;
use std::collections::BTreeMap;

mod projections;
pub(crate) use projections::ProjectionError;
pub(crate) const MAX_WITNESS_NODES: usize = 65_536;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Head {
    Bool,
    Integer(super::IntegerType),
    Record(usize),
    Enum(usize),
    Slice(Access),
    ExclusiveReference,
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
            Ty::Reference {
                access: Access::Exclusive,
                ..
            } => Some(Self::ExclusiveReference),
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
                let item = match referent.as_ref() {
                    Ty::Slice(item) => item,
                    referent => referent,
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
    pub premises: Premises,
    pub methods: BTreeMap<usize, usize>,
    pub span: Span,
}

pub(crate) enum Premises {
    // Sorted (head argument position, trait id) pairs.
    Arguments(Vec<(usize, usize)>),
    Subject { trait_id: usize, sized: bool },
}

impl Premises {
    pub fn subject_sized(&self, traits: &Traits, ty: &Ty, assumptions: &[TypeRequirement]) -> bool {
        !matches!(self, Self::Subject { sized: true, .. })
            || ty.known_sized().unwrap_or_else(|| {
                traits.projection_sized(ty) ||
                assumptions.iter().any(|required| {
                    matches!(required, TypeRequirement::Sized(subject) | TypeRequirement::Copy(subject) if subject == ty)
                })
            })
    }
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
        assumptions: &[TypeRequirement],
    ) -> Option<(usize, Vec<Ty>, Vec<Origin>)> {
        let witness = program
            .traits
            .proved_witness(subject, self.trait_id, assumptions)?;
        let function = witness.methods[&self.requirement];
        let mut budget = MAX_WITNESS_NODES;
        let (types, origins) = program
            .witness_arguments(witness, subject, assumptions, &mut budget)
            .ok()?;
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
        let (function, mut types, _) = self.select(program, subject, &[])?;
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
        for mapped in actual
            .associated
            .iter()
            .filter(|slot| slot.index >= actual_base)
        {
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
    // The enclosing rigid projection and corresponding requirement slot.
    pub item: usize,
    pub required_item: usize,
    // The original receiver is a borrow of a descriptor, not of Self's
    // referent. Forwarding steps reborrow through that one descriptor.
    pub reborrow: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WritableReceiver {
    Direct {
        parameter: usize,
        subject: super::parameters::TypeParameter,
    },
    Projected(ProjectedReceiver),
}

impl WritableReceiver {
    pub fn parameter(self) -> usize {
        match self {
            Self::Direct { parameter, .. } => parameter,
            Self::Projected(effect) => effect.parameter,
        }
    }

    pub fn subject(self) -> super::parameters::TypeParameter {
        match self {
            Self::Direct { subject, .. } => subject,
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
    pub output: ProjectedOutput,
    pub method_output: ProjectedOutput,
    pub method: BoundMethod,
}

/// The checked coordinate of one whole associated error in a public result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectedOutput {
    Result,
    Record(usize),
    CountAndStatus,
    RecordWithStop { field: usize, variant: usize },
}

impl ProjectedOutput {
    pub fn method(result: &super::Ty) -> Option<(Self, &super::Ty)> {
        use super::Ty;
        let (shape, status) = match result {
            Ty::Tuple(items) => {
                let [Ty::Integer(super::IntegerType::Int), status] = items.as_slice() else {
                    return None;
                };
                (Self::CountAndStatus, status)
            }
            _ => (Self::Result, result),
        };
        match status {
            Ty::Result(success, error) if **success == Ty::Unit => Some((shape, error)),
            _ => None,
        }
    }

    pub fn error_path(self) -> Vec<super::borrowing::Component> {
        use super::{Tag, borrowing::Component};
        let failure = Tag::Err.component();
        match self {
            Self::Result => vec![failure],
            Self::Record(field) => vec![failure, Component::Field(field)],
            Self::CountAndStatus => vec![Component::Field(1), failure],
            Self::RecordWithStop { field, variant } => {
                vec![
                    failure,
                    Component::Field(field),
                    Component::Variant(variant),
                ]
            }
        }
    }
}

pub(crate) struct BodyProjection {
    pub slot: AssociatedSlot,
    pub sized: bool,
    pub bound: Option<usize>,
}

#[derive(Default)]
pub(crate) struct BodyProjections {
    pub slots: Vec<BodyProjection>,
    // An applied associated-bound equality can name an existing sibling.
    pub equalities: BTreeMap<(usize, usize), BTreeMap<String, usize>>,
}

impl BodyProjections {
    pub fn resolve(&self, subject: usize, trait_id: usize, member: &str) -> Option<usize> {
        if let Some(&index) = self
            .equalities
            .get(&(subject, trait_id))
            .and_then(|members| members.get(member))
        {
            return Some(index);
        }
        self.slots.iter().find_map(|projection| {
            let slot = &projection.slot;
            (slot.subject == subject && slot.trait_id == trait_id && slot.member == member)
                .then_some(slot.index)
        })
    }
}

#[derive(Default)]
pub(crate) struct Traits {
    pub names: Vec<String>,
    pub by_head: BTreeMap<Head, BTreeMap<usize, TraitWitness>>,
    pub blanket: BTreeMap<usize, TraitWitness>,
    pub callable_methods: BTreeMap<Head, usize>,
    // Rigid equation identities available to body elaboration, never caller
    // arguments. Lowering closes only equations referenced by checked IR.
    pub body_projections: BTreeMap<usize, BodyProjections>,
    // Literals receive these already-selected equations as lexical arguments;
    // they may name the equation but don't ask the caller to select it again.
    pub lexical_projections: BTreeMap<usize, Vec<AssociatedSlot>>,
    // A public signature selects the route. Every selected body must prove
    // the exact relay before the checked program can be published.
    pub bound_relays: BTreeMap<usize, BoundRelay>,
    // The one opaque receiver and optional independent result are selected
    // from the public signature and requirements, never from the calling body.
    pub writable_receivers: BTreeMap<usize, WritableReceiver>,
}

impl Traits {
    pub fn body_projection(&self, parameter: TypeParameter) -> Option<&BodyProjection> {
        let Owner::Function(function) = parameter.owner else {
            return None;
        };
        let slots = &self.body_projections.get(&function)?.slots;
        let first = slots.first()?.slot.index;
        slots.get(parameter.index.checked_sub(first)?)
    }

    pub fn projection_sized(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Parameter(parameter)
            if self.body_projection(*parameter).is_some_and(|projection| projection.sized))
    }

    pub fn for_type(&self, ty: &Ty) -> Option<&BTreeMap<usize, TraitWitness>> {
        self.by_head.get(&Head::of(ty)?)
    }

    /// Structural candidate only. The registry has already ruled out overlap.
    pub fn witness(&self, ty: &Ty, trait_id: usize) -> Option<&TraitWitness> {
        self.for_type(ty)
            .and_then(|witnesses| witnesses.get(&trait_id))
            .or_else(|| self.blanket.get(&trait_id))
    }

    pub fn holds(&self, ty: &Ty, trait_id: usize, assumptions: &[TypeRequirement]) -> bool {
        let mut remaining = MAX_WITNESS_NODES;
        let mut pending = vec![(ty, trait_id)];
        while let Some((ty, trait_id)) = pending.pop() {
            let Some(rest) = remaining.checked_sub(1) else {
                return false;
            };
            remaining = rest;
            if matches!(ty, Ty::Parameter(parameter)
                if self.body_projection(*parameter).is_some_and(|projection| projection.bound == Some(trait_id)))
                || assumptions.iter().any(|premise| {
                    matches!(premise, TypeRequirement::Trait {
                    ty: subject, trait_id: required,
                } if *required == trait_id && subject == ty)
                })
            {
                continue;
            }
            let Some(witness) = self.witness(ty, trait_id) else {
                return false;
            };
            match &witness.premises {
                Premises::Subject { trait_id, .. } => {
                    if !witness.premises.subject_sized(self, ty, assumptions) {
                        return false;
                    }
                    pending.push((ty, *trait_id));
                }
                Premises::Arguments(guards) if !guards.is_empty() => {
                    let mut guards = guards.iter().peekable();
                    for (slot, argument) in Head::arguments(ty).enumerate() {
                        while let Some(&&(index, required)) = guards.peek() {
                            if index != slot {
                                break;
                            }
                            let ArgumentRef::Type(argument) = argument else {
                                unreachable!("checked trait guard on a type slot");
                            };
                            if pending.len() >= remaining {
                                return false;
                            }
                            pending.push((argument, required));
                            guards.next();
                        }
                    }
                    debug_assert!(guards.next().is_none());
                }
                Premises::Arguments(_) => {}
            }
        }
        true
    }

    pub fn proved_witness(
        &self,
        ty: &Ty,
        trait_id: usize,
        assumptions: &[TypeRequirement],
    ) -> Option<&TraitWitness> {
        let witness = self.witness(ty, trait_id)?;
        let applicable = match witness.premises {
            Premises::Subject { trait_id, .. } => {
                witness.premises.subject_sized(self, ty, assumptions)
                    && self.holds(ty, trait_id, assumptions)
            }
            Premises::Arguments(ref guards) if Head::of(ty) == Some(Head::ExclusiveReference) => {
                let Ty::Reference { referent, .. } = ty else {
                    unreachable!("checked head")
                };
                guards.iter().all(|&(slot, required)| {
                    debug_assert_eq!(slot, 1);
                    self.holds(referent, required, assumptions)
                })
            }
            Premises::Arguments(_) => self.holds(ty, trait_id, assumptions),
        };
        applicable.then_some(witness)
    }
}
