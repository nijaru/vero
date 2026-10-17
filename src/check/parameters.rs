use super::types::{Position, embedded_origins};
use crate::ast::{TypeArg, TypeExprKind};
use crate::{
    ast,
    ir::{
        Ty,
        origins::{Bounds, Origin, Owner},
        parameters::{Parameter, Parameters, TypeParameter, TypeRequirement},
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

// Unknown templates retain requirements; they never acquire an operational
// Copy promise. Closed uses validate after final nominal/Drop classification.
pub(super) fn known_copy(program: &crate::ir::CheckedProgram, ty: &Ty) -> Option<bool> {
    fn visit(
        program: &crate::ir::CheckedProgram,
        ty: &Ty,
        memo: &mut BTreeMap<Ty, Option<bool>>,
    ) -> Option<bool> {
        if let Some(result) = memo.get(ty) {
            return *result;
        }
        let result = match ty {
            Ty::Parameter(_) | Ty::TypeVariable(_) => None,
            Ty::Result(ok, error) => {
                match (visit(program, ok, memo), visit(program, error, memo)) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (Some(true), Some(true)) => Some(true),
                    _ => None,
                }
            }
            Ty::Record(id, _) if ty.has_parameters() => {
                if !program.records[*id].copy_marker || program.records[*id].destructor.is_some() {
                    return Some(false);
                }
                let mut result = Some(true);
                for field in 0..program.records[*id].fields.len() {
                    result = match (result, visit(program, &program.field_type(ty, field), memo)) {
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        (Some(true), Some(true)) => Some(true),
                        _ => None,
                    };
                }
                result
            }
            Ty::Enum(id, _) if ty.has_parameters() => {
                if !program.enums[*id].copy_marker || program.enums[*id].destructor.is_some() {
                    return Some(false);
                }
                let mut result = Some(true);
                for variant in 0..program.enums[*id].variants.len() {
                    if let Some(payload) = program.variant_type(ty, variant) {
                        result = match (result, visit(program, &payload, memo)) {
                            (Some(false), _) | (_, Some(false)) => Some(false),
                            (Some(true), Some(true)) => Some(true),
                            _ => None,
                        };
                    }
                }
                result
            }
            // A reference's Copy contract does not depend on its referent.
            _ => Some(program.copyable(ty)),
        };
        memo.insert(ty.clone(), result);
        result
    }
    visit(program, ty, &mut BTreeMap::new())
}

pub(super) fn validate_copy(
    program: &crate::ir::CheckedProgram,
    requirements: &[TypeRequirement],
    span: Span,
) -> Result<()> {
    for required in requirements {
        if let TypeRequirement::Copy(ty) = required
            && known_copy(program, ty) == Some(false)
        {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("{} does not satisfy Copy", program.type_name(ty)),
            ));
        }
    }
    Ok(())
}

// Expand structural declaration facts without inventing origin terms for an
// unknown family. Phantom nominal arguments do not themselves contain borrows.
pub(super) fn expand_requirements(
    program: &crate::ir::CheckedProgram,
    requirements: &[TypeRequirement],
) -> Vec<TypeRequirement> {
    let mut pending = requirements.to_vec();
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    while let Some(required) = pending.pop() {
        let (ty, origin) = match &required {
            TypeRequirement::Copy(ty) => (ty, None),
            TypeRequirement::Outlives { ty, origin } => (ty, Some(*origin)),
        };
        if !seen.insert((ty.clone(), origin)) {
            continue;
        }
        let children = match ty {
            Ty::Record(id, _) if origin.is_some() || program.records[*id].destructor.is_none() => {
                (0..program.records[*id].fields.len())
                    .map(|id| program.field_type(ty, id))
                    .collect::<Vec<_>>()
            }
            Ty::Enum(id, _) if origin.is_some() || program.enums[*id].destructor.is_none() => (0
                ..program.enums[*id].variants.len())
                .filter_map(|id| program.variant_type(ty, id))
                .collect(),
            Ty::Result(ok, error) => vec![*ok.clone(), *error.clone()],
            Ty::List(item) if origin.is_some() => vec![*item.clone()],
            Ty::Reference { referent, .. } if origin.is_some() => vec![*referent.clone()],
            _ => vec![],
        };
        // Copy keeps the enclosing obligation, including intrinsically affine
        // or Drop types. Outlives of nominal storage reduces to actual fields.
        if origin.is_none()
            || !matches!(
                ty,
                Ty::Record(..) | Ty::Enum(..) | Ty::Result(..) | Ty::List(_)
            )
        {
            result.push(required.clone());
        }
        for ty in children {
            pending.push(match origin {
                Some(origin) => TypeRequirement::Outlives { ty, origin },
                None => TypeRequirement::Copy(ty),
            });
        }
    }
    result
}

