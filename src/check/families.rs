//! Declaration-compatible whole-family suppliers. Physical types never identify
//! formal type parameters or select one private body's source occurrence.
mod inventory;
#[cfg(test)]
mod tests;

use super::authority::proof::{Fact, Proof};
use crate::ir::{
    CheckedProgram, Passing, Signature, Ty,
    borrowing::{Borrowing, Component, Exposure, Family},
    capabilities::Port,
    incoming::Incoming,
    origins::Owner,
    parameters::TypeParameter,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OpaqueEffects {
    General,
    Preserved,
    Consumed,
    Finite(FiniteEffects),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum FiniteEffects {
    // Hook-free owned sums/products with at most two coexistent opaque owners.
    // Cases are expanded under the caller's ordinary alternative-work budget.
    Owned,
    Choice([usize; 2]),
    Optional {
        inputs: [Option<usize>; 2],
        result_path: Vec<Component>,
        retained: usize,
        discarded: usize,
    },
    OptionalSlot {
        input: usize,
        discarded: usize,
    },
}

// These known subtrees contain no opaque owners and need no owner-case product.
// Their Shared descriptor presence and suppliers stay in ordinary effect analysis.
// An Exclusive root may replace known Shared slots, but descendants must remain
// Shared-only, without opaque values, owning primitives or extraction operations.
// Only owned nodes must be cleanup-free: a reference does not acquire or destroy
// its referent. Borrowed nominal hooks keep their ordinary observation/loan duties.
// Keep the grammar explicit; cleanup-free alone could admit a future callable,
// and producer/trait requirements would need separate qualification.
pub(super) fn owner_metadata(program: &CheckedProgram, ty: &Ty) -> bool {
    let (ty, owned) = match ty {
        Ty::Reference {
            access: crate::ir::loans::Access::Exclusive,
            referent,
            ..
        } => (referent.as_ref(), false),
        _ => (ty, true),
    };
    let mut pending = vec![(ty.clone(), owned)];
    let mut visited = BTreeSet::new();
    while let Some((ty, owned)) = pending.pop() {
        if !visited.insert((ty.clone(), owned)) {
            continue;
        }
        if owned && program.needs_drop(&ty) {
            return false;
        }
        match &ty {
            Ty::Unit
            | Ty::Never
            | Ty::Integer(_)
            | Ty::Float(_)
            | Ty::Bool
            | Ty::BuiltinEnum(_) => {}
            Ty::FunctionPointer(contract) => {
                if contract
                    .params
                    .iter()
                    .chain(std::iter::once(&contract.result))
                    .any(|ty| ty.has_parameters() || program.contains_borrow(ty))
                {
                    return false;
                }
            }
            Ty::Tuple(items) => pending.extend(items.iter().cloned().map(|ty| (ty, owned))),
            Ty::Array(item, _) if item.array_scalar() => {}
            Ty::Record(id, _) => {
                pending.extend(
                    (0..program.records[*id].fields.len())
                        .map(|field| (program.field_type(&ty, field), owned)),
                );
            }
            Ty::Enum(..) | Ty::Result(..) => {
                pending.extend(
                    program
                        .variant_tags(&ty)
                        .into_iter()
                        .filter_map(|tag| program.payload_type(&ty, tag))
                        .map(|payload| (payload, owned)),
                );
            }
            Ty::ByteView(_) | Ty::TextView(_) => {}
            Ty::Reference {
                access: crate::ir::loans::Access::Shared,
                referent,
                ..
            } => pending.push((*referent.clone(), false)),
            Ty::NumericVariable(_)
            | Ty::TypeVariable(_)
            | Ty::Parameter(_)
            | Ty::Bytes
            | Ty::TextBacking
            | Ty::Reference { .. }
            | Ty::List(_)
            | Ty::Array(..)
            | Ty::Slice(_) => return false,
        }
    }
    true
}

// A deliberately closed normal-return contract: one original mutable buffer
// supplies the whole element family, with no other family inputs or outputs.
// The buffer may change; this promises no identity, count, tags or ordering.
// A shared observer can inspect T, but cannot introduce or publish another T.
pub(super) fn continuing_population(
    program: &CheckedProgram,
    signature: &Signature,
) -> Option<Incoming> {
    use crate::ir::{loans::Access, parameters::TypeRequirement};
    if signature.implementation_scope().is_some()
        || signature.list_operation.is_some()
        || signature.parameters.types.len() != 1
        || signature.type_requirements.iter().any(|requirement| {
            !matches!(
                requirement,
                TypeRequirement::Sized(_)
                    | TypeRequirement::Copy(_)
                    | TypeRequirement::Outlives { .. }
            )
        })
    {
        return None;
    }
    let (slot, element) = signature
        .params
        .iter()
        .enumerate()
        .find_map(|(index, param)| {
            let Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } = &param.ty
            else {
                return None;
            };
            let (Ty::List(element) | Ty::Slice(element)) = referent.as_ref() else {
                return None;
            };
            let Ty::Parameter(element) = **element else {
                return None;
            };
            Some((index, element))
        })?;
    let scalar = |ty: &Ty| {
        matches!(
            ty,
            Ty::Unit | Ty::Integer(_) | Ty::Float(_) | Ty::Bool | Ty::BuiltinEnum(_)
        )
    };
    let closed_value = |ty: &Ty| !ty.has_parameters() && !program.contains_borrow(ty);
    if !closed_value(&signature.result)
        || signature.params.iter().enumerate().any(|(index, param)| {
            index != slot
                && !scalar(&param.ty)
                && !matches!(&param.ty, Ty::FunctionPointer(contract)
                    if closed_value(&contract.result)
                    && contract.params.iter().all(|ty| scalar(ty) || matches!(ty,
                        Ty::Reference { access: Access::Shared, referent, .. }
                        if **referent == Ty::Parameter(element))))
        })
    {
        return None;
    }
    Some(Incoming::new(slot, vec![]).contents(&[Component::Element]))
}

#[derive(Clone, Debug)]
pub(super) struct Transport {
    pub parameter: TypeParameter,
    pub inputs: Vec<Incoming>,
    pub outputs: Vec<Port>,
}

struct Declaration {
    copyable: bool,
    sources: BTreeSet<Incoming>,
}

// Lives only through body checking, after headers and nominal properties freeze.
// Build each queried declaration once, not once per family leaf. Laziness avoids
// expanding unrelated descriptor schemas just because a function is generic.
pub(super) struct Suppliers<'a> {
    pub program: &'a CheckedProgram,
    functions: Vec<OnceLock<BTreeMap<TypeParameter, Declaration>>>,
    opaque_effects: Vec<OnceLock<OpaqueEffects>>,
    transports: Vec<OnceLock<Vec<Transport>>>,
    relays: Vec<OnceLock<Option<super::function_pointers::Relay>>>,
}

