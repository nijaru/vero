//! Type terms and their obligations are elaborated without operand storage.
//!
//! The access walk admits obligations at the actual use site. Collecting a
//! requirement here does not prove an origin relationship or supply loan DATA.
use super::{
    Names,
    types::{Origins, Position},
};
use crate::{
    ast,
    ir::{
        CheckedProgram, Ty,
        origins::{Bounds, Origin, Owner},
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
}

impl TypeApplication {
    pub fn local(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        syntax: &ast::TypeExpr,
    ) -> Result<Self> {
        let mut origins = Origins::body(function, &program.signatures[function].origins);
        let ty = names.type_in(program, module, syntax, &mut origins, Position::Local)?;
        let mut obligations = Obligations::for_type(program, &ty, syntax.span)?;
        for (longer, shorter) in origins.requirements.iter() {
            obligations.requirements.require(longer, shorter);
        }
        obligations.applications.extend(origins.alias_arguments);
        Ok(Self { ty, obligations })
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
        function: usize,
        id: usize,
        explicit: Option<&[ast::TypeArg]>,
        span: Span,
    ) -> Result<Self> {
        let template = names.alias_template(program, id, span)?;
        let arguments = value_origins(program, function, Owner::Alias(id), explicit, span)?;
        let expansion = template.instantiate(program, id, &arguments);
        Ok(Self {
            ty: expansion.ty,
            obligations: Obligations {
                requirements: expansion.requirements,
                // Alias binders may disappear from the expanded type. Their
                // complete vector still needs resolution, including phantoms.
                applications: arguments.into_iter().collect(),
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
    let scope = explicit.map(|_| Origins::body(function, &program.signatures[function].origins));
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
