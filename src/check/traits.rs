//! Ordinary associated types on coherent, statically selected implementations.
//!
//! A trait signature is a declaration template, not an executable function. Its
//! Self and member slots are opaque until an implementation is selected. Once
//! checked against that template, an override enters the ordinary call pipeline
//! with its concrete types, origin contract, and function identity.
mod associated_bounds;
mod bound_calls;
pub(super) use bound_calls::scalar as scalar_call_type;
mod relays;
pub(super) use bound_calls::{
    AppliedProjectedMethod, closed_shared_view_layout, direct_requirement,
    projected_method_requirement, relay_requirement,
};
pub(super) use relays::relay_limit;

use super::{FunctionDefinition, Names, Symbol, headers, parameters, types::Position, well_formed};
use crate::ast::{self, TypeExprKind};
use crate::ir::{
    self, CheckedProgram, Ty,
    origins::{Bounds, Origin, Owner},
    parameters::{Parameter, Parameters, Substitution, TypeParameter, TypeRequirement},
    traits::{ArgumentRef, Head, TraitWitness},
};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Traits {
    declarations: Vec<Trait>,
    overrides: BTreeMap<usize, usize>,
    // Input-origin binders introduced by each parameter of the requirement,
    // including those from aliases that disappear in the expanded type.
    implicit_origins: Vec<Vec<usize>>,
}

pub(super) struct InheritedHeader<'a> {
    pub params: Vec<Option<Ty>>,
    pub result: Option<Ty>,
    pub bounds: Bounds,
    pub requirements: Vec<TypeRequirement>,
    pub implicit_origins: &'a [usize],
    pub explicit_end: usize,
}

pub(super) struct Trait {
    pub(super) module: usize,
    pub(super) public: bool,
    pub(super) associated: Vec<String>,
    pub(super) sized_members: BTreeSet<String>,
    pub(super) associated_bounds: BTreeMap<usize, associated_bounds::Bound>,
    pub(super) methods: BTreeMap<String, usize>,
}

impl Traits {
    pub(super) fn into_declarations(self) -> Vec<Trait> {
        self.declarations
    }
}

pub(super) fn declare(
    program: &mut CheckedProgram,
    names: &mut Names<'_>,
    definitions: Vec<(usize, &ast::Decl)>,
) -> Result<()> {
    let mut bounded = Vec::new();
    let mut requirements = Vec::new();
    // All nominal trait/member identities precede checking method headers.
    // A method may project from a bound on one of its own type parameters.
    for (module, syntax) in definitions {
        let ast::Decl::Trait {
            name,
            public,
            parameters,
            bounds,
            associated,
            methods,
            span,
        } = syntax
        else {
            unreachable!("collected trait declaration")
        };
        if !parameters.is_empty() || !bounds.is_empty() {
            return Err(limit(
                *span,
                "trait parameters and trait-level requirements",
            ));
        }
        let trait_id = names.traits.declarations.len();
        let mut members = BTreeSet::new();
        for (subject, item) in associated.iter().enumerate() {
            member_name(&mut members, &item.name, item.span)?;
            if let Some(bound) = &item.bound {
                bounded.push((trait_id, subject, bound));
            }
        }
        let mut declaration = Trait {
            module,
            public: *public,
            associated: associated.iter().map(|item| item.name.clone()).collect(),
            sized_members: BTreeSet::new(),
            associated_bounds: BTreeMap::new(),
            methods: BTreeMap::new(),
        };
        for method in methods {
            member_name(&mut members, &method.name, method.span)?;
            declaration
                .methods
                .insert(method.name.clone(), requirements.len());
            requirements.push((trait_id, method));
        }
        program.traits.names.push(name.clone());
        names.traits.declarations.push(declaration);
    }
    for (trait_id, subject, source) in bounded {
        let bound = names
            .traits
            .resolve_associated_bound(names, trait_id, source)?;
        names.traits.declarations[trait_id]
            .associated_bounds
            .insert(subject, bound);
    }
    for (trait_id, method) in requirements {
        let declaration = &names.traits.declarations[trait_id];
        let module = declaration.module;
        let inherited = Parameters {
            types: std::iter::once("Self".into())
                .chain(
                    declaration
                        .associated
                        .iter()
                        .map(|item| format!("Self.{item}")),
                )
                .collect(),
            ..Default::default()
        };
        let id = declaration.methods[&method.name];
        let owner = Owner::TraitMethod(id);
        let (mut scope, parameters) =
            parameters::Scope::callable(owner, &inherited, &method.parameters)?;
        let rigid = |index| Ty::Parameter(TypeParameter { owner, index });
        let self_ty = rigid(0);
        scope.self_type = Some(self_ty.clone());
        scope.associated_types = declaration
            .associated
            .iter()
            .enumerate()
            .map(|(index, name)| (name.clone(), rigid(index + 1)))
            .collect();
        let origins = headers::check_header(
            program, names, module, method, None, owner, scope, parameters,
        )?;
        names.traits.implicit_origins.push(origins);
        let signature = &program.trait_signatures[id];
        if !signature.params.first().is_some_and(|param| {
            param.name == "self"
                && match &param.ty {
                    Ty::Reference { referent, .. } => **referent == self_ty,
                    ty => *ty == self_ty,
                }
        }) {
            return Err(limit(
                method.span,
                "trait functions without a Self receiver",
            ));
        }
        if signature
            .params
            .iter()
            .skip(1)
            .any(|param| param.name == "self")
        {
            return Err(Diagnostic::new(
                method.span,
                "T001",
                "self must be the first parameter",
            ));
        }
    }
    // Only storage formation in a requirement's interface constrains its
    // associated equations. Method-local predicates are not trait premises.
    for declaration in &mut names.traits.declarations {
        declaration.sized_members = declaration
            .methods
            .values()
            .flat_map(|&id| {
                let signature = &program.trait_signatures[id];
                signature
                    .params
                    .iter()
                    .map(|param| &param.ty)
                    .chain([&signature.result])
                    .flat_map(|ty| program.value_requirements(ty))
                    .filter_map(move |required| match required {
                        TypeRequirement::Sized(Ty::Parameter(TypeParameter { owner, index }))
                            if owner == Owner::TraitMethod(id) =>
                        {
                            index.checked_sub(1)
                        }
                        _ => None,
                    })
            })
            .filter_map(|member| declaration.associated.get(member).cloned())
            .collect();
    }
    names.traits.close_associated_layout();
    // Method-generic projections can depend on any trait in this batch.
    for (id, signature) in program.trait_signatures.iter_mut().enumerate() {
        for required in names
            .traits
            .projected_requirements(Owner::TraitMethod(id), &signature.parameters)
        {
            if !signature.type_requirements.contains(&required) {
                signature.type_requirements.push(required);
            }
        }
    }
    Ok(())
}

