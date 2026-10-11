//! Type terms and their obligations are elaborated without operand storage.
//!
//! The access walk admits obligations at the actual use site. Collecting a
//! requirement here does not prove an origin relationship or supply loan DATA.
use super::{Names, parameters::Scope, types::Position};
use crate::{
    ast,
    ir::{
        CheckedProgram, Ty,
        origins::{Bounds, Origin, Owner},
        parameters::{Argument, TypeRequirement},
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeSet;

#[derive(Clone, Default)]
pub(super) struct Obligations {
    pub requirements: Bounds,
    pub applications: BTreeSet<Origin>,
}

impl Obligations {
    pub fn extend(&mut self, other: Self) {
        for (longer, shorter) in other.requirements.iter() {
            self.requirements.require(longer, shorter);
        }
        self.applications.extend(other.applications);
    }

    pub fn for_type(program: &CheckedProgram, ty: &Ty, span: Span) -> Result<Self> {
        super::types::supported(program, ty, span)?;
        let mut obligations = Self::default();
        super::well_formed::requirements(program, ty, &mut obligations.requirements);
        let mut pending = vec![ty];
        while let Some(ty) = pending.pop() {
            match ty {
                Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
                    obligations.applications.extend(
                        arguments
                            .iter()
                            .copied()
                            .filter(|origin| matches!(origin, Origin::Inferred { .. })),
                    );
                }
                Ty::List(item) => pending.push(item),
                Ty::Result(ok, error) => pending.extend([ok.as_ref(), error.as_ref()]),
                Ty::Reference { referent, .. } => pending.push(referent),
                _ => {}
            }
        }
        Ok(obligations)
    }
}

#[derive(Clone)]
pub(super) struct TypeApplication {
    pub ty: Ty,
    pub obligations: Obligations,
    // Erasure does not erase argument validation. Flexible local terms close
    // in the lexical solver, before operational access checking.
    pub arguments: Vec<Ty>,
    pub type_requirements: Vec<TypeRequirement>,
}

impl TypeApplication {
    pub fn close(
        &mut self,
        program: &CheckedProgram,
        function: usize,
        resolve: &impl Fn(&Ty) -> Ty,
        span: Span,
    ) -> Result<()> {
        let mut pending = std::iter::once(&self.ty)
            .chain(&self.arguments)
            .chain(self.type_requirements.iter().map(TypeRequirement::ty))
            .collect::<Vec<_>>();
        let mut flexible = false;
        while let Some(ty) = pending.pop() {
            match ty {
                Ty::TypeVariable(crate::ir::TypeVariable::Alias(..)) => {
                    flexible = true;
                    break;
                }
                Ty::Reference { referent, .. } | Ty::List(referent) => pending.push(referent),
                Ty::Result(ok, error) => pending.extend([ok.as_ref(), error.as_ref()]),
                _ => {}
            }
        }
        self.ty = resolve(&self.ty);
        let mut obligations = Obligations::default();
        if flexible {
            obligations.extend(Obligations::for_type(program, &self.ty, span)?);
            for argument in &mut self.arguments {
                *argument = resolve(argument);
                obligations.extend(Obligations::for_type(program, argument, span)?);
            }
        }
        let mut scope = Scope::body(function, &program.signatures[function].origins);
        for required in std::mem::take(&mut self.type_requirements) {
            scope.require(match required {
                TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                    ty: resolve(&ty),
                    origin,
                },
                TypeRequirement::Copy(ty) => TypeRequirement::Copy(resolve(&ty)),
            });
        }
        scope.validate_copy(program, span)?;
        assert!(
            scope
                .type_requirements
                .iter()
                .all(|required| matches!(required, TypeRequirement::Copy(_))),
            "closed local type requirements"
        );
        for (longer, shorter) in scope.requirements.iter() {
            obligations.requirements.require(longer, shorter);
        }
        self.obligations.extend(obligations);
        Ok(())
    }

    pub fn local(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        syntax: &ast::TypeExpr,
    ) -> Result<Self> {
        let mut origins = Scope::body(function, &program.signatures[function].origins);
        let ty = names.type_in(program, module, syntax, &mut origins, Position::Local)?;
        let mut obligations = Obligations::for_type(program, &ty, syntax.span)?;
        for argument in &origins.type_arguments {
            obligations.extend(Obligations::for_type(program, argument, syntax.span)?);
        }
        for (longer, shorter) in origins.requirements.iter() {
            obligations.requirements.require(longer, shorter);
        }
        obligations.applications.extend(origins.alias_arguments);
        Ok(Self {
            ty,
            obligations,
            arguments: origins.type_arguments,
            type_requirements: origins.type_requirements,
        })
    }

    pub fn nominal(
        program: &CheckedProgram,
        function: usize,
        owner: Owner,
        explicit: Option<&[ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        if explicit.is_none()
            && let Some(ty) = expected
        {
            match (owner, ty) {
                (Owner::Record(id), Ty::Record(other, _))
                | (Owner::Enum(id), Ty::Enum(other, _))
                    if id == *other =>
                {
                    return Ok(ty.clone());
                }
                _ => {}
            }
        }
        let arguments = value_origins(program, function, owner, explicit, span)?;
        Ok(match owner {
            Owner::Record(id) => Ty::Record(id, arguments),
            Owner::Enum(id) => Ty::Enum(id, arguments),
            Owner::Alias(_) | Owner::Implementation(_) | Owner::Function(_) => {
                unreachable!("nominal construction")
            }
        })
    }

    pub fn alias(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        id: usize,
        explicit: Option<&[ast::TypeArg]>,
        span: Span,
    ) -> Result<Self> {
        let template = names.alias_template(program, id, span)?;
        let mut scope = Scope::body(function, &program.signatures[function].origins);
        if explicit.is_some_and(|arguments| arguments.is_empty())
            && !program.alias_parameters[id].order.is_empty()
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of alias arguments",
            ));
        }
        let arguments = names.alias_arguments(
            program,
            module,
            id,
            explicit.unwrap_or(&[]),
            &mut scope,
            Position::Local,
            span,
        )?;
        let mut applications = arguments
            .values
            .iter()
            .filter_map(|argument| match argument {
                Argument::Origin(origin) => Some(*origin),
                Argument::Type(_) => None,
            })
            .collect::<BTreeSet<_>>();
        let expansion = template.instantiate(program, id, arguments, span)?;
        for argument in &expansion.type_arguments {
            let obligations = Obligations::for_type(program, argument, span)?;
            applications.extend(obligations.applications);
            for (longer, shorter) in obligations.requirements.iter() {
                scope.requirements.require(longer, shorter);
            }
        }
        for required in expansion.type_requirements {
            scope.require(required);
        }
        for (longer, shorter) in expansion.requirements.iter() {
            scope.requirements.require(longer, shorter);
        }
        Ok(Self {
            ty: expansion.ty,
            arguments: expansion.type_arguments,
            type_requirements: scope.type_requirements,
            obligations: Obligations {
                requirements: scope.requirements,
                // Alias binders may disappear from the expanded type. Their
                // complete vector still needs resolution, including phantoms.
                applications: applications
                    .into_iter()
                    .chain(scope.alias_arguments)
                    .collect(),
            },
        })
    }
}

fn value_origins(
    program: &CheckedProgram,
    function: usize,
    owner: Owner,
    explicit: Option<&[ast::TypeArg]>,
    span: Span,
) -> Result<Vec<Origin>> {
    let count = program.origin_labels(owner).len();
    if explicit.is_some_and(|arguments| arguments.len() != count) {
        return Err(Diagnostic::new(
            span,
            "T001",
            "wrong number of value origin arguments",
        ));
    }
    let scope = explicit.map(|_| Scope::body(function, &program.signatures[function].origins));
    (0..count)
        .map(|index| {
            if let (Some(arguments), Some(scope)) = (explicit, &scope) {
                let argument = arguments[index].origin()?;
                if argument.name != "_" {
                    return scope.named(argument);
                }
            }
            Ok(Origin::inferred(function, span, index))
        })
        .collect()
}
