use super::{Names, parameters::Scope, types::Position};
use crate::{
    ast,
    ir::{
        CheckedProgram, Ty,
        origins::{Bounds, Owner},
        parameters::{Argument, Substitution, TypeRequirement},
    },
    source::{Diagnostic, Result, Span},
};
use std::cell::{Cell, RefCell};

pub(super) const MAX_EXPANDED_NODES: usize = 65_536;

pub(super) fn size_limit(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T010",
        "type alias expansion exceeds the compiler type-size limit",
    )
}

pub(super) struct Definition<'a> {
    pub module: usize,
    pub name: &'a str,
    pub ty: &'a ast::TypeExpr,
    pub bounds: &'a [ast::GenericBound],
    pub parameters: &'a [ast::TypeArg],
}

pub(super) struct Arguments {
    pub values: Vec<Argument>,
    pub retained: Vec<Ty>,
}

#[derive(Clone)]
pub(super) struct Expansion {
    pub ty: Ty,
    pub requirements: Bounds,
    pub type_requirements: Vec<TypeRequirement>,
    pub type_arguments: Vec<Ty>,
    pub pointer_wf: Vec<super::invocation::PointerWf>,
}

impl Expansion {
    pub fn freshen_pointers(
        &mut self,
        program: &CheckedProgram,
        aliases: &Aliases<'_>,
        span: Span,
    ) -> Result<()> {
        let mut replacements = Vec::new();
        for pending in &mut self.pointer_wf {
            pending.freshen(program, aliases, span, &mut replacements)?;
        }
        self.ty = super::invocation::replace(&self.ty, &replacements);
        for ty in &mut self.type_arguments {
            *ty = super::invocation::replace(ty, &replacements);
        }
        super::invocation::replace_requirements(&mut self.type_requirements, &replacements);
        Ok(())
    }

    pub fn instantiate(
        &self,
        program: &CheckedProgram,
        id: usize,
        arguments: Arguments,
        span: Span,
    ) -> Result<Self> {
        let substitution = Substitution::new(
            Owner::Alias(id),
            &program.alias_parameters[id],
            &arguments.values,
        );
        let mut remaining = MAX_EXPANDED_NODES;
        for ty in std::iter::once(&self.ty)
            .chain(&self.type_arguments)
            .chain(
                self.type_requirements
                    .iter()
                    .flat_map(TypeRequirement::terms),
            )
            .chain(
                self.pointer_wf
                    .iter()
                    .flat_map(super::invocation::PointerWf::terms),
            )
            .chain(&arguments.retained)
            .chain(
                arguments
                    .values
                    .iter()
                    .filter_map(|argument| match argument {
                        Argument::Type(ty) => Some(ty),
                        Argument::Origin(_) => None,
                    }),
            )
        {
            let nodes = substitution
                .node_count(ty, remaining)
                .ok_or_else(|| size_limit(span))?;
            remaining -= nodes;
        }
        let mut requirements = Bounds::default();
        for (longer, shorter) in self.requirements.iter() {
            requirements.require(substitution.origin(longer), substitution.origin(shorter));
        }
        let mut expansion = Self {
            ty: substitution.ty(&self.ty),
            type_arguments: self
                .type_arguments
                .iter()
                .map(|ty| substitution.ty(ty))
                .collect(),
            requirements,
            type_requirements: self
                .type_requirements
                .iter()
                .map(|required| required.substitute(&substitution))
                .collect(),
            pointer_wf: self.pointer_wf.clone(),
        };
        for pending in &mut expansion.pointer_wf {
            pending.instantiate(&substitution);
        }
        for ty in arguments
            .retained
            .into_iter()
            .chain(
                arguments
                    .values
                    .into_iter()
                    .filter_map(|argument| match argument {
                        Argument::Type(ty) => Some(ty),
                        Argument::Origin(_) => None,
                    }),
            )
        {
            if !expansion.type_arguments.contains(&ty) {
                expansion.type_arguments.push(ty);
            }
        }
        Ok(expansion)
    }
}

#[derive(Clone)]
enum State {
    Unresolved,
    Resolving,
    Resolved(Expansion),
}

// Only declaration templates retain alias parameters. Every use substitutes
// them away and checks its obligations before the canonical type is consumed.
pub(super) struct Aliases<'a> {
    definitions: Vec<Definition<'a>>,
    states: RefCell<Vec<State>>,
    next_pointer: Cell<usize>,
    pointer_ids: RefCell<std::collections::BTreeMap<(Owner, Span), usize>>,
}