fn member_name<'a>(seen: &mut BTreeSet<&'a str>, name: &'a str, span: Span) -> Result<()> {
    if super::reserved_name(name) || name == "_" || !seen.insert(name) {
        return Err(Diagnostic::new(
            span,
            "N001",
            "duplicate or reserved trait member",
        ));
    }
    Ok(())
}

fn limit(span: Span, feature: &str) -> Diagnostic {
    Diagnostic::new(span, "T010", format!("{feature} not supported yet"))
}

impl<'a> Names<'a> {
    pub(super) fn qualified_projection(
        &self,
        program: &CheckedProgram,
        module: usize,
        scope: &mut parameters::Scope,
        position: Position,
        syntax: &ast::TypeExpr,
    ) -> Result<Ty> {
        let TypeExprKind::Projection {
            subject,
            contract,
            member,
        } = &syntax.kind
        else {
            unreachable!("qualified associated type")
        };
        let TypeExprKind::Named { path, args: None } = &subject.kind else {
            return Err(limit(
                subject.span,
                "qualified projections other than on a type parameter",
            ));
        };
        let Some(parameter) = (path.len() == 1)
            .then(|| scope.type_parameter(&path[0]))
            .flatten()
        else {
            return Err(limit(
                subject.span,
                "qualified projections other than on a type parameter",
            ));
        };
        let subject_ty = Ty::Parameter(parameter);
        if !(scope.accepts_impl_projection(&subject_ty)
            || matches!(position, Position::Local) && scope.is_function_parameter(&subject_ty))
        {
            return Err(limit(
                syntax.span,
                "qualified projections outside function bodies or implementation equations",
            ));
        }
        let TypeExprKind::Named { path, args: None } = &contract.kind else {
            return Err(limit(
                contract.span,
                "qualified projections on applied traits",
            ));
        };
        let Symbol::Trait(id) = self.symbol(module, path, contract.span)? else {
            return Err(Diagnostic::new(
                contract.span,
                "T001",
                "expected a trait after 'as'",
            ));
        };
        if !self.traits.declarations[id].associated.contains(member) {
            return Err(Diagnostic::new(
                syntax.span,
                "N002",
                format!("unknown associated type {member}"),
            ));
        }
        self.associated_projection(
            program,
            scope,
            parameter,
            member,
            (Some(id), position),
            syntax.span,
        )
    }

