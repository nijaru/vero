//! Public function-pointer adaptation. Destination invocation origins are rigid;
//! source invocation origins are existential forwarding regions. The proof is
//! isolated: neither its regions nor its requested relations enter caller facts.
use crate::ir::{
    CheckedProgram, PointerContract, Signature, Ty,
    loans::Access,
    origins::{Bounds, Origin},
    parameters::{Argument, TypeRequirement},
};
use std::collections::BTreeSet;

pub(super) fn adapts(
    program: &CheckedProgram,
    source: &PointerContract,
    destination: &PointerContract,
    enclosing: Option<&Signature>,
) -> bool {
    let empty = Bounds::default();
    prove(
        program,
        source,
        destination,
        enclosing.map_or(&empty, |signature| &signature.bounds),
        enclosing.map_or(&[], |signature| signature.type_requirements.as_slice()),
        0,
    )
}

pub(super) fn nominal_callable_contract(
    program: &CheckedProgram,
    ty: &Ty,
    requested: Access,
) -> Option<PointerContract> {
    use crate::ir::{origins::Owner, traits::Head};

    let target = *program.traits.callable_methods.get(&Head::of(ty)?)?;
    let signature = &program.signatures[target];
    let owner = Owner::Function(target);
    let (receiver, visible) = signature.params.split_first()?;
    let Ty::Reference {
        origin: receiver_origin,
        access,
        referent,
    } = &receiver.ty
    else {
        return None;
    };
    if requested == Access::Shared && *access == Access::Exclusive {
        return None;
    }
    let (application, actual) = match (referent.as_ref(), ty) {
        (Ty::Record(_, application), Ty::Record(_, actual))
        | (Ty::Enum(_, application), Ty::Enum(_, actual)) => (application, actual),
        _ => return None,
    };
    if application.len() != actual.len() {
        return None;
    }
    let mut fixed = vec![None; signature.parameters.origins.len()];
    for (formal, actual) in application.iter().zip(actual) {
        match (formal, actual) {
            (
                Argument::Origin(Origin::Parameter {
                    owner: binder,
                    index,
                }),
                Argument::Origin(actual),
            ) if *binder == owner => {
                if fixed[*index]
                    .replace(*actual)
                    .is_some_and(|old| old != *actual)
                {
                    return None;
                }
            }
            (formal, actual) if formal == actual => {}
            _ => return None,
        }
    }
    // This route does not lend from the environment. Remove only the
    // receiver's formation edges; the ordinary receiver input proves those.
    if visible
        .iter()
        .map(|param| &param.ty)
        .chain([&signature.result])
        .any(|ty| any_free_origin(ty, |origin| origin == *receiver_origin))
    {
        return None;
    }
    let captured = super::types::embedded_origins(referent);
    let mut bounds = Bounds::default();
    for (longer, shorter) in signature.bounds.iter() {
        if shorter == *receiver_origin
            && (captured.contains(&longer) || longer == Origin::Static || longer == shorter)
        {
            continue;
        }
        if longer == *receiver_origin || shorter == *receiver_origin {
            return None;
        }
        bounds.require(longer, shorter);
    }
    let mut requirements = vec![];
    for required in &signature.type_requirements {
        if let TypeRequirement::Outlives { ty, origin } = required
            && *origin == *receiver_origin
            && ty == referent.as_ref()
        {
            continue;
        }
        if required
            .terms()
            .any(|ty| any_free_origin(ty, |origin| origin == *receiver_origin))
            || matches!(required, TypeRequirement::Outlives { origin, .. } if origin == receiver_origin)
        {
            return None;
        }
        requirements.push(required.clone());
    }
    let template = PointerContract::bind(
        owner,
        fixed.len(),
        bounds,
        requirements,
        visible.iter().map(|param| param.ty.clone()).collect(),
        signature.result.clone(),
    );
    let mut count = 0;
    let origins = fixed
        .into_iter()
        .map(|origin| {
            origin.unwrap_or_else(|| {
                let index = count;
                count += 1;
                Origin::Bound { depth: 0, index }
            })
        })
        .collect::<Vec<_>>();
    let mut applied = template.open(&origins);
    applied.origin_count = count;
    Some(applied)
}

