//! Opaque values cannot be projected or recreated by the current generic operations.
//! Count whole affine occurrences, not their concrete hidden descriptor leaves.
use crate::ir::{
    CheckedProgram, Signature, Ty, borrowing::Component, capabilities::Port, incoming::Incoming,
    loans::Access, parameters::TypeParameter,
};
use std::collections::BTreeMap;

type Counts = BTreeMap<TypeParameter, usize>;

#[derive(Clone)]
struct Inventory {
    minimum: Counts,
    // None means unbounded, not an unknown source of new opaque values.
    maximum: Option<Counts>,
}

impl Inventory {
    fn empty() -> Self {
        Self {
            minimum: Counts::new(),
            maximum: Some(Counts::new()),
        }
    }

    fn product(self, other: Self) -> Option<Self> {
        fn add(mut first: Counts, second: Counts) -> Option<Counts> {
            for (parameter, count) in second {
                let value = first.entry(parameter).or_default();
                *value = value.checked_add(count)?;
            }
            Some(first)
        }
        Some(Self {
            minimum: add(self.minimum, other.minimum)?,
            maximum: match (self.maximum, other.maximum) {
                (Some(first), Some(second)) => Some(add(first, second)?),
                _ => None,
            },
        })
    }

    fn alternative(mut self, other: Self) -> Self {
        self.minimum.retain(|parameter, count| {
            *count = (*count).min(other.minimum.get(parameter).copied().unwrap_or(0));
            *count != 0
        });
        self.maximum = match (self.maximum, other.maximum) {
            (Some(mut first), Some(second)) => {
                for (parameter, count) in second {
                    let value = first.entry(parameter).or_default();
                    *value = (*value).max(count);
                }
                Some(first)
            }
            _ => None,
        };
        self
    }
}

fn inventory(
    program: &CheckedProgram,
    ty: &Ty,
    memo: &mut BTreeMap<Ty, Option<Inventory>>,
    color: Option<TypeParameter>,
) -> Option<Inventory> {
    if let Some(color) = color {
        let mut terms = vec![ty];
        let mut mentioned = false;
        while let Some(term) = terms.pop() {
            if matches!(term, Ty::Parameter(parameter) if *parameter == color) {
                mentioned = true;
                break;
            }
            terms.extend(term.terms());
        }
        if !mentioned {
            return Some(Inventory::empty());
        }
    }
    if let Some(result) = memo.get(ty) {
        return result.clone();
    }
    // Recursive inventories remain unqualified. Cache shared nominal subtrees,
    // including unsuccessful queries, instead of expanding a type DAG as a tree.
    memo.insert(ty.clone(), None);
    let result = match ty {
        Ty::Parameter(_) if program.copyable(ty) => Some(Inventory::empty()),
        Ty::Parameter(parameter) => {
            let counts: Counts = [(*parameter, 1)].into();
            Some(Inventory {
                minimum: counts.clone(),
                maximum: Some(counts),
            })
        }
        Ty::Array(_, 0) => Some(Inventory::empty()),
        Ty::Array(item, _) if item.array_scalar() => inventory(program, item, memo, color),
        Ty::Reference { .. }
        | Ty::ByteView(_)
        | Ty::TextView(_)
        | Ty::Never
        | Ty::Slice(_)
        | Ty::Array(..) => None,
        Ty::Tuple(items) => items.iter().try_fold(Inventory::empty(), |result, item| {
            result.product(inventory(program, item, memo, color)?)
        }),
        Ty::Record(id, _) => {
            (0..program.records[*id].fields.len()).try_fold(Inventory::empty(), |result, field| {
                result.product(inventory(
                    program,
                    &program.field_type(ty, field),
                    memo,
                    color,
                )?)
            })
        }
        Ty::Enum(..) | Ty::Result(..) | Ty::BuiltinEnum(_) => {
            let mut result: Option<Inventory> = None;
            for tag in program.variant_tags(ty) {
                let payload = program.payload_type(ty, tag);
                if payload.as_ref().is_some_and(|ty| !program.inhabited(ty)) {
                    continue;
                }
                let next = match payload {
                    Some(ty) => inventory(program, &ty, memo, color)?,
                    None => Inventory::empty(),
                };
                result = Some(match result {
                    Some(previous) => previous.alternative(next),
                    None => next,
                });
            }
            result
        }
        Ty::List(element) => {
            let element = inventory(program, element, memo, color)?;
            Some(Inventory {
                minimum: Counts::new(),
                maximum: element.maximum.filter(|maximum| maximum.is_empty()),
            })
        }
        Ty::Unit
        | Ty::Integer(_)
        | Ty::Float(_)
        | Ty::Bool
        | Ty::Bytes
        | Ty::TextBacking
        | Ty::FunctionPointer(..) => Some(Inventory::empty()),
        Ty::NumericVariable(_) | Ty::TypeVariable(_) => {
            unreachable!("resolved interface inventory")
        }
    };
    memo.insert(ty.clone(), result.clone());
    result
}

