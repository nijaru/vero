//! Instantiate checked declaration contracts, without storage or loan evidence.
use super::{
    Names,
    parameters::Scope,
    type_application::{Obligations, TypeApplication},
    types::Position,
};
use crate::ast;
use crate::ir::{
    CheckedProgram, Signature, Ty, TypeVariable,
    origins::{Origin, Owner},
    parameters::{Argument, Parameter, Substitution},
};
use crate::source::{Diagnostic, Result, Span};

pub(super) struct CallHeader<'a> {
    pub function: usize,
    pub signature: &'a Signature,
    pub types: Vec<Ty>,
    pub origins: Vec<Origin>,
}

impl<'a> CallHeader<'a> {
    #[expect(
        clippy::too_many_arguments,
        reason = "source application and lexical contexts"
    )]
    pub fn source(
        program: &'a CheckedProgram,
        names: &Names<'_>,
        module: usize,
        caller: usize,
        function: usize,
        explicit: Option<&[ast::TypeArg]>,
        arguments: usize,
        receiver: bool,
        span: Span,
    ) -> Result<(Self, TypeApplication)> {
        let signature = &program.signatures[function];
        if signature.params.len() != arguments + usize::from(receiver) {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} expects {} argument(s), found {}",
                    signature.name,
                    signature.params.len() - usize::from(receiver),
                    arguments,
                ),
            ));
        }
        if explicit.is_some_and(|arguments| arguments.len() != signature.parameters.order.len()) {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of function arguments",
            ));
        }
        let mut scope = Scope::checked_body(program, caller);
        let resolved = names.type_arguments(
            program,
            module,
            Owner::Function(function),
            explicit.unwrap_or(&[]),
            &mut scope,
            Position::Local,
            span,
        )?;
        let mut origins = (0..signature.parameters.origins.len())
            .map(|index| {
                let parameter = Origin::Parameter {
                    owner: Owner::Function(function),
                    index,
                };
                if signature.bounds.outlives(parameter, Origin::Static) {
                    Origin::Static
                } else {
                    Origin::inferred(caller, span, index)
                }
            })
            .collect::<Vec<_>>();
        let mut types = (0..signature.parameters.types.len())
            .map(|index| Ty::TypeVariable(TypeVariable::Call(span, index)))
            .collect::<Vec<_>>();
        for (slot, (parameter, argument)) in signature
            .parameters
            .order
            .iter()
            .zip(resolved.values)
            .enumerate()
        {
            match (parameter, argument) {
                (Parameter::Type(index), Argument::Type(ty)) => {
                    let hole = explicit.is_none_or(|arguments| matches!(&arguments[slot],
                        ast::TypeArg::Type(syntax) if matches!(&syntax.kind,
                            ast::TypeExprKind::Named { path, args } if path == &["_"] && args.is_empty())));
                    types[*index] = match ty {
                        Ty::TypeVariable(TypeVariable::Alias(..)) if hole => {
                            Ty::TypeVariable(TypeVariable::Call(span, *index))
                        }
                        ty => ty,
                    };
                }
                (Parameter::Origin(index), Argument::Origin(origin)) => {
                    // A static requirement also fixes omitted/placeholder slots.
                    if !matches!(origin, Origin::Inferred { .. }) {
                        origins[*index] = origin;
                    }
                }
                _ => unreachable!("checked function argument kind"),
            }
        }
        let header = Self::new(program, function, types, origins);
        let substitution = header.substitution();
        // Bound expansion and every retained erased term before substitution.
        let mut nodes = 0usize;
        for ty in signature
            .params
            .iter()
            .map(|p| &p.ty)
            .chain(std::iter::once(&signature.result))
            .chain(signature.type_requirements.iter().map(|r| r.ty()))
            .chain(&header.types)
            .chain(&resolved.retained)
            .chain(&scope.type_arguments)
        {
            nodes = substitution
                .node_count(ty, super::aliases::MAX_EXPANDED_NODES)
                .and_then(|count| nodes.checked_add(count))
                .filter(|count| *count <= super::aliases::MAX_EXPANDED_NODES)
                .ok_or_else(|| super::aliases::size_limit(span))?;
        }
        let mut obligations = Obligations::default();
        for (longer, shorter) in scope.requirements.iter().chain(header.requirements()) {
            obligations.requirements.require(longer, shorter);
        }
        obligations.applications.extend(scope.alias_arguments);
        // Phantom written origins need an application witness. Ordinary input
        // origins are constrained by operand types even in inactive payload
        // paths; lifetime inference must not demand fabricated loan DATA.
        let incoming = signature
            .params
            .iter()
            .flat_map(|p| super::types::embedded_origins(&p.ty))
            .chain(super::types::embedded_origins(&signature.result))
            .collect::<std::collections::BTreeSet<_>>();
        for parameter in &signature.parameters.order {
            if let Parameter::Origin(index) = parameter {
                let rigid = Origin::Parameter {
                    owner: Owner::Function(function),
                    index: *index,
                };
                if !incoming.contains(&rigid)
                    && matches!(header.origins[*index], Origin::Inferred { .. })
                {
                    obligations.applications.insert(header.origins[*index]);
                }
            }
        }
        let mut arguments = header.types.clone();
        arguments.extend(resolved.retained);
        arguments.extend(scope.type_arguments);
        let visible = signature
            .params
            .iter()
            .flat_map(|p| super::types::embedded_origins(&header.ty(&p.ty)))
            .chain(super::types::embedded_origins(
                &header.ty(&signature.result),
            ))
            .collect::<std::collections::BTreeSet<_>>();
        obligations.applications.extend(
            arguments
                .iter()
                .flat_map(super::types::embedded_origins)
                .filter(|origin| {
                    matches!(origin, Origin::Inferred { .. }) && !visible.contains(origin)
                }),
        );
        let mut type_requirements = scope.type_requirements;
        type_requirements.extend(
            signature
                .type_requirements
                .iter()
                .map(|r| r.substitute(&substitution)),
        );
        let application = TypeApplication {
            ty: header.ty(&signature.result),
            arguments,
            type_requirements,
            obligations,
        };
        Ok((header, application))
    }

    pub fn new(
        program: &'a CheckedProgram,
        function: usize,
        types: Vec<Ty>,
        origins: Vec<Origin>,
    ) -> Self {
        let signature = &program.signatures[function];
        assert_eq!(
            types.len(),
            signature.parameters.types.len(),
            "instantiated call types"
        );
        assert_eq!(
            origins.len(),
            signature.parameters.origins.len(),
            "instantiated call origins"
        );
        Self {
            function,
            signature,
            types,
            origins,
        }
    }

    pub fn destructor(
        program: &'a CheckedProgram,
        function: usize,
        ty: &Ty,
        receiver: Origin,
    ) -> Self {
        let target = program
            .implementation_target(function)
            .expect("checked Drop target");
        let arguments = match ty {
            Ty::Record(_, args) | Ty::Enum(_, args) => args,
            _ => unreachable!("nominal destructor"),
        };
        let parameters = match &target {
            Ty::Record(_, args) | Ty::Enum(_, args) => args,
            _ => unreachable!("nominal Drop target"),
        };
        assert_eq!(
            parameters.len(),
            arguments.len(),
            "Drop target origin arity"
        );
        let mut types = vec![Ty::Unit; program.signatures[function].parameters.types.len()];
        let mut origins = vec![None; program.signatures[function].parameters.origins.len()];
        // Cover phantom implementation binders and nominal-vector permutations.
        for (parameter, argument) in parameters.iter().zip(arguments) {
            match (parameter, argument) {
                (Argument::Type(Ty::Parameter(parameter)), Argument::Type(actual)) if matches!(parameter.owner, Owner::Function(id) if id == function) =>
                {
                    types[parameter.index] = actual.clone();
                }
                (Argument::Origin(parameter), Argument::Origin(argument)) => {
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
                _ => unreachable!("Drop target argument kind"),
            }
        }
        let Ty::Reference {
            origin:
                Origin::Parameter {
                    owner: Owner::Function(id),
                    index,
                },
            ..
        } = program.signatures[function].params[0].ty
        else {
            unreachable!("checked Drop descriptor origin");
        };
        assert_eq!(id, function, "Drop receiver origin namespace");
        assert!(
            origins[index].replace(receiver).is_none(),
            "distinct receiver origin"
        );
        let origins = origins
            .into_iter()
            .map(|o| o.expect("complete Drop origin vector"))
            .collect();
        let header = Self::new(program, function, types, origins);
        assert_eq!(header.ty(&target), *ty, "exact cleanup target type");
        header
    }

    fn substitution(&self) -> Substitution<'_> {
        Substitution::function(self.function, &self.types, &self.origins)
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
        self.substitution().ty(ty)
    }
    pub fn requirements(&self) -> impl Iterator<Item = (Origin, Origin)> + '_ {
        self.signature
            .bounds
            .iter()
            .map(|(a, b)| (self.origin(a), self.origin(b)))
    }
}
