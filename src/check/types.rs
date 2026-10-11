use super::{Names, parameters::Scope, result};
use crate::ast::{self, TypeArg, TypeExprKind};
use crate::ir::{
    Ty,
    loans::Access,
    origins::{Origin, Owner},
    parameters::{Argument, Parameter},
};
use crate::source::{Diagnostic, Result, Span};

#[derive(Clone, Copy)]
pub(super) enum Position {
    Input,
    Output,
    Local,
    Declaration,
}

impl Names<'_> {
    #[expect(
        clippy::too_many_arguments,
        reason = "a declaration application needs its lexical and type contexts"
    )]
    pub(super) fn alias_arguments(
        &self,
        program: &crate::ir::CheckedProgram,
        module: usize,
        id: usize,
        arguments: &[TypeArg],
        scope: &mut Scope,
        position: Position,
        span: Span,
    ) -> Result<super::aliases::Arguments> {
        let parameters = &program.alias_parameters[id];
        let omitted = arguments.is_empty() && matches!(position, Position::Local);
        if !omitted && arguments.len() != parameters.order.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of alias arguments",
            ));
        }
        let (values, retained) = scope.arguments(|scope| {
            if omitted {
                return Ok(parameters.order.iter().enumerate().map(|(index, parameter)| {
                    match parameter {
                        Parameter::Type(_) => Argument::Type(scope.inferred_argument(span, index)),
                        Parameter::Origin(_) => Argument::Origin(scope.inferred_origin(span, index)),
                    }
                }).collect());
            }
            arguments.iter().zip(&parameters.order).enumerate()
                .map(|(index, (argument, parameter))| match (argument, parameter) {
                    (TypeArg::Type(syntax), Parameter::Type(_)) => {
                        let hole = matches!(&syntax.kind, TypeExprKind::Named { path, args } if path == &["_"] && args.is_empty());
                        let ty = if hole && matches!(position, Position::Local) {
                            scope.inferred_argument(syntax.span, index)
                        } else {
                            self.type_in(program, module, syntax, scope, position)?
                        };
                        super::well_formed::requirements(program, &ty, &mut scope.requirements);
                        Ok(Argument::Type(ty))
                    }
                    (TypeArg::Origin(origin), Parameter::Origin(_)) => {
                        let position = if matches!(position, Position::Input) {
                            Position::Declaration
                        } else {
                            position
                        };
                        scope
                            .resolve(Some(origin), origin.span, position)
                            .map(Argument::Origin)
                    }
                    (TypeArg::Type(ty), Parameter::Origin(_)) => Err(Diagnostic::new(
                        ty.span,
                        "T001",
                        "expected an origin argument",
                    )),
                    (TypeArg::Origin(origin), Parameter::Type(_)) => Err(Diagnostic::new(
                        origin.span,
                        "T001",
                        "expected a type argument",
                    )),
                })
                .collect()
        })?;
        Ok(super::aliases::Arguments { values, retained })
    }

    pub(super) fn type_in(
        &self,
        program: &crate::ir::CheckedProgram,
        module: usize,
        syntax: &ast::TypeExpr,
        origins: &mut Scope,
        position: Position,
    ) -> Result<Ty> {
        let ty = match &syntax.kind {
            TypeExprKind::Reference {
                origin,
                exclusive,
                referent,
            } => {
                let origin = origins.resolve(origin.as_ref(), syntax.span, position)?;
                let referent = self.type_in(program, module, referent, origins, position)?;
                origins.require_type_outlives(&referent, origin);

                Ty::Reference {
                    origin,
                    access: if *exclusive {
                        Access::Exclusive
                    } else {
                        Access::Shared
                    },
                    referent: Box::new(referent),
                }
            }
            TypeExprKind::Named { path, args } => {
                let type_arg = |index: usize, origins: &mut Scope| -> Result<Ty> {
                    match &args[index] {
                        TypeArg::Type(ty) => self.type_in(program, module, ty, origins, position),
                        TypeArg::Origin(name) => Err(Diagnostic::new(
                            name.span,
                            "T001",
                            "expected a type argument, not an origin",
                        )),
                    }
                };
                if let [name] = path.as_slice() {
                    if let Some(parameter) = origins.type_parameter(name) {
                        if !args.is_empty() {
                            return Err(Diagnostic::new(
                                syntax.span,
                                "T001",
                                "a type parameter takes no arguments",
                            ));
                        }
                        return Ok(Ty::Parameter(parameter));
                    }
                    if name == "_" {
                        return Err(Diagnostic::new(
                            syntax.span,
                            "T001",
                            "type argument inference is not supported for aliases yet; write a type",
                        ));
                    }
                }
                match path.as_slice() {
                    [name]
                        if matches!(name.as_str(), "ByteView" | "TextView") && args.len() <= 1 =>
                    {
                        let origin = match args.first() {
                            Some(TypeArg::Origin(origin)) => Some(origin),
                            Some(TypeArg::Type(ty)) => {
                                return Err(Diagnostic::new(
                                    ty.span,
                                    "T001",
                                    format!("{name} requires an origin argument"),
                                ));
                            }
                            None => None,
                        };
                        let origin = origins.resolve(origin, syntax.span, position)?;
                        if name == "TextView" {
                            Ty::TextView(origin)
                        } else {
                            Ty::ByteView(origin)
                        }
                    }
                    [name] if name == "List" && args.len() == 1 => {
                        Ty::List(Box::new(type_arg(0, origins)?))
                    }
                    [name] if name == "Result" && args.len() == 2 => {
                        result(type_arg(0, origins)?, type_arg(1, origins)?)
                    }
                    [name] if args.is_empty() && name == "Unit" => Ty::Unit,
                    [name] if args.is_empty() && crate::ir::IntegerType::named(name).is_some() => {
                        Ty::Integer(crate::ir::IntegerType::named(name).expect("integer name"))
                    }
                    [name] if args.is_empty() && crate::ir::FloatType::named(name).is_some() => {
                        Ty::Float(crate::ir::FloatType::named(name).expect("float name"))
                    }
                    [name] if args.is_empty() && name == "Bool" => Ty::Bool,
                    [name] if args.is_empty() && name == "Bytes" => Ty::Bytes,
                    [name] if args.is_empty() && name == "Never" => Ty::Never,
                    _ => {
                        if args.is_empty()
                            && let [name] = path.as_slice()
                            && let Some(kind) = crate::ir::BuiltinEnum::named(name)
                        {
                            return Ok(Ty::BuiltinEnum(kind));
                        }
                        let owner = match self.symbol(module, path, syntax.span)? {
                            super::Symbol::Record(id) => Owner::Record(id),
                            super::Symbol::Enum(id) => Owner::Enum(id),
                            super::Symbol::Alias(id) => {
                                let template = self.alias_template(program, id, syntax.span)?;
                                let arguments = self.alias_arguments(
                                    program,
                                    module,
                                    id,
                                    args,
                                    origins,
                                    position,
                                    syntax.span,
                                )?;
                                origins
                                    .alias_arguments
                                    .extend(arguments.values.iter().filter_map(|argument| {
                                        match argument {
                                            Argument::Origin(origin @ Origin::Inferred { .. }) => {
                                                Some(*origin)
                                            }
                                            _ => None,
                                        }
                                    }));
                                let expansion =
                                    template.instantiate(program, id, arguments, syntax.span)?;
                                for (longer, shorter) in expansion.requirements.iter() {
                                    origins.requirements.require(longer, shorter);
                                }
                                for argument in expansion.type_arguments {
                                    super::well_formed::requirements(
                                        program,
                                        &argument,
                                        &mut origins.requirements,
                                    );
                                    if !origins.type_arguments.contains(&argument) {
                                        origins.type_arguments.push(argument);
                                    }
                                }
                                for required in expansion.type_requirements {
                                    origins.require_type_outlives(&required.ty, required.origin);
                                }
                                if matches!(position, Position::Input) {
                                    origins.include_type(&expansion.ty);
                                }
                                return Ok(expansion.ty);
                            }
                            super::Symbol::Function(_) => {
                                return Err(Diagnostic::new(
                                    syntax.span,
                                    "T001",
                                    "a function is not a type",
                                ));
                            }
                        };
                        let arity = program.origin_labels(owner).len();
                        let omitted = args.is_empty() && matches!(position, Position::Local);
                        if !omitted && args.len() != arity {
                            return Err(Diagnostic::new(
                                syntax.span,
                                "T001",
                                "wrong number of nominal origin arguments",
                            ));
                        }
                        let arguments = if omitted {
                            let origin = origins.resolve(None, syntax.span, position)?;
                            let Origin::Inferred { function, .. } = origin else {
                                unreachable!("local nominal inference");
                            };
                            (0..arity)
                                .map(|index| Origin::inferred(function, syntax.span, index))
                                .collect()
                        } else {
                            args.iter()
                                .map(|argument| match argument {
                                    TypeArg::Origin(origin) => {
                                        origins.resolve(Some(origin), origin.span, position)
                                    }
                                    TypeArg::Type(ty) => Err(Diagnostic::new(
                                        ty.span,
                                        "T001",
                                        "nominal applications require origin arguments",
                                    )),
                                })
                                .collect::<Result<Vec<_>>>()?
                        };
                        match owner {
                            Owner::Record(id) => Ty::Record(id, arguments),
                            Owner::Enum(id) => Ty::Enum(id, arguments),
                            Owner::Alias(_) | Owner::Implementation(_) | Owner::Function(_) => {
                                unreachable!("resolved nominal declaration")
                            }
                        }
                    }
                }
            }
        };
        Ok(ty)
    }
}

