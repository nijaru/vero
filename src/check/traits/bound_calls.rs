//! Applied requirement contracts and signature-derived writable receiver ports.
use crate::check::Names;
use crate::ir::{
    CheckedProgram, PointerContract, Signature, Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Substitution, TypeParameter, TypeRequirement},
    traits::{BoundMethod, ProjectedReceiver, WritableReceiver},
};

pub(in crate::check) fn direct_requirement(
    names: &Names<'_>,
    program: &CheckedProgram,
    method: BoundMethod,
    subject: TypeParameter,
) -> Option<PointerContract> {
    let required = &program.trait_signatures[method.requirement];
    if required
        .parameters
        .order
        .iter()
        .any(|binder| matches!(binder, crate::ir::parameters::Parameter::Type(_)))
    {
        return None;
    }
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
    // Match the checked associated member, not just its spelling. Keep
    // receiver and request origins independent of the result equation.
    let mut associated = None;
    if *access == Access::Exclusive
        && let [request] = rest
        && let Ty::ByteView(request_origin) = request.ty
        && request_origin != *origin
        && matches!(origin, Origin::Parameter { owner: binder, .. } if *binder == owner)
        && matches!(request_origin, Origin::Parameter { owner: binder, .. } if binder == owner)
        && required.parameters.origins.len() == 2
        && required.bounds.iter().next().is_none()
        && let Ty::Result(success, error) = &required.result
        && **success == Ty::Unit
        && let Ty::Parameter(slot) = **error
        && slot.owner == owner
        && let Some(member) = slot.index.checked_sub(1).and_then(|index| {
            names.traits.declarations[method.trait_id]
                .associated
                .get(index)
        })
        && let Owner::Function(function) = subject.owner
        && let Some(local) = program.signatures[function]
            .parameters
            .associated
            .iter()
            .find(|local| {
                local.subject == subject.index
                    && local.trait_id == method.trait_id
                    && local.member == *member
            })
    {
        associated = Some((
            slot.index,
            TypeParameter {
                owner: subject.owner,
                index: local.index,
            },
        ));
    }
    if (associated.is_none()
        && ((*access == Access::Exclusive && !scalar_receiver(required, owner))
            || !shared_result(required, &self_ty, *origin)))
        || **referent != self_ty
        || !rest.iter().all(|param| shared_input(&param.ty))
        || !required.type_requirements.iter().all(|requirement| {
            if let Some((index, _)) = associated {
                matches!(requirement, TypeRequirement::Outlives { ty, origin: bound }
                    if *ty == self_ty && *bound == *origin)
                    || matches!(requirement, TypeRequirement::Sized(ty)
                        if *ty == rigid(index) || *ty == self_ty)
            } else {
                *requirement.ty() == self_ty || shared_input(requirement.ty())
            }
        })
    {
        return None;
    }

    // Keep the original invocation binders. Applying an associated equation
    // supplies a type slot, not either new borrowing origin.
    let mut types = (0..required.parameters.types.len())
        .map(rigid)
        .collect::<Vec<_>>();
    types[0] = Ty::Parameter(subject);
    if let Some((index, parameter)) = associated {
        types[index] = Ty::Parameter(parameter);
    }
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
        substitution.ty(&required.result),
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
                if let Some(projected) = self.projected_receiver(program, function, signature) {
                    return Some((function, WritableReceiver::Projected(projected)));
                }
                let owner = Owner::Function(function);
                if signature.implementation.is_some()
                    || signature.parameters.types.len() != 1
                    || !scalar_receiver(signature, owner)
                {
                    return None;
                }
                let subject = TypeParameter { owner, index: 0 };
                let exposed = signature.type_requirements.iter().any(|requirement| {
                    if let TypeRequirement::Callable {
                        ty: Ty::Parameter(param),
                        access: Access::Exclusive,
                        ..
                    } = requirement
                    {
                        return *param == subject;
                    }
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
                exposed.then_some((function, WritableReceiver::Scalar(subject)))
            })
            .collect();
    }

    fn projected_receiver(
        &self,
        program: &CheckedProgram,
        function: usize,
        signature: &Signature,
    ) -> Option<ProjectedReceiver> {
        let owner = Owner::Function(function);
        let subject = TypeParameter { owner, index: 0 };
        let parameter = signature.params.iter().position(|param| {
            matches!(&param.ty, Ty::Reference { access: Access::Exclusive, referent, .. }
                if **referent == Ty::Parameter(subject))
        })?;
        let [slot] = signature.parameters.associated.as_slice() else {
            return None;
        };
        let error = TypeParameter {
            owner,
            index: slot.index,
        };
        if signature.parameters.types.len() != 2
            || slot.subject != 0
            || !signature.params.iter().enumerate().all(|(index, arg)| {
                index == parameter
                    || scalar(&arg.ty)
                    || matches!(arg.ty, Ty::ByteView(_) | Ty::TextView(_))
                    // A shared nominal receiver with no embedded loans is
                    // not a reachable supplier for the opaque writer slot.
                    || (index == 0 && signature.implementation.is_some()
                        && matches!(&arg.ty, Ty::Reference { access: Access::Shared, referent, .. }
                            if !program.contains_borrow(referent)))
            })
            || !matches!(&signature.result, Ty::Result(ok, err) if **ok == Ty::Unit && **err == Ty::Parameter(error))
        {
            return None;
        }
        let declaration = &self.traits.declarations[slot.trait_id];
        let mut selected = declaration.methods.values().filter_map(|&id| {
            let method = BoundMethod {
                trait_id: slot.trait_id,
                requirement: id,
                subject: 0,
            };
            let contract = direct_requirement(self, program, method, subject)?;
            (contract.result == signature.result).then_some(method)
        });
        let method = selected.next()?;
        selected.next().is_none().then_some(ProjectedReceiver {
            parameter,
            subject,
            error,
            method,
        })
    }
}

pub(in crate::check) fn scalar(ty: &Ty) -> bool {
    matches!(ty, Ty::Unit | Ty::Bool | Ty::Integer(_) | Ty::Float(_))
}

fn shared_input(ty: &Ty) -> bool {
    scalar(ty)
        || matches!(ty, Ty::ByteView(_) | Ty::TextView(_))
        || matches!(ty, Ty::Reference { access: Access::Shared, referent, .. } if scalar(referent))
}