// Unlike preservation bounds, a transport plan needs fixed, mandatory ports.
// Query one rigid color at a time: an optional/unbounded U is not a source of T.
fn fixed_ports(
    program: &CheckedProgram,
    ty: &Ty,
    color: TypeParameter,
    path: &mut Vec<Component>,
    memo: &mut BTreeMap<Ty, Option<Inventory>>,
    ports: &mut Vec<Vec<Component>>,
) -> Option<()> {
    let counts = inventory(program, ty, memo, Some(color))?;
    if counts.maximum.as_ref().is_some_and(BTreeMap::is_empty) {
        return Some(());
    }
    match ty {
        Ty::Parameter(parameter) if *parameter == color && !program.copyable(ty) => {
            ports.push(path.clone());
        }
        Ty::Record(..) | Ty::Tuple(_) => {
            for field in 0..program.product_len(ty).expect("product") {
                path.push(Component::Field(field));
                fixed_ports(
                    program,
                    &program.field_type(ty, field),
                    color,
                    path,
                    memo,
                    ports,
                )?;
                path.pop();
            }
        }
        _ => return None,
    }
    Some(())
}

pub(super) fn transports(program: &CheckedProgram, signature: &Signature) -> Vec<super::Transport> {
    if signature.parameters.types.is_empty()
        || super::super::function_pointers::can_produce_family(program, signature)
    {
        return vec![];
    }
    let mut terms = signature
        .params
        .iter()
        .map(|parameter| &parameter.ty)
        .chain([&signature.result])
        .collect::<Vec<_>>();
    let mut colors = std::collections::BTreeSet::new();
    while let Some(ty) = terms.pop() {
        if let Ty::Parameter(parameter) = ty {
            colors.insert(*parameter);
        }
        terms.extend(ty.terms());
    }
    colors
        .into_iter()
        .filter_map(|color| {
            let mut memo = BTreeMap::new();
            let mut inputs = vec![];
            let mut outputs = vec![];
            for (index, parameter) in signature.params.iter().enumerate() {
                let (ty, slot) = match &parameter.ty {
                    Ty::Reference {
                        access: Access::Exclusive,
                        referent,
                        ..
                    } => (&**referent, true),
                    ty => (ty, false),
                };
                let mut ports = vec![];
                fixed_ports(program, ty, color, &mut vec![], &mut memo, &mut ports)?;
                for path in ports {
                    let source = if slot {
                        Incoming::new(index, vec![]).contents(&path)
                    } else {
                        Incoming::new(index, path)
                    };
                    inputs.push(source.clone());
                    if slot {
                        outputs.push(Port::Slot(source));
                    }
                }
            }
            let mut ports = vec![];
            fixed_ports(
                program,
                &signature.result,
                color,
                &mut vec![],
                &mut memo,
                &mut ports,
            )?;
            outputs.extend(ports.into_iter().map(Port::Result));
            (!inputs.is_empty() && inputs.len() == outputs.len()).then_some(super::Transport {
                parameter: color,
                inputs,
                outputs,
            })
        })
        .collect()
}