pub(super) fn supported(program: &crate::ir::CheckedProgram, ty: &Ty, span: Span) -> Result<()> {
    fn visit(
        program: &crate::ir::CheckedProgram,
        ty: &Ty,
        span: Span,
        element: bool,
        active: &mut Vec<Ty>,
    ) -> Result<()> {
        if !program.contains_borrow(ty) {
            return Ok(());
        }
        if element && matches!(ty.borrow(), Some((_, Access::Exclusive))) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "exclusive borrowed components through collection elements are not supported yet",
            ));
        }
        if active.contains(ty) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "recursive referenced data needs finite alias summaries; not supported yet",
            ));
        }
        active.push(ty.clone());
        match ty {
            Ty::Reference { referent, .. } => visit(program, referent, span, element, active)?,
            Ty::List(_) | Ty::Result(_, _) | Ty::Record(_, _) | Ty::Enum(_, _) => {
                for (path, leaf) in program.borrow_components(ty) {
                    use crate::ir::borrowing::Component;
                    let element = element || path.contains(&Component::Element);
                    visit(program, &leaf, span, element, active)?;
                }
            }
            _ => {}
        }
        active.pop();
        Ok(())
    }
    visit(program, ty, span, false, &mut Vec::new())
}

pub(super) fn embedded_origins(ty: &Ty) -> Vec<Origin> {
    match ty {
        Ty::ByteView(origin) | Ty::TextView(origin) => vec![*origin],
        Ty::Reference {
            origin, referent, ..
        } => {
            let mut origins = vec![*origin];
            origins.extend(embedded_origins(referent));
            origins
        }
        Ty::Record(_, args) | Ty::Enum(_, args) => args.clone(),
        Ty::List(item) => embedded_origins(item),
        Ty::Result(ok, error) => {
            let mut origins = embedded_origins(ok);
            origins.extend(embedded_origins(error));
            origins
        }
        _ => vec![],
    }
}
