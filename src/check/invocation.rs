//! Pointer interfaces are elaborated in a private frame, then closed only after
//! their owner's input facts and final nominal properties are available.
#[cfg(test)]
mod tests;

use super::{
    Names,
    parameters::{self, Scope},
    types::Position,
    well_formed,
};
use crate::{
    ast,
    ir::{
        CheckedProgram, Param, PointerContract, Ty,
        origins::{Bounds, Origin, Owner},
        parameters::{Argument, Substitution, TypeRequirement},
    },
    source::{Diagnostic, Result, Span},
};

#[derive(Default)]
pub(super) struct Residual {
    pub bounds: Bounds,
    pub types: Vec<TypeRequirement>,
}

#[derive(Clone)]
pub(super) struct PointerWf {
    pub span: Span,
    pub invocation_owner: Owner,
    pub domain_bounds: Bounds,
    pub domain_type_requirements: Vec<TypeRequirement>,
    pub input_validation_terms: Vec<Ty>,
    pub output_bounds: Bounds,
    pub output_type_requirements: Vec<TypeRequirement>,
    pub output_validation_terms: Vec<Ty>,
    template: Ty,
    output_origins: std::collections::BTreeMap<Origin, Span>,
    nested: Vec<PointerWf>,
}

impl PointerWf {
    pub fn terms(&self) -> impl Iterator<Item = &Ty> {
        std::iter::once(&self.template)
            .chain(&self.input_validation_terms)
            .chain(&self.output_validation_terms)
            .chain(
                self.domain_type_requirements
                    .iter()
                    .map(TypeRequirement::ty),
            )
            .chain(
                self.output_type_requirements
                    .iter()
                    .map(TypeRequirement::ty),
            )
            .chain(self.nested.iter().flat_map(Self::terms_flat))
    }

    fn terms_flat(&self) -> Vec<&Ty> {
        self.terms().collect()
    }