pub(super) fn opaque_effects(
    program: &CheckedProgram,
    signature: &Signature,
) -> super::OpaqueEffects {
    use super::OpaqueEffects;

    if signature.parameters.types.is_empty()
        || super::super::function_pointers::can_produce_family(program, signature)
    {
        // Without a closed source inventory, even equal counts can hide a
        // disposal and a fresh owner. Select no inventory-based fast path.
        return OpaqueEffects::General;
    }
    let owned_or_general = || {
        if closed_owned(program, signature) {
            OpaqueEffects::Finite(super::FiniteEffects::Owned)
        } else {
            OpaqueEffects::General
        }
    };
    let mut memo = BTreeMap::new();
    // A borrowed whole-value slot contributes its OLD contents to the input
    // inventory and its continuing contents to the output inventory. The
    // reference descriptor is not another owner of that value. Capture the
    // original slot: rebinding a reference does not destroy its former storage.
    // Nested reference routes remain unqualified by `inventory`; counting their
    // observations as independent owners would require separate alias accounting.
    let Some((input, continuing)) = signature.params.iter().try_fold(
        (Inventory::empty(), Inventory::empty()),
        |(input, continuing), parameter| {
            let (owned, slots) = match &parameter.ty {
                Ty::Reference {
                    access: crate::ir::loans::Access::Exclusive,
                    referent,
                    ..
                } => (
                    Inventory::empty(),
                    inventory(program, referent, &mut memo, None)?,
                ),
                ty => (inventory(program, ty, &mut memo, None)?, Inventory::empty()),
            };
            Some((
                input.product(owned)?.product(slots.clone())?,
                continuing.product(slots)?,
            ))
        },
    ) else {
        return owned_or_general();
    };
    let Some(output) = inventory(program, &signature.result, &mut memo, None)
        .and_then(|output| output.product(continuing))
    else {
        return owned_or_general();
    };
    // Closed operations cannot supply more affine T values than were passed.
    // If results plus continuing slots need at least the maximum incoming count
    // of EVERY family, all supplied values survive on each normal return.
    if input.maximum.as_ref().is_some_and(|maximum| {
        maximum
            .iter()
            .all(|(parameter, count)| output.minimum.get(parameter).copied().unwrap_or(0) >= *count)
    }) {
        OpaqueEffects::Preserved
    } else if output
        .maximum
        .as_ref()
        .is_some_and(|counts| counts.is_empty())
    {
        // No affine occurrence can survive in results or continuing slots,
        // including when the incoming population has no finite maximum.
        // Each original whole value is disposed, even if generic code moved it
        // between private slots first. Its hidden leaves never become sources
        // for another original occurrence's representation-aware destruction.
        OpaqueEffects::Consumed
    } else if let Some(inputs) = whole_value_choice(program, signature) {
        OpaqueEffects::Finite(super::FiniteEffects::Choice(inputs))
    } else if let Some(optional) = optional_whole_value(program, signature) {
        OpaqueEffects::Finite(optional)
    } else if let Some(optional) = optional_whole_inputs(program, signature) {
        OpaqueEffects::Finite(optional)
    } else if let Some(slot) = optional_whole_slot(program, signature) {
        OpaqueEffects::Finite(slot)
    } else {
        owned_or_general()
    }
}

// Unlike the coarse per-color bounds, this qualification retains sum/product
// structure. Shared closed-data controls have no owners or writes; other
// capabilities and shell hooks need their own effects. Only opaque leaves may
// hide such behavior here.
fn closed_owned(program: &CheckedProgram, signature: &Signature) -> bool {
    fn shape(
        program: &CheckedProgram,
        ty: &Ty,
        memo: &mut BTreeMap<Ty, Option<usize>>,
    ) -> Option<usize> {
        if let Some(count) = memo.get(ty) {
            return *count;
        }
        memo.insert(ty.clone(), None);
        if matches!(ty, Ty::Parameter(_)) {
            let count = (!program.copyable(ty)).then_some(1);
            memo.insert(ty.clone(), count);
            return count;
        }
        if super::owner_metadata(program, ty) {
            memo.insert(ty.clone(), Some(0));
            return Some(0);
        }
        if program.destructor(ty).is_some() {
            return None;
        }
        let count = match ty {
            Ty::Record(..) | Ty::Tuple(_) => (0..program.product_len(ty).expect("product"))
                .try_fold(0usize, |count, field| {
                    count.checked_add(shape(program, &program.field_type(ty, field), memo)?)
                }),
            Ty::Enum(..) | Ty::Result(..) => {
                program
                    .variant_tags(ty)
                    .into_iter()
                    .try_fold(0usize, |count, tag| {
                        let next = match program.payload_type(ty, tag) {
                            Some(payload) if program.inhabited(&payload) => {
                                shape(program, &payload, memo)?
                            }
                            _ => 0,
                        };
                        Some(count.max(next))
                    })
            }
            _ => None,
        };
        memo.insert(ty.clone(), count);
        count
    }
    let mut memo = BTreeMap::new();
    let inputs = signature
        .params
        .iter()
        .try_fold(0usize, |count, parameter| {
            count.checked_add(shape(program, &parameter.ty, &mut memo)?)
        });
    let output = shape(program, &signature.result, &mut memo);
    // A phantom/unused type parameter does not make known descriptor ports an
    // opaque-owner operation. Leave those to ordinary symbolic call analysis,
    // rather than expanding an unrelated product of metadata alternatives.
    let fixed_family_inputs = || {
        let mut owner = None;
        signature.params.iter().all(|param| {
            if let Ty::Parameter(parameter) = param.ty {
                !program.copyable(&param.ty) && *owner.get_or_insert(parameter) == parameter
            } else {
                super::owner_metadata(program, &param.ty)
            }
        })
    };
    matches!((inputs, output), (Some(inputs), Some(output))
        if (inputs <= 2 && output <= 2 && (inputs != 0 || output != 0))
            || (inputs == 3 && output <= 3 && fixed_family_inputs()))
}

