//! Admission for checked finite borrowing interfaces. Signature dependencies
//! are not stored runtime borrowing; unsupported opaque producers remain explicit.
use crate::{
    ir::{
        CheckedProgram, PointerContract, Signature, Ty, borrowing::Leaf, capabilities::Port,
        origins::Origin,
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

pub(super) fn validate(
    program: &CheckedProgram,
    root: &Ty,
    span: Span,
    complete: bool,
) -> Result<()> {
    if visit_contracts(program, [root], |contract| {
        contract_supported(program, contract, span, complete)?;
        Ok(false)
    })?
    .is_none()
    {
        return Err(super::aliases::size_limit(span));
    }
    Ok(())
}

// A concrete target can create a replacement for a caller's rigid T. In
// particular, equal input/output counts no longer prove conservation, nor do
// they prove that an absent caller source makes a result impossible.
pub(super) fn can_produce_family(program: &CheckedProgram, signature: &Signature) -> bool {
    visit_contracts(
        program,
        signature.params.iter().map(|parameter| &parameter.ty),
        |contract| Ok(has_family_result(program, contract)),
    )
    .unwrap_or(None)
    .unwrap_or(true)
}

pub(super) fn has_family_result(program: &CheckedProgram, contract: &PointerContract) -> bool {
    contract.result.has_parameters()
        && program
            .returnable_borrow_leaves(&contract.result)
            .iter()
            .any(|(_, leaf)| matches!(leaf, Leaf::Family(_)))
}

pub(super) struct Relay {
    pub parameter: usize,
    // Direct relays consume this order; carry relays may select any one of
    // these enclosing inputs and hold the remaining two across the call.
    pub inputs: Vec<usize>,
    pub result: RelayResult,
}

pub(super) enum RelayResult {
    Same,
    DiscardBool,
    Wrap([Vec<crate::ir::borrowing::Component>; 2]),
    Carry([[usize; 3]; 2]),
    MapError,
}

// The signature supplies a candidate public envelope, never whole-input
// identity. The body checker must verify this exact projection on checked IR.
pub(super) fn relay_policy(program: &CheckedProgram, sig: &Signature) -> Option<Relay> {
    let mut policy = None;
    for (index, param) in sig.params.iter().enumerate() {
        if let Ty::FunctionPointer(contract) = &param.ty {
            if policy.is_some() || !has_family_result(program, contract) {
                return None;
            }
            policy = Some((index, contract));
        }
    }
    let (index, contract) = policy?;
    let inputs: Vec<_> = (0..sig.params.len()).filter(|&i| i != index).collect();
    let result = if let [input] = inputs.as_slice()
        && policy_maps_error(&sig.params[*input].ty, contract, &sig.result)
    {
        RelayResult::MapError
    } else if let Some(fields) = policy_carry(program, sig, index) {
        RelayResult::Carry(fields)
    } else {
        if inputs
            .iter()
            .any(|&i| !relay_operand(program, &sig.params[i].ty))
            || !inputs
                .iter()
                .map(|&i| &sig.params[i].ty)
                .eq(contract.params.iter())
        {
            return None;
        }
        if contract.result == sig.result {
            RelayResult::Same
        } else if policy_discards_bool(&contract.result, &sig.result) {
            RelayResult::DiscardBool
        } else {
            RelayResult::Wrap(policy_result_wrapping(
                program,
                &contract.result,
                &sig.result,
            )?)
        }
    };
    Some(Relay {
        parameter: index,
        inputs,
        result,
    })
}

// Two exclusive paths: forward the success family, or consume the error
// family in a structural call producing a different whole family.
fn policy_maps_error(input: &Ty, contract: &PointerContract, output: &Ty) -> bool {
    matches!((input, output, contract.params.as_slice(), &contract.result),
        (Ty::Result(ok, error), Ty::Result(out_ok, out_error),
         [Ty::Parameter(from)], Ty::Parameter(to))
            if contract.origin_count == 0
                && ok == out_ok && **error == Ty::Parameter(*from)
                && **out_error == Ty::Parameter(*to) && from != to
                && matches!(ok.as_ref(), Ty::Parameter(success) if success != from && success != to))
}

// One policy operand and two separately held owners of the same family.
// The interface does not choose which input plays which role, or where each
// whole owner lands in the returned product.
fn policy_carry(
    program: &CheckedProgram,
    sig: &Signature,
    policy: usize,
) -> Option<[[usize; 3]; 2]> {
    use crate::ir::Tag;
    let Ty::FunctionPointer(contract) = &sig.params[policy].ty else {
        return None;
    };
    let [family @ Ty::Parameter(_)] = contract.params.as_slice() else {
        return None;
    };
    if sig.params.len() != 4
        || contract.origin_count != 0
        || program.copyable(family)
        || sig
            .params
            .iter()
            .enumerate()
            .any(|(i, p)| i != policy && p.ty != *family)
        || contract.result != Ty::Result(Box::new(family.clone()), Box::new(family.clone()))
        || !matches!(sig.result, Ty::Result(..))
    {
        return None;
    }
    let fields = |tag| {
        let ty = program.payload_type(&sig.result, tag)?;
        let Ty::Record(id, _) = ty else {
            return None;
        };
        if program.destructor(&ty).is_some() {
            return None;
        }
        let mut owners = Vec::new();
        for field in 0..program.records[id].fields.len() {
            let child = program.field_type(&ty, field);
            if child == *family {
                owners.push(field);
            } else if program.contains_borrow(&child) || program.needs_drop(&child) {
                return None;
            }
        }
        owners.try_into().ok()
    };
    Some([fields(Tag::Ok)?, fields(Tag::Err)?])
}

// Bool and Unit carry no ownership or descriptor ports. Discarding Bool on
// success can preserve the callback's complete borrowing envelope unchanged.
fn policy_discards_bool(source: &Ty, destination: &Ty) -> bool {
    matches!((source, destination), (Ty::Result(ok, error), Ty::Result(out_ok, out_error))
        if **ok == Ty::Bool && **out_ok == Ty::Unit && error == out_error)
}

// Paths within each Result payload. A wrapper may only add hook-free records
// around the corresponding whole owner; it cannot move owners across tags.
fn policy_result_wrapping(
    program: &CheckedProgram,
    source: &Ty,
    destination: &Ty,
) -> Option<[Vec<crate::ir::borrowing::Component>; 2]> {
    let (Ty::Result(ok, error), Ty::Result(out_ok, out_error)) = (source, destination) else {
        return None;
    };
    let path = |input: &Ty, output: &Ty| {
        if !matches!(input, Ty::Parameter(_)) {
            return None;
        }
        let (owner, fields) = whole_result_path(program, output)?;
        (owner == *input).then_some(fields)
    };
    Some([path(ok, out_ok)?, path(error, out_error)?])
}

fn relay_operand(program: &CheckedProgram, ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Reference {
            access: crate::ir::loans::Access::Shared,
            ..
        }
    ) || transports_whole_owner(program, ty)
}

// An indexed projection has a rigid error that does not name either
// invocation binder. This recognizes shape only; enclosing calls still
// need checked publication of the actual error and source population.
pub(super) fn indexed_error_shape(
    contract: &PointerContract,
) -> Option<(
    crate::ir::parameters::TypeParameter,
    crate::ir::parameters::TypeParameter,
)> {
    use crate::ir::loans::Access;
    let [
        Ty::Reference {
            origin: a,
            access: Access::Shared,
            referent: left,
        },
        Ty::Reference {
            origin: b,
            access: Access::Shared,
            referent: right,
        },
    ] = contract.params.as_slice()
    else {
        return None;
    };
    let Ty::Result(ok, error) = &contract.result else {
        return None;
    };
    let (Ty::Parameter(item), Ty::Parameter(error)) = (&**left, &**error) else {
        return None;
    };
    let fresh = |origin| matches!(origin, Origin::Bound { depth: 0, .. });
    if contract.origin_count != 2
        || contract.bounds.iter().any(|(a, b)| fresh(a) && !fresh(b))
        || left != right
        || **ok != Ty::Bool
        || item == error
        || *a != (Origin::Bound { depth: 0, index: 0 })
        || *b != (Origin::Bound { depth: 0, index: 1 })
    {
        return None;
    }
    Some((*item, *error))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct IndexedError {
    pub source: usize,
    pub policy: usize,
    pub item: crate::ir::parameters::TypeParameter,
    pub error: crate::ir::parameters::TypeParameter,
    pub mutable: bool,
}

pub(super) fn indexed_error(signature: &Signature) -> Option<IndexedError> {
    use crate::ir::loans::Access;
    let mut policies = signature
        .params
        .iter()
        .enumerate()
        .filter_map(|(id, param)| {
            let Ty::FunctionPointer(contract) = &param.ty else {
                return None;
            };
            indexed_error_shape(contract).map(|(item, error)| (id, item, error))
        });
    let (policy, item, error) = policies.next()?;
    let Ty::Result(ok, refusal) = &signature.result else {
        return None;
    };
    if policies.next().is_some()
        || !matches!(**ok, Ty::Bool | Ty::Unit)
        || **refusal != Ty::Parameter(error)
    {
        return None;
    }
    let mut source = None;
    for (index, param) in signature.params.iter().enumerate() {
        if index == policy {
            continue;
        }
        match &param.ty {
            Ty::Reference {
                access, referent, ..
            } if matches!(&**referent, Ty::Slice(term) if **term == Ty::Parameter(item)) => {
                if source
                    .replace((index, *access == Access::Exclusive))
                    .is_some()
                {
                    return None;
                }
            }
            Ty::Integer(crate::ir::IntegerType::Int) => {}
            _ => return None,
        }
    }
    let (source, mutable) = source?;
    // The mutable interface supplies no replacement elements. T is a
    // separate affine family; neither a trait nor Copy can expose a way
    // to manufacture another T from the element population.
    if (!mutable && **ok != Ty::Bool)
        || (mutable
            && (**ok != Ty::Unit
                || signature.parameters.types.len() != 2
                || signature.type_requirements.iter().any(|r| {
                    matches!(
                        r,
                        crate::ir::parameters::TypeRequirement::Copy(_)
                            | crate::ir::parameters::TypeRequirement::Trait { .. }
                    )
                })))
    {
        return None;
    }
    Some(IndexedError {
        source,
        mutable,
        policy,
        item,
        error,
    })
}

fn abstract_result_limit(
    program: &CheckedProgram,
    contract: &PointerContract,
) -> Option<&'static str> {
    if indexed_error_shape(contract).is_some() {
        return None;
    }
    if contract.origin_count != 0 {
        return Some(
            "function-pointer results containing a generic owner do not yet support fresh invocation origins",
        );
    }
    if contract.params.iter().any(|ty| !relay_operand(program, ty)) {
        return Some(
            "function-pointer results containing a generic owner currently require generic value inputs (directly or within supported records and sum cases) or fixed-origin shared references",
        );
    }
    (!transports_whole_owner(program, &contract.result)).then_some("unsupported generic owner output shape for a function pointer; the current relay supports one whole generic owner directly or per result case")
}

fn transports_whole_owner(program: &CheckedProgram, ty: &Ty) -> bool {
    let mut pending = vec![ty.clone()];
    let mut seen = BTreeSet::new();
    let mut has_owner = false;
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty.clone()) {
            continue;
        }
        if seen.len() > super::aliases::MAX_EXPANDED_NODES {
            return false;
        }
        match ty {
            Ty::Parameter(_) => has_owner = true,
            Ty::Record(..) => {
                // Builtin cleanup of a disjoint borrow-free field has no
                // capability effects. Transport it with the existing record.
                let Some((_, child)) =
                    whole_owner_field(program, &ty, CheckedProgram::has_drop_hook)
                else {
                    return false;
                };
                pending.push(child);
            }
            Ty::Result(..) | Ty::Enum(..) if program.destructor(&ty).is_none() => {
                // Cases are exclusive, including when nested. They need not
                // carry the same family, but cannot carry coexisting owners.
                pending.extend(program.variant_tags(&ty).into_iter().filter_map(|tag| {
                    let arm = program.payload_type(&ty, tag)?;
                    (!matches!(arm, Ty::Unit | Ty::Bool) && program.inhabited(&arm)).then_some(arm)
                }));
            }
            _ => return false,
        }
    }
    has_owner
}