    pub fn substitute(&mut self, origins: &impl Fn(Origin) -> Origin, types: &impl Fn(&Ty) -> Ty) {
        self.template = types(&self.template);
        for ty in self
            .input_validation_terms
            .iter_mut()
            .chain(&mut self.output_validation_terms)
        {
            *ty = types(ty);
        }
        for bounds in [&mut self.domain_bounds, &mut self.output_bounds] {
            let previous = std::mem::take(bounds);
            for (longer, shorter) in previous.iter() {
                bounds.require(origins(longer), origins(shorter));
            }
        }
        for required in self
            .domain_type_requirements
            .iter_mut()
            .chain(&mut self.output_type_requirements)
        {
            *required = match required {
                TypeRequirement::Copy(ty) => TypeRequirement::Copy(types(ty)),
                TypeRequirement::Sized(ty) => TypeRequirement::Sized(types(ty)),
                TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                    ty: types(ty),
                    origin: origins(*origin),
                },
            };
        }
        self.output_origins = std::mem::take(&mut self.output_origins)
            .into_iter()
            .map(|(origin, span)| (origins(origin), span))
            .collect();
        for nested in &mut self.nested {
            nested.substitute(origins, types);
        }
    }

    pub fn freshen(
        &mut self,
        program: &CheckedProgram,
        aliases: &super::aliases::Aliases<'_>,
        span: Span,
        replacements: &mut Vec<(Ty, Ty)>,
    ) -> Result<()> {
        let previous = self.template.clone();
        let previous_owner = self.invocation_owner;
        let id = aliases.pointer_id(previous_owner, span)?;
        let owner = Owner::Invocation(Span {
            source: usize::MAX,
            start: id,
            end: id,
        });
        let reparent = |origin: Origin| origin.reparent(previous_owner, owner);
        self.substitute(&reparent, &|ty| ty.substitute(&reparent));
        self.invocation_owner = owner;
        for nested in &mut self.nested {
            nested.freshen(program, aliases, span, replacements)?;
        }
        // Rewrite all retained terms as well as the expanded signature. Erased
        // arguments can contain an independently scoped pointer themselves.
        let nested = std::mem::take(&mut self.nested);
        self.substitute(&|origin| origin, &|ty| replace(ty, replacements));
        self.nested = nested;
        self.refresh_sized(program);
        replacements.push((previous, self.template.clone()));
        Ok(())
    }

    fn interface_sized(&self, program: &CheckedProgram) -> Vec<TypeRequirement> {
        let Ty::FunctionPointer(template) = &self.template else {
            unreachable!("pending pointer")
        };
        let mut required = vec![];
        for ty in template
            .params
            .iter()
            .chain(std::iter::once(&template.result))
        {
            required.extend(program.value_requirements(ty));
        }
        for ty in self
            .input_validation_terms
            .iter()
            .chain(&self.output_validation_terms)
        {
            required.extend(program.type_requirements(ty));
        }
        required.extend(self.output_type_requirements.iter().cloned());
        required.retain(|required| matches!(required, TypeRequirement::Sized(_)));
        required
    }

    fn refresh_sized(&mut self, program: &CheckedProgram) {
        // Alias templates may predate final nominal requirements. Refresh the
        // published pending type as well as its eventual invocation domain.
        for required in self.interface_sized(program) {
            if !self.domain_type_requirements.contains(&required) {
                self.domain_type_requirements.push(required);
            }
        }
        let Ty::FunctionPointer(template) = &mut self.template else {
            unreachable!("pending pointer")
        };
        template.type_requirements = self.domain_type_requirements.clone();
    }

    fn inventory<'a>(&'a self, records: &mut Vec<&'a Self>) {
        records.push(self);
        for nested in &self.nested {
            nested.inventory(records);
        }
    }

    pub fn instantiate(&mut self, substitution: &Substitution<'_>) {
        self.substitute(&|origin| substitution.origin(origin), &|ty| {
            substitution.ty(ty)
        });
    }

    fn finish(
        &self,
        program: &CheckedProgram,
        registry: &[&Self],
        enclosing_bounds: &Bounds,
        enclosing_types: &[TypeRequirement],
        residual: &mut Option<Residual>,
    ) -> Result<Ty> {
        let Ty::FunctionPointer(template) = &self.template else {
            unreachable!("pending pointer")
        };
        let mut domain = self.domain_bounds.clone();
        let mut typed = self.domain_type_requirements.clone();
        for ty in &template.params {
            well_formed::requirements(program, ty, &mut domain);
            typed.extend(program.type_requirements(ty));
        }
        for ty in &self.input_validation_terms {
            well_formed::requirements(program, ty, &mut domain);
            typed.extend(program.type_requirements(ty));
        }
        typed.extend(self.interface_sized(program));
        let mut scope = Scope::declaration(self.invocation_owner, &[])?;
        for required in parameters::expand_requirements(program, &typed) {
            scope.require(required);
        }
        merge(&mut domain, &scope.requirements);
        let mut domain_types = scope.type_requirements;
        let mut bounds = enclosing_bounds.clone();
        merge(&mut bounds, &domain);
        let mut assumptions = enclosing_types.to_vec();
        assumptions.extend(domain_types.clone());
        parameters::validate_requirements(program, &domain_types, self.span)?;

        let mut output_scope = Scope::declaration(self.invocation_owner, &[])?;
        output_scope.output_origins = self.output_origins.clone();
        output_scope.requirements = self.output_bounds.clone();
        output_scope.type_requirements = self.output_type_requirements.clone();
        output_scope.type_arguments = self.output_validation_terms.clone();
        output_scope.pointer_wf = self.nested.clone();
        let params = template
            .params
            .iter()
            .cloned()
            .map(|ty| Param {
                name: String::new(),
                mutable: false,
                ty,
            })
            .collect::<Vec<_>>();
        let output = super::headers::elision::resolve(
            template.result.clone(),
            &params,
            &bounds,
            &mut output_scope,
        )?;
        let mut nested_registry = Vec::new();
        for nested in &output_scope.pointer_wf {
            nested.inventory(&mut nested_registry);
        }
        nested_registry.extend_from_slice(registry);
        let mut replacements = Vec::new();
        for nested in &output_scope.pointer_wf {
            let closed =
                nested.finish(program, &nested_registry, &bounds, &assumptions, residual)?;
            replacements.push((nested.template.clone(), closed));
        }
        // An alias type argument may have inserted another pending pointer
        // underneath this frame. Close it in place, without cloning its record
        // into every alias occurrence or rebinding an already closed pointer.
        for ty in template
            .params
            .iter()
            .chain(std::iter::once(&output))
            .chain(&self.input_validation_terms)
            .chain(&output_scope.type_arguments)
        {
            close_inserted(
                program,
                ty,
                &nested_registry,
                &bounds,
                &assumptions,
                &mut replacements,
                residual,
            )?;
        }
        let params = template
            .params
            .iter()
            .map(|ty| replace(ty, &replacements))
            .collect();
        let output = replace(&output, &replacements);
        replace_requirements(&mut domain_types, &replacements);
        let mut required_bounds = output_scope.requirements;
        let mut goals = output_scope.type_requirements;
        for ty in std::iter::once(&output).chain(&output_scope.type_arguments) {
            well_formed::requirements(program, ty, &mut required_bounds);
            goals.extend(program.type_requirements(ty));
        }
        for (longer, shorter) in required_bounds.iter() {
            if !bounds.outlives(longer, shorter) {
                if let Some(residual) = residual.as_mut()
                    && free_origin(longer)
                    && free_origin(shorter)
                {
                    residual.bounds.require(longer, shorter);
                } else {
                    return Err(Diagnostic::new(
                        self.span,
                        "B003",
                        "output well-formedness requires an origin outlives bound",
                    ));
                }
            }
        }
        for required in parameters::expand_requirements(program, &goals) {
            if parameters::requirement_holds(program, &required, &assumptions, &bounds) {
                continue;
            }
            if let Some(residual) = residual.as_mut()
                && let TypeRequirement::Outlives { ty, origin } = &required
                && free_origin(*origin)
                && free_type(ty)
            {
                residual.types.push(required);
            } else {
                parameters::prove_requirements(
                    program,
                    &[required],
                    &assumptions,
                    &bounds,
                    self.span,
                )?;
            }
        }
        let contract = PointerContract::bind(
            self.invocation_owner,
            template.origin_count,
            domain,
            domain_types,
            params,
            output,
        );
        Ok(Ty::FunctionPointer(Box::new(contract)))
    }
}