    pub(super) fn associated_projection(
        &self,
        program: &CheckedProgram,
        scope: &mut parameters::Scope,
        subject: TypeParameter,
        member: &str,
        (qualification, position): (Option<usize>, Position),
        span: Span,
    ) -> Result<Ty> {
        let ty = Ty::Parameter(subject);
        if !(scope.is_function_parameter(&ty) && !matches!(position, Position::Declaration)
            || scope.accepts_impl_projection(&ty))
        {
            return Err(limit(
                span,
                "associated projections in nested callable types, bounds, or data declarations",
            ));
        }
        let mut candidates = scope
            .type_requirements
            .iter()
            .filter_map(|required| match required {
                TypeRequirement::Trait {
                    ty: actual,
                    trait_id,
                } if *actual == ty
                    && qualification.is_none_or(|id| id == *trait_id)
                    && self.traits.declarations[*trait_id]
                        .associated
                        .iter()
                        .any(|name| name == member) =>
                {
                    Some(*trait_id)
                }
                _ => None,
            });
        let Some(id) = candidates.next() else {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("no declared trait bound supplies associated type {member}"),
            ));
        };
        if candidates.next().is_some() {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("ambiguous associated type {member} in declared trait bounds"),
            ));
        }
        if matches!(position, Position::Local)
            && let Owner::Function(function) = subject.owner
            && let Some(index) = program
                .traits
                .body_projections
                .get(&function)
                .and_then(|projections| projections.resolve(subject.index, id, member))
        {
            return Ok(Ty::Parameter(TypeParameter {
                owner: subject.owner,
                index,
            }));
        }
        scope.associated_slot(subject, id, member, span)
    }

    pub(super) fn register_trait_impls(
        &mut self,
        program: &mut CheckedProgram,
        functions: &mut Vec<FunctionDefinition<'a>>,
    ) -> Result<()> {
        for (module, input) in self.inputs.iter().enumerate() {
            for syntax in &input.syntax.declarations {
                let ast::Decl::Implementation {
                    kind:
                        ast::ImplementationKind::Trait {
                            contract: trait_ty,
                            associated,
                        },
                    parameters: binders,
                    bounds: declared_bounds,
                    ty: target,
                    functions: members,
                    span,
                    ..
                } = syntax
                else {
                    continue;
                };
                let TypeExprKind::Named { path, args: None } = &trait_ty.kind else {
                    return Err(limit(trait_ty.span, "applied trait implementation heads"));
                };
                let Symbol::Trait(trait_id) = self.symbol(module, path, trait_ty.span)? else {
                    return Err(Diagnostic::new(
                        trait_ty.span,
                        "T001",
                        "expected a trait before 'for'",
                    ));
                };
                let declaration = &self.traits.declarations[trait_id];
                let id = program.implementations.len();
                let owner = Owner::Implementation(id);
                let (mut scope, parameters) = parameters::Scope::generic(owner, binders)?;
                let mut explicit = Vec::new();
                self.generic_bounds_in(
                    program,
                    module,
                    declared_bounds,
                    &mut scope,
                    Some(&mut explicit),
                )?;
                let target = self.type_in(
                    program,
                    module,
                    target,
                    &mut scope,
                    super::Position::Declaration,
                )?;
                use ir::traits::Premises;
                let head = Head::of(&target);
                let blanket = if head.is_none() {
                    let parameter = Ty::Parameter(TypeParameter { owner, index: 0 });
                    let mut premise = None;
                    let mut sized = false;
                    for bound in &explicit {
                        match bound {
                            TypeRequirement::Trait { ty, trait_id }
                                if ty == &parameter && premise.is_none() =>
                            {
                                premise = Some(*trait_id);
                            }
                            TypeRequirement::Sized(ty) if ty == &parameter && !sized => {
                                sized = true
                            }
                            _ => {
                                return Err(limit(
                                    *span,
                                    "trait implementations on this non-nominal target",
                                ));
                            }
                        }
                    }
                    let Some(premise) = premise else {
                        return Err(limit(
                            *span,
                            "trait implementations on this non-nominal target",
                        ));
                    };
                    if declared_bounds.len() != explicit.len()
                        || target != parameter
                        || parameters.order != [Parameter::Type(0)]
                        || !self.same_module(
                            declaration.module,
                            self.traits.declarations[premise].module,
                        )
                    {
                        return Err(limit(
                            *span,
                            "blanket implementations other than one type parameter with one co-owned trait bound and optional Sized",
                        ));
                    }
                    Some(Premises::Subject {
                        trait_id: premise,
                        sized,
                    })
                } else {
                    None
                };
                let type_declaration = match head {
                    Some(Head::Record(i)) => {
                        Some((program.records[i].module, &program.records[i].name))
                    }
                    Some(Head::Enum(i)) => Some((program.enums[i].module, &program.enums[i].name)),
                    _ => None,
                };
                if !self.same_module(module, declaration.module)
                    && !type_declaration.is_some_and(|(owner, _)| self.same_module(module, owner))
                {
                    return Err(Diagnostic::new(
                        *span,
                        "N003",
                        "implementation must be in the trait or type's defining module",
                    ));
                }
                // A head is a bijection of the implementation binders
                // to the target slots, not a type or origin specialization.
                let mut used = BTreeMap::new();
                for (position, argument) in head
                    .into_iter()
                    .flat_map(|_| Head::arguments(&target))
                    .enumerate()
                {
                    let (binder, slot) = match argument {
                        ArgumentRef::Type(Ty::Parameter(TypeParameter { owner, index })) => {
                            (*owner, Parameter::Type(*index))
                        }
                        ArgumentRef::Origin(Origin::Parameter { owner, index }) => {
                            (owner, Parameter::Origin(index))
                        }
                        _ => return Err(limit(*span, "specialized trait implementation heads")),
                    };
                    if binder != owner || used.insert(slot, position).is_some() {
                        return Err(limit(*span, "specialized trait implementation heads"));
                    }
                }
                if head.is_some() && used.len() != parameters.order.len() {
                    return Err(Diagnostic::new(
                        *span,
                        "T001",
                        "unconstrained trait implementation parameter",
                    ));
                }
                let forwarding = head == Some(Head::ExclusiveReference);
                if forwarding {
                    let Ty::Reference { referent, .. } = &target else {
                        unreachable!("reference head");
                    };
                    if declared_bounds.len() != 1
                        || !matches!(explicit.as_slice(),
                        [TypeRequirement::Trait { ty, trait_id: premise }] if ty == referent.as_ref() && *premise == trait_id)
                    {
                        return Err(limit(
                            *span,
                            "exclusive-reference implementations without exactly the same trait bound on the referent",
                        ));
                    }
                }
                let previous = if let Some(head) = head {
                    program
                        .traits
                        .by_head
                        .get(&head)
                        .and_then(|traits| traits.get(&trait_id))
                } else {
                    program.traits.blanket.get(&trait_id)
                };
                if let Some(previous) = previous {
                    return Err(
                        Diagnostic::new(*span, "T001", "overlapping trait implementation")
                            .related(previous.span, "previous implementation"),
                    );
                }
                let mut guards = BTreeSet::new();
                for required in explicit.iter().filter(|_| blanket.is_none()) {
                    let TypeRequirement::Trait {
                        ty: Ty::Parameter(subject),
                        trait_id: premise,
                    } = required
                    else {
                        return Err(limit(
                            *span,
                            "non-trait guards on headed trait implementations",
                        ));
                    };
                    if !forwarding
                        && (type_declaration.is_none()
                            || !declaration.associated.is_empty()
                            || !self.traits.declarations[*premise].associated.is_empty())
                    {
                        return Err(limit(
                            *span,
                            "trait guards outside nominal implementations of traits without associated types",
                        ));
                    }
                    guards.insert((used[&Parameter::Type(subject.index)], *premise));
                }
                let mut bounds = Bounds::default();
                well_formed::requirements(program, &target, &mut bounds);
                let mut formation = program.type_requirements(&target);
                if let Ty::Reference {
                    origin, referent, ..
                } = &target
                {
                    // The already-formed reference supplies the lifetime of
                    // its referent (or all of a slice's elements).
                    let data = match referent.as_ref() {
                        Ty::Slice(item) => item.as_ref(),
                        other => other,
                    };
                    formation.push(TypeRequirement::Outlives {
                        ty: data.clone(),
                        origin: *origin,
                    });
                }
                let public_equations = declaration.public
                    && type_declaration.is_none_or(|(module, name)| self.is_public(module, name));
                if public_equations {
                    self.traits.check_public_bounds(program, &explicit, *span)?;
                }
                formation.extend(explicit);
                let type_requirements = parameters::expand_requirements(program, &formation);
                scope.self_type = Some(target.clone());
                if blanket.is_some() || forwarding {
                    scope.allow_impl_projections(&parameters);
                }
                // Register the rigid binder namespace before checking its
                // equations, including diagnostics naming unmet obligations.
                program.implementations.push(ir::Implementation {
                    parameters,
                    bounds: bounds.clone(),
                    type_requirements,
                    ty: target,
                    associated_types: None,
                });
                let mut equations = BTreeMap::new();
                for item in associated {
                    if !declaration.associated.contains(&item.name) {
                        return Err(Diagnostic::new(
                            item.span,
                            "T001",
                            "unknown associated type in implementation",
                        ));
                    }
                    if equations.contains_key(&item.name) {
                        return Err(Diagnostic::new(
                            item.span,
                            "N001",
                            "duplicate associated type equation",
                        ));
                    }
                    let value = item.value.as_ref().expect("parsed equation");
                    let ty = self.type_in(
                        program,
                        module,
                        value,
                        &mut scope,
                        super::Position::Declaration,
                    )?;
                    if public_equations {
                        self.public_type(program, &ty, item.span)?;
                    }
                    equations.insert(item.name.clone(), ty);
                }
                for name in &declaration.associated {
                    if !equations.contains_key(name) {
                        return Err(Diagnostic::new(
                            *span,
                            "T001",
                            format!("missing associated type {name}"),
                        ));
                    }
                }
                let header = &mut program.implementations[id];
                scope.finish_associated(&mut header.parameters);
                header.type_requirements.extend(
                    self.traits
                        .projected_requirements(owner, &header.parameters),
                );
                let type_requirements = &program.implementations[id].type_requirements;
                // The equations must be well formed throughout the target's
                // domain. Formation may not silently narrow the impl head.
                well_formed::check_bounds(&scope.requirements, &mut bounds, false, *span)?;
                for ty in equations.values().chain(&scope.type_arguments) {
                    well_formed::check(program, ty, &mut bounds, false, *span)?;
                    scope
                        .type_requirements
                        .extend(program.type_requirements(ty));
                }
                for item in associated {
                    if declaration.sized_members.contains(&item.name) {
                        parameters::prove_requirements(
                            program,
                            &[TypeRequirement::Sized(equations[&item.name].clone())],
                            type_requirements,
                            &bounds,
                            item.span,
                        )?;
                    }
                }
                let replacements = scope.close_pointers(program, &bounds, type_requirements)?;
                parameters::prove_requirements(
                    program,
                    &parameters::expand_requirements(program, &scope.type_requirements),
                    type_requirements,
                    &bounds,
                    *span,
                )?;
                for value in equations.values_mut() {
                    *value = super::invocation::replace(value, &replacements);
                    super::types::supported(program, value, *span)?;
                }
                for ty in &scope.type_arguments {
                    super::types::supported(program, ty, *span)?;
                    if public_equations {
                        self.public_type(program, ty, *span)?;
                    }
                }
                program.implementations[id].associated_types = Some(equations);
                let mut methods = BTreeMap::new();
                for member in members {
                    let Some(&requirement) = declaration.methods.get(&member.name) else {
                        return Err(Diagnostic::new(
                            member.span,
                            "T001",
                            "method is not a requirement of this trait",
                        ));
                    };
                    if member.public {
                        return Err(Diagnostic::new(
                            member.span,
                            "T001",
                            "trait method visibility is declared by the trait",
                        ));
                    }
                    let function = functions.len();
                    if methods.insert(requirement, function).is_some() {
                        return Err(Diagnostic::new(
                            member.span,
                            "N001",
                            "duplicate method implementation",
                        ));
                    }
                    self.traits.overrides.insert(function, requirement);
                    functions.push(FunctionDefinition {
                        module,
                        syntax: member,
                        implementation: Some(id),
                    });
                }
                for (name, id) in &declaration.methods {
                    if !methods.contains_key(id) {
                        return Err(Diagnostic::new(
                            *span,
                            "T001",
                            format!("missing trait method {name}"),
                        ));
                    }
                }
                let witness = TraitWitness {
                    implementation: id,
                    premises: blanket
                        .unwrap_or_else(|| Premises::Arguments(guards.into_iter().collect())),
                    methods,
                    span: *span,
                };
                if let Some(head) = head {
                    program
                        .traits
                        .by_head
                        .entry(head)
                        .or_default()
                        .insert(trait_id, witness);
                } else {
                    program.traits.blanket.insert(trait_id, witness);
                }
            }
        }
        self.check_blanket_coherence(program)?;
        self.traits.check_associated_bounds(program)
    }

    fn check_blanket_coherence(&self, program: &CheckedProgram) -> Result<()> {
        use ir::traits::Premises;
        for blanket in program.traits.blanket.values() {
            let Premises::Subject {
                trait_id: premise, ..
            } = blanket.premises
            else {
                unreachable!("blanket premise");
            };
            if program.traits.blanket.contains_key(&premise) {
                return Err(limit(
                    blanket.span,
                    "non-decreasing blanket implementation chains",
                ));
            }
        }
        // Check both sides across the entire registered declaration set.
        // A guarded headed premise is potentially satisfied: absence of
        // its evidence for a particular application is not disjointness.
        for witnesses in program.traits.by_head.values() {
            for (trait_id, explicit) in witnesses {
                let Some(blanket) = program.traits.blanket.get(trait_id) else {
                    continue;
                };
                let Premises::Subject {
                    trait_id: premise, ..
                } = blanket.premises
                else {
                    unreachable!("blanket premise");
                };
                if witnesses.contains_key(&premise) {
                    return Err(Diagnostic::new(
                        explicit.span,
                        "T001",
                        "overlapping trait implementation",
                    )
                    .related(blanket.span, "blanket implementation also applies"));
                }
            }
        }
        Ok(())
    }

    fn trait_in_scope(&self, module: usize, id: usize) -> bool {
        self.same_module(module, self.traits.declarations[id].module)
            || self.local_members[module]
                .values()
                .chain(self.namespace(module).values())
                .any(|decl| decl.symbol == Symbol::Trait(id))
    }

    pub(super) fn trait_member<'t>(
        &self,
        program: &CheckedProgram,
        ty: &'t Ty,
        name: &str,
        (module, caller): (usize, usize),
        qualification: Option<usize>,
        span: Span,
    ) -> Result<Option<(usize, &'t Ty)>> {
        use ir::traits::Premises;
        let assumptions = &program.signatures[caller].type_requirements;
        let open = |ty: &Ty| {
            let mut pending = vec![ty];
            while let Some(ty) = pending.pop() {
                if matches!(ty, Ty::TypeVariable(_) | Ty::NumericVariable(_)) {
                    return true;
                }
                pending.extend(ty.terms());
            }
            false
        };
        let method_at = |subject: &Ty, id: usize| {
            let &method = self.traits.declarations[id].methods.get(name)?;
            if qualification.is_none()
                && Head::of(subject) == Some(Head::ExclusiveReference)
                && matches!(
                    program.trait_signatures[method].params[0].ty,
                    Ty::Reference { .. }
                )
            {
                // Dot uses ordinary reference adjustment, not a new borrow
                // of the descriptor; the descriptor itself may be immutable.
                return None;
            }
            Some(method)
        };
        let eligible = |subject: &Ty, id: usize, witness: &TraitWitness| {
            let Premises::Subject {
                trait_id: premise, ..
            } = witness.premises
            else {
                unreachable!("blanket premise");
            };
            qualification.is_none_or(|requested| requested == id)
                && method_at(subject, id).is_some()
                && (witness
                    .premises
                    .subject_sized(&program.traits, subject, assumptions)
                    || (subject.known_sized().is_none() && open(subject)))
                && (program.traits.holds(subject, premise, assumptions)
                    || (open(subject) && program.traits.witness(subject, premise).is_some()))
        };
        let (mut subject, walk) = if let Some(id) = qualification {
            // Qualified calls take ordinary inputs. A mutable receiver opens
            // one shell; a shared input can borrow through further shells.
            let access = self.traits.declarations[id]
                .methods
                .get(name)
                .and_then(|&method| {
                    program.trait_signatures[method].params[0]
                        .ty
                        .borrow()
                        .map(|(_, access)| access)
                });
            match (access, ty) {
                (Some(access), Ty::Reference { referent, .. }) => {
                    (referent.as_ref(), access == ir::loans::Access::Shared)
                }
                _ => (ty, false),
            }
        } else {
            (ty, true)
        };
        let mut missing_import = None;
        if walk {
            while let Ty::Reference { referent, .. } = subject {
                let candidates =
                    program
                        .traits
                        .for_type(subject)
                        .into_iter()
                        .flatten()
                        .map(|(&id, _)| id)
                        .chain(program.traits.blanket.iter().filter_map(|(&id, witness)| {
                            eligible(subject, id, witness).then_some(id)
                        }));
                let open = open(subject);
                let found = candidates.into_iter().any(|id| {
                    if qualification.is_some_and(|requested| requested != id)
                        || method_at(subject, id).is_none()
                        || (!open
                            && program
                                .traits
                                .proved_witness(subject, id, assumptions)
                                .is_none())
                    {
                        return false;
                    }
                    if qualification.is_some() || self.trait_in_scope(module, id) {
                        true
                    } else {
                        if self.traits.declarations[id].public {
                            missing_import = Some(&program.traits.names[id]);
                        }
                        false
                    }
                });
                if found {
                    break;
                }
                subject = referent;
            }
        }
        let candidates = program
            .traits
            .for_type(subject)
            .into_iter()
            .flatten()
            .chain(
                program
                    .traits
                    .blanket
                    .iter()
                    .filter(|&(&id, witness)| eligible(subject, id, witness)),
            );
        let mut visible = Vec::new();
        for (&id, implementation) in candidates {
            let declaration = &self.traits.declarations[id];
            let Some(&function) = method_at(subject, id)
                .and_then(|requirement| implementation.methods.get(&requirement))
            else {
                continue;
            };
            if let Some(requested) = qualification {
                if id != requested {
                    continue;
                }
            } else if !self.trait_in_scope(module, id) {
                if declaration.public {
                    missing_import = Some(&program.traits.names[id]);
                }
                continue;
            }
            visible.push((id, function));
        }
        // A lone structural candidate can constrain the call before proving
        // its premises after inference. When looking among several closed
        // candidates, an inactive guarded witness does not create ambiguity.
        if visible.len() > 1 && !open(subject) {
            visible.retain(|&(id, _)| {
                program
                    .traits
                    .proved_witness(subject, id, assumptions)
                    .is_some()
            });
        }
        if visible.len() > 1 {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!("ambiguous trait method {name}; qualify it with its trait name"),
            ));
        }
        let selected = visible.pop().map(|(_, function)| function);
        if selected.is_none() {
            if let Some(id) = qualification {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    format!(
                        "no applicable implementation of {}.{name}",
                        program.traits.names[id]
                    ),
                ));
            }
            if let Some(trait_name) = missing_import {
                return Err(Diagnostic::new(
                    span,
                    "N002",
                    format!("method {name} requires importing {trait_name} or qualifying the call"),
                ));
            }
        }
        Ok(selected.map(|function| (function, subject)))
    }
}