pub(super) fn type_outlives(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    origin: Origin,
    assumptions: &[TypeRequirement],
    bounds: &Bounds,
) -> bool {
    fn outlives(
        program: &crate::ir::CheckedProgram,
        ty: &Ty,
        origin: Origin,
        assumptions: &[TypeRequirement],
        bounds: &Bounds,
        seen: &mut BTreeSet<Ty>,
    ) -> bool {
        if assumptions.iter().any(|fact| {
            matches!(fact,
            TypeRequirement::Outlives { ty: known, origin: longer }
                if known == ty && bounds.outlives(*longer, origin))
        }) {
            return true;
        }
        if !seen.insert(ty.clone()) {
            return true;
        }
        match ty {
            Ty::Parameter(_) | Ty::TypeVariable(_) => false,
            Ty::ByteView(nested) | Ty::TextView(nested) => bounds.outlives(*nested, origin),
            Ty::Reference {
                origin: nested,
                referent,
                ..
            } => {
                bounds.outlives(*nested, origin)
                    && outlives(program, referent, origin, assumptions, bounds, seen)
            }
            Ty::Record(id, _) => (0..program.records[*id].fields.len()).all(|field| {
                outlives(
                    program,
                    &program.field_type(ty, field),
                    origin,
                    assumptions,
                    bounds,
                    seen,
                )
            }),
            Ty::Enum(id, _) => (0..program.enums[*id].variants.len()).all(|variant| {
                program
                    .variant_type(ty, variant)
                    .is_none_or(|ty| outlives(program, &ty, origin, assumptions, bounds, seen))
            }),
            _ => ty
                .terms()
                .all(|ty| outlives(program, ty, origin, assumptions, bounds, seen)),
        }
    }
    outlives(
        program,
        ty,
        origin,
        assumptions,
        bounds,
        &mut BTreeSet::new(),
    )
}

// Prove symbolic requirements from the independently checked declaration.
// Closed origin edges remain ordinary operational obligations at local uses.
pub(super) fn prove_requirements(
    program: &crate::ir::CheckedProgram,
    requirements: &[TypeRequirement],
    assumptions: &[TypeRequirement],
    bounds: &Bounds,
    span: Span,
) -> Result<()> {
    for required in requirements {
        let proved = match required {
            TypeRequirement::Copy(ty) => program.copyable(ty),
            TypeRequirement::Outlives { ty, origin } => {
                type_outlives(program, ty, *origin, assumptions, bounds)
            }
        };
        if !proved {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} does not satisfy the declaration's {} requirement",
                    program.type_name(required.ty()),
                    match required {
                        TypeRequirement::Copy(_) => "Copy".into(),
                        TypeRequirement::Outlives { origin, .. } => program.origin_name(*origin),
                    },
                ),
            ));
        }
    }
    Ok(())
}

pub(super) struct RequiredTypes {
    pub span: Span,
    pub requirements: Vec<TypeRequirement>,
}

pub(super) struct Scope {
    owner: Owner,
    named: BTreeMap<String, Origin>,
    types: BTreeMap<String, TypeParameter>,
    pub type_requirements: Vec<TypeRequirement>,
    pub type_arguments: Vec<Ty>,
    pub labels: Vec<String>,
    incoming: BTreeSet<Origin>,
    pub requirements: Bounds,
    pub alias_arguments: BTreeSet<Origin>,
}

impl Scope {
    // Argument syntax can introduce origin terms and obligations, but only the
    // expanded value type supplies input origins for output elision. Retained
    // terms belong to this application, not earlier unrelated header uses.
    pub fn arguments<R>(
        &mut self,
        resolve: impl FnOnce(&mut Self) -> Result<R>,
    ) -> Result<(R, Vec<Ty>)> {
        let incoming = self.incoming.clone();
        let previous = std::mem::take(&mut self.type_arguments);
        let result = resolve(self);
        self.incoming = incoming;
        let retained = std::mem::replace(&mut self.type_arguments, previous);
        result.map(|arguments| (arguments, retained))
    }

    pub fn inferred_origin(&self, span: Span, index: usize) -> Origin {
        let Owner::Function(function) = self.owner else {
            unreachable!("local alias inference");
        };
        Origin::inferred(function, span, index)
    }

    pub fn inferred_argument(&self, span: Span, index: usize) -> Ty {
        assert!(
            matches!(self.owner, Owner::Function(_)),
            "local alias inference"
        );
        Ty::TypeVariable(crate::ir::TypeVariable::Alias(span, index))
    }

    pub fn type_parameter(&self, name: &str) -> Option<TypeParameter> {
        self.types.get(name).copied()
    }

    pub fn declaration(owner: Owner, declared: &[ast::OriginExpr]) -> Result<Self> {
        let mut origins = Self {
            owner,
            named: BTreeMap::new(),
            types: BTreeMap::new(),
            type_requirements: vec![],
            type_arguments: vec![],
            labels: vec![],
            incoming: BTreeSet::new(),
            requirements: Bounds::default(),
            alias_arguments: BTreeSet::new(),
        };
        origins.extend(declared)?;
        Ok(origins)
    }

