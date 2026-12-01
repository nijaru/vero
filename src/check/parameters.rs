use super::types::{Position, embedded_origins};
use crate::ast::{TypeArg, TypeExprKind};
use crate::{
    ast,
    ir::{
        Ty,
        origins::{Bounds, Origin, Owner},
        parameters::{AssociatedSlot, Parameter, Parameters, TypeParameter, TypeRequirement},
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
            Ty::Tuple(items) => {
                let mut result = Some(true);
                for item in items {
                    result = match (result, visit(program, item, memo)) {
                        (Some(false), _) | (_, Some(false)) => Some(false),
                        (Some(true), Some(true)) => Some(true),
                        _ => None,
                    };
                }
                result
            }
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

pub(super) fn validate_requirements(
    program: &crate::ir::CheckedProgram,
    requirements: &[TypeRequirement],
    span: Span,
) -> Result<()> {
    for required in requirements {
        let (ty, property, known) = match required {
            TypeRequirement::Copy(ty) => (ty, "Copy", known_copy(program, ty)),
            TypeRequirement::Sized(ty) => (ty, "Sized", ty.known_sized()),
            TypeRequirement::Outlives { .. }
            | TypeRequirement::Trait { .. }
            | TypeRequirement::Callable { .. } => continue,
        };
        if known == Some(false) {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("{} does not satisfy {property}", program.type_name(ty)),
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
    expand_requirements_with_limit(program, requirements, usize::MAX)
        .expect("unlimited declaration expansion")
}

pub(super) fn expand_requirements_with_limit(
    program: &crate::ir::CheckedProgram,
    requirements: &[TypeRequirement],
    mut remaining: usize,
) -> Option<Vec<TypeRequirement>> {
    let mut pending = requirements.to_vec();
    let mut seen = BTreeSet::new();
    let mut result = vec![];
    let mut sized = vec![];
    while let Some(required) = pending.pop() {
        remaining = remaining.checked_sub(1)?;
        if !seen.insert(required.clone()) {
            continue;
        }
        let (ty, origin) = match &required {
            TypeRequirement::Sized(ty) => {
                sized.push(ty.clone());
                continue;
            }
            TypeRequirement::Trait { .. } | TypeRequirement::Callable { .. } => {
                result.push(required);
                continue;
            }
            TypeRequirement::Copy(ty) => (ty, None),
            TypeRequirement::Outlives { ty, origin } => (ty, Some(*origin)),
        };
        let children = match ty {
            Ty::Tuple(items) => items.clone(),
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
            Ty::List(item) | Ty::Slice(item) if origin.is_some() => vec![*item.clone()],
            Ty::Reference { referent, .. } if origin.is_some() => vec![*referent.clone()],
            _ => vec![],
        };
        // Copy keeps the enclosing obligation, including intrinsically affine
        // or Drop types. Outlives of nominal storage reduces to actual fields.
        if origin.is_none()
            || !matches!(
                ty,
                Ty::Tuple(_)
                    | Ty::Record(..)
                    | Ty::Enum(..)
                    | Ty::Result(..)
                    | Ty::List(_)
                    | Ty::Slice(_)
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
    for ty in sized {
        if ty.known_sized() != Some(true) && !copy_under(program, &ty, &result) {
            result.push(TypeRequirement::Sized(ty));
        }
    }
    Some(result)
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
            Ty::FunctionPointer(_) => true,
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

// Copy proof is structural under this frame's assumptions. In particular it
// must not query the unfinished enclosing function's signature for T's facts.
fn copy_under(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    assumptions: &[TypeRequirement],
) -> bool {
    fn visit(
        program: &crate::ir::CheckedProgram,
        ty: &Ty,
        assumptions: &[TypeRequirement],
        seen: &mut BTreeSet<Ty>,
    ) -> bool {
        if assumptions.contains(&TypeRequirement::Copy(ty.clone())) {
            return true;
        }
        if !seen.insert(ty.clone()) {
            return true;
        }
        match ty {
            Ty::Parameter(_) | Ty::TypeVariable(_) => false,
            Ty::FunctionPointer(_) => true,
            Ty::Tuple(items) => items
                .iter()
                .all(|item| visit(program, item, assumptions, seen)),
            Ty::Result(ok, error) => {
                visit(program, ok, assumptions, seen) && visit(program, error, assumptions, seen)
            }
            Ty::Record(id, _) => {
                let declaration = &program.records[*id];
                declaration.copy_marker
                    && declaration.destructor.is_none()
                    && (0..declaration.fields.len()).all(|field| {
                        visit(program, &program.field_type(ty, field), assumptions, seen)
                    })
            }
            Ty::Enum(id, _) => {
                let declaration = &program.enums[*id];
                declaration.copy_marker
                    && declaration.destructor.is_none()
                    && (0..declaration.variants.len()).all(|variant| {
                        program
                            .variant_type(ty, variant)
                            .is_none_or(|ty| visit(program, &ty, assumptions, seen))
                    })
            }
            Ty::Reference { access, .. } => *access == crate::ir::loans::Access::Shared,
            Ty::Bytes | Ty::TextBacking | Ty::List(_) | Ty::Slice(_) => false,
            _ => true,
        }
    }
    visit(program, ty, assumptions, &mut BTreeSet::new())
}

pub(super) fn requirements_hold(
    program: &crate::ir::CheckedProgram,
    requirements: &[TypeRequirement],
    assumptions: &[TypeRequirement],
    bounds: &Bounds,
) -> bool {
    requirements
        .iter()
        .all(|required| requirement_holds(program, required, assumptions, bounds))
}

pub(super) fn requirement_holds(
    program: &crate::ir::CheckedProgram,
    required: &TypeRequirement,
    assumptions: &[TypeRequirement],
    bounds: &Bounds,
) -> bool {
    match required {
        TypeRequirement::Trait { ty, trait_id } => trait_holds(program, ty, *trait_id, assumptions),
        TypeRequirement::Callable {
            ty,
            contract,
            access,
        } => {
            let Ty::FunctionPointer(contract) = contract.as_ref() else {
                unreachable!("checked callable domain")
            };
            assumptions.contains(required)
                || super::callable::adapts_callable(
                    program,
                    ty,
                    contract,
                    *access,
                    bounds,
                    assumptions,
                )
        }
        TypeRequirement::Copy(ty) => copy_under(program, ty, assumptions),
        TypeRequirement::Sized(ty) => ty.known_sized().unwrap_or_else(|| {
            assumptions.contains(&TypeRequirement::Sized(ty.clone()))
                || copy_under(program, ty, assumptions)
        }),
        TypeRequirement::Outlives { ty, origin } => {
            type_outlives(program, ty, *origin, assumptions, bounds)
        }
    }
}

/// Prove the selected witness's explicit premises. Each premise names a
/// proper type argument rather than a new application, so the proof descends
/// through the actual type. Count repeated premises too, to bound branching.
pub(super) fn trait_holds(
    program: &crate::ir::CheckedProgram,
    ty: &Ty,
    trait_id: usize,
    assumptions: &[TypeRequirement],
) -> bool {
    use crate::ir::traits::{ArgumentRef, Head};

    let mut remaining = super::aliases::MAX_EXPANDED_NODES;
    let mut pending = vec![(ty, trait_id)];
    while let Some((ty, trait_id)) = pending.pop() {
        let Some(rest) = remaining.checked_sub(1) else {
            return false;
        };
        remaining = rest;
        if assumptions.iter().any(|premise| {
            matches!(premise, TypeRequirement::Trait {
            ty: subject, trait_id: required,
        } if *required == trait_id && subject == ty)
        }) {
            continue;
        }
        let Some(witness) = program
            .traits
            .for_type(ty)
            .and_then(|witnesses| witnesses.get(&trait_id))
        else {
            return false;
        };
        if !witness.guards.is_empty() {
            let mut guards = witness.guards.iter().peekable();
            // Guards are sorted by their index in the full application, including origins.
            for (slot, argument) in Head::arguments(ty).enumerate() {
                while let Some(&&(index, required)) = guards.peek() {
                    if index != slot {
                        break;
                    }
                    let ArgumentRef::Type(argument) = argument else {
                        unreachable!("checked trait guard on a type slot");
                    };
                    if pending.len() == remaining {
                        return false;
                    }
                    pending.push((argument, required));
                    guards.next();
                }
            }
            debug_assert!(guards.next().is_none());
        }
    }
    true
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
    if requirements_hold(program, requirements, assumptions, bounds) {
        return Ok(());
    }
    for required in requirements {
        let proved = requirement_holds(program, required, assumptions, bounds);
        if !proved {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "{} does not satisfy the declaration's {} requirement",
                    program.type_name(required.ty()),
                    match required {
                        TypeRequirement::Copy(_) => "Copy".into(),
                        TypeRequirement::Sized(_) => "Sized".into(),
                        TypeRequirement::Callable { access, .. } => match access {
                            crate::ir::loans::Access::Shared => "shared callable".into(),
                            crate::ir::loans::Access::Exclusive => "mutable callable".into(),
                        },
                        TypeRequirement::Trait { trait_id, .. } =>
                            program.traits.names[*trait_id].clone(),
                        TypeRequirement::Outlives { origin, .. } => {
                            format!("origin {}", program.origin_name(*origin))
                        }
                    },
                ),
            ));
        }
    }
    Ok(())
}

pub(super) struct Scope {
    owner: Owner,
    named: BTreeMap<String, Origin>,
    types: BTreeMap<String, TypeParameter>,
    associated: Vec<AssociatedSlot>,
    projection_binders: Option<std::ops::Range<usize>>,
    infer_types: bool,
    pub self_type: Option<Ty>,
    pub associated_types: BTreeMap<String, Ty>,
    pub type_requirements: Vec<TypeRequirement>,
    pub type_arguments: Vec<Ty>,
    pub pointer_wf: Vec<super::invocation::PointerWf>,
    pub labels: Vec<String>,
    pub output_origins: BTreeMap<Origin, Span>,
    pub requirements: Bounds,
    pub alias_arguments: BTreeSet<Origin>,
}

impl Scope {
    pub fn close_pointers(
        &mut self,
        program: &crate::ir::CheckedProgram,
        bounds: &Bounds,
        assumptions: &[TypeRequirement],
    ) -> Result<Vec<(Ty, Ty)>> {
        let replacements = super::invocation::finish(
            program,
            std::mem::take(&mut self.pointer_wf),
            bounds,
            assumptions,
        )?;
        for ty in &mut self.type_arguments {
            *ty = super::invocation::replace(ty, &replacements);
        }
        super::invocation::replace_requirements(&mut self.type_requirements, &replacements);
        Ok(replacements)
    }

    // Retained validation terms belong to this application, not earlier
    // unrelated header uses. Header elision separately reads expanded inputs.
    pub fn arguments<R>(
        &mut self,
        resolve: impl FnOnce(&mut Self) -> Result<R>,
    ) -> Result<(R, Vec<Ty>)> {
        let previous = std::mem::take(&mut self.type_arguments);
        let result = resolve(self);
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
            matches!(self.owner, Owner::Function(_)) || self.infer_types,
            "local type inference"
        );
        Ty::TypeVariable(crate::ir::TypeVariable::TypeArgument(span, index))
    }

    pub fn is_function_parameter(&self, ty: &Ty) -> bool {
        matches!(self.owner, Owner::Function(_) | Owner::TraitMethod(_))
            && matches!(ty, Ty::Parameter(parameter) if parameter.owner == self.owner)
    }

    pub fn is_implementation_parameter(&self, ty: &Ty) -> bool {
        matches!(self.owner, Owner::Implementation(_))
            && matches!(ty, Ty::Parameter(parameter) if parameter.owner == self.owner)
    }

    pub fn associated_slot(
        &mut self,
        subject: TypeParameter,
        trait_id: usize,
        member: &str,
        span: Span,
    ) -> Result<Ty> {
        assert_eq!(subject.owner, self.owner);
        let index = if let Some(slot) = self.associated.iter().find(|slot| {
            slot.subject == subject.index && slot.trait_id == trait_id && slot.member == member
        }) {
            slot.index
        } else if let Some(binders) = &self.projection_binders {
            if !binders.contains(&subject.index) {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "associated projection requires a type parameter declared on the function itself",
                ));
            }
            let index = self.types.len() + self.associated.len();
            self.associated.push(AssociatedSlot {
                index,
                subject: subject.index,
                trait_id,
                member: member.into(),
            });
            index
        } else {
            return Err(Diagnostic::new(
                span,
                "T010",
                "associated projection must first appear in the function's parameter or result types",
            ));
        };
        Ok(Ty::Parameter(TypeParameter {
            owner: self.owner,
            index,
        }))
    }

    pub fn finish_associated(&mut self, parameters: &mut Parameters) {
        for slot in &self.associated {
            assert_eq!(parameters.types.len(), slot.index);
            parameters.types.push(format!(
                "{}.{}",
                parameters.types[slot.subject], slot.member
            ));
        }
        parameters.associated = std::mem::take(&mut self.associated);
    }

    pub fn type_parameter(&self, name: &str) -> Option<TypeParameter> {
        self.types.get(name).copied()
    }

    pub fn declaration(owner: Owner, declared: &[ast::OriginExpr]) -> Result<Self> {
        let mut origins = Self {
            owner,
            named: BTreeMap::new(),
            types: BTreeMap::new(),
            associated: vec![],
            projection_binders: None,
            infer_types: false,
            self_type: None,
            associated_types: BTreeMap::new(),
            type_requirements: vec![],
            type_arguments: vec![],
            pointer_wf: vec![],
            labels: vec![],
            output_origins: BTreeMap::new(),
            requirements: Bounds::default(),
            alias_arguments: BTreeSet::new(),
        };
        origins.extend(declared)?;
        Ok(origins)
    }

    pub fn infers_types(&self, position: Position) -> bool {
        self.infer_types || matches!(position, Position::Local)
    }

    pub fn invocation(
        &self,
        span: Span,
        declared: &[ast::OriginExpr],
        position: Position,
    ) -> Result<Self> {
        let mut invocation = Self::declaration(Owner::Invocation(span), declared)?;
        for (name, origin) in &self.named {
            invocation.named.entry(name.clone()).or_insert(*origin);
        }
        invocation.types = self.types.clone();
        invocation.self_type = self.self_type.clone();
        invocation.associated_types = self.associated_types.clone();
        invocation.infer_types = self.infers_types(position);
        Ok(invocation)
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
                TypeArg::ConstInteger(value) => {
                    return Err(Diagnostic::new(
                        value.span,
                        "N001",
                        "a binder needs a declared parameter, not an integer",
                    ));
                }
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
                    if args.is_some()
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
            TypeRequirement::Copy(_)
            | TypeRequirement::Sized(_)
            | TypeRequirement::Trait { .. }
            | TypeRequirement::Callable { .. } => {
                if !self.type_requirements.contains(&required) {
                    self.type_requirements.push(required);
                }
            }
        }
    }

    // Retain unknown type-outlives facts directly. Closed components reduce to
    // ordinary origin edges; an opaque parameter never becomes a made-up origin.
    pub fn require_type_outlives(&mut self, ty: &Ty, origin: Origin) {
        match ty {
            Ty::FunctionPointer(_) => {}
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
            Ty::Tuple(items) => {
                for item in items {
                    self.require_type_outlives(item, origin);
                }
            }
            Ty::List(item) | Ty::Slice(item) => self.require_type_outlives(item, origin),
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
        Self::callable(Owner::Function(function), inherited, declared)
    }

    pub fn callable(
        owner: Owner,
        inherited: &Parameters,
        declared: &[ast::TypeArg],
    ) -> Result<(Self, Parameters)> {
        let mut scope = Self::with_owner(owner, &inherited.origins);
        scope.types = inherited
            .types
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), TypeParameter { owner, index }))
            .collect();
        let mut parameters = scope.binders(declared)?;
        let mut types = inherited.types.clone();
        types.extend(parameters.types);
        if matches!(owner, Owner::Function(_) | Owner::TraitMethod(_)) {
            scope.projection_binders = Some(inherited.types.len()..types.len());
        }
        parameters.types = types;
        parameters.origins = scope.labels.clone();
        // Implementation parameters are scoped but inferred from the receiver;
        // only the method's own binders occupy explicit call slots.
        Ok((scope, parameters))
    }

    // A literal inherits public declaration facts, not the enclosing frame.
    // Give those facts the child template's rigid binder identities.
    pub fn closure(
        function: usize,
        enclosing: usize,
        signature: &crate::ir::Signature,
    ) -> Result<(Self, Parameters)> {
        let (mut scope, parameters) = Self::function(function, &signature.parameters, &[])?;
        let types = (0..parameters.types.len())
            .map(|index| {
                Ty::Parameter(TypeParameter {
                    owner: scope.owner,
                    index,
                })
            })
            .collect::<Vec<_>>();
        let origins = (0..parameters.origins.len())
            .map(|index| Origin::Parameter {
                owner: scope.owner,
                index,
            })
            .collect::<Vec<_>>();
        let substitution =
            crate::ir::parameters::Substitution::function(enclosing, &types, &origins);
        for (longer, shorter) in signature.bounds.iter() {
            scope
                .requirements
                .require(substitution.origin(longer), substitution.origin(shorter));
        }
        for required in &signature.type_requirements {
            scope.require(required.substitute(&substitution));
        }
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
        scope.associated = signature.parameters.associated.clone();
        if let Some(id) = signature.implementation_scope() {
            scope.implementation_types(program, id);
        }
        scope
    }

    pub fn implementation_types(&mut self, program: &crate::ir::CheckedProgram, id: usize) {
        let header = &program.implementations[id];
        let arguments = header.parameters.rigid_arguments(self.owner);
        let substitution = crate::ir::parameters::Substitution::new(
            Owner::Implementation(id),
            &header.parameters,
            &arguments,
        );
        self.self_type = Some(substitution.ty(&header.ty));
        if let Some(types) = &header.associated_types {
            self.associated_types = types
                .iter()
                .map(|(name, ty)| (name.clone(), substitution.ty(ty)))
                .collect();
        }
    }

    fn extend(&mut self, declared: &[ast::OriginExpr]) -> Result<()> {
        for name in declared {
            self.declare_origin(&name.name, name.span)?;
        }
        Ok(())
    }

    fn declare_origin(&mut self, name: &str, span: Span) -> Result<usize> {
        if name == "_" || name == "static" || self.named.contains_key(name) {
            return Err(Diagnostic::new(
                span,
                "N001",
                "duplicate or reserved origin parameter",
            ));
        }
        let index = self.labels.len();
        self.labels.push(name.into());
        self.named.insert(
            name.into(),
            Origin::Parameter {
                owner: self.owner,
                index,
            },
        );
        Ok(index)
    }

    pub(super) fn inherit_origin(&mut self, name: &str, span: Span) -> Result<usize> {
        if self.named.contains_key(name) {
            // Keep the surrounding lexical name. The inherited method slot
            // is still independent; an override can name it by writing its
            // own origin binder with a different name.
            let index = self.labels.len();
            self.labels.push(String::new());
            Ok(index)
        } else {
            self.declare_origin(name, span)
        }
    }

    pub(super) fn inherit_type(&mut self, name: &str, span: Span) -> Result<usize> {
        if self.types.contains_key(name) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "write the method type binder with a distinct name to avoid shadowing the implementation binder",
            ));
        }
        let index = self.types.len();
        self.types.insert(
            name.into(),
            TypeParameter {
                owner: self.owner,
                index,
            },
        );
        if let Some(range) = &mut self.projection_binders {
            range.end += 1;
        }
        Ok(index)
    }

    pub fn body(function: usize, labels: &[String]) -> Self {
        Self::with_owner(Owner::Function(function), labels)
    }

    fn with_owner(owner: Owner, labels: &[String]) -> Self {
        Self {
            owner,
            infer_types: false,
            self_type: None,
            associated_types: BTreeMap::new(),
            types: BTreeMap::new(),
            associated: vec![],
            projection_binders: None,
            type_requirements: vec![],
            type_arguments: vec![],
            pointer_wf: vec![],
            named: labels
                .iter()
                .enumerate()
                .filter(|(_, name)| !name.is_empty())
                .map(|(index, name)| (name.clone(), Origin::Parameter { owner, index }))
                .collect(),
            labels: labels.to_vec(),
            output_origins: BTreeMap::new(),
            requirements: Bounds::default(),
            alias_arguments: BTreeSet::new(),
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
                format!("unknown origin `{}`", syntax.name),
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
            Some(_) if matches!(position, Position::Declaration) => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "declaration origins must be explicitly named",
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
                    let origin = if matches!(self.owner, Owner::Invocation(_)) {
                        let index = self.labels.len();
                        self.labels.push(String::new());
                        Origin::Parameter {
                            owner: self.owner,
                            index,
                        }
                    } else if matches!(self.owner, Owner::TraitMethod(_)) {
                        // A declaration-only output hole, replaced by elision
                        // before this contract acquires checked identity.
                        Origin::Parameter {
                            owner: self.owner,
                            index: usize::MAX - self.output_origins.len(),
                        }
                    } else {
                        self.inferred_origin(span, self.output_origins.len())
                    };
                    self.output_origins.insert(origin, span);
                    origin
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
        Ok(origin)
    }
}
