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
    pub type_requirements: Vec<TypeRequirement>,
    pub applications: BTreeSet<Origin>,
}

impl Obligations {
    pub fn extend(&mut self, other: Self) {
        for (longer, shorter) in other.requirements.iter() {
            self.requirements.require(longer, shorter);
        }
        for required in other.type_requirements {
            if !self.type_requirements.contains(&required) {
                self.type_requirements.push(required);
            }
        }
        self.applications.extend(other.applications);
    }

    pub fn for_type(program: &CheckedProgram, ty: &Ty, span: Span) -> Result<Self> {
        super::types::supported(program, ty, span)?;
        let mut obligations = Self::default();
        super::well_formed::requirements(program, ty, &mut obligations.requirements);
        let mut typed = program.type_requirements(ty);
        let mut pending = vec![ty];
        while let Some(ty) = pending.pop() {
            match ty {
                Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
                    for argument in arguments {
                        match argument {
                            Argument::Origin(origin)
                                if matches!(origin, Origin::Inferred { .. }) =>
                            {
                                obligations.applications.insert(*origin);
                            }
                            Argument::Type(ty) => pending.push(ty),
                            _ => {}
                        }
                    }
                }
                Ty::List(item) => pending.push(item),
                Ty::Result(ok, error) => pending.extend([ok.as_ref(), error.as_ref()]),
                Ty::Reference {
                    origin, referent, ..
                } => {
                    typed.push(TypeRequirement::Outlives {
                        ty: *referent.clone(),
                        origin: *origin,
                    });
                    pending.push(referent);
                }
                _ => {}
            }
        }
        let mut scope = Scope::body(0, &[]);
        for required in super::parameters::expand_requirements(program, &typed) {
            if matches!(required, TypeRequirement::Outlives { .. }) {
                scope.require(required);
            }
        }
        for (longer, shorter) in scope.requirements.iter() {
            obligations.requirements.require(longer, shorter);
        }
        obligations.type_requirements = scope.type_requirements;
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
        self.ty = resolve(&self.ty);
        for required in &mut self.obligations.type_requirements {
            *required = match required {
                TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                    ty: resolve(ty),
                    origin: *origin,
                },
                TypeRequirement::Copy(_) => unreachable!("only outlives is deferred"),
            };
        }
        let mut obligations = Obligations::for_type(program, &self.ty, span)?;
        for argument in &mut self.arguments {
            *argument = resolve(argument);
            obligations.extend(Obligations::for_type(program, argument, span)?);
        }
        let mut scope = Scope::body(function, &program.signatures[function].parameters.origins);
        let mut requirements = std::iter::once(&self.ty)
            .chain(&self.arguments)
            .flat_map(|ty| program.type_requirements(ty))
            .collect::<Vec<_>>();
        for required in std::mem::take(&mut self.type_requirements) {
            requirements.push(match required {
                TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                    ty: resolve(&ty),
                    origin,
                },
                TypeRequirement::Copy(ty) => TypeRequirement::Copy(resolve(&ty)),
            });
        }
        for required in super::parameters::expand_requirements(program, &requirements) {
            scope.require(required);
        }
        scope.validate_copy(program, span)?;
        // Copy is a lexical declaration fact. Type-outlives needs the
        // operational source region, including checked local borrows, and is
        // retained independently of erased arguments until that phase.
        obligations.type_requirements.extend(
            scope
                .type_requirements
                .into_iter()
                .filter(|required| matches!(required, TypeRequirement::Outlives { .. })),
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
        let mut origins = Scope::checked_body(program, function);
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

    #[expect(
        clippy::too_many_arguments,
        reason = "a construction has declaration and lexical contexts"
    )]
    pub fn nominal(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        owner: Owner,
        explicit: Option<&[ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Self> {
        let mut scope = Scope::checked_body(program, function);
        let contextual = explicit.is_none().then_some(expected).flatten().filter(|ty| matches!((owner, ty),
            (Owner::Record(id), Ty::Record(other, _)) | (Owner::Enum(id), Ty::Enum(other, _)) if id == *other));
        let ty = if let Some(ty) = contextual {
            ty.clone()
        } else {
            if explicit.is_some_and(|arguments| arguments.is_empty())
                && !program.parameters(owner).order.is_empty()
            {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "wrong number of declaration arguments",
                ));
            }
            let arguments = names.type_arguments(
                program,
                module,
                owner,
                explicit.unwrap_or(&[]),
                &mut scope,
                Position::Local,
                span,
            )?;
            scope.type_arguments.extend(arguments.retained);
            scope
                .type_arguments
                .extend(
                    arguments
                        .values
                        .iter()
                        .filter_map(|argument| match argument {
                            Argument::Type(ty) => Some(ty.clone()),
                            Argument::Origin(_) => None,
                        }),
                );
            match owner {
                Owner::Record(id) => Ty::Record(id, arguments.values),
                Owner::Enum(id) => Ty::Enum(id, arguments.values),
                _ => unreachable!("nominal construction"),
            }
        };
        for required in program.application_type_requirements(&ty) {
            scope.require(required);
        }
        let mut obligations = if explicit.is_some() {
            Obligations::for_type(program, &ty, span)?
        } else {
            Obligations::default()
        };
        for (longer, shorter) in scope.requirements.iter() {
            obligations.requirements.require(longer, shorter);
        }
        obligations.applications.extend(scope.alias_arguments);
        for argument in &scope.type_arguments {
            obligations.extend(Obligations::for_type(program, argument, span)?);
        }
        Ok(Self {
            ty,
            arguments: scope.type_arguments,
            type_requirements: scope.type_requirements,
            obligations,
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
        let mut scope = Scope::checked_body(program, function);
        if explicit.is_some_and(|arguments| arguments.is_empty())
            && !program.alias_parameters[id].order.is_empty()
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of alias arguments",
            ));
        }
        let arguments = names.type_arguments(
            program,
            module,
            Owner::Alias(id),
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
                type_requirements: vec![],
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