pub(super) fn instantiate_associated(
    program: &CheckedProgram,
    signature: &ir::Signature,
    types: &mut [Ty],
    scope: &parameters::Scope,
    preview: Option<&dyn Fn(&Ty) -> Ty>,
    span: Span,
) -> Result<()> {
    let mut budget = super::aliases::MAX_EXPANDED_NODES;
    for slot in &signature.parameters.associated {
        if types[slot.subject].has_variables()
            && let Some(preview) = preview
        {
            types[slot.subject] = preview(&types[slot.subject]);
        }
        let subject = &types[slot.subject];
        if subject.has_variables() {
            if preview.is_some() {
                // No inverse equation: the receiving shape may be provisional,
                // but only independent constraints on the subject select a witness.
                continue;
            }
            return Err(Diagnostic::new(
                span,
                "T010",
                format!(
                    "associated projection requires an explicit type for {}",
                    signature.parameters.types[slot.subject]
                ),
            ));
        }
        use ir::traits::ProjectionError;
        let ty = program
            .project_associated(
                subject,
                slot.trait_id,
                &slot.member,
                &scope.type_requirements,
                &mut budget,
            )
            .map_err(|error| match error {
                ProjectionError::Size => super::aliases::size_limit(span),
                ProjectionError::MissingWitness => Diagnostic::new(
                    span,
                    "T001",
                    format!(
                        "{} does not satisfy the declaration's {} requirement",
                        program.type_name(subject),
                        program.traits.names[slot.trait_id]
                    ),
                ),
                ProjectionError::Unnamed => Diagnostic::new(
                    span,
                    "T010",
                    format!(
                        "no checked equation for associated projection {}.{} in this context",
                        program.type_name(subject),
                        slot.member
                    ),
                ),
            })?;
        types[slot.index] = ty;
    }
    Ok(())
}