pub(super) fn adapts_callable(
    program: &CheckedProgram,
    ty: &Ty,
    expected: &PointerContract,
    access: Access,
    bounds: &Bounds,
    assumptions: &[TypeRequirement],
) -> bool {
    let nominal;
    let actual = if let Ty::FunctionPointer(contract) = ty {
        contract.as_ref()
    } else {
        nominal = nominal_callable_contract(program, ty, access);
        let Some(contract) = nominal.as_ref() else {
            return false;
        };
        contract
    };
    // No unchecked ABI adapter: this route executes a checked function or
    // an existing code pointer with exactly the opened argument layouts.
    actual.result.physical() == expected.result.physical()
        && actual.params.len() == expected.params.len()
        && actual
            .params
            .iter()
            .zip(&expected.params)
            .all(|(a, b)| a.physical() == b.physical())
        && prove(program, actual, expected, bounds, assumptions, 0)
}

fn prove(
    program: &CheckedProgram,
    source: &PointerContract,
    destination: &PointerContract,
    enclosing_bounds: &Bounds,
    enclosing_types: &[TypeRequirement],
    depth: usize,
) -> bool {
    if source.params.len() != destination.params.len() {
        return false;
    }
    // These proof-local indices are never inserted into a checked type. Opening
    // each contract first also preserves the independent scopes of nested pointers.
    // Nested proofs inherit premises, so their proof-local depths must also be
    // distinct from enclosing proof frames, even for independent contracts.
    let flexible = (0..source.origin_count)
        .map(|index| Origin::Bound {
            depth: depth + 1,
            index,
        })
        .collect::<Vec<_>>();
    let rigid = (0..destination.origin_count)
        .map(|index| Origin::Bound { depth, index })
        .collect::<Vec<_>>();
    let source = source.open(&flexible);
    let destination = destination.open(&rigid);
    let mut assumptions = enclosing_bounds.clone();
    for (longer, shorter) in destination.bounds.iter() {
        assumptions.require(longer, shorter);
    }
    let mut type_assumptions = enclosing_types.to_vec();
    type_assumptions.extend(destination.type_requirements.iter().cloned());
    // Substitution can reveal actual descriptor components in a published
    // type-outlives premise. Expose their edges within this proof; neither a
    // phantom argument nor a source-side requirement is such a premise.
    let outlives = type_assumptions
        .iter()
        .filter(|fact| matches!(fact, TypeRequirement::Outlives { .. }))
        .cloned()
        .collect::<Vec<_>>();
    let Some(expanded) = super::parameters::expand_requirements_with_limit(
        program,
        &outlives,
        super::aliases::MAX_EXPANDED_NODES,
    ) else {
        return false;
    };
    for fact in expanded {
        if let TypeRequirement::Outlives { ty, origin } = fact
            && let Some((nested, _)) = ty.borrow()
        {
            assumptions.require(nested, origin);
        }
    }
    let mut proof = Adaptation {
        program,
        constraints: assumptions.clone(),
        assumptions,
        type_assumptions,
        flexible: flexible.into_iter().collect(),
        depth,
    };
    for (longer, shorter) in source.bounds.iter() {
        proof.constraints.require(longer, shorter);
    }
    for (actual, required) in destination.params.iter().zip(&source.params) {
        if !proof.forward(actual, required, false) {
            return false;
        }
    }
    if program.inhabited(&source.result)
        && !proof.forward(&source.result, &destination.result, false)
    {
        return false;
    }
    // Existential regions may shorten several inputs together. They cannot
    // establish a new relationship between the destination's rigid regions.
    let fixed = proof
        .constraints
        .iter()
        .flat_map(|(a, b)| [a, b])
        .filter(|origin| !proof.flexible.contains(origin))
        .collect::<BTreeSet<_>>();
    if fixed.iter().any(|&a| {
        fixed
            .iter()
            .any(|&b| proof.constraints.outlives(a, b) && !proof.assumptions.outlives(a, b))
    }) {
        return false;
    }
    super::parameters::requirements_hold(
        program,
        &source.type_requirements,
        &proof.type_assumptions,
        &proof.constraints,
    )
}

// A once-selected generic type may contain its own quantified pointers, but
// cannot capture a region belonging to the surrounding pointer invocation.
pub(super) fn free_invocation_origins(root: &Ty) -> bool {
    any_free_origin(root, |origin| matches!(origin, Origin::Bound { .. }))
}

