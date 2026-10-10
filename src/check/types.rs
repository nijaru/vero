use super::{Names, result};
use crate::ast::{self, TypeArg, TypeExprKind};
use crate::ir::{
    Ty,
    loans::Access,
    origins::{Bounds, Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
pub(super) enum Position {
    Input,
    Output,
    Local,
    Declaration,
}

pub(super) struct Origins {
    owner: Owner,
    named: BTreeMap<String, Origin>,
    pub labels: Vec<String>,
    incoming: BTreeSet<Origin>,
    pub requirements: Bounds,
    pub alias_arguments: BTreeSet<Origin>,
}

impl Origins {
    pub fn declaration(owner: Owner, declared: &[ast::OriginExpr]) -> Result<Self> {
        let mut origins = Self {
            owner,
            named: BTreeMap::new(),
            labels: vec![],
            incoming: BTreeSet::new(),
            requirements: Bounds::default(),
            alias_arguments: BTreeSet::new(),
        };
        origins.extend(declared)?;
        Ok(origins)
    }

    pub fn function(
        function: usize,
        inherited: &[String],
        declared: &[ast::OriginExpr],
    ) -> Result<Self> {
        let mut origins = Self::body(function, inherited);
        origins.extend(declared)?;
        Ok(origins)
    }

    fn extend(&mut self, declared: &[ast::OriginExpr]) -> Result<()> {
        for name in declared {
            if name.name == "_" || name.name == "static" || self.named.contains_key(&name.name) {
                return Err(Diagnostic::new(
                    name.span,
                    "N001",
                    "duplicate or reserved origin parameter",
                ));
            }
            let origin = Origin::Parameter {
                owner: self.owner,
                index: self.labels.len(),
            };
            self.labels.push(name.name.clone());
            self.named.insert(name.name.clone(), origin);
        }
        Ok(())
    }

    pub fn body(function: usize, labels: &[String]) -> Self {
        Self {
            owner: Owner::Function(function),
            named: labels
                .iter()
                .enumerate()
                .filter(|(_, name)| !name.is_empty())
                .map(|(index, name)| {
                    (
                        name.clone(),
                        Origin::Parameter {
                            owner: Owner::Function(function),
                            index,
                        },
                    )
                })
                .collect(),
            labels: labels.to_vec(),
            incoming: BTreeSet::new(),
            requirements: Bounds::default(),
            alias_arguments: BTreeSet::new(),
        }
    }

    fn include_type(&mut self, ty: &Ty) {
        let mut pending = vec![ty];
        while let Some(ty) = pending.pop() {
            match ty {
                Ty::ByteView(origin) | Ty::TextView(origin) => {
                    self.incoming.insert(*origin);
                }
                Ty::Reference {
                    origin, referent, ..
                } => {
                    self.incoming.insert(*origin);
                    pending.push(referent);
                }
                Ty::Record(_, arguments) | Ty::Enum(_, arguments) => {
                    self.incoming.extend(arguments.iter().copied());
                }
                Ty::List(item) => pending.push(item),
                Ty::Result(ok, error) => pending.extend([ok.as_ref(), error.as_ref()]),
                _ => {}
            }
        }
    }

    pub fn bounds(&self, syntax: &[ast::OriginBound]) -> Result<Bounds> {
        let mut bounds = Bounds::default();
        for bound in syntax {
            bounds.require(self.named(&bound.longer)?, self.named(&bound.shorter)?);
        }
        Ok(bounds)
    }

    pub fn named(&self, syntax: &ast::OriginExpr) -> Result<Origin> {
        if syntax.name == "static" {
            return Ok(Origin::Static);
        }
        self.named.get(&syntax.name).copied().ok_or_else(|| {
            Diagnostic::new(
                syntax.span,
                "N002",
                format!("unknown origin '{}", syntax.name),
            )
        })
    }

    fn resolve(
        &mut self,
        syntax: Option<&ast::OriginExpr>,
        span: Span,
        position: Position,
    ) -> Result<Origin> {
        let origin = match syntax {
            Some(name) if name.name != "_" => self.named(name)?,
            Some(_) if !matches!(position, Position::Local) => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "'_ is only available for local origin inference",
                ));
            }
            _ => match position {
                Position::Input => {
                    let index = self.labels.len();
                    self.labels.push(String::new());
                    Origin::Parameter {
                        owner: self.owner,
                        index,
                    }
                }
                Position::Output => {
                    if self.incoming.len() != 1 {
                        return Err(Diagnostic::new(
                            span,
                            "B003",
                            "borrowed output needs a named origin or exactly one explicit incoming origin",
                        ));
                    }
                    *self.incoming.first().expect("one incoming origin")
                }
                Position::Local => {
                    let Owner::Function(function) = self.owner else {
                        unreachable!("local inference belongs to a function")
                    };
                    Origin::inferred(function, span, 0)
                }
                Position::Declaration => {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "declaration origins must be explicitly specified",
                    ));
                }
            },
        };
        if matches!(position, Position::Input) {
            self.incoming.insert(origin);
        }
        Ok(origin)
    }
}

