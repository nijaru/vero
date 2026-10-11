//! Named function contracts are resolved once, before any body or call.
use super::{
    FunctionDefinition, Names,
    parameters::{self, Scope},
    types::{self, Position},
    well_formed,
};
use crate::{
    ast::Mode,
    ir::{
        self, CheckedProgram, Ty,
        origins::{Origin, Owner},
    },
    source::{Diagnostic, Result},
};
use std::collections::BTreeSet;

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
        let (mut scope, mut parameters) = Scope::function(
            function_id,
            inherited.map_or(&[], |header| &header.origins),
            &function.parameters,
        )?;
        names.generic_bounds(program, *module, &function.bounds, &mut scope)?;
        let mut bounds = std::mem::take(&mut scope.requirements);
        if let Some(id) = implementation {
            for (longer, shorter) in program.implementations[*id].bounds.iter() {
                let reparent = |origin: Origin| {
                    origin.reparent(Owner::Implementation(*id), Owner::Function(function_id))
                };
                bounds.require(reparent(longer), reparent(shorter));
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
            for argument in &scope.type_arguments {
                types::supported(program, argument, parameter.ty.span)?;
            }
            types::supported(program, &ty, parameter.ty.span)?;
            well_formed::check_bounds(&scope.requirements, &mut bounds, true, parameter.span)?;
            scope.requirements = ir::origins::Bounds::default();
            well_formed::check(program, &ty, &mut bounds, true, parameter.span)?;
            params.push(ir::Param {
                name: parameter.name.clone(),
                // Freeze only after ALL input well-formedness facts are known.
                passing: ir::Passing::Shared,
                adjustment: if matches!(ty, Ty::Reference { .. }) {
                    ir::ArgumentAdjustment::Reference
                } else {
                    ir::ArgumentAdjustment::Value
                },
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
        let assumptions = scope.type_requirements.clone();
        let retained_inputs = scope.type_arguments.len();
        let result = names.type_in(
            program,
            *module,
            &function.result,
            &mut scope,
            Position::Output,
        )?;
        if function.public {
            names.public_type(program, &result, function.result.span)?;
            for argument in &scope.type_arguments {
                names.public_type(program, argument, function.result.span)?;
            }
        }
        for argument in &scope.type_arguments {
            types::supported(program, argument, function.result.span)?;
        }
        types::supported(program, &result, function.result.span)?;
        well_formed::check_bounds(
            &scope.requirements,
            &mut bounds,
            false,
            function.result.span,
        )?;
        well_formed::check(program, &result, &mut bounds, false, function.result.span)?;
        let mut output_requirements = scope.type_requirements;
        output_requirements.extend(program.type_requirements(&result));
        for ty in &scope.type_arguments[retained_inputs..] {
            output_requirements.extend(program.type_requirements(ty));
        }
        parameters.origins = scope.labels;
        program.signatures.push(ir::Signature {
            implementation: *implementation,
            name: function.name.clone(),
            parameters,
            type_requirements: assumptions,
            bounds,
            params,
            result,
        });
        let signature = &program.signatures[function_id];
        parameters::prove_requirements(
            program,
            &parameters::expand_requirements(program, &output_requirements),
            &signature.type_requirements,
            &signature.bounds,
            function.result.span,
        )?;
        parameters::validate_copy(program, &signature.type_requirements, function.span)?;
        let passes = signature
            .params
            .iter()
            .zip(&function.params)
            .map(|(parameter, syntax)| passing(program, syntax.mode, &parameter.ty))
            .collect::<Vec<_>>();
        for (parameter, pass) in program.signatures[function_id]
            .params
            .iter_mut()
            .zip(passes)
        {
            parameter.passing = pass;
        }
    }
    Ok(())
}

pub(super) fn passing(program: &CheckedProgram, mode: Mode, ty: &Ty) -> ir::Passing {
    match mode {
        Mode::Read if program.copyable(ty) => ir::Passing::ReadCopy,
        Mode::Read => ir::Passing::Shared,
        Mode::Mut => ir::Passing::Exclusive,
        Mode::Take => ir::Passing::Take,
    }
}

#[cfg(test)]
mod tests;