pub(super) fn any_free_origin(root: &Ty, predicate: impl Fn(Origin) -> bool) -> bool {
    let mut pending = vec![(root, 0)];
    let free = |origin, depth| {
        !matches!(origin, Origin::Bound { depth: bound, .. } if bound < depth) && predicate(origin)
    };
    while let Some((ty, depth)) = pending.pop() {
        match ty {
            Ty::FunctionPointer(contract) => {
                let nested = depth + 1;
                let free = |origin| free(origin, nested);
                if contract.bounds.iter().any(|(a, b)| free(a) || free(b))
                    || contract.type_requirements.iter().any(|required| matches!(required, crate::ir::parameters::TypeRequirement::Outlives { origin, .. } if free(*origin)))
                {
                    return true;
                }
                pending.extend(ty.terms().map(|ty| (ty, nested)));
            }
            Ty::ByteView(origin) | Ty::TextView(origin) | Ty::Reference { origin, .. }
                if free(*origin, depth) =>
            {
                return true;
            }
            Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
                if arguments.iter().any(
                    |argument| matches!(argument, Argument::Origin(origin) if free(*origin, depth)),
                ) {
                    return true;
                }
                pending.extend(ty.terms().map(|ty| (ty, depth)));
            }
            _ => pending.extend(ty.terms().map(|ty| (ty, depth))),
        }
    }
    false
}

struct Adaptation<'a> {
    program: &'a CheckedProgram,
    assumptions: Bounds,
    constraints: Bounds,
    type_assumptions: Vec<TypeRequirement>,
    flexible: BTreeSet<Origin>,
    depth: usize,
}

