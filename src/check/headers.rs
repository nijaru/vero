//! Named function contracts are resolved once, before any body or call.
use super::{
    FunctionDefinition, Names,
    parameters::{self, Scope},
    types::{self, Position},
    well_formed,
};
use crate::{
    ast::FunctionHeader,
    ir::{
        self, CheckedProgram,
        origins::Owner,
        parameters::{Parameters, Substitution, TypeRequirement},
    },
    source::{Diagnostic, Result},
};
use std::collections::BTreeSet;

mod defaults;
pub(super) mod elision;

fn list_operation(
    program: &CheckedProgram,
    names: &Names<'_>,
    method: &str,
    params: &[ir::Param],
    result: &ir::Ty,
    span: crate::source::Span,
) -> Result<ir::ListOperation> {
    use ir::{ListOperation, Tag, Ty, loans::Access, parameters::Argument};
    let invalid = || {
        Diagnostic::new(
            span,
            "T001",
            format!("invalid standard List.{method} interface"),
        )
    };
    let [receiver, inputs @ ..] = params else {
        return Err(invalid());
    };
    let Ty::Reference {
        access: Access::Exclusive,
        referent,
        ..
    } = &receiver.ty
    else {
        return Err(invalid());
    };
    let Ty::List(element) = referent.as_ref() else {
        return Err(invalid());
    };
    if matches!(method, "remove" | "swap_remove") {
        return if matches!(inputs, [index] if index.ty == Ty::Integer(ir::IntegerType::Int))
            && *result == **element
        {
            Ok(ListOperation::Remove {
                swap: method == "swap_remove",
            })
        } else {
            Err(invalid())
        };
    }
    if method == "clear" {
        return if inputs.is_empty() && *result == Ty::Unit {
            Ok(ListOperation::Clear)
        } else {
            Err(invalid())
        };
    }
    if matches!(method, "pop" | "_take_front") {
        let Some(super::Symbol::Enum(id)) =
            names.standard_symbol(crate::stdlib::Module::Option, "Option")
        else {
            return Err(invalid());
        };
        let option = &program.enums[id];
        if !inputs.is_empty()
            || option.destructor.is_some()
            || option.variants.len() != 2
            || option.parameters.types.len() != 1
            || !option.parameters.origins.is_empty()
            || *result != Ty::Enum(id, vec![Argument::Type(*element.clone())])
        {
            return Err(invalid());
        }
        let tag = |name, payload| {
            option
                .variants
                .iter()
                .enumerate()
                .position(|(variant, (case, _))| {
                    case == name && program.variant_type(result, variant) == payload
                })
                .map(|variant| Tag::Variant { id, variant })
                .ok_or_else(invalid)
        };
        return Ok(ListOperation::Pop {
            some: tag("Some", Some(*element.clone()))?,
            none: tag("None", None)?,
            front: method == "_take_front",
        });
    }
    let [input] = inputs else {
        return Err(invalid());
    };
    let reserve = matches!(method, "reserve" | "try_reserve");
    if reserve && input.ty != Ty::Integer(ir::IntegerType::Int) || !reserve && input.ty != **element
    {
        return Err(invalid());
    }
    match method {
        "reserve" if *result == Ty::Unit => return Ok(ListOperation::Reserve),
        "push" if *result == Ty::Unit => return Ok(ListOperation::Push),
        "try_reserve" | "try_push" => {}
        _ => return Err(invalid()),
    }
    let Some(super::Symbol::Enum(id)) =
        names.standard_symbol(crate::stdlib::Module::Alloc, "AllocationError")
    else {
        return Err(invalid());
    };
    let error_ty = Ty::Enum(id, vec![]);
    if program.enums[id].destructor.is_some() || program.enums[id].variants.len() != 2 {
        return Err(invalid());
    }
    let tag = |name| {
        program.enums[id]
            .variants
            .iter()
            .position(|(variant, payload)| variant == name && payload.is_none())
            .map(|variant| Tag::Variant { id, variant })
            .ok_or_else(invalid)
    };
    let allocation = ir::AllocationVariants {
        out_of_memory: tag("OutOfMemory")?,
        capacity_overflow: tag("CapacityOverflow")?,
    };
    if reserve {
        if *result != super::result(Ty::Unit, error_ty) {
            return Err(invalid());
        }
        return Ok(ListOperation::TryReserve(allocation));
    }
    let Some(super::Symbol::Record(id)) =
        names.standard_symbol(crate::stdlib::Module::Alloc, "PushError")
    else {
        return Err(invalid());
    };
    let record = &program.records[id];
    let push_error = Ty::Record(id, vec![Argument::Type(*element.clone())]);
    if record.fields.len() != 2
        || record.destructor.is_some()
        || record.parameters.types.len() != 1
        || !record.parameters.origins.is_empty()
        || *result != super::result(Ty::Unit, push_error.clone())
    {
        return Err(invalid());
    }
    let field = |name, ty| {
        record
            .fields
            .iter()
            .enumerate()
            .position(|(index, field)| {
                field.name == name && program.field_type(&push_error, index) == ty
            })
            .ok_or_else(invalid)
    };
    Ok(ListOperation::TryPush {
        allocation,
        item: field("item", *element.clone())?,
        error: field("error", error_ty)?,
    })
}