impl<'a> Suppliers<'a> {
    pub fn new(program: &'a CheckedProgram) -> Self {
        Self {
            program,
            functions: (0..program.signatures.len())
                .map(|_| OnceLock::new())
                .collect(),
            opaque_effects: (0..program.signatures.len())
                .map(|_| OnceLock::new())
                .collect(),
            transports: (0..program.signatures.len())
                .map(|_| OnceLock::new())
                .collect(),
            relays: (0..program.signatures.len())
                .map(|_| OnceLock::new())
                .collect(),
        }
    }

    fn declaration(&self, function: usize, parameter: TypeParameter) -> Option<&Declaration> {
        let declarations = self.functions[function].get_or_init(|| {
            let signature = &self.program.signatures[function];
            let mut declarations = signature
                .parameters
                .types
                .iter()
                .enumerate()
                .map(|(index, _)| {
                    let parameter = TypeParameter {
                        owner: Owner::Function(function),
                        index,
                    };
                    (
                        parameter,
                        Declaration {
                            copyable: self.program.copyable(&Ty::Parameter(parameter)),
                            sources: BTreeSet::new(),
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>();
            for (id, parameter) in signature.params.iter().enumerate() {
                for input in self.program.input_schema(id, Passing::Take, &parameter.ty) {
                    if let Ty::Parameter(parameter) = input.ty {
                        let declaration = declarations
                            .get_mut(&parameter)
                            .expect("declared function type parameter");
                        if input.passing != Passing::Shared || declaration.copyable {
                            declaration.sources.insert(input.source);
                        }
                    }
                }
            }
            declarations
        });
        declarations.get(&parameter)
    }

    pub fn get(&self, function: usize, parameter: TypeParameter) -> &BTreeSet<Incoming> {
        &self
            .declaration(function, parameter)
            .expect("declared whole-family parameter")
            .sources
    }

    // Closed opaque operations preserve whole occurrences, not independent
    // hidden leaves. Mandatory results and continuing whole slots can retain
    // every input; no possible affine output instead requires complete disposal.
    // Neither case grants purity, readiness or List membership. New operations
    // or bounds exposing T must revisit this closure before inheriting it.
    pub fn opaque_effects(&self, function: usize) -> OpaqueEffects {
        self.opaque_effects[function]
            .get_or_init(|| {
                inventory::opaque_effects(self.program, &self.program.signatures[function])
            })
            .clone()
    }

    pub fn transports(&self, function: usize) -> &[Transport] {
        self.transports[function]
            .get_or_init(|| inventory::transports(self.program, &self.program.signatures[function]))
    }

    // This is the signature's candidate projection. Body verification is still
    // required before publishing a checked program, including for unused relays.
    pub fn relay(&self, function: usize) -> Option<&super::function_pointers::Relay> {
        self.relays[function]
            .get_or_init(|| {
                super::function_pointers::relay_policy(
                    self.program,
                    &self.program.signatures[function],
                )
            })
            .as_ref()
    }

    pub fn graph_ownership(
        &self,
        function: usize,
        expected: TypeParameter,
        graph: &Borrowing,
        path: &[Component],
    ) -> Proof {
        if let Some(calls) = graph.vacancy(path) {
            return calls.iter().fold(Proof::yes(), |proof, call| {
                proof.and(&Proof::fact(Fact::Family(call.clone())))
            });
        }
        graph.family(path).map_or_else(Proof::no, |family| {
            self.ownership(function, expected, family)
        })
    }

    // Whole-value transport preserves the opaque graph's capabilities. This
    // proves provenance and exposure, not permission to project T or ignore real
    // storage loans. Invocation envelopes and destruction storage check apart.
    pub fn ownership(&self, function: usize, expected: TypeParameter, family: &Family) -> Proof {
        if family.parameter != expected
            || (family.alternatives.is_empty()
                && !family.policy_result
                && !family.indexed_error
                && family.bound_results.is_empty())
        {
            return Proof::no();
        }
        if family.indexed_error
            && !super::function_pointers::indexed_error(&self.program.signatures[function])
                .is_some_and(|projection| projection.error == expected)
        {
            return Proof::no();
        }
        if !family.bound_results.is_empty()
            && !self
                .program
                .traits
                .writable_receivers
                .get(&function)
                .is_some_and(|effect| {
                    matches!(effect, crate::ir::traits::WritableReceiver::Projected(projection)
                        if projection.error == expected && family.bound_results.iter().all(|method| *method == projection.method))
                })
        {
            return Proof::no();
        }
        if family.policy_result && self.relay(function).is_none() {
            return Proof::no();
        }
        let Some(declaration) = self.declaration(function, expected) else {
            return Proof::no();
        };
        if (family.exposure != Exposure::Full && !declaration.copyable)
            || family
                .alternatives
                .iter()
                .any(|alternative| !declaration.sources.contains(&alternative.source))
        {
            return Proof::no();
        }
        family
            .alternatives
            .iter()
            .fold(Proof::yes(), |proof, alternative| {
                alternative.calls.iter().fold(proof, |proof, call| {
                    proof.and(&Proof::fact(Fact::Family(call.clone())))
                })
            })
    }
}