// One of at most two whole operands can survive in one payload, or every
// operand is destroyed. The other variant and controls carry no capabilities.
// A single operand may also return beneath hook-free record shells whose
// other fields carry only Copy, borrow-free metadata.
fn optional_whole_value(
    program: &CheckedProgram,
    signature: &Signature,
) -> Option<super::FiniteEffects> {
    let result = &signature.result;
    let (result_path, ty, retained, discarded) = optional_result(program, result)?;
    let inputs = whole_value_inputs(program, signature, &ty)?;
    let inputs = match inputs.as_slice() {
        [input] => [Some(*input), None],
        [left, right] if result_path.is_empty() => [Some(*left), Some(*right)],
        _ => return None,
    };
    Some(super::FiniteEffects::Optional {
        inputs,
        result_path,
        retained,
        discarded,
    })
}

fn optional_result(
    program: &CheckedProgram,
    result: &Ty,
) -> Option<(Vec<Component>, Ty, usize, usize)> {
    if let Some((ty, retained, discarded)) = optional_payload(program, result) {
        return Some((vec![], ty, retained, discarded));
    }
    let count = program.product_len(result)?;
    if program.destructor(result).is_some() {
        return None;
    }
    let mut payload = None;
    for field in 0..count {
        let ty = program.field_type(result, field);
        if program.copyable(&ty) && !program.contains_borrow(&ty) {
            continue;
        }
        let (mut path, ty, retained, discarded) = optional_result(program, &ty)?;
        path.insert(0, Component::Field(field));
        if payload.replace((path, ty, retained, discarded)).is_some() {
            return None;
        }
    }
    payload
}

// Two already-optional operands can retain either whole sum (including an
// absent entry), or dispose both. Their shells carry no other capabilities.
fn optional_whole_inputs(
    program: &CheckedProgram,
    signature: &Signature,
) -> Option<super::FiniteEffects> {
    let result = &signature.result;
    let (_, retained, discarded) = optional_payload(program, result)?;
    let [left, right]: [usize; 2] = whole_value_inputs(program, signature, result)?
        .try_into()
        .ok()?;
    Some(super::FiniteEffects::Optional {
        inputs: [Some(left), Some(right)],
        result_path: vec![],
        retained,
        discarded,
    })
}

// A single borrowed optional slot is the only possible supplier and sink.
// Rebinding its reference does not change the original continuing storage.
fn optional_whole_slot(
    program: &CheckedProgram,
    signature: &Signature,
) -> Option<super::FiniteEffects> {
    if signature.result != Ty::Unit {
        return None;
    }
    let mut slot = None;
    for (input, parameter) in signature.params.iter().enumerate() {
        if program.copyable(&parameter.ty) && !program.contains_borrow(&parameter.ty) {
            continue;
        }
        let Ty::Reference {
            access: Access::Exclusive,
            referent,
            ..
        } = &parameter.ty
        else {
            return None;
        };
        let (_, _, discarded) = optional_payload(program, referent)?;
        if slot
            .replace(super::FiniteEffects::OptionalSlot { input, discarded })
            .is_some()
        {
            return None;
        }
    }
    slot
}

fn optional_payload(program: &CheckedProgram, ty: &Ty) -> Option<(Ty, usize, usize)> {
    if !matches!(ty, Ty::Enum(..) | Ty::Result(..)) {
        return None;
    }
    let tags = program.variant_tags(ty);
    let [first, second] = tags.as_slice() else {
        return None;
    };
    for (retained, discarded) in [(*first, *second), (*second, *first)] {
        let Some(payload @ Ty::Parameter(_)) = program.payload_type(ty, retained) else {
            continue;
        };
        // Affinity alone adds no cleanup or loan: a nominal error can be
        // non-Copy while carrying neither, such as Pool's Unavailable.Empty.
        if program
            .payload_type(ty, discarded)
            .is_some_and(|ty| program.needs_drop(&ty) || program.contains_borrow(&ty))
        {
            continue;
        }
        let (Component::Variant(retained), Component::Variant(discarded)) =
            (retained.component(), discarded.component())
        else {
            unreachable!("sum tags select variant payloads");
        };
        return Some((payload, retained, discarded));
    }
    None
}

// Two mandatory affine operands and one whole result have exactly two possible
// dispositions. Other inputs must supply neither owners nor borrowed access.
// Unlike a List result, the result cannot retain an arbitrary subpopulation.
fn whole_value_choice(program: &CheckedProgram, signature: &Signature) -> Option<[usize; 2]> {
    let Ty::Parameter(_) = signature.result else {
        return None;
    };
    whole_value_inputs(program, signature, &signature.result)?
        .try_into()
        .ok()
}

fn whole_value_inputs(
    program: &CheckedProgram,
    signature: &Signature,
    ty: &Ty,
) -> Option<Vec<usize>> {
    let mut inputs = vec![];
    for (index, parameter) in signature.params.iter().enumerate() {
        if parameter.ty == *ty {
            inputs.push(index);
        } else if !program.copyable(&parameter.ty) || program.contains_borrow(&parameter.ty) {
            return None;
        }
    }
    Some(inputs)
}
