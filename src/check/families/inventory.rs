//! Opaque values cannot be projected or recreated by the current generic operations.
//! Count whole affine occurrences, not their concrete hidden descriptor leaves.
use crate::ir::{CheckedProgram, Ty, parameters::TypeParameter};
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
) -> Option<Inventory> {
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
        Ty::Reference { .. } | Ty::ByteView(_) | Ty::TextView(_) | Ty::Never => None,
        Ty::Record(id, _) => {
            (0..program.records[*id].fields.len()).try_fold(Inventory::empty(), |result, field| {
                result.product(inventory(program, &program.field_type(ty, field), memo)?)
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
                    Some(ty) => inventory(program, &ty, memo)?,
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
            let element = inventory(program, element, memo)?;
            Some(Inventory {
                minimum: Counts::new(),
                maximum: element.maximum.filter(|maximum| maximum.is_empty()),
            })
        }
        Ty::Unit | Ty::Integer(_) | Ty::Float(_) | Ty::Bool | Ty::Bytes => Some(Inventory::empty()),
        Ty::NumericVariable(_) | Ty::TypeVariable(_) => {
            unreachable!("resolved interface inventory")
        }
    };
    memo.insert(ty.clone(), result.clone());
    result
}

pub(super) fn opaque_effects(program: &CheckedProgram, function: usize) -> super::OpaqueEffects {
    use super::OpaqueEffects;

    let signature = &program.signatures[function];
    if signature.parameters.types.is_empty() {
        return OpaqueEffects::General;
    }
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
                } => (Inventory::empty(), inventory(program, referent, &mut memo)?),
                ty => (inventory(program, ty, &mut memo)?, Inventory::empty()),
            };
            Some((
                input.product(owned)?.product(slots.clone())?,
                continuing.product(slots)?,
            ))
        },
    ) else {
        return OpaqueEffects::General;
    };
    let Some(maximum) = input.maximum else {
        return OpaqueEffects::General;
    };
    let Some(output) = inventory(program, &signature.result, &mut memo)
        .and_then(|output| output.product(continuing))
    else {
        return OpaqueEffects::General;
    };
    // Closed operations cannot supply more affine T values than were passed.
    // If results plus continuing slots need at least the maximum incoming count
    // of EVERY family, all supplied values survive on each normal return.
    if maximum
        .iter()
        .all(|(parameter, count)| output.minimum.get(parameter).copied().unwrap_or(0) >= *count)
    {
        OpaqueEffects::Preserved
    } else if output.maximum.is_some_and(|counts| counts.is_empty()) {
        // No affine occurrence can survive in results or continuing slots.
        // Each original whole value is disposed, even if generic code moved it
        // between private slots first. Its hidden leaves never become sources
        // for another original occurrence's representation-aware destruction.
        OpaqueEffects::Consumed
    } else {
        OpaqueEffects::General
    }
}
