//! Applied requirement contracts and signature-derived writable receiver ports.
use crate::check::Names;
use crate::ir::{
    CheckedProgram, PointerContract, Signature, Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Substitution, TypeParameter, TypeRequirement},
    traits::{BoundMethod, BoundRelay, ProjectedOutput, ProjectedReceiver, WritableReceiver},
};

pub(in crate::check) fn relay_requirement(
    program: &CheckedProgram,
    function: usize,
    relay: BoundRelay,
) -> PointerContract {
    let required = &program.trait_signatures[relay.method.requirement];
    let owner = Owner::TraitMethod(relay.method.requirement);
    let parameter = |owner, index| Ty::Parameter(TypeParameter { owner, index });
    let mut types = (0..required.parameters.types.len())
        .map(|index| parameter(owner, index))
        .collect::<Vec<_>>();
    types[0] = parameter(Owner::Function(function), relay.method.subject);
    types[relay.required_item] = parameter(Owner::Function(function), relay.item);
    bind_requirement(required, owner, &types)
}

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
        && let Ty::ByteView(request_origin) | Ty::TextView(request_origin) = request.ty
        && request_origin != *origin
        && matches!(origin, Origin::Parameter { owner: binder, .. } if *binder == owner)
        && matches!(request_origin, Origin::Parameter { owner: binder, .. } if binder == owner)
        && required.parameters.origins.len() == 2
        && required.bounds.iter().next().is_none()
        && let Some((output, Ty::Parameter(slot))) = ProjectedOutput::method(&required.result)
        && (output == ProjectedOutput::Result || matches!(request.ty, Ty::ByteView(_)))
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
    Some(bind_requirement(required, owner, &types))
}

fn bind_requirement(required: &Signature, owner: Owner, types: &[Ty]) -> PointerContract {
    let count = required.parameters.origins.len();
    let origins = (0..count)
        .map(|index| Origin::Parameter { owner, index })
        .collect::<Vec<_>>();
    let substitution = Substitution::for_owner(owner, types, &origins);
    PointerContract::bind(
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
    )
}

#[derive(Clone)]
pub(in crate::check) struct AppliedProjectedMethod {
    pub types: [Ty; 2],
    pub effect: ProjectedReceiver,
}