impl Adaptation<'_> {
    fn relate(&mut self, actual: Origin, required: Origin, invariant: bool) {
        self.constraints.require(actual, required);
        if invariant {
            self.constraints.require(required, actual);
        }
    }

    fn forward(&mut self, actual: &Ty, required: &Ty, invariant: bool) -> bool {
        match (actual, required) {
            (Ty::ByteView(a), Ty::ByteView(b)) | (Ty::TextView(a), Ty::TextView(b)) => {
                self.relate(*a, *b, invariant);
                true
            }
            (
                Ty::Reference {
                    origin: a,
                    access: x,
                    referent: t,
                },
                Ty::Reference {
                    origin: b,
                    access: y,
                    referent: u,
                },
            ) if x == y => {
                self.relate(*a, *b, invariant);
                // Forwarding a descriptor may shorten its lease, not rewrite
                // the stored reference/nominal shape reached through it.
                self.forward(t, u, true)
            }
            (Ty::FunctionPointer(a), Ty::FunctionPointer(b)) => {
                let nested = |source, destination| {
                    prove(
                        self.program,
                        source,
                        destination,
                        &self.assumptions,
                        &self.type_assumptions,
                        self.depth + 2,
                    )
                };
                nested(a, b) && (!invariant || nested(b, a))
            }
            (Ty::List(a), Ty::List(b)) | (Ty::Slice(a), Ty::Slice(b)) => self.forward(a, b, true),
            (Ty::Tuple(a), Ty::Tuple(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(a, b)| self.forward(a, b, invariant))
            }
            (Ty::Result(a, b), Ty::Result(c, d)) => {
                self.forward(a, c, true) && self.forward(b, d, true)
            }
            (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y))
                if a == b && x.len() == y.len() =>
            {
                x.iter().zip(y).all(|(a, b)| match (a, b) {
                    (Argument::Origin(a), Argument::Origin(b)) => {
                        self.relate(*a, *b, true);
                        true
                    }
                    (Argument::Type(a), Argument::Type(b)) => self.forward(a, b, true),
                    _ => false,
                })
            }
            _ => actual == required,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{
        IntegerType,
        loans::Access,
        origins::Owner,
        parameters::{TypeParameter, TypeRequirement},
    };

    fn adapts(
        program: &CheckedProgram,
        source: &PointerContract,
        destination: &PointerContract,
    ) -> bool {
        super::adapts(program, source, destination, None)
    }

    fn program() -> CheckedProgram {
        crate::check_source("fn generic[T](x:ref T)->bool{true}\nfn main()->i64{0}").unwrap()
    }
    fn origin(index: usize) -> Origin {
        Origin::Bound { depth: 0, index }
    }
    fn reference(index: usize) -> Ty {
        Ty::Reference {
            origin: origin(index),
            access: Access::Shared,
            referent: Box::new(Ty::Integer(IntegerType::I64)),
        }
    }
    fn pointer(count: usize, params: Vec<Ty>, result: Ty) -> PointerContract {
        PointerContract {
            origin_count: count,
            bounds: Bounds::default(),
            type_requirements: vec![],
            params,
            result,
        }
    }

    #[test]
    fn independent_inputs_can_shorten_together_but_results_keep_their_correlation() {
        let program = program();
        let common = pointer(1, vec![reference(0), reference(0)], Ty::Bool);
        let independent = pointer(2, vec![reference(0), reference(1)], Ty::Bool);
        assert!(adapts(&program, &common, &independent));
        assert!(adapts(&program, &independent, &common));
        let common_result = pointer(1, vec![reference(0), reference(0)], reference(0));
        let first_result = pointer(2, vec![reference(0), reference(1)], reference(0));
        assert!(!adapts(&program, &common_result, &first_result));
        assert!(adapts(&program, &first_result, &common_result));
    }

    #[test]
    fn source_domains_are_goals_and_fixed_origins_never_become_universal() {
        let program = program();
        let fresh = pointer(1, vec![reference(0)], Ty::Bool);
        let mut restricted = fresh.clone();
        restricted.bounds.require(origin(0), Origin::Static);
        assert!(!adapts(&program, &restricted, &fresh));
        assert!(adapts(&program, &fresh, &restricted));
        let mut fixed = pointer(0, vec![reference(0)], Ty::Bool);
        if let Ty::Reference { origin, .. } = &mut fixed.params[0] {
            *origin = Origin::Static;
        }
        assert!(!adapts(&program, &fixed, &fresh));
        assert!(adapts(&program, &fresh, &fixed));
    }

    #[test]
    fn type_domains_are_proved_without_becoming_ambient_assumptions() {
        let program = program();
        let function = program
            .signatures
            .iter()
            .position(|sig| sig.name == "generic")
            .unwrap();
        let ty = Ty::Parameter(TypeParameter {
            owner: Owner::Function(function),
            index: 0,
        });
        let mut source = pointer(0, vec![], Ty::Bool);
        source.type_requirements.push(TypeRequirement::Copy(ty));
        let destination = pointer(0, vec![], Ty::Bool);
        assert!(!adapts(&program, &source, &destination));
        assert!(adapts(&program, &source, &source));
        assert!(!adapts(&program, &source, &destination));
        let mut sized = destination.clone();
        sized.type_requirements.push(TypeRequirement::Sized(
            source.type_requirements[0].ty().clone(),
        ));
        assert!(!adapts(&program, &sized, &destination));
        assert!(adapts(&program, &destination, &sized));
        assert!(adapts(&program, &sized, &source));
        assert!(!adapts(&program, &source, &sized));
    }

    #[test]
    fn enclosing_invocation_bounds_cannot_constrain_an_independent_nested_binder() {
        let program = program();
        let fresh = pointer(1, vec![reference(0)], Ty::Bool);
        let mut fixed = pointer(0, vec![reference(0)], Ty::Bool);
        if let Ty::Reference { origin, .. } = &mut fixed.params[0] {
            *origin = Origin::Static;
        }
        let source = pointer(0, vec![Ty::FunctionPointer(Box::new(fresh))], Ty::Bool);
        let mut destination = pointer(1, vec![Ty::FunctionPointer(Box::new(fixed))], Ty::Bool);
        destination.bounds.require(origin(0), Origin::Static);
        assert!(!adapts(&program, &source, &destination));
    }

    #[test]
    fn nested_ordinary_pointer_scopes_remain_independent() {
        let program = program();
        let inner = pointer(1, vec![reference(0)], Ty::Bool);
        let source = pointer(
            1,
            vec![Ty::FunctionPointer(Box::new(inner.clone())), reference(0)],
            Ty::Bool,
        );
        let destination = pointer(
            2,
            vec![Ty::FunctionPointer(Box::new(inner)), reference(1)],
            Ty::Bool,
        );
        assert!(adapts(&program, &source, &destination));
    }
}
