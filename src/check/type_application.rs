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
    source::{Result, Span},
};
use std::collections::BTreeSet;

#[derive(Clone, Default)]
pub(super) struct Obligations {
    pub requirements: Bounds,
    pub type_requirements: Vec<TypeRequirement>,
    pub applications: BTreeSet<Origin>,
    pub pointer_wf: Vec<super::invocation::PointerWf>,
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
        self.pointer_wf.extend(other.pointer_wf);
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
                Ty::FunctionPointer(_) => {}
                Ty::List(item) | Ty::Slice(item) => pending.push(item),
                Ty::Tuple(items) => pending.extend(items),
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
    pub fn replace_pointers(&mut self, replacements: &[(Ty, Ty)]) {
        self.ty = super::invocation::replace(&self.ty, replacements);
        for ty in &mut self.arguments {
            *ty = super::invocation::replace(ty, replacements);
        }
        super::invocation::replace_requirements(&mut self.type_requirements, replacements);
        super::invocation::replace_requirements(
            &mut self.obligations.type_requirements,
            replacements,
        );
    }

    pub fn close(
        &mut self,
        program: &CheckedProgram,
        function: usize,
        resolve: &impl Fn(&Ty) -> Ty,
        span: Span,
    ) -> Result<Vec<(Ty, Ty)>> {
        for pending in &mut self.obligations.pointer_wf {
            pending.substitute(&|origin| origin, resolve);
        }
        let signature = &program.signatures[function];
        let (replacements, residual) = super::invocation::finish_local(
            program,
            std::mem::take(&mut self.obligations.pointer_wf),
            &signature.bounds,
            &signature.type_requirements,
        )?;
        for (longer, shorter) in residual.bounds.iter() {
            self.obligations.requirements.require(longer, shorter);
        }
        self.obligations.type_requirements.extend(residual.types);
        self.ty = super::invocation::replace(&resolve(&self.ty), &replacements);
        for required in &mut self.obligations.type_requirements {
            *required = match required {
                TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                    ty: resolve(ty),
                    origin: *origin,
                },
                TypeRequirement::Copy(_) | TypeRequirement::Sized(_) => {
                    unreachable!("only outlives is deferred")
                }
            };
        }
        let mut obligations = Obligations::for_type(program, &self.ty, span)?;
        for argument in &mut self.arguments {
            *argument = super::invocation::replace(&resolve(argument), &replacements);
            obligations.extend(Obligations::for_type(program, argument, span)?);
        }
        let mut scope = Scope::body(function, &program.signatures[function].parameters.origins);
        let mut requirements = program.value_requirements(&self.ty);
        requirements.extend(
            self.arguments
                .iter()
                .flat_map(|ty| program.type_requirements(ty)),
        );
        for required in std::mem::take(&mut self.type_requirements) {
            requirements.push(match required {
                TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                    ty: resolve(&ty),
                    origin,
                },
                TypeRequirement::Copy(ty) => TypeRequirement::Copy(resolve(&ty)),
                TypeRequirement::Sized(ty) => TypeRequirement::Sized(resolve(&ty)),
            });
        }
        for required in super::parameters::expand_requirements(program, &requirements) {
            scope.require(required);
        }
        for required in &scope.type_requirements {
            if matches!(
                required,
                TypeRequirement::Copy(_) | TypeRequirement::Sized(_)
            ) {
                super::parameters::prove_requirements(
                    program,
                    std::slice::from_ref(required),
                    &signature.type_requirements,
                    &signature.bounds,
                    span,
                )?;
            }
        }
        // Copy and Sized are lexical declaration facts. Type-outlives needs the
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
        Ok(replacements)
    }

    pub fn local(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        syntax: &ast::TypeExpr,
        target: Option<(crate::ir::loans::Access, Origin)>,
    ) -> Result<Self> {
        let mut origins = Scope::checked_body(program, function);
        let ty = names.type_in(program, module, syntax, &mut origins, Position::Local)?;
        let ty = if let Some((access, origin)) = target {
            Ty::Reference {
                access,
                origin,
                referent: Box::new(ty),
            }
        } else {
            ty
        };
        let mut obligations = Obligations::for_type(program, &ty, syntax.span)?;
        for argument in &origins.type_arguments {
            obligations.extend(Obligations::for_type(program, argument, syntax.span)?);
        }
        for (longer, shorter) in origins.requirements.iter() {
            obligations.requirements.require(longer, shorter);
        }
        obligations.applications.extend(origins.alias_arguments);
        obligations.pointer_wf = origins.pointer_wf;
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
            let arguments = names.type_arguments(
                program,
                module,
                owner,
                explicit,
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
        obligations.pointer_wf = scope.pointer_wf;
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
        let arguments = names.type_arguments(
            program,
            module,
            Owner::Alias(id),
            explicit,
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
        let mut expansion = template.instantiate(program, id, arguments, span)?;
        expansion.freshen_pointers(program, &names.aliases, span)?;
        for argument in &expansion.type_arguments {
            let obligations = Obligations::for_type(program, argument, span)?;
            applications.extend(obligations.applications);
            for (longer, shorter) in obligations.requirements.iter() {
                scope.requirements.require(longer, shorter);
            }
        }
        scope.pointer_wf.extend(expansion.pointer_wf);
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
                pointer_wf: scope.pointer_wf,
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