fn whole_result_path(
    program: &CheckedProgram,
    result: &Ty,
) -> Option<(Ty, Vec<crate::ir::borrowing::Component>)> {
    use crate::ir::borrowing::Component;
    let mut ty = result.clone();
    let mut path = vec![];
    while matches!(ty, Ty::Record(..)) {
        if path.len() >= super::aliases::MAX_EXPANDED_NODES {
            return None;
        }
        // A relay constructing a wrapper permits literal metadata only.
        let (field, child) = whole_owner_field(program, &ty, CheckedProgram::needs_drop)?;
        path.push(Component::Field(field));
        ty = child;
    }
    matches!(ty, Ty::Parameter(_)).then_some((ty, path))
}

fn whole_owner_field(
    program: &CheckedProgram,
    record: &Ty,
    constraining_cleanup: fn(&CheckedProgram, &Ty) -> bool,
) -> Option<(usize, Ty)> {
    let Ty::Record(id, _) = record else {
        unreachable!("checked record");
    };
    if program.destructor(record).is_some() {
        return None;
    }
    let mut selected = None;
    for field in 0..program.records[*id].fields.len() {
        let child = program.field_type(record, field);
        if (program.contains_borrow(&child) || constraining_cleanup(program, &child))
            && selected.replace((field, child)).is_some()
        {
            return None;
        }
    }
    selected
}