    pub fn generic(owner: Owner, declared: &[ast::TypeArg]) -> Result<(Self, Parameters)> {
        let mut scope = Self::declaration(owner, &[])?;
        let parameters = scope.binders(declared)?;
        Ok((scope, parameters))
    }

    fn binders(&mut self, declared: &[ast::TypeArg]) -> Result<Parameters> {
        let scope = self;
        let mut parameters = Parameters::default();
        for argument in declared {
            match argument {
                TypeArg::Origin(origin) => {
                    let index = scope.labels.len();
                    scope.extend(std::slice::from_ref(origin))?;
                    parameters.order.push(Parameter::Origin(index));
                }
                TypeArg::Type(ty) => {
                    let TypeExprKind::Named { path, args } = &ty.kind else {
                        return Err(Diagnostic::new(
                            ty.span,
                            "N001",
                            "a type parameter needs a simple name",
                        ));
                    };
                    let [name] = path.as_slice() else {
                        return Err(Diagnostic::new(
                            ty.span,
                            "N001",
                            "a type parameter needs a simple name",
                        ));
                    };
                    if !args.is_empty()
                        || name == "_"
                        || super::reserved_name(name)
                        || scope.types.contains_key(name)
                    {
                        return Err(Diagnostic::new(
                            ty.span,
                            "N001",
                            "duplicate or reserved type parameter",
                        ));
                    }
                    let index = scope.types.len();
                    parameters.types.push(name.clone());
                    parameters.order.push(Parameter::Type(index));
                    scope.types.insert(
                        name.clone(),
                        TypeParameter {
                            owner: scope.owner,
                            index,
                        },
                    );
                }
            }
        }
        parameters.origins = scope.labels.clone();
        Ok(parameters)
    }

    pub fn require(&mut self, required: TypeRequirement) {
        match required {
            TypeRequirement::Outlives { ty, origin } => self.require_type_outlives(&ty, origin),
            TypeRequirement::Copy(_) => {
                if !self.type_requirements.contains(&required) {
                    self.type_requirements.push(required);
                }
            }
        }
    }

    pub fn validate_copy(&self, program: &crate::ir::CheckedProgram, span: Span) -> Result<()> {
        validate_copy(program, &self.type_requirements, span)
    }

    // Retain unknown type-outlives facts directly. Closed components reduce to
    // ordinary origin edges; an opaque parameter never becomes a made-up origin.
    pub fn require_type_outlives(&mut self, ty: &Ty, origin: Origin) {
        match ty {
            Ty::Parameter(_) | Ty::TypeVariable(_) => {
                let required = TypeRequirement::Outlives {
                    ty: ty.clone(),
                    origin,
                };
                if !self.type_requirements.contains(&required) {
                    self.type_requirements.push(required);
                }
            }
            Ty::Reference {
                origin: nested,
                referent,
                ..
            } => {
                self.requirements.require(*nested, origin);
                self.require_type_outlives(referent, origin);
            }
            Ty::List(item) => self.require_type_outlives(item, origin),
            Ty::Result(ok, error) => {
                self.require_type_outlives(ok, origin);
                self.require_type_outlives(error, origin);
            }
            _ if ty.has_parameters() => {
                let required = TypeRequirement::Outlives {
                    ty: ty.clone(),
                    origin,
                };
                if !self.type_requirements.contains(&required) {
                    self.type_requirements.push(required);
                }
            }
            _ => {
                for nested in embedded_origins(ty) {
                    self.requirements.require(nested, origin);
                }
            }
        }
    }

    pub fn function(
        function: usize,
        inherited: &Parameters,
        declared: &[ast::TypeArg],
    ) -> Result<(Self, Parameters)> {
        let mut scope = Self::body(function, &inherited.origins);
        scope.types = inherited
            .types
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    name.clone(),
                    TypeParameter {
                        owner: Owner::Function(function),
                        index,
                    },
                )
            })
            .collect();
        let mut parameters = scope.binders(declared)?;
        let mut types = inherited.types.clone();
        types.extend(parameters.types);
        parameters.types = types;
        parameters.origins = scope.labels.clone();
        // Implementation parameters are scoped but inferred from the receiver;
        // only the method's own binders occupy explicit call slots.
        Ok((scope, parameters))
    }

    pub fn checked_body(program: &crate::ir::CheckedProgram, function: usize) -> Self {
        let signature = &program.signatures[function];
        let mut scope = Self::body(function, &signature.parameters.origins);
        scope.types = signature
            .parameters
            .types
            .iter()
            .enumerate()
            .map(|(index, name)| {
                (
                    name.clone(),
                    TypeParameter {
                        owner: Owner::Function(function),
                        index,
                    },
                )
            })
            .collect();
        scope.type_requirements = signature.type_requirements.clone();
        scope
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
            types: BTreeMap::new(),
            type_requirements: vec![],
            type_arguments: vec![],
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

    pub(super) fn include_type(&mut self, ty: &Ty) {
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
                Ty::Record(..) | Ty::Enum(..) => {
                    self.incoming.extend(embedded_origins(ty));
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

    pub(super) fn resolve(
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
