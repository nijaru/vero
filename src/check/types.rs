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
}

pub(super) struct Origins {
    function: usize,
    named: BTreeMap<String, Origin>,
    pub labels: Vec<String>,
    incoming: BTreeSet<Origin>,
}

impl Origins {
    pub fn declaration(function: usize, declared: &[ast::OriginExpr]) -> Result<Self> {
        let mut origins = Self {
            function,
            named: BTreeMap::new(),
            labels: vec![],
            incoming: BTreeSet::new(),
        };
        for name in declared {
            if name.name == "_" || name.name == "static" || origins.named.contains_key(&name.name) {
                return Err(Diagnostic::new(
                    name.span,
                    "N001",
                    "duplicate or reserved origin parameter",
                ));
            }
            let origin = Origin::Parameter {
                owner: Owner::Function(function),
                index: origins.labels.len(),
            };
            origins.labels.push(name.name.clone());
            origins.named.insert(name.name.clone(), origin);
        }
        Ok(origins)
    }

    pub fn body(function: usize, labels: &[String]) -> Self {
        Self {
            function,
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
        }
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
                        owner: Owner::Function(self.function),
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
                Position::Local => Origin::inferred(self.function, span, 0),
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
                let referent = self.type_in(module, referent, origins, position)?;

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
                        TypeArg::Type(ty) => self.type_in(module, ty, origins, position),
                        TypeArg::Origin(name) => Err(Diagnostic::new(
                            name.span,
                            "T001",
                            "expected a type argument, not an origin",
                        )),
                    }
                };
                match path.as_slice() {
                    [name] if name == "View" && args.len() <= 1 => {
                        let origin = match args.first() {
                            Some(TypeArg::Origin(origin)) => Some(origin),
                            Some(TypeArg::Type(ty)) => {
                                return Err(Diagnostic::new(
                                    ty.span,
                                    "T001",
                                    "View requires an origin argument",
                                ));
                            }
                            None => None,
                        };
                        Ty::View(origins.resolve(origin, syntax.span, position)?)
                    }
                    [name] if name == "List" && args.len() == 1 => {
                        Ty::List(Box::new(type_arg(0, origins)?))
                    }
                    [name] if name == "Result" && args.len() == 2 => {
                        result(type_arg(0, origins)?, type_arg(1, origins)?)
                    }
                    _ if !args.is_empty() => {
                        return Err(Diagnostic::new(
                            syntax.span,
                            "T010",
                            "type applications require List[T], Result[T, E], or View['a]",
                        ));
                    }
                    [name] => match name.as_str() {
                        "Unit" => Ty::Unit,
                        "Never" => {
                            return Err(Diagnostic::new(
                                syntax.span,
                                "T010",
                                "Never is an internal control-flow type, not a supported source type",
                            ));
                        }
                        "I64" => Ty::I64,
                        "Bool" => Ty::Bool,
                        "Bytes" => Ty::Bytes,
                        "IoError" => Ty::IoError,
                        _ => self.nominal(module, path, syntax.span)?,
                    },
                    _ => self.nominal(module, path, syntax.span)?,
                }
            }
        };
        Ok(ty)
    }
}

pub(super) fn supported(program: &crate::ir::CheckedProgram, ty: &Ty, span: Span) -> Result<()> {
    match ty {
        Ty::Reference { referent, .. } => {
            if program.contains_borrow(referent) {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "references to borrow-containing storage need aliased component contents; not supported yet",
                ));
            }
            supported(program, referent, span)?;
        }
        Ty::List(_) | Ty::Result(_, _) => {
            if program
                .borrow_components(ty)
                .iter()
                .any(|(_, leaf)| leaf.borrow().expect("borrow component").1 == Access::Exclusive)
            {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "exclusive borrowed components in containers are not supported yet",
                ));
            }
            match ty {
                Ty::List(item) => supported(program, item, span)?,
                Ty::Result(ok, error) => {
                    supported(program, ok, span)?;
                    supported(program, error, span)?;
                }
                _ => unreachable!("container type"),
            }
        }
        _ => {}
    }
    Ok(())
}

// Input well-formedness supplies assumptions. Outputs must prove the same
// relationships using those assumptions and the explicit header, not the body.
pub(super) fn well_formed(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    bounds: &mut Bounds,
    assume: bool,
    span: Span,
) -> Result<()> {
    for (longer, shorter) in program.application_bounds(ty) {
        if assume {
            bounds.require(longer, shorter);
        } else if !bounds.outlives(longer, shorter) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "output well-formedness requires an origin outlives bound",
            ));
        }
    }
    match ty {
        Ty::List(item) => well_formed(program, item, bounds, assume, span)?,
        Ty::Result(ok, error) => {
            well_formed(program, ok, bounds, assume, span)?;
            well_formed(program, error, bounds, assume, span)?;
        }
        _ => {}
    }
    if let Ty::Reference {
        origin, referent, ..
    } = ty
    {
        for nested in embedded_origins(referent) {
            if assume {
                bounds.require(nested, *origin);
            } else if !bounds.outlives(nested, *origin) {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "output well-formedness requires an origin outlives bound",
                ));
            }
        }
        well_formed(program, referent, bounds, assume, span)?;
    }
    Ok(())
}

pub(super) fn embedded_origins(ty: &Ty) -> Vec<Origin> {
    match ty {
        Ty::View(origin) => vec![*origin],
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