fn visit_contracts<'a>(
    program: &CheckedProgram,
    roots: impl IntoIterator<Item = &'a Ty>,
    mut visit: impl FnMut(&PointerContract) -> Result<bool>,
) -> Result<Option<bool>> {
    let mut pending = roots
        .into_iter()
        .filter(|ty| contains_pointer(program, ty))
        .cloned()
        .collect::<Vec<_>>();
    // Match the previous left-to-right validation of independent roots.
    pending.reverse();
    let mut seen = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty.clone()) {
            continue;
        }
        if let Ty::FunctionPointer(contract) = &ty
            && visit(contract)?
        {
            return Ok(Some(true));
        }
        pending.extend(ty.terms().cloned());
        match &ty {
            Ty::Record(id, _)
                if program.records[*id]
                    .fields
                    .iter()
                    .any(|field| contains_pointer(program, &field.ty)) =>
            {
                pending.extend(
                    (0..program.records[*id].fields.len())
                        .map(|field| program.field_type(&ty, field)),
                );
            }
            Ty::Enum(id, _)
                if program.enums[*id].variants.iter().any(|(_, payload)| {
                    payload
                        .as_ref()
                        .is_some_and(|ty| contains_pointer(program, ty))
                }) =>
            {
                pending.extend(
                    (0..program.enums[*id].variants.len())
                        .filter_map(|variant| program.variant_type(&ty, variant)),
                );
            }
            _ => {}
        }
        if seen.len() > super::aliases::MAX_EXPANDED_NODES {
            return Ok(None);
        }
    }
    Ok(Some(false))
}