pub(super) fn finish(
    program: &CheckedProgram,
    pending: Vec<PointerWf>,
    bounds: &Bounds,
    assumptions: &[TypeRequirement],
) -> Result<Vec<(Ty, Ty)>> {
    let mut registry = Vec::new();
    for pending in &pending {
        pending.inventory(&mut registry);
    }
    finish_records(program, &pending, &registry, bounds, assumptions, &mut None)
}

pub(super) fn finish_local(
    program: &CheckedProgram,
    pending: Vec<PointerWf>,
    bounds: &Bounds,
    assumptions: &[TypeRequirement],
) -> Result<(Vec<(Ty, Ty)>, Residual)> {
    let mut registry = Vec::new();
    for pending in &pending {
        pending.inventory(&mut registry);
    }
    let mut residual = Some(Residual::default());
    let replacements = finish_records(
        program,
        &pending,
        &registry,
        bounds,
        assumptions,
        &mut residual,
    )?;
    Ok((
        replacements,
        residual.expect("local closure retains residual obligations"),
    ))
}

fn finish_records(
    program: &CheckedProgram,
    pending: &[PointerWf],
    registry: &[&PointerWf],
    bounds: &Bounds,
    assumptions: &[TypeRequirement],
    residual: &mut Option<Residual>,
) -> Result<Vec<(Ty, Ty)>> {
    pending
        .iter()
        .map(|pending| {
            Ok((
                pending.template.clone(),
                pending.finish(program, registry, bounds, assumptions, residual)?,
            ))
        })
        .collect()
}

fn identity_edge(longer: Origin, shorter: Origin) -> bool {
    longer == shorter
        && matches!(
            longer,
            Origin::Parameter {
                owner: Owner::Invocation(_),
                index: usize::MAX
            }
        )
}

fn free_origin(origin: Origin) -> bool {
    !matches!(
        origin,
        Origin::Parameter {
            owner: Owner::Invocation(_),
            ..
        } | Origin::Bound { .. }
    )
}

fn free_type(ty: &Ty) -> bool {
    let free = std::cell::Cell::new(true);
    let _ = ty.substitute(&|origin| {
        if !free_origin(origin) {
            free.set(false);
        }
        origin
    });
    free.get()
}

pub(super) fn pending(ty: &Ty) -> bool {
    matches!(ty, Ty::FunctionPointer(contract) if contract.bounds.iter().any(|(a, b)| identity_edge(a, b)))
}

fn same_template(left: &Ty, right: &Ty) -> bool {
    fn identity(ty: &Ty) -> Option<Origin> {
        let Ty::FunctionPointer(contract) = ty else {
            return None;
        };
        contract
            .bounds
            .iter()
            .find_map(|(longer, shorter)| identity_edge(longer, shorter).then_some(longer))
    }
    identity(left).is_some_and(|id| Some(id) == identity(right))
}

fn close_inserted(
    program: &CheckedProgram,
    ty: &Ty,
    registry: &[&PointerWf],
    bounds: &Bounds,
    assumptions: &[TypeRequirement],
    replacements: &mut Vec<(Ty, Ty)>,
    residual: &mut Option<Residual>,
) -> Result<()> {
    if replacements.iter().any(|(raw, _)| same_template(raw, ty)) {
        return Ok(());
    }
    if let Some(record) = registry
        .iter()
        .find(|record| same_template(&record.template, ty))
    {
        replacements.push((
            record.template.clone(),
            record.finish(program, registry, bounds, assumptions, residual)?,
        ));
        return Ok(());
    }
    for ty in ty.terms() {
        close_inserted(
            program,
            ty,
            registry,
            bounds,
            assumptions,
            replacements,
            residual,
        )?;
    }
    Ok(())
}