impl<'a> Aliases<'a> {
    pub fn new(definitions: Vec<Definition<'a>>) -> Self {
        let states = RefCell::new(vec![State::Unresolved; definitions.len()]);
        Self {
            definitions,
            states,
            next_pointer: Cell::new(usize::MAX),
            pointer_ids: RefCell::new(Default::default()),
        }
    }

    // Alias uses need independent temporary invocation owners even when all
    // their distinguishing arguments disappear from the expanded signature.
    pub fn pointer_id(&self, owner: Owner, span: Span) -> Result<usize> {
        if let Some(id) = self.pointer_ids.borrow().get(&(owner, span)) {
            return Ok(*id);
        }
        let id = self.next_pointer.get();
        let next = id
            .checked_sub(1)
            .filter(|next| *next > MAX_EXPANDED_NODES)
            .ok_or_else(|| size_limit(span))?;
        self.next_pointer.set(next);
        self.pointer_ids.borrow_mut().insert((owner, span), id);
        Ok(id)
    }
}

impl Names<'_> {
    pub(super) fn alias_template(
        &self,
        program: &CheckedProgram,
        id: usize,
        span: Span,
    ) -> Result<Expansion> {
        match self.aliases.states.borrow()[id].clone() {
            State::Resolved(expansion) => return Ok(expansion),
            State::Resolving => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "recursive type alias expansion",
                ));
            }
            State::Unresolved => {}
        }
        self.aliases.states.borrow_mut()[id] = State::Resolving;
        let definition = &self.aliases.definitions[id];
        // A fresh declaration scope owns nested alias obligations; resolving
        // a template never changes the caller's origin/elision context.
        let (mut scope, _) = Scope::generic(Owner::Alias(id), definition.parameters)?;
        self.generic_bounds(program, definition.module, definition.bounds, &mut scope)?;
        let mut requirements = Bounds::default();
        let ty = self.type_in(
            program,
            definition.module,
            definition.ty,
            &mut scope,
            Position::Declaration,
        )?;
        for (longer, shorter) in scope.requirements.iter() {
            requirements.require(longer, shorter);
        }
        // Bound expanded size: a short alias DAG can otherwise allocate an
        // exponential tree, independently of alias-chain or nominal depth.
        let mut nodes = 0;
        let mut pending = std::iter::once(&ty)
            .chain(&scope.type_arguments)
            .chain(
                scope
                    .type_requirements
                    .iter()
                    .flat_map(TypeRequirement::terms),
            )
            .chain(
                scope
                    .pointer_wf
                    .iter()
                    .flat_map(super::invocation::PointerWf::terms),
            )
            .collect::<Vec<_>>();
        while let Some(node) = pending.pop() {
            nodes += 1;
            if nodes > MAX_EXPANDED_NODES {
                return Err(size_limit(span));
            }
            pending.extend(node.terms());
        }
        let expansion = Expansion {
            ty,
            requirements,
            type_requirements: scope.type_requirements,
            type_arguments: scope.type_arguments,
            pointer_wf: scope.pointer_wf,
        };
        self.aliases.states.borrow_mut()[id] = State::Resolved(expansion.clone());
        Ok(expansion)
    }

    pub(super) fn generic_bounds(
        &self,
        program: &CheckedProgram,
        module: usize,
        bounds: &[ast::GenericBound],
        scope: &mut Scope,
    ) -> Result<()> {
        self.generic_bounds_in(program, module, bounds, scope, None)
    }

    pub(super) fn generic_bounds_in(
        &self,
        program: &CheckedProgram,
        module: usize,
        bounds: &[ast::GenericBound],
        scope: &mut Scope,
        mut impl_guards: Option<&mut Vec<TypeRequirement>>,
    ) -> Result<()> {
        for bound in bounds {
            if let Some(access) = bound.callable_access {
                use crate::ir::loans::Access;
                let access = match access {
                    ast::CallableAccess::Shared => Access::Shared,
                    ast::CallableAccess::Exclusive => Access::Exclusive,
                };
                let kind = match access {
                    Access::Shared => "shared",
                    Access::Exclusive => "mutable",
                };
                let (ast::TypeArg::Type(subject), ast::TypeArg::Type(required)) =
                    (&bound.subject, &bound.requirement)
                else {
                    return Err(Diagnostic::new(
                        bound.subject.span(),
                        "T001",
                        format!("{kind} callable bounds require a type parameter"),
                    ));
                };
                let ty = self.type_in(program, module, subject, scope, Position::Declaration)?;
                if !scope.is_function_parameter(&ty) {
                    return Err(Diagnostic::new(
                        subject.span,
                        "T010",
                        format!(
                            "{kind} callable bounds currently require a function type parameter"
                        ),
                    ));
                }
                let ty_contract =
                    self.type_in(program, module, required, scope, Position::Declaration)?;
                let Ty::FunctionPointer(contract) = &ty_contract else {
                    unreachable!("callable bound syntax");
                };
                let supported = |ty: &Ty| {
                    ty.array_scalar()
                        || matches!(ty, Ty::ByteView(_) | Ty::TextView(_))
                        || matches!(ty, Ty::Reference { access: crate::ir::loans::Access::Shared, referent, .. }
                            if scope.is_function_parameter(referent)
                                || (!referent.has_parameters() && !program.contains_borrow(referent)))
                };
                let result = &contract.result;
                let supported_result = result.array_scalar()
                    || matches!(result, Ty::Result(ok, error)
                        if ok.array_scalar()
                            && !error.has_parameters()
                            && !error.has_variables()
                            && error.known_sized() == Some(true)
                            && !program.contains_borrow(error));
                if access == Access::Exclusive {
                    let scalar = super::traits::scalar_call_type;
                    if !scalar(&contract.result) || !contract.params.iter().all(scalar) {
                        return Err(Diagnostic::new(
                            required.span,
                            "T010",
                            "mutable callable bounds currently require scalar inputs and result",
                        ));
                    }
                } else if !supported_result || !contract.params.iter().all(supported) {
                    return Err(Diagnostic::new(
                        required.span,
                        "T010",
                        "shared callable bounds currently require shared or scalar inputs and scalar success with a closed error without loans",
                    ));
                }
                scope.require(TypeRequirement::Callable {
                    ty,
                    contract: Box::new(ty_contract),
                    access,
                });
                continue;
            }
            let shorter = match &bound.requirement {
                ast::TypeArg::Origin(origin) => Some(scope.named(origin)?),
                ast::TypeArg::ConstInteger(value) => {
                    return Err(Diagnostic::new(
                        value.span,
                        "T001",
                        "a requirement needs a type or origin, not an integer",
                    ));
                }
                ast::TypeArg::Type(ty) if matches!(&ty.kind, ast::TypeExprKind::Named { path, args } if (path == &["Copy"] || path == &["Sized"]) && args.is_none()) => {
                    None
                }
                ast::TypeArg::Type(ty) => {
                    if let ast::TypeExprKind::Named { path, args } = &ty.kind
                        && let Ok(super::Symbol::Trait(trait_id)) =
                            self.symbol(module, path, ty.span)
                    {
                        let ast::TypeArg::Type(subject) = &bound.subject else {
                            return Err(Diagnostic::new(
                                bound.subject.span(),
                                "T001",
                                "type requirements require a type, not an origin",
                            ));
                        };
                        let subject =
                            self.type_in(program, module, subject, scope, Position::Declaration)?;
                        let impl_guard =
                            impl_guards.is_some() && scope.is_implementation_parameter(&subject);
                        if args.is_some() || !(scope.is_function_parameter(&subject) || impl_guard)
                        {
                            return Err(Diagnostic::new(
                                ty.span,
                                "T010",
                                if impl_guards.is_some() {
                                    "an impl guard requires a type parameter and an unapplied trait"
                                } else {
                                    "only unapplied trait requirements on function type parameters are supported yet"
                                },
                            ));
                        }
                        let requirement = TypeRequirement::Trait {
                            ty: subject,
                            trait_id,
                        };
                        if let Some(guards) = &mut impl_guards {
                            guards.push(requirement.clone());
                        }
                        scope.require(requirement);
                        continue;
                    }
                    return Err(Diagnostic::new(
                        ty.span,
                        "T010",
                        "expected Copy, Sized, or a trait requirement",
                    ));
                }
            };
            match &bound.subject {
                ast::TypeArg::ConstInteger(value) => {
                    return Err(Diagnostic::new(
                        value.span,
                        "T001",
                        "a requirement subject needs a type or origin, not an integer",
                    ));
                }
                ast::TypeArg::Origin(longer) => {
                    let longer = scope.named(longer)?;
                    let shorter = shorter.ok_or_else(|| {
                        Diagnostic::new(
                            bound.subject.span(),
                            "T001",
                            "type requirements require a type, not an origin",
                        )
                    })?;
                    scope.requirements.require(longer, shorter);
                }
                ast::TypeArg::Type(ty) => {
                    let ty = self.type_in(program, module, ty, scope, Position::Declaration)?;
                    if let Some(shorter) = shorter {
                        scope.require_type_outlives(&ty, shorter);
                    } else if matches!(&bound.requirement, ast::TypeArg::Type(requirement)
                        if matches!(&requirement.kind, ast::TypeExprKind::Named { path, .. } if path == &["Sized"]))
                    {
                        let requirement = TypeRequirement::Sized(ty.clone());
                        if let Some(guards) = &mut impl_guards {
                            guards.push(requirement.clone());
                        }
                        scope.require(requirement);
                    } else {
                        scope.require(TypeRequirement::Copy(ty.clone()));
                    }
                    if !scope.type_arguments.contains(&ty) {
                        scope.type_arguments.push(ty);
                    }
                }
            }
        }

        Ok(())
    }

    pub(super) fn resolve_aliases(&self, program: &CheckedProgram) -> Result<()> {
        for (id, definition) in self.aliases.definitions.iter().enumerate() {
            let expansion = self.alias_template(program, id, definition.ty.span)?;
            if self.is_public(definition.module, definition.name) {
                self.public_type(program, &expansion.ty, definition.ty.span)?;
                for ty in &expansion.type_arguments {
                    self.public_type(program, ty, definition.ty.span)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn check_aliases(
        &self,
        program: &CheckedProgram,
    ) -> Result<Vec<super::interface::AliasHeader>> {
        let mut headers = Vec::with_capacity(self.aliases.definitions.len());
        for (id, definition) in self.aliases.definitions.iter().enumerate() {
            let expansion = self.alias_template(program, id, definition.ty.span)?;
            let mut bounds = expansion.requirements;
            let mut requirements = expansion.type_requirements;
            for ty in std::iter::once(&expansion.ty).chain(&expansion.type_arguments) {
                super::well_formed::requirements(program, ty, &mut bounds);
                requirements.extend(program.type_requirements(ty));
            }
            let pointers =
                super::invocation::finish(program, expansion.pointer_wf, &bounds, &requirements)?;
            super::parameters::validate_requirements(program, &requirements, definition.ty.span)?;
            let target = super::invocation::replace(&expansion.ty, &pointers);
            template_supported(program, &target, definition.ty.span, false)?;
            for argument in &expansion.type_arguments {
                let ty = super::invocation::replace(argument, &pointers);
                template_supported(program, &ty, definition.ty.span, false)?;
            }
            super::invocation::replace_requirements(&mut requirements, &pointers);
            headers.push(super::interface::AliasHeader {
                file: definition.module,
                target,
                bounds,
                requirements,
            });
        }
        Ok(headers)
    }
}

// Alias templates have no executable operations or loan DATA. Check their
// known structure without treating an unknown parameter as a borrow-free type.
// Each closed use still passes the ordinary supported-type checks.
pub(super) fn template_supported(
    program: &CheckedProgram,
    ty: &Ty,
    span: Span,
    element: bool,
) -> Result<()> {
    let context = super::types::MemberContext::default();
    let context = if element { context.element() } else { context };
    template_visit(program, ty, span, context, &mut Default::default())
}

fn template_visit(
    program: &CheckedProgram,
    ty: &Ty,
    span: Span,
    context: super::types::MemberContext,
    seen: &mut std::collections::BTreeSet<(Ty, super::types::MemberContext)>,
) -> Result<()> {
    if !seen.insert((ty.clone(), context)) {
        return Ok(());
    }
    match ty {
        Ty::Parameter(_) | Ty::TypeVariable(_) | Ty::NumericVariable(_) => Ok(()),
        Ty::Reference {
            access, referent, ..
        } => template_visit(
            program,
            referent,
            span,
            context.referent(*access, span)?,
            seen,
        ),
        Ty::List(item) | Ty::Slice(item) => {
            template_visit(program, item, span, context.element(), seen)
        }
        Ty::Tuple(items) => {
            for item in items {
                template_visit(program, item, span, context, seen)?;
            }
            Ok(())
        }
        Ty::Result(ok, error) => {
            template_visit(program, ok, span, context, seen)?;
            template_visit(program, error, span, context, seen)
        }
        Ty::Record(id, _) if ty.is_open() => {
            for field in 0..program.records[*id].fields.len() {
                template_visit(program, &program.field_type(ty, field), span, context, seen)?;
            }
            Ok(())
        }
        Ty::Enum(id, _) if ty.is_open() => {
            for variant in 0..program.enums[*id].variants.len() {
                if let Some(payload) = program.variant_type(ty, variant) {
                    template_visit(program, &payload, span, context, seen)?;
                }
            }
            Ok(())
        }
        _ => super::types::supported_context(program, ty, span, context),
    }
}
