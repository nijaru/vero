//! Instantiate declaration types without reading operand storage or loan state.
//!
//! The template remains in the callee namespace for header-only provenance;
//! substitution supplies caller type terms, not evidence or access rights.
use super::parameters::Scope;
use crate::ast;
use crate::ir::{
    CheckedProgram, Signature, Ty,
    origins::{Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

pub(super) struct CallHeader<'a> {
    pub function: usize,
    pub signature: &'a Signature,
    pub origins: Vec<Origin>,
}

impl<'a> CallHeader<'a> {
    pub fn source(
        program: &'a CheckedProgram,
        caller: usize,
        function: usize,
        explicit: Option<&[ast::TypeArg]>,
        arguments: usize,
        receiver: bool,
        span: Span,
    ) -> Result<Self> {
        let signature = &program.signatures[function];
        if signature.params.len() != arguments + usize::from(receiver) {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} expects {} argument(s), found {}",
                    signature.name,
                    signature.params.len() - usize::from(receiver),
                    arguments
                ),
            ));
        }
        if explicit.is_some_and(|arguments| arguments.len() != signature.explicit_origins.len()) {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of function origin arguments",
            ));
        }
        let inferred = |index| {
            let parameter = Origin::Parameter {
                owner: Owner::Function(function),
                index,
            };
            if signature.bounds.outlives(parameter, Origin::Static) {
                Origin::Static
            } else {
                Origin::inferred(caller, span, index)
            }
        };
        let mut origins = (0..signature.origins.len())
            .map(inferred)
            .collect::<Vec<_>>();
        if let Some(arguments) = explicit {
            let scope = Scope::body(caller, &program.signatures[caller].origins);
            for (index, argument) in signature.explicit_origins.clone().zip(arguments) {
                let argument = argument.origin()?;
                if argument.name != "_" {
                    origins[index] = scope.named(argument)?;
                }
            }
        }
        Ok(Self::new(program, function, origins))
    }

    pub fn new(program: &'a CheckedProgram, function: usize, origins: Vec<Origin>) -> Self {
        let signature = &program.signatures[function];
        assert_eq!(
            origins.len(),
            signature.origins.len(),
            "instantiated call origins"
        );
        Self {
            function,
            signature,
            origins,
        }
    }

    pub fn destructor(program: &'a CheckedProgram, function: usize, ty: &Ty) -> Self {
        let target = program
            .implementation_target(function)
            .expect("checked Drop target");
        let arguments = match ty {
            Ty::Record(_, arguments) | Ty::Enum(_, arguments) => arguments,
            _ => unreachable!("nominal destructor"),
        };
        let parameters = match &target {
            Ty::Record(_, parameters) | Ty::Enum(_, parameters) => parameters,
            _ => unreachable!("nominal Drop target"),
        };
        assert_eq!(
            parameters.len(),
            arguments.len(),
            "Drop target origin arity"
        );
        let mut origins = vec![None; program.signatures[function].origins.len()];
        // Universal headers cover every binder, including phantom parameters
        // and permutations of the nominal type's origin vector.
        for (parameter, argument) in parameters.iter().zip(arguments) {
            let (
                crate::ir::parameters::Argument::Origin(parameter),
                crate::ir::parameters::Argument::Origin(argument),
            ) = (parameter, argument)
            else {
                unreachable!("origin-only Drop target");
            };
            let Origin::Parameter {
                owner: Owner::Function(id),
                index,
            } = *parameter
            else {
                unreachable!("universal Drop origin binder");
            };
            assert_eq!(id, function, "Drop function origin namespace");
            assert!(
                origins[index].replace(*argument).is_none(),
                "unique Drop origin binder"
            );
        }
        let origins = origins
            .into_iter()
            .map(|origin| origin.expect("complete Drop origin vector"))
            .collect();
        let header = Self::new(program, function, origins);
        assert_eq!(header.ty(&target), *ty, "exact cleanup target type");
        header
    }

    pub fn origin(&self, origin: Origin) -> Origin {
        match origin {
            Origin::Parameter {
                owner: Owner::Function(function),
                index,
            } if function == self.function => self.origins[index],
            other => other,
        }
    }

    pub fn ty(&self, ty: &Ty) -> Ty {
        ty.substitute(&|origin| self.origin(origin))
    }

    pub fn requirements(&self) -> impl Iterator<Item = (Origin, Origin)> + '_ {
        self.signature
            .bounds
            .iter()
            .map(|(longer, shorter)| (self.origin(longer), self.origin(shorter)))
    }
}