fn contract_supported(
    program: &CheckedProgram,
    contract: &PointerContract,
    span: Span,
    complete: bool,
) -> Result<()> {
    let mut pending = vec![contract];
    while let Some(contract) = pending.pop() {
        if contract.bounds.iter().any(|(a, b)| dependent(a) || dependent(b))
            || contract.type_requirements.iter().any(|required| matches!(required, crate::ir::parameters::TypeRequirement::Outlives { origin, .. } if dependent(*origin)))
        {
            return Err(unsupported(span, "nested pointer contracts depending on an outer invocation origin are not supported yet"));
        }
        let mut types = contract
            .params
            .iter()
            .chain(std::iter::once(&contract.result))
            .chain(
                contract
                    .type_requirements
                    .iter()
                    .flat_map(crate::ir::parameters::TypeRequirement::terms),
            )
            .collect::<Vec<_>>();
        while let Some(ty) = types.pop() {
            match ty {
                Ty::FunctionPointer(contract) => pending.push(contract),
                Ty::ByteView(origin) | Ty::TextView(origin) | Ty::Reference { origin, .. } if dependent(*origin) => {
                    return Err(unsupported(span, "nested pointer contracts depending on an outer invocation origin are not supported yet"));
                }
                Ty::Record(_, args) | Ty::Enum(_, args) if args.iter().any(|arg| matches!(arg, crate::ir::parameters::Argument::Origin(origin) if dependent(*origin))) => {
                    return Err(unsupported(span, "nested pointer contracts depending on an outer invocation origin are not supported yet"));
                }
                _ => types.extend(ty.terms()),
            }
        }
    }
    if contract
        .params
        .iter()
        .chain(std::iter::once(&contract.result))
        .any(Ty::has_variables)
    {
        if complete {
            return Err(unsupported(
                span,
                "unresolved function-pointer components are not supported",
            ));
        }
        return Ok(());
    }
    let leaves = program.returnable_borrow_leaves(&contract.result);
    if leaves
        .iter()
        .any(|(_, leaf)| matches!(leaf, Leaf::Family(_)))
        && let Some(limit) = abstract_result_limit(program, contract)
    {
        return Err(unsupported(span, limit));
    }
    for (path, _) in leaves {
        if !Port::Result(path).finite() {
            return Err(unsupported(
                span,
                "indirect repeated descriptor outputs are not supported yet",
            ));
        }
    }
    for (source, ty) in program.writable_slots(&Signature::pointer(contract)) {
        if matches!(ty, Ty::Parameter(_)) || !Port::Slot(source).finite() {
            return Err(unsupported(
                span,
                "indirect writable opaque-family or repeated descriptor slots are not supported yet",
            ));
        }
    }
    Ok(())
}

fn dependent(origin: Origin) -> bool {
    matches!(origin, Origin::Bound { depth, .. } if depth > 0)
}

// Discover contracts through declaration syntax, without expanding recursive
// generic applications that contain no callable contract of their own.
fn contains_pointer(program: &CheckedProgram, root: &Ty) -> bool {
    let mut pending = vec![root];
    let mut nominal = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        if matches!(ty, Ty::FunctionPointer(..)) {
            return true;
        }
        pending.extend(ty.terms());
        match ty {
            Ty::Record(id, _) if nominal.insert((true, *id)) => {
                pending.extend(program.records[*id].fields.iter().map(|field| &field.ty))
            }
            Ty::Enum(id, _) if nominal.insert((false, *id)) => pending.extend(
                program.enums[*id]
                    .variants
                    .iter()
                    .filter_map(|(_, payload)| payload.as_ref()),
            ),
            _ => {}
        }
    }
    false
}

fn unsupported(span: Span, message: &str) -> Diagnostic {
    Diagnostic::new(span, "T010", message)
}
