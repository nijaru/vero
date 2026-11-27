//! Named function contracts are resolved once, before any body or call.
use super::{
    FunctionDefinition, Names,
    parameters::{self, Scope},
    types::{self, Position},
    well_formed,
};
use crate::{
    ir::{self, CheckedProgram, origins::Owner, parameters::Substitution},
    source::{Diagnostic, Result},
};
use std::collections::BTreeSet;

pub(super) mod elision;

fn list_reservation(
    program: &CheckedProgram,
    names: &Names<'_>,
    params: &[ir::Param],
    result: &ir::Ty,
    span: crate::source::Span,
) -> Result<ir::ListReserve> {
    use ir::{Tag, Ty, loans::Access};
    let invalid = || Diagnostic::new(span, "T001", "invalid standard List.reserve interface");
    let [receiver, additional] = params else {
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
    if !matches!(referent.as_ref(), Ty::List(_))
        || additional.ty != Ty::Integer(ir::IntegerType::Int)
    {
        return Err(invalid());
    }
    let Some(super::Symbol::Enum(id)) =
        names.standard_symbol(crate::stdlib::Module::Alloc, "AllocationError")
    else {
        return Err(invalid());
    };
    if *result != super::result(Ty::Unit, Ty::Enum(id, vec![]))
        || program.enums[id].destructor.is_some()
    {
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
    Ok(ir::ListReserve {
        out_of_memory: tag("OutOfMemory")?,
        capacity_overflow: tag("CapacityOverflow")?,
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
        let (mut scope, mut parameters) =
            Scope::function(function_id, &inherited_parameters, &function.parameters)?;
        names.generic_bounds(program, *module, &function.bounds, &mut scope)?;
        let mut bounds = std::mem::take(&mut scope.requirements);
        if let Some(id) = implementation {
            let header = &program.implementations[*id];
            let arguments = header
                .parameters
                .rigid_arguments(Owner::Function(function_id));
            let substitution =
                Substitution::new(Owner::Implementation(*id), &header.parameters, &arguments);
            for required in &header.type_requirements {
                scope.require(required.substitute(&substitution));
            }
            for (longer, shorter) in header.bounds.iter() {
                bounds.require(substitution.origin(longer), substitution.origin(shorter));
            }
        }
        let mut params = Vec::new();
        let mut seen = BTreeSet::new();
        for parameter in &function.params {
            if parameter.name == "_" || !seen.insert(&parameter.name) {
                return Err(Diagnostic::new(
                    parameter.span,
                    "N001",
                    "duplicate or unnamed parameter",
                ));
            }
            let ty = names.type_in(program, *module, &parameter.ty, &mut scope, Position::Input)?;
            if function.public {
                names.public_type(program, &ty, parameter.ty.span)?;
                for argument in &scope.type_arguments {
                    names.public_type(program, argument, parameter.ty.span)?;
                }
            }
            well_formed::check_bounds(&scope.requirements, &mut bounds, true, parameter.span)?;
            scope.requirements = ir::origins::Bounds::default();
            well_formed::check(program, &ty, &mut bounds, true, parameter.span)?;
            params.push(ir::Param {
                name: parameter.name.clone(),
                mutable: parameter.mutable,
                ty,
            });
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
        let result_span = function
            .result
            .as_ref()
            .map_or(function.body.span, |ty| ty.span);
        let result = match &function.result {
            Some(ty) => names.type_in(program, *module, ty, &mut scope, Position::Output)?,
            None => ir::Ty::Unit,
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
                    .filter(|required| {
                        matches!(required, ir::parameters::TypeRequirement::Sized(_))
                    }),
            );
        }
        for ty in &scope.type_arguments {
            assumptions.extend(
                program
                    .type_requirements(ty)
                    .into_iter()
                    .filter(|required| {
                        matches!(required, ir::parameters::TypeRequirement::Sized(_))
                    }),
            );
        }
        assumptions.extend(
            scope
                .type_requirements
                .iter()
                .filter(|required| matches!(required, ir::parameters::TypeRequirement::Sized(_)))
                .cloned(),
        );
        let assumptions = parameters::expand_requirements(program, &assumptions);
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
        let list_reserve = if names.inputs[*module].standard == Some(crate::stdlib::Module::Slice)
            && inherited.is_some_and(|header| matches!(header.ty, ir::Ty::List(_)))
            && function.name == "reserve"
        {
            Some(list_reservation(
                program,
                names,
                &params,
                &result,
                function.span,
            )?)
        } else {
            None
        };
        parameters.origins = scope.labels.clone();
        program.signatures.push(ir::Signature {
            implementation: *implementation,
            list_reserve,
            name: function.name.clone(),
            parameters,
            type_requirements: assumptions,
            bounds,
            params,
            result,
        });
        let signature = &program.signatures[function_id];
        let replacements =
            scope.close_pointers(program, &signature.bounds, &signature.type_requirements)?;
        let signature = &mut program.signatures[function_id];
        for param in &mut signature.params {
            param.ty = super::invocation::replace(&param.ty, &replacements);
        }
        signature.result = super::invocation::replace(&signature.result, &replacements);
        super::invocation::replace_requirements(&mut signature.type_requirements, &replacements);
        super::invocation::replace_requirements(&mut output_requirements, &replacements);
        let signature = &program.signatures[function_id];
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
        if inherited.is_some_and(|header| program.destructor(&header.ty) == Some(function_id)) {
            super::drop::signature(program, function_id, function, &scope.type_arguments)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
