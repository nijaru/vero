//! Check declarations, not host instantiations. A requirement is either f64
//! itself or the capabilities of a type still abstract in the caller's scope.
use super::*;
use crate::checked::types::{MAX_STORAGE_DEPTH, find_matching_impl, substitution_fits};

type Caps = BTreeSet<Type>;

fn capabilities(p: &CheckedProgram, env: &GenericParams, ty: &Type, site: Span) -> Result<Caps> {
    let mut caps = Caps::new();
    let mut seen = BTreeSet::new();
    let mut work = vec![(ty.normalize(p, env), 0)];
    while let Some((t, depth)) = work.pop() {
        if depth > MAX_STORAGE_DEPTH || !substitution_fits([&t], &[]) {
            return Err(invalid(site, "capability type expansion is too large"));
        }
        if !seen.insert(t.clone()) {
            continue;
        }
        match t {
            // A projection is an atom, not a use of its base or trait arguments.
            Type::F64 | Type::Param(_) | Type::AssocProj { .. } => {
                caps.insert(t);
            }
            Type::Closure(shape) => {
                // The environment's substitutions are not stored values.
                work.extend(shape.fields.into_iter().map(|(_, t)| (t, depth + 1)));
                work.extend(
                    shape
                        .signature
                        .params
                        .into_iter()
                        .map(|(_, t)| (t, depth + 1)),
                );
                work.push((shape.signature.result, depth + 1));
            }
            _ => {
                // GPU descriptors store handles, not their element types.
                if let Some((_, args)) = p.gpu.descriptor(&t) {
                    work.extend(args.iter().map(|arg| (arg.clone(), depth + 1)));
                } else if matches!(t, Type::Struct(..) | Type::Enum(..)) {
                    work.extend(
                        t.nominal_components(p)
                            .iter()
                            .map(|f| (f.normalize(p, env), depth + 1)),
                    );
                } else {
                    t.any_child(|child| {
                        work.push((child.clone(), depth + 1));
                        false
                    });
                }
            }
        }
    }
    Ok(caps)
}

// The checked tree includes statements pruned from MIR. Collect default
// expressions the same way before constant folding discards intermediates.
#[derive(Clone, Default)]
pub(super) struct Facts {
    types: BTreeMap<Type, Span>,
    calls: Vec<(FnId, Vec<Type>, Span)>,
    methods: Vec<(TraitId, usize, Vec<Type>, Span)>,
}

impl walk::Visitor for Facts {
    fn place(&mut self, place: &mut CheckedPlace) {
        self.types.entry(place.ty.clone()).or_insert(place.span);
    }

    fn expression(&mut self, e: &mut CheckedExpr) {
        use CheckedExprKind as C;
        self.types.entry(e.ty.clone()).or_insert(e.span);
        let mut call = |id, args: &[Type]| self.calls.push((id, args.to_vec(), e.span));
        match &e.kind {
            C::Call(CallTarget::Function(id, args), _)
            | C::FunctionAddress(id, args)
            | C::WithProjection {
                accessor: id,
                type_args: args,
                ..
            } => call(*id, args),
            C::Call(
                CallTarget::TraitMethod {
                    trait_id,
                    method_index,
                    receiver_ty,
                    trait_args,
                    fn_args,
                },
                _,
            ) => {
                let args = std::iter::once(receiver_ty)
                    .chain(trait_args)
                    .chain(fn_args)
                    .cloned()
                    .collect();
                self.methods.push((*trait_id, *method_index, args, e.span));
            }
            C::Closure(_) => {
                if let Type::Closure(shape) = &e.ty {
                    call(shape.function, &shape.type_args);
                }
            }
            C::Call(CallTarget::Callable { callee, .. }, _) => {
                if let Type::Closure(shape) = &callee.ty {
                    call(shape.function, &shape.type_args);
                }
            }
            _ => (),
        }
    }
}

impl Facts {
    fn resolve_methods(&mut self, p: &CheckedProgram, env: &GenericParams) {
        for (id, index, args, site) in self.methods.drain(..) {
            let tr = &p.traits[id.0];
            let m = &tr.methods[index];
            if m.portable.is_some_and(|c| c.f64) {
                self.types.entry(Type::F64).or_insert(site);
            }
            for t in m.params.iter().map(|a| &a.ty).chain([&m.call_type()]) {
                self.types
                    .entry(t.substitute_and_normalize(p, env, &args))
                    .or_insert(site);
            }
            // Portable slots bound all witnesses. An unmarked slot instead
            // relies on the selected concrete implementation's contract.
            let (trait_args, method_args) = args[1..].split_at(tr.generics.params.len());
            if m.portable.is_none()
                && let Some((imp, mut sub)) = find_matching_impl(p, env, id, &args[0], trait_args)
            {
                if let Some((_, witness)) = p.impls[imp.0]
                    .methods
                    .iter()
                    .find(|(name, _)| *name == m.name)
                {
                    sub.extend_from_slice(method_args);
                    self.calls.push((*witness, sub, site));
                } else if let Some(default) = m.default_body {
                    self.calls.push((default, args, site));
                }
            }
        }
    }
}

// Callback preparation lives in the submitter's generic environment, not
// the callback declaration's. Keep the instantiated callable type with it.
#[derive(Clone)]
pub(super) struct Preparation {
    env: GenericParams,
    ty: Type,
    facts: Facts,
}

