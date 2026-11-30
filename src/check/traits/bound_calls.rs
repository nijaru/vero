//! Applied requirement contracts and signature-derived writable receiver ports.
use crate::check::Names;
use crate::ir::{
    CheckedProgram, PointerContract, Signature, Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Substitution, TypeParameter, TypeRequirement},
    traits::BoundMethod,
};

pub(in crate::check) fn direct_requirement(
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
        access,
        origin,
        referent,
    } = &receiver.ty
    else {
        return None;
    };
    if (*access == Access::Exclusive && !scalar_receiver(required, owner))
        || **referent != self_ty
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

// Both a requirement and a scalar wrapper have one exclusive receiver, with
// no result or other input that could carry the opaque owner's capabilities.
fn scalar_receiver(signature: &Signature, owner: Owner) -> bool {
    let Some((receiver, inputs)) = signature.params.split_first() else {
        return false;
    };
    matches!(&receiver.ty, Ty::Reference {
        access: Access::Exclusive,
        referent,
        ..
    } if **referent == Ty::Parameter(TypeParameter { owner, index: 0 }))
        && inputs.iter().all(|param| scalar(&param.ty))
        && scalar(&signature.result)
}

impl Names<'_> {
    pub(in crate::check) fn register_writable_receivers(&self, program: &mut CheckedProgram) {
        program.traits.writable_receivers = program
            .signatures
            .iter()
            .enumerate()
            .filter_map(|(function, signature)| {
                let owner = Owner::Function(function);
                if signature.implementation.is_some()
                    || signature.parameters.types.len() != 1
                    || !scalar_receiver(signature, owner)
                {
                    return None;
                }
                let subject = TypeParameter { owner, index: 0 };
                let exposed = signature.type_requirements.iter().any(|requirement| {
                    let TypeRequirement::Trait {
                        ty: Ty::Parameter(param),
                        trait_id,
                    } = requirement
                    else {
                        return false;
                    };
                    *param == subject
                        && self.traits.declarations[*trait_id]
                            .methods
                            .values()
                            .any(|&id| {
                                scalar_receiver(
                                    &program.trait_signatures[id],
                                    Owner::TraitMethod(id),
                                )
                            })
                });
                exposed.then_some((function, subject))
            })
            .collect();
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