impl Traits {
    pub(super) fn check_public_bounds(
        &self,
        program: &CheckedProgram,
        requirements: &[TypeRequirement],
        span: Span,
    ) -> Result<()> {
        for required in requirements {
            if let TypeRequirement::Trait { trait_id, .. } = required
                && !self.declarations[*trait_id].public
            {
                return Err(Diagnostic::new(
                    span,
                    "N003",
                    format!(
                        "public contract names private trait {}",
                        program.traits.names[*trait_id]
                    ),
                ));
            }
        }
        Ok(())
    }

    pub(super) fn requirement(&self, function: usize) -> Option<usize> {
        self.overrides.get(&function).copied()
    }

    /// Open only the omitted parts of a checked requirement in the
    /// override's binder namespace. Written types still check normally.
    pub(super) fn inherited_header(
        &self,
        program: &CheckedProgram,
        function: usize,
        implementation: usize,
        parameters: &mut Parameters,
        scope: &mut parameters::Scope,
        syntax: &ast::FunctionHeader,
    ) -> Result<Option<InheritedHeader<'_>>> {
        let Some(method) = self.requirement(function) else {
            return Ok(None);
        };
        let required = &program.trait_signatures[method];
        let inherit_binders = syntax.parameters.is_empty() && !required.parameters.order.is_empty();
        if !inherit_binders
            && syntax.result.is_some()
            && syntax.params.iter().all(|param| param.ty.is_some())
        {
            return Ok(None);
        }
        let header = &program.implementations[implementation];
        let owner = Owner::Function(function);
        let inherited = header.parameters.origins.len();
        if inherit_binders {
            for binder in &required.parameters.order {
                match *binder {
                    Parameter::Origin(index) => {
                        let name = &required.parameters.origins[index];
                        let index = scope.inherit_origin(name, syntax.span)?;
                        parameters.order.push(Parameter::Origin(index));
                    }
                    Parameter::Type(index) => {
                        let name = &required.parameters.types[index];
                        let index = scope.inherit_type(name, syntax.span)?;
                        parameters.types.push(name.clone());
                        parameters.order.push(Parameter::Type(index));
                    }
                }
            }
        }
        if syntax.params.len() != required.params.len()
            || !override_explicit_binders_match(parameters, required, header)
        {
            return Err(override_mismatch(&required.name, syntax.span));
        }