impl Preparation {
    pub(super) fn new(expr: &mut CheckedExpr, env: &GenericParams) -> Self {
        let mut facts = Facts::default();
        walk::walk_expr(expr, &mut facts);
        Self {
            env: env.clone(),
            ty: expr.ty.clone(),
            facts,
        }
    }
}

enum Boundary {
    Declared(Caps),
    Infer(FnId),
}

struct Scope<'a> {
    env: &'a GenericParams,
    boundary: Boundary,
}

impl Scope<'_> {
    fn require(
        &self,
        p: &CheckedProgram,
        ty: &Type,
        site: Span,
        pending: &mut Vec<(FnId, Type)>,
    ) -> Result<()> {
        for atom in capabilities(p, self.env, ty, site)? {
            match &self.boundary {
                Boundary::Infer(id) => pending.push((*id, atom)),
                Boundary::Declared(allowed)
                    if !allowed.contains(&Type::F64) && !allowed.contains(&atom) =>
                {
                    let name = atom.display_in(p, self.env);
                    return Err(invalid(
                        site,
                        format!(
                            "{name} requires capabilities outside the signature; declare additional f64 with `portable[f64] fn` or `kernel[gpu, f64] fn`"
                        ),
                    ));
                }
                _ => (),
            }
        }
        Ok(())
    }
}

fn signature(p: &CheckedProgram, id: FnId) -> Result<Caps> {
    let f = &p.functions[id.0];
    let mut caps = capabilities(p, &f.generics, &f.call_type(), f.span)?;
    for param in &f.params {
        caps.extend(capabilities(p, &f.generics, &param.ty, param.span)?);
    }
    if !p.gpu.additions(id).f64 || caps.contains(&Type::F64) {
        return Ok(caps);
    }
    // Header checking proves signature equality after substitution. Only an
    // addition not already supplied by the signature can widen a trait slot.
    if let Some(imp) = f.impl_trait {
        let tr = &p.traits[p.impls[imp.0].trait_ref.trait_id.0];
        if tr
            .methods
            .iter()
            .any(|m| m.name == f.name && m.portable.is_some_and(|c| !c.f64))
        {
            return Err(invalid(
                f.span,
                "implementation adds f64 beyond the portable trait method's ceiling",
            ));
        }
    }
    caps.insert(Type::F64);
    Ok(caps)
}

pub(super) fn check(
    p: &mut CheckedProgram,
    callbacks: &mut [compute::Callback],
    mut defaults: BTreeMap<FnId, Facts>,
) -> Result<()> {
    let roots: BTreeSet<_> = p
        .portable_functions
        .iter()
        .chain(p.gpu.kernels.keys())
        .copied()
        .chain(callbacks.iter().map(|c| c.function))
        .collect();
    let mut pending: Vec<_> = roots.iter().copied().collect();
    let mut scopes = Vec::new();
    for callback in callbacks {
        let prep = &mut callback.preparation;
        let mut allowed = capabilities(p, &prep.env, &prep.ty, callback.span)?;
        if p.gpu.additions(callback.function).f64 {
            allowed.insert(Type::F64);
        }
        let mut facts = std::mem::take(&mut prep.facts);
        facts.resolve_methods(p, &prep.env);
        pending.extend(facts.calls.iter().map(|c| c.0));
        scopes.push((
            Scope {
                env: &prep.env,
                boundary: Boundary::Declared(allowed),
            },
            facts,
        ));
    }
    let mut bodies = BTreeMap::new();
    while let Some(id) = pending.pop() {
        if bodies.contains_key(&id) || p.functions[id.0].is_builtin {
            continue;
        }
        let mut facts = defaults.remove(&id).unwrap_or_default();
        walk::walk_block(&mut p.functions[id.0].body, &mut facts);
        let f = &p.functions[id.0];
        facts.resolve_methods(p, &f.generics);
        for local in &f.locals {
            facts.types.entry(local.ty.clone()).or_insert(local.span);
        }
        pending.extend(facts.calls.iter().map(|c| c.0));
        bodies.insert(id, facts);
    }
    let mut requirements = Vec::new();
    for (id, facts) in bodies {
        let published = signature(p, id)?;
        requirements.extend(published.iter().cloned().map(|t| (id, t)));
        let boundary = if roots.contains(&id) {
            Boundary::Declared(published)
        } else {
            // These bodies are proof inputs even when the call was pruned from MIR.
            p.gpu.reachable_functions.insert(id);
            Boundary::Infer(id)
        };
        scopes.push((
            Scope {
                env: &p.functions[id.0].generics,
                boundary,
            },
            facts,
        ));
    }
    let mut callers = BTreeMap::<FnId, Vec<_>>::new();
    for (scope, facts) in &scopes {
        for (ty, site) in &facts.types {
            scope.require(p, ty, *site, &mut requirements)?;
        }
        for (target, args, site) in &facts.calls {
            callers
                .entry(*target)
                .or_default()
                .push((scope, args, *site));
        }
    }

    // Only undeclared helpers export inferred body requirements. At each
    // declaration boundary prove containment and stop; its callers depend on
    // the published ceiling alone, never a specialized body.
    let mut sent = BTreeSet::new();
    while let Some((target, atom)) = requirements.pop() {
        if !sent.insert((target, atom.clone())) {
            continue;
        }
        for &(scope, args, site) in callers.get(&target).into_iter().flatten() {
            if !substitution_fits([&atom], args) {
                return Err(invalid(site, "capability substitution is too large"));
            }
            scope.require(p, &atom.substitute(args), site, &mut requirements)?;
        }
    }
    Ok(())
}