impl Names<'_> {
    pub(super) fn type_in(
        &self,
        program: &crate::ir::CheckedProgram,
        module: usize,
        syntax: &ast::TypeExpr,
        origins: &mut Origins,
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
                let type_arg = |index: usize, origins: &mut Origins| -> Result<Ty> {
                    match &args[index] {
                        TypeArg::Type(ty) => self.type_in(program, module, ty, origins, position),
                        TypeArg::Origin(name) => Err(Diagnostic::new(
                            name.span,
                            "T001",
                            "expected a type argument, not an origin",
                        )),
                    }
                };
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
                                let arity = program.origin_labels(Owner::Alias(id)).len();
                                if args.len() != arity {
                                    return Err(Diagnostic::new(
                                        syntax.span,
                                        "T001",
                                        "wrong number of alias origin arguments",
                                    ));
                                }
                                let argument_position = if matches!(position, Position::Input) {
                                    Position::Declaration
                                } else {
                                    position
                                };
                                let arguments = args
                                    .iter()
                                    .map(|argument| match argument {
                                        TypeArg::Origin(origin) => origins.resolve(
                                            Some(origin),
                                            origin.span,
                                            argument_position,
                                        ),
                                        TypeArg::Type(ty) => Err(Diagnostic::new(
                                            ty.span,
                                            "T001",
                                            "type alias requires origin arguments",
                                        )),
                                    })
                                    .collect::<Result<Vec<_>>>()?;
                                origins.alias_arguments.extend(
                                    arguments
                                        .iter()
                                        .copied()
                                        .filter(|origin| matches!(origin, Origin::Inferred { .. })),
                                );
                                let expansion = template.instantiate(program, id, &arguments);
                                for (longer, shorter) in expansion.requirements.iter() {
                                    origins.requirements.require(longer, shorter);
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
        variant: bool,
        indirect: bool,
        active: &mut Vec<Ty>,
    ) -> Result<()> {
        if !program.contains_borrow(ty) {
            return Ok(());
        }
        if (element || (variant && indirect)) && matches!(ty.borrow(), Some((_, Access::Exclusive)))
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "exclusive borrowed components through collection elements or referenced variants are not supported yet",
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
            Ty::Reference { referent, .. } => {
                visit(program, referent, span, element, false, true, active)?
            }
            Ty::List(_) | Ty::Result(_, _) | Ty::Record(_, _) | Ty::Enum(_, _) => {
                for (path, leaf) in program.borrow_components(ty) {
                    use crate::ir::borrowing::Component;
                    let element = element || path.contains(&Component::Element);
                    let variant = variant
                        || path
                            .iter()
                            .any(|part| matches!(part, Component::Variant(_)));
                    visit(program, &leaf, span, element, variant, indirect, active)?;
                }
            }
            _ => {}
        }
        active.pop();
        Ok(())
    }
    visit(program, ty, span, false, false, false, &mut Vec::new())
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