        let mut types = override_types(scope, required, parameters, owner);
        for slot in &required.parameters.associated {
            let Ty::Parameter(subject) = types[slot.subject] else {
                unreachable!("projection from a method type parameter")
            };
            types.push(scope.associated_slot(subject, slot.trait_id, &slot.member, syntax.span)?);
        }
        let origins = (inherited..inherited + required.parameters.origins.len())
            .map(|index| Origin::Parameter { owner, index })
            .collect::<Vec<_>>();
        let contract = Substitution::for_owner(Owner::TraitMethod(method), &types, &origins);
        check_override_size(required, &contract, syntax.span)?;
        let mut bounds = Bounds::default();
        for (a, b) in required.bounds.iter() {
            bounds.require(contract.origin(a), contract.origin(b));
        }
        Ok(Some(InheritedHeader {
            params: syntax
                .params
                .iter()
                .zip(&required.params)
                .map(|(actual, required)| actual.ty.is_none().then(|| contract.ty(&required.ty)))
                .collect(),
            result: syntax
                .result
                .is_none()
                .then(|| contract.ty(&required.result)),
            requirements: required
                .type_requirements
                .iter()
                .map(|requirement| requirement.substitute(&contract))
                .collect(),
            bounds,
            implicit_origins: &self.implicit_origins[method],
            explicit_end: scope.labels.len(),
        }))
    }

    pub(super) fn check_implementations(
        &self,
        program: &mut CheckedProgram,
        functions: &[FunctionDefinition<'_>],
    ) -> Result<()> {
        for (&function, &method) in &self.overrides {
            let actual = &program.signatures[function];
            let required = &program.trait_signatures[method];
            let owner = Owner::Function(function);
            let id = actual
                .implementation
                .expect("registered trait implementation");
            let header = &program.implementations[id];
            let inherited = header.parameters.origins.len();
            let site = functions[function].syntax.span;
            let mismatch = || override_mismatch(&required.name, site);
            if actual.params.len() != required.params.len()
                || actual.parameters.origins.len() != inherited + required.parameters.origins.len()
                || !override_explicit_binders_match(&actual.parameters, required, header)
            {
                return Err(mismatch());
            }
            let mut scope = parameters::Scope::body(function, &actual.parameters.origins);
            scope.implementation_types(program, id);
            let mut types = override_types(&scope, required, &actual.parameters, owner);
            if required.parameters.associated.len() + header.parameters.associated.len()
                != actual.parameters.associated.len()
            {
                return Err(mismatch());
            }
            for slot in &required.parameters.associated {
                let Ty::Parameter(subject) = types[slot.subject] else {
                    unreachable!("projection from a method type parameter")
                };
                let actual = actual
                    .parameters
                    .associated
                    .iter()
                    .find(|actual| {
                        actual.subject == subject.index
                            && actual.trait_id == slot.trait_id
                            && actual.member == slot.member
                    })
                    .ok_or_else(mismatch)?;
                types.push(Ty::Parameter(TypeParameter {
                    owner,
                    index: actual.index,
                }));
            }
            let origins = (inherited..actual.parameters.origins.len())
                .map(|index| Origin::Parameter { owner, index })
                .collect::<Vec<_>>();
            let contract = Substitution::for_owner(Owner::TraitMethod(method), &types, &origins);
            check_override_size(required, &contract, site)?;
            if actual
                .params
                .iter()
                .zip(&required.params)
                .any(|(actual, required)| actual.ty != contract.ty(&required.ty))
                || actual.result != contract.ty(&required.result)
            {
                return Err(mismatch());
            }
            let types = header.parameters.rigid_types(owner);
            let origins = header.parameters.rigid_origins(owner);
            let target = Substitution::for_owner(Owner::Implementation(id), &types, &origins);
            let mut bounds = Bounds::default();
            for (a, b) in header.bounds.iter() {
                bounds.require(target.origin(a), target.origin(b));
            }
            for (a, b) in required.bounds.iter() {
                bounds.require(contract.origin(a), contract.origin(b));
            }
            for ty in actual.params.iter().map(|param| &param.ty) {
                well_formed::requirements(program, ty, &mut bounds);
                scope
                    .type_requirements
                    .extend(program.type_requirements(ty));
            }
            for requirement in header
                .type_requirements
                .iter()
                .map(|required| required.substitute(&target))
                .chain(
                    required
                        .type_requirements
                        .iter()
                        .map(|required| required.substitute(&contract)),
                )
            {
                scope.require(requirement);
            }
            for (a, b) in scope.requirements.iter() {
                bounds.require(a, b);
            }
            let types = parameters::expand_requirements(program, &scope.type_requirements);
            if actual.bounds.iter().any(|(a, b)| !bounds.outlives(a, b))
                || !parameters::requirements_hold(
                    program,
                    &actual.type_requirements,
                    &types,
                    &bounds,
                )
            {
                return Err(Diagnostic::new(
                    site,
                    "T001",
                    "trait method implementation adds an input requirement",
                ));
            }
            // Publish the requirement's contract, not stronger permissions
            // inferred from the body or weaker obligations of an override.
            let actual = &mut program.signatures[function];
            actual.bounds = bounds;
            actual.type_requirements = types;
            for (actual, required) in actual.params.iter_mut().zip(&required.params) {
                actual.default.clone_from(&required.default);
            }
        }
        Ok(())
    }
}