// Pending interfaces contain rigid temporary owners, never canonical Bound
// references. Replace children before binding the parent exactly once.
pub(super) fn replace_requirements(
    requirements: &mut [TypeRequirement],
    replacements: &[(Ty, Ty)],
) {
    for required in requirements {
        *required = match required {
            TypeRequirement::Copy(ty) => TypeRequirement::Copy(replace(ty, replacements)),
            TypeRequirement::Sized(ty) => TypeRequirement::Sized(replace(ty, replacements)),
            TypeRequirement::Outlives { ty, origin } => TypeRequirement::Outlives {
                ty: replace(ty, replacements),
                origin: *origin,
            },
        };
    }
}

pub(super) fn replace(ty: &Ty, replacements: &[(Ty, Ty)]) -> Ty {
    if let Some((_, closed)) = replacements.iter().find(|(raw, _)| same_template(raw, ty)) {
        return closed.clone();
    }
    match ty {
        Ty::FunctionPointer(contract) => {
            let mut contract = *contract.clone();
            contract.params = contract
                .params
                .iter()
                .map(|ty| replace(ty, replacements))
                .collect();
            contract.result = replace(&contract.result, replacements);
            replace_requirements(&mut contract.type_requirements, replacements);
            Ty::FunctionPointer(Box::new(contract))
        }
        Ty::Record(id, arguments) | Ty::Enum(id, arguments) => {
            let arguments = arguments
                .iter()
                .map(|argument| match argument {
                    Argument::Type(ty) => Argument::Type(replace(ty, replacements)),
                    other => other.clone(),
                })
                .collect();
            if matches!(ty, Ty::Record(..)) {
                Ty::Record(*id, arguments)
            } else {
                Ty::Enum(*id, arguments)
            }
        }
        Ty::Reference {
            origin,
            access,
            referent,
        } => Ty::Reference {
            origin: *origin,
            access: *access,
            referent: Box::new(replace(referent, replacements)),
        },
        Ty::Tuple(items) => Ty::Tuple(
            items
                .iter()
                .map(|item| replace(item, replacements))
                .collect(),
        ),
        Ty::List(item) => Ty::List(Box::new(replace(item, replacements))),
        Ty::Slice(item) => Ty::Slice(Box::new(replace(item, replacements))),
        Ty::Result(ok, error) => Ty::Result(
            Box::new(replace(ok, replacements)),
            Box::new(replace(error, replacements)),
        ),
        other => other.clone(),
    }
}

impl Names<'_> {
    pub(super) fn pointer_type(
        &self,
        program: &CheckedProgram,
        module: usize,
        syntax: &ast::TypeExpr,
        outer: &mut Scope,
        position: Position,
    ) -> Result<Ty> {
        let ast::TypeExprKind::FunctionPointer {
            invocation,
            params,
            result,
        } = &syntax.kind
        else {
            unreachable!("pointer type syntax")
        };
        let owner = Owner::Invocation(syntax.span);
        let mut scope = outer.invocation(
            syntax.span,
            invocation
                .as_ref()
                .map_or(&[], |invocation| invocation.origins.as_slice()),
            position,
        )?;
        if let Some(invocation) = invocation {
            self.generic_bounds(program, module, &invocation.bounds, &mut scope)?;
        }
        let mut inputs = Vec::new();
        for param in params {
            inputs.push(self.type_in(program, module, param, &mut scope, Position::Input)?);
        }
        let domain_bounds = std::mem::take(&mut scope.requirements);
        let domain_type_requirements = std::mem::take(&mut scope.type_requirements);
        let input_validation_terms = std::mem::take(&mut scope.type_arguments);
        let input_origins = scope.labels.len();
        let output = self.type_in(program, module, result, &mut scope, Position::Output)?;
        let template = Ty::FunctionPointer(Box::new(PointerContract {
            origin_count: input_origins,
            bounds: {
                // A checker-only identity, not a validity premise. Transparent
                // aliases can erase every distinguishing signature term. The
                // reflexive edge keeps their pending records distinct and is
                // discarded (not bound) when the canonical contract is built.
                let mut identity = domain_bounds.clone();
                let marker = Origin::Parameter {
                    owner,
                    index: usize::MAX,
                };
                identity.require(marker, marker);
                identity
            },
            type_requirements: domain_type_requirements.clone(),
            params: inputs,
            result: output,
        }));
        let mut pending = PointerWf {
            span: syntax.span,
            invocation_owner: owner,
            domain_bounds,
            domain_type_requirements,
            input_validation_terms,
            output_bounds: scope.requirements,
            output_type_requirements: scope.type_requirements,
            output_validation_terms: scope.type_arguments,
            output_origins: scope.output_origins,
            template,
            nested: scope.pointer_wf,
        };
        pending.refresh_sized(program);
        let template = pending.template.clone();
        outer.pointer_wf.push(pending);
        Ok(template)
    }
}

fn merge(destination: &mut Bounds, source: &Bounds) {
    for (longer, shorter) in source.iter() {
        destination.require(longer, shorter);
    }
}