pub(super) fn check(
    program: &mut CheckedProgram,
    names: &Names<'_>,
    definitions: &[FunctionDefinition<'_>],
) -> Result<()> {
    for (function_id, definition) in definitions.iter().enumerate() {
        let FunctionDefinition {
            module,
            syntax: function,
            implementation,
        } = definition;
        let inherited = implementation.map(|id| &program.implementations[id]);
        let inherited_parameters = inherited
            .map_or_else(ir::parameters::Parameters::default, |header| {
                header.parameters.clone()
            });
        let (scope, parameters) =
            Scope::function(function_id, &inherited_parameters, &function.parameters)?;
        check_header(
            program,
            names,
            *module,
            &function.header,
            *implementation,
            Owner::Function(function_id),
            scope,
            parameters,
        )?;
    }
    Ok(())
}

#[expect(
    clippy::too_many_arguments,
    reason = "lexical binder scope and signature identity"
)]
pub(super) fn check_header(
    program: &mut CheckedProgram,
    names: &Names<'_>,
    module: usize,
    function: &FunctionHeader,
    implementation: Option<usize>,
    owner: Owner,
    mut scope: Scope,
    mut parameters: Parameters,
) -> Result<Vec<usize>> {
    if let Some(id) = implementation {
        scope.implementation_types(program, id);
    }
    let drop_function = match (owner, implementation) {
        (Owner::Function(id), Some(site))
            if program.destructor(&program.implementations[site].ty) == Some(id) =>
        {
            Some(id)
        }
        _ => None,
    };
    let mut inherited = match (owner, implementation) {
        (Owner::Function(id), Some(implementation)) => names.traits.inherited_header(
            program,
            id,
            implementation,
            &mut parameters,
            &mut scope,
            function,
        )?,
        _ => None,
    };
    names.generic_bounds(program, module, &function.bounds, &mut scope)?;
    if let Some(header) = inherited.as_mut() {
        for required in std::mem::take(&mut header.requirements) {
            scope.require(required);
        }
    }
    if function.public {
        names
            .traits
            .check_public_bounds(program, &scope.type_requirements, function.span)?;
        for requirement in &scope.type_requirements {
            if let TypeRequirement::Callable { contract, .. } = requirement {
                let mut pending = vec![contract.as_ref()];
                while let Some(ty) = pending.pop() {
                    if matches!(ty, ir::Ty::Record(..) | ir::Ty::Enum(..)) {
                        names.public_type(program, ty, function.span)?;
                    }
                    pending.extend(ty.terms());
                }
            }
        }
    }
    let mut bounds = std::mem::take(&mut scope.requirements);
    if let Some(id) = implementation {
        let header = &program.implementations[id];
        let types = header.parameters.rigid_types(owner);
        let origins = header.parameters.rigid_origins(owner);
        let substitution = Substitution::for_owner(Owner::Implementation(id), &types, &origins);
        for required in &header.type_requirements {
            scope.require(required.substitute(&substitution));
        }
        for (longer, shorter) in header.bounds.iter() {
            bounds.require(substitution.origin(longer), substitution.origin(shorter));
        }
    }
    let allows_defaults = match owner {
        Owner::TraitMethod(_) => true,
        Owner::Function(_) => {
            function.name != "drop"
                && implementation
                    .is_none_or(|id| program.implementations[id].associated_types.is_none())
        }
        _ => false,
    };
    let mut params = Vec::new();
    let mut seen = BTreeSet::new();
    let mut implicit_origins = Vec::new();
    let mut expected_start = inherited.as_ref().map_or(0, |header| header.explicit_end);
    for (index, parameter) in function.params.iter().enumerate() {
        if parameter.name == "_" || !seen.insert(&parameter.name) {
            return Err(Diagnostic::new(
                parameter.span,
                "N001",
                "duplicate or unnamed parameter",
            ));
        }
        let start = scope.labels.len();
        let type_span = parameter.ty.as_ref().map_or(parameter.span, |ty| ty.span);
        let ty = if let Some(ty) = &parameter.ty {
            names.type_in(program, module, ty, &mut scope, Position::Input)?
        } else if drop_function.is_some() {
            if parameter.name != "self" || function.params.len() != 1 {
                return Err(super::drop::invalid_signature(function.span));
            }
            let target = scope.self_type.clone().expect("checked Drop target");
            let origin = scope.resolve(None, type_span, Position::Input)?;
            scope.require_type_outlives(&target, origin);
            ir::Ty::Reference {
                origin,
                access: ir::loans::Access::Exclusive,
                referent: Box::new(target),
            }
        } else {
            let header = inherited
                .as_mut()
                .expect("parameter omitted in an override");
            if start != expected_start {
                return Err(super::traits::override_mismatch(&function.name, type_span));
            }
            // Give this input the same fresh identity range as the requirement.
            // A later written input still introduces its own implicit binders.
            scope.labels.extend(std::iter::repeat_n(
                String::new(),
                header.implicit_origins[index],
            ));
            header.params[index]
                .take()
                .expect("inherited parameter type")
        };
        if matches!(owner, Owner::TraitMethod(_)) {
            implicit_origins.push(scope.labels.len() - start);
        }
        if let Some(header) = &inherited {
            expected_start += header.implicit_origins[index];
        }
        if function.public {
            names.public_type(program, &ty, type_span)?;
            for argument in &scope.type_arguments {
                names.public_type(program, argument, type_span)?;
            }
        }
        well_formed::check_bounds(&scope.requirements, &mut bounds, true, parameter.span)?;
        scope.requirements = ir::origins::Bounds::default();
        well_formed::check(program, &ty, &mut bounds, true, parameter.span)?;
        let default = parameter
            .default
            .as_ref()
            .map(|expr| {
                if !allows_defaults {
                    return Err(Diagnostic::new(
                        expr.span,
                        "T010",
                        "trait implementations and Drop hooks cannot declare parameter defaults",
                    ));
                }
                defaults::check(expr, &ty)
            })
            .transpose()?;
        params.push(ir::Param {
            name: parameter.name.clone(),
            mutable: parameter.mutable,
            ty,
            default,
        });
    }
    let mut inherited_result = None;
    if let Some(header) = inherited {
        if scope.labels.len() != expected_start {
            return Err(super::traits::override_mismatch(
                &function.name,
                function.span,
            ));
        }
        for (a, b) in header.bounds.iter() {
            bounds.require(a, b);
        }
        inherited_result = header.result;
    }
    let expanded = parameters::expand_requirements(program, &scope.type_requirements);
    scope.type_requirements.clear();
    for required in expanded {
        scope.require(required);
    }
    for (longer, shorter) in scope.requirements.iter() {
        bounds.require(longer, shorter);
    }
    scope.requirements = ir::origins::Bounds::default();
    let mut assumptions = scope.type_requirements.clone();
    let retained_inputs = scope.type_arguments.len();
    let result_span = function.result.as_ref().map_or(function.span, |ty| ty.span);
    let result = match &function.result {
        Some(ty) => names.type_in(program, module, ty, &mut scope, Position::Output)?,
        None => inherited_result.unwrap_or(ir::Ty::Unit),
    };
    let result = elision::resolve(result, &params, &bounds, &mut scope)?;
    // Layout kinds belong to the whole written interface, including its
    // result. Other output requirements remain goals, not assumptions.
    for ty in params
        .iter()
        .map(|param| &param.ty)
        .chain(std::iter::once(&result))
    {
        assumptions.extend(
            program
                .value_requirements(ty)
                .into_iter()
                .filter(|required| matches!(required, ir::parameters::TypeRequirement::Sized(_))),
        );
    }
    for ty in &scope.type_arguments {
        assumptions.extend(
            program
                .type_requirements(ty)
                .into_iter()
                .filter(|required| matches!(required, ir::parameters::TypeRequirement::Sized(_))),
        );
    }
    assumptions.extend(
        scope
            .type_requirements
            .iter()
            .filter(|required| matches!(required, ir::parameters::TypeRequirement::Sized(_)))
            .cloned(),
    );
    let mut assumptions = parameters::expand_requirements(program, &assumptions);
    if function.public {
        names.public_type(program, &result, result_span)?;
        for argument in &scope.type_arguments {
            names.public_type(program, argument, result_span)?;
        }
    }
    well_formed::check_bounds(&scope.requirements, &mut bounds, false, result_span)?;
    well_formed::check(program, &result, &mut bounds, false, result_span)?;
    let mut output_requirements = scope.type_requirements.clone();
    output_requirements.extend(program.type_requirements(&result));
    for ty in &scope.type_arguments[retained_inputs..] {
        output_requirements.extend(program.type_requirements(ty));
    }
    let list_method = names.inputs[module].standard == Some(crate::stdlib::Module::Slice)
        && implementation
            .is_some_and(|id| matches!(program.implementations[id].ty, ir::Ty::List(_)))
        && matches!(
            function.name.as_str(),
            "reserve"
                | "try_reserve"
                | "push"
                | "try_push"
                | "pop"
                | "clear"
                | "remove"
                | "swap_remove"
        );
    let iterator_step = names.inputs[module].standard == Some(crate::stdlib::Module::Iter)
        && implementation.is_none()
        && !function.public
        && function.name == "_take_front";
    let list_operation = if list_method || iterator_step {
        Some(list_operation(
            program,
            names,
            &function.name,
            &params,
            &result,
            function.span,
        )?)
    } else {
        None
    };
    parameters.origins = scope.labels.clone();
    scope.finish_associated(&mut parameters);
    // These facts follow from the declared projection, on either side of
    // the signature. They are not extra bounds inferred from a body.
    for requirement in names.traits.projected_requirements(owner, &parameters) {
        if !assumptions.contains(&requirement) {
            assumptions.push(requirement);
        }
    }
    let signature = ir::Signature {
        implementation,
        lexical_implementation: None,
        list_operation,
        name: function.name.clone(),
        parameters,
        type_requirements: assumptions,
        bounds,
        params,
        result,
    };
    signature_storage(program, owner).push(signature);
    let signature = signature_for(program, owner);
    let replacements =
        scope.close_pointers(program, &signature.bounds, &signature.type_requirements)?;
    let signature = signature_storage(program, owner)
        .last_mut()
        .expect("inserted signature");
    for param in &mut signature.params {
        param.ty = super::invocation::replace(&param.ty, &replacements);
    }
    signature.result = super::invocation::replace(&signature.result, &replacements);
    super::invocation::replace_requirements(&mut signature.type_requirements, &replacements);
    super::invocation::replace_requirements(&mut output_requirements, &replacements);
    let signature = signature_for(program, owner);
    for param in &signature.params {
        types::supported(program, &param.ty, function.span)?;
    }
    types::supported(program, &signature.result, result_span)?;
    for argument in &scope.type_arguments {
        types::supported(program, argument, result_span)?;
    }
    parameters::prove_requirements(
        program,
        &parameters::expand_requirements(program, &output_requirements),
        &signature.type_requirements,
        &signature.bounds,
        result_span,
    )?;
    parameters::validate_requirements(program, &signature.type_requirements, function.span)?;
    if let Some(id) = drop_function {
        super::drop::signature(program, id, function, &scope.type_arguments)?;
    }
    Ok(implicit_origins)
}

fn signature_storage(program: &mut CheckedProgram, owner: Owner) -> &mut Vec<ir::Signature> {
    match owner {
        Owner::Function(_) => &mut program.signatures,
        Owner::TraitMethod(_) => &mut program.trait_signatures,
        _ => unreachable!("signature owner"),
    }
}

fn signature_for(program: &CheckedProgram, owner: Owner) -> &ir::Signature {
    match owner {
        Owner::Function(id) => &program.signatures[id],
        Owner::TraitMethod(id) => &program.trait_signatures[id],
        _ => unreachable!("signature owner"),
    }
}

#[cfg(test)]
mod tests;