pub(super) fn override_mismatch(method: &str, span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T001",
        format!("method {method} does not match the trait signature"),
    )
}

fn override_explicit_binders_match(
    actual: &Parameters,
    required: &ir::Signature,
    header: &ir::Implementation,
) -> bool {
    let inherited_origins = header.parameters.origins.len();
    let inherited_types = header.parameters.types.len();
    let declared_types = required.parameters.types.len() - required.parameters.associated.len();
    let first_method_type = declared_types
        - required
            .parameters
            .order
            .iter()
            .filter(|binder| matches!(binder, Parameter::Type(_)))
            .count();
    actual.types.len() + header.parameters.associated.len() - actual.associated.len()
        == inherited_types + declared_types - first_method_type
        && actual.order.len() == required.parameters.order.len()
        && actual
            .order
            .iter()
            .zip(&required.parameters.order)
            .all(|(actual, required)| match (actual, required) {
                (Parameter::Origin(a), Parameter::Origin(b)) => *a == inherited_origins + *b,
                (Parameter::Type(a), Parameter::Type(b)) => {
                    *a == inherited_types + (*b - first_method_type)
                }
                _ => false,
            })
}

fn override_types(
    scope: &parameters::Scope,
    required: &ir::Signature,
    actual: &Parameters,
    owner: Owner,
) -> Vec<Ty> {
    let method_types = actual.order.iter().filter_map(|binder| match binder {
        Parameter::Type(index) => Some(Ty::Parameter(TypeParameter {
            owner,
            index: *index,
        })),
        Parameter::Origin(_) => None,
    });
    let associated_end = 1 + scope.associated_types.len();
    std::iter::once(scope.self_type.clone().expect("trait Self"))
        .chain(
            required.parameters.types[1..associated_end]
                .iter()
                .map(|name| {
                    scope.associated_types
                        [name.strip_prefix("Self.").expect("trait member parameter")]
                    .clone()
                }),
        )
        .chain(method_types)
        .collect()
}

fn check_override_size(
    required: &ir::Signature,
    contract: &Substitution<'_>,
    span: Span,
) -> Result<()> {
    let mut remaining = super::aliases::MAX_EXPANDED_NODES;
    for ty in required
        .params
        .iter()
        .map(|param| &param.ty)
        .chain(std::iter::once(&required.result))
        .chain(
            required
                .type_requirements
                .iter()
                .flat_map(TypeRequirement::terms),
        )
    {
        remaining -= contract
            .node_count(ty, remaining)
            .ok_or_else(|| super::aliases::size_limit(span))?;
    }
    Ok(())
}