/// A shared receiver with a separate method-local writer may relay that
/// writer's projected error. The writer is fixed by the caller's exact
/// writable interface, not by an equality inferred from the error payload.
pub(in crate::check) fn projected_method_requirement(
    program: &CheckedProgram,
    caller: usize,
    method: BoundMethod,
    subject: TypeParameter,
) -> Option<(PointerContract, AppliedProjectedMethod)> {
    let WritableReceiver::Projected(outer) = *program.traits.writable_receivers.get(&caller)?
    else {
        return None;
    };
    if outer.independent_shared != Some(subject) {
        return None;
    }
    let required = &program.trait_signatures[method.requirement];
    let owner = Owner::TraitMethod(method.requirement);
    let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
    let [receiver, writer] = required.params.as_slice() else {
        return None;
    };
    let [slot] = required.parameters.associated.as_slice() else {
        return None;
    };
    let [crate::ir::parameters::Parameter::Type(1)] = required.parameters.order.as_slice() else {
        return None;
    };
    let outer_slot = &program.signatures[caller].parameters.associated[0];
    let receiver_origin = receiver.ty.borrow()?.0;
    let writer_origin = writer.ty.borrow()?.0;
    let invocation_origin =
        |origin| matches!(origin, Origin::Parameter { owner: binder, .. } if binder == owner);
    if slot.subject != 1
        || slot.index != 2
        || slot.trait_id != outer_slot.trait_id
        || slot.member != outer_slot.member
        || required.parameters.types.len() != 3
        || required.parameters.origins.len() != 2
        || required.bounds.iter().next().is_some()
        || !matches!(&receiver.ty, Ty::Reference { access: Access::Shared, referent, .. }
            if **referent == rigid(0))
        || !matches!(&writer.ty, Ty::Reference { access: Access::Exclusive, referent, .. }
            if **referent == rigid(1))
        || receiver_origin == writer_origin
        || !invocation_origin(receiver_origin)
        || !invocation_origin(writer_origin)
        || required.type_requirements.iter().any(|requirement| {
            matches!(requirement, TypeRequirement::Outlives { ty, origin }
                if !(*ty == rigid(0) && *origin == receiver_origin
                    || *ty == rigid(1) && *origin == writer_origin))
        })
        || !matches!(&required.result, Ty::Result(ok, err)
            if **ok == Ty::Unit && **err == rigid(2))
    {
        return None;
    }
    let types = [Ty::Parameter(outer.subject), Ty::Parameter(outer.error)];
    let applied = [Ty::Parameter(subject), types[0].clone(), types[1].clone()];
    Some((
        bind_requirement(required, owner, &applied),
        AppliedProjectedMethod {
            types,
            effect: ProjectedReceiver {
                parameter: 1,
                output: ProjectedOutput::Result,
                method_output: ProjectedOutput::Result,
                ..outer
            },
        },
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

// A direct trait requirement (or its existing scalar relay) has the
// exclusive receiver first and scalar inputs and result.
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

// A callable relay can also operate on closed data. Its peers have no
// writable descriptor slots and its result publishes no loans. Do not
// add a peer-to-receiver path through a separate callable or trait bound.
fn callable_receiver(
    program: &CheckedProgram,
    signature: &Signature,
    subject: TypeParameter,
) -> Option<usize> {
    let closed = |ty: &Ty| !ty.has_parameters() && !program.contains_borrow(ty);
    if !closed(&signature.result) || program.has_drop_hook(&signature.result) {
        return None;
    }
    for required in &signature.type_requirements {
        match required {
            TypeRequirement::Trait { .. }
            | TypeRequirement::Callable {
                access: Access::Shared,
                ..
            } if required.ty().has_parameters() => return None,
            _ => {}
        }
    }

    let mut slot = None;
    for (index, param) in signature.params.iter().enumerate() {
        match &param.ty {
            Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } if **referent == Ty::Parameter(subject) => {
                if slot.replace(index).is_some() {
                    return None;
                }
            }
            Ty::Reference { referent, .. } if closed(referent) => {}
            Ty::TextView(_) | Ty::ByteView(_) => {}
            ty if scalar(ty) => {}
            _ => return None,
        }
    }
    slot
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
                if signature.implementation.is_some() || signature.parameters.types.len() != 1 {
                    return None;
                }
                let subject = TypeParameter { owner, index: 0 };
                if signature.type_requirements.iter().any(|requirement| {
                    matches!(requirement, TypeRequirement::Callable {
                        ty: Ty::Parameter(param),
                        access: Access::Exclusive,
                        ..
                    } if *param == subject)
                }) {
                    let parameter = if scalar_receiver(signature, owner) {
                        0
                    } else {
                        callable_receiver(program, signature, subject)?
                    };
                    return Some((function, WritableReceiver::Direct { parameter, subject }));
                }
                if !scalar_receiver(signature, owner) {
                    return None;
                }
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
                exposed.then_some((
                    function,
                    WritableReceiver::Direct {
                        parameter: 0,
                        subject,
                    },
                ))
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
        let [slot] = signature.parameters.associated.as_slice() else {
            return None;
        };
        let subject = TypeParameter {
            owner,
            index: slot.subject,
        };
        let mut writer_slots = signature
            .params
            .iter()
            .enumerate()
            .filter_map(|(index, param)| {
                matches!(&param.ty, Ty::Reference { access: Access::Exclusive, referent, .. }
                if **referent == Ty::Parameter(subject))
                .then_some(index)
            });
        let parameter = writer_slots.next()?;
        if writer_slots.next().is_some() {
            return None;
        }
        let (writer_origin, _) = signature.params[parameter].ty.borrow()?;
        let implementation = signature
            .implementation
            .map(|id| &program.implementations[id]);
        let inherited =
            implementation.map_or(0, |implementation| implementation.parameters.types.len());
        let independent_shared = match signature.params.first().map(|p| &p.ty) {
            Some(Ty::Reference {
                access: Access::Shared,
                origin,
                referent,
            }) => match &**referent {
                Ty::Parameter(other)
                    if other.owner == owner && *other != subject && other.index >= inherited =>
                {
                    Some(*other)
                }
                // The only opaque shared argument is a direct parameter of a
                // one-parameter nominal head. It predates the independent
                // writer binder and contains no inherited origin relationships.
                Ty::Record(_, arguments) | Ty::Enum(_, arguments)
                    if inherited == 1
                        && implementation.is_some_and(|imp| imp.parameters.origins.is_empty())
                        && program.implementation_target(function).as_ref()
                            == Some(&**referent)
                        && !signature.bounds.outlives(*origin, writer_origin)
                        && matches!(arguments.as_slice(), [crate::ir::parameters::Argument::Type(Ty::Parameter(other))]
                            if other.owner == owner && other.index == 0) =>
                {
                    Some(TypeParameter { owner, index: 0 })
                }
                _ => None,
            },
            _ => None,
        };
        let error = TypeParameter {
            owner,
            index: slot.index,
        };
        let opaque = Ty::Parameter(error);
        let output = projected_output(program, &signature.result, &opaque)?;
        let extra_shared = independent_shared.is_some_and(|shared| shared.index >= inherited);
        if signature.parameters.types.len() != inherited + 2 + usize::from(extra_shared)
            || !signature.params.iter().enumerate().all(|(index, arg)| {
                index == parameter
                    || (index == 0 && independent_shared.is_some())
                    || scalar(&arg.ty)
                    || matches!(arg.ty, Ty::ByteView(_) | Ty::TextView(_))
                    || matches!(&arg.ty, Ty::Reference { access: Access::Shared, origin, referent }
                        if !signature.bounds.outlives(*origin, writer_origin)
                            && !referent.has_parameters() && !program.contains_borrow(referent))
                    || (index == 0
                        && signature.implementation.is_some()
                        && projected_shared_receiver(program, signature, &arg.ty, writer_origin))
            })
        {
            return None;
        }
        let declaration = &self.traits.declarations[slot.trait_id];
        let selected = declaration.methods.values().filter_map(|&id| {
            let method = BoundMethod {
                trait_id: slot.trait_id,
                requirement: id,
                subject: subject.index,
            };
            let contract = direct_requirement(self, program, method, subject)?;
            let (method_output, error) = ProjectedOutput::method(&contract.result)?;
            if *error != opaque
                || match output {
                    ProjectedOutput::RecordWithStop { .. } | ProjectedOutput::CountAndStatus => {
                        method_output != ProjectedOutput::CountAndStatus
                    }
                    _ => method_output != ProjectedOutput::Result,
                }
            {
                return None;
            }
            let byte_request = matches!(contract.params.get(1), Some(Ty::ByteView(_)));
            Some((method, method_output, byte_request))
        });
        // This checker route publishes one port. Keep an existing byte port
        // eligible if its trait also declares a new text-shaped candidate.
        let mut bytes = selected.clone().filter(|(_, _, byte)| *byte);
        let (method, method_output, _) = if let Some(port) = bytes.next() {
            bytes.next().is_none().then_some(port)?
        } else {
            let mut text = selected;
            let port = text.next()?;
            text.next().is_none().then_some(port)?
        };
        // Count-bearing ports need just the original opaque writer; do not
        // extend the existing borrowed generic formatter protocol to them.
        if method_output == ProjectedOutput::CountAndStatus
            && (independent_shared.is_some() || implementation.is_some())
        {
            return None;
        }
        Some(ProjectedReceiver {
            independent_shared,
            parameter,
            subject,
            error,
            output,
            method_output,
            method,
        })
    }
}

// Extra metadata cannot contribute a loan or arrange cleanup that touches
// one. The associated value is carried whole at one checked coordinate.
fn projected_output(program: &CheckedProgram, result: &Ty, opaque: &Ty) -> Option<ProjectedOutput> {
    let (shape, failure) = ProjectedOutput::method(result)?;
    if failure == opaque {
        return Some(shape);
    }
    if shape != ProjectedOutput::Result || !matches!(failure, Ty::Record(..)) {
        return None;
    }
    let envelope = program.destruction(failure);
    if envelope.hook.is_some() {
        return None;
    }
    let crate::ir::cleanup::Contents::Fields(fields) = envelope.contents else {
        unreachable!("checked record fields");
    };
    let mut selected = None;
    for (field, ty) in fields.iter().enumerate() {
        let output = if ty == opaque {
            ProjectedOutput::Record(field)
        } else if !ty.has_parameters() && !program.contains_borrow(ty) && !program.needs_drop(ty) {
            continue;
        } else {
            let Ty::Enum(id, _) = ty else {
                return None;
            };
            if program.destructor(ty).is_some() || program.enums[*id].variants.len() != 2 {
                return None;
            }
            let variant = match (program.variant_type(ty, 0), program.variant_type(ty, 1)) {
                (Some(payload), None) if payload == *opaque => 0,
                (None, Some(payload)) if payload == *opaque => 1,
                _ => return None,
            };
            ProjectedOutput::RecordWithStop { field, variant }
        };
        if selected.replace(output).is_some() {
            return None;
        }
    }
    selected
}

// A closed shared view receiver supplies read-only requests, not backing for
// the writer. Check the declared origins before allowing that slot to open.
fn projected_shared_receiver(
    program: &CheckedProgram,
    signature: &Signature,
    receiver: &Ty,
    writer: Origin,
) -> bool {
    let Ty::Reference {
        access: Access::Shared,
        origin,
        referent,
    } = receiver
    else {
        return false;
    };
    !program.contains_borrow(referent)
        || (!signature.bounds.outlives(*origin, writer)
            && !referent.has_parameters()
            && closed_shared_view_layout(program, referent, |data| {
                !signature.bounds.outlives(data, writer)
            }))
}

// Only the descriptor types and origins matter, not the number of paths
// leading to the same stored type. Walk the finite owned shape once per type.
pub(in crate::check) fn closed_shared_view_layout(
    program: &CheckedProgram,
    ty: &Ty,
    view_origin: impl Fn(Origin) -> bool,
) -> bool {
    let mut pending = vec![ty.clone()];
    let mut seen = std::collections::BTreeSet::new();
    let mut remaining = crate::check::aliases::MAX_EXPANDED_NODES;
    while let Some(ty) = pending.pop() {
        let Some(rest) = remaining.checked_sub(1) else {
            return false;
        };
        remaining = rest;
        match ty {
            Ty::ByteView(origin) | Ty::TextView(origin) if view_origin(origin) => {}
            Ty::Unit
            | Ty::Never
            | Ty::Bool
            | Ty::Integer(_)
            | Ty::Float(_)
            | Ty::BuiltinEnum(_)
            | Ty::FunctionPointer(_)
            | Ty::Bytes
            | Ty::TextBacking
            | Ty::Array(_, 0) => {}
            Ty::Record(..)
            | Ty::Enum(..)
            | Ty::Array(..)
            | Ty::Tuple(_)
            | Ty::List(_)
            | Ty::Slice(_)
            | Ty::Result(..) => {
                if !seen.contains(&ty) {
                    pending.extend(
                        program
                            .storage_shape(&ty)
                            .components()
                            .map(|(_, child)| child),
                    );
                    seen.insert(ty);
                }
            }
            _ => return false,
        }
    }
    true
}

pub(in crate::check) fn scalar(ty: &Ty) -> bool {
    matches!(ty, Ty::Unit | Ty::Bool | Ty::Integer(_) | Ty::Float(_))
}

fn shared_input(ty: &Ty) -> bool {
    scalar(ty)
        || matches!(ty, Ty::ByteView(_) | Ty::TextView(_))
        || matches!(ty, Ty::Reference { access: Access::Shared, referent, .. } if scalar(referent))
}
