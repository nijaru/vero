//! Applied requirement contracts for ordinary bound calls. The shared subset
//! needs neither opaque publication nor a deferred receiver transition.
use crate::ir::{
    CheckedProgram, PointerContract, Signature, Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Substitution, TypeParameter, TypeRequirement},
    traits::BoundMethod,
};

pub(in crate::check) fn shared_requirement(
    program: &CheckedProgram,
    method: BoundMethod,
    subject: TypeParameter,
) -> Option<PointerContract> {
    let required = &program.trait_signatures[method.requirement];
    let owner = Owner::TraitMethod(method.requirement);
    let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
    let self_ty = rigid(0);
    let (receiver, rest) = required.params.split_first()?;
    let Ty::Reference {
        access: Access::Shared,
        origin,
        referent,
    } = &receiver.ty
    else {
        return None;
    };
    if **referent != self_ty
        || !shared_result(required, &self_ty, *origin)
        || !rest.iter().all(|param| shared_input(&param.ty))
        || !required
            .type_requirements
            .iter()
            .all(|requirement| *requirement.ty() == self_ty || shared_input(requirement.ty()))
    {
        return None;
    }

    // The admitted schema cannot name an associated slot. Keep all of the
    // requirement's origin binders, even if empty payloads supply no loans.
    let mut types = (0..required.parameters.types.len())
        .map(rigid)
        .collect::<Vec<_>>();
    types[0] = Ty::Parameter(subject);
    let count = required.parameters.origins.len();
    let origins = (0..count)
        .map(|index| Origin::Parameter { owner, index })
        .collect::<Vec<_>>();
    let substitution = Substitution::for_owner(owner, &types, &origins);
    Some(PointerContract::bind(
        owner,
        count,
        required.bounds.clone(),
        required
            .type_requirements
            .iter()
            .map(|r| r.substitute(&substitution))
            .collect(),
        required
            .params
            .iter()
            .map(|p| substitution.ty(&p.ty))
            .collect(),
        required.result.clone(),
    ))
}

fn shared_result(required: &Signature, self_ty: &Ty, receiver: Origin) -> bool {
    let finite = |ty: &Ty| {
        if scalar(ty) {
            return true;
        }
        let (Ty::ByteView(output) | Ty::TextView(output)) = ty else {
            return false;
        };
        // A declared view input supplies the loan. This subset must not
        // depend on finding a descriptor inside the opaque receiver. Compare
        // the requirement's rigid origins, not equal caller substitutions.
        !required.bounds.outlives(receiver, *output)
            && !required.type_requirements.iter().any(|bound| {
                matches!(bound, TypeRequirement::Outlives { ty, origin }
                    if ty == self_ty && required.bounds.outlives(*origin, *output))
            })
            && required.params[1..]
                .iter()
                .any(|param| match (&param.ty, ty) {
                    (Ty::ByteView(input), Ty::ByteView(_))
                    | (Ty::TextView(input), Ty::TextView(_)) => {
                        required.bounds.outlives(*input, *output)
                    }
                    _ => false,
                })
    };
    match &required.result {
        Ty::Result(success, error) => scalar(success) && finite(error),
        result => finite(result),
    }
}

fn scalar(ty: &Ty) -> bool {
    matches!(ty, Ty::Unit | Ty::Bool | Ty::Integer(_) | Ty::Float(_))
}

fn shared_input(ty: &Ty) -> bool {
    scalar(ty)
        || matches!(ty, Ty::ByteView(_) | Ty::TextView(_))
        || matches!(ty, Ty::Reference { access: Access::Shared, referent, .. } if scalar(referent))
}
