//! Validate operation names after the complete method registry is available.
//! This is header resolution only: no body or hidden opaque witness is used.
use super::*;

struct Operation {
    id: LendingOperation,
    result: Type,
    inputs: Vec<String>,
}

fn operation(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
    path: &[String],
    span: Span,
) -> Result<Operation> {
    let name = &path[0];
    let ty = ty.normalize(program, env);
    let mut candidates = Vec::new();
    // An impl's binders can be reordered or nested in its receiver. An
    // operation path supplies no extra arguments to solve the rest.
    let impl_args = |imp: &CheckedImpl| -> Result<Option<Vec<Type>>> {
        let mut slots = vec![None; imp.generics.params.len()];
        if !types::unify_pattern(program, env, &imp.target_ty, &ty, &mut slots) {
            return Ok(None);
        }
        let args = slots
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| invalid(span, format!("ambiguous lending operation {name}")))?;
        Ok(Some(args))
    };
    if let Type::Struct(owner, args) = &ty {
        for (index, f) in program.functions.iter().enumerate().filter(|(_, f)| {
            f.name == *name
                && f.params.first().is_some_and(|p| {
                    p.name == "self" && matches!(&p.ty,Type::Struct(id,_) if id==owner)
                })
        }) {
            let result = f.result_header_err.as_ref().map_or_else(
                || f.return_ty.clone(),
                |e| Type::result(f.return_ty.clone(), e.clone()),
            );
            let subst;
            let args = if let Some(id) = f.impl_trait {
                let Some(bindings) = impl_args(&program.impls[id.0])? else {
                    continue;
                };
                subst = bindings;
                &subst
            } else {
                args
            };
            let mut id = LendingOperation::function(program, FnId(index));
            id.map_types(&mut |t| t.substitute_and_normalize(program, env, args));
            candidates.push(Operation {
                id,
                result: result.substitute(args),
                inputs: f.params.iter().skip(1).map(|p| p.name.clone()).collect(),
            });
        }
    }
    if let Type::Param(i) = &ty
        && name == "call"
        && let Some((names, sig)) = env.params.get(*i).and_then(|p| p.callable.as_ref())
    {
        candidates.push(Operation {
            id: LendingOperation::Invocation,
            result: sig.result.clone(),
            inputs: names.clone(),
        });
    }
    let mut bounds = types::collect_bound_traits(program, env, &ty);
    // Inherited methods have a generic Self receiver and therefore do not
    // appear in the concrete function scan above.
    if let Type::Struct(owner, _) = &ty {
        for imp in &program.impls {
            if matches!(&imp.target_ty, Type::Struct(id, _) if id == owner)
                && !imp.methods.iter().any(|(n, _)| n == name)
                && program.traits[imp.trait_ref.trait_id.0]
                    .methods
                    .iter()
                    .any(|m| m.name == *name && m.default_body.is_some())
                && let Some(args) = impl_args(imp)?
            {
                bounds.push(imp.trait_ref.substitute_and_normalize(program, env, &args));
            }
        }
    }
    if let Type::Dyn(interface) = &ty {
        bounds.push(interface.primary.clone());
    }
    for tr in bounds {
        let mut sub = vec![ty.clone()];
        sub.extend_from_slice(&tr.args);
        for (index, method) in program.traits[tr.trait_id.0].methods.iter().enumerate() {
            if method.name != *name || method.params.first().is_none_or(|p| p.name != "self") {
                continue;
            }
            let result = method.result_header_err.as_ref().map_or_else(
                || method.return_ty.clone(),
                |e| Type::result(method.return_ty.clone(), e.clone()),
            );
            candidates.push(Operation {
                id: LendingOperation::Method(tr.clone(), index),
                result: result.substitute(&sub),
                inputs: method
                    .params
                    .iter()
                    .skip(1)
                    .map(|p| p.name.clone())
                    .collect(),
            });
        }
    }
    if candidates.len() != 1 {
        return Err(invalid(
            span,
            format!("unknown or ambiguous lending operation {name}"),
        ));
    }
    let mut op = candidates.pop().unwrap();
    for segment in &path[1..] {
        op.result = match (op.result.normalize(program, env), segment.as_str()) {
            (Type::Option(t), "Some") => *t,
            (Type::Result { ok, .. }, "Ok") => *ok,
            (Type::Result { err, .. }, "Err") => *err,
            _ => {
                return Err(invalid(
                    span,
                    format!("invalid payload path {}", path.join(".")),
                ));
            }
        };
    }
    Ok(op)
}

fn source(
    program: &CheckedProgram,
    env: &GenericParams,
    params: &[&Type],
    s: &mut DependencySource,
    span: Span,
) -> Result<()> {
    if s.operation.is_empty() {
        return Ok(());
    }
    let op = operation(program, env, params[s.param], &s.operation, span)?;
    // Methods reserve slot zero for self; callable inputs start at zero.
    let offset = usize::from(op.id != LendingOperation::Invocation);
    s.resolved = Some(op.id);
    for input in &mut s.bindings {
        input.param_index = offset
            + op.inputs
                .iter()
                .position(|n| n == &input.name)
                .ok_or_else(|| invalid(span, format!("unknown operation input {}", input.name)))?;
        for term in &mut input.terms {
            source(program, env, params, term, span)?;
        }
    }
    if op.inputs.len() != s.bindings.len() {
        return Err(invalid(
            span,
            "operation projection requires named input substitutions",
        ));
    }
    Ok(())
}

// Forwarding an unchanged sum preserves its alternatives. Expand only
// the known wrapper prefix, leaving generic payloads symbolic.
fn alternatives(ty: &Type) -> Vec<Vec<VariantId>> {
    fn nested(tag: VariantId, ty: &Type) -> Vec<Vec<VariantId>> {
        alternatives(ty)
            .into_iter()
            .map(|mut path| {
                path.insert(0, tag);
                path
            })
            .collect()
    }
    match ty {
        Type::Option(t) => nested(VariantId::Some, t),
        Type::Result { ok, err } => nested(VariantId::Ok, ok)
            .into_iter()
            .chain(nested(VariantId::Err, err))
            .collect(),
        _ => vec![vec![]],
    }
}

// A maximum on a sum applies independently to each payload. Keep these
// coordinates on the transfer, so refining one leaf cannot mask its siblings.
pub(in crate::checked) fn receiver_sources(
    params: &[CheckedParam],
    result: &Type,
    sources: &mut Vec<DependencySource>,
) {
    if params.first().is_none_or(|p| p.name != "self") {
        return;
    }
    let paths = alternatives(result);
    if paths == [Vec::<VariantId>::new()] {
        return;
    }
    for source in std::mem::take(sources) {
        if source.param != 0 {
            sources.push(source);
            continue;
        }
        for path in &paths {
            let component = path
                .iter()
                .flat_map(|&tag| [LoanProjection::Variant(tag), LoanProjection::Field(0)])
                .collect::<Vec<_>>();
            if component.starts_with(&source.component) {
                sources.push(DependencySource {
                    component,
                    ..source.clone()
                });
            } else if source.component.starts_with(&component) {
                sources.push(source.clone());
            }
        }
    }
}

fn resolve(
    program: &CheckedProgram,
    env: &GenericParams,
    params: &[&Type],
    result: &Type,
    contract: &LendingContract,
) -> Result<LendingContract> {
    let mut resolved = LendingContract::default();
    for (&input, bounds) in &contract.0 {
        let ty = input.map_or(result, |i| params[i]);
        let mut parts = vec![];
        for b in bounds {
            let op = operation(program, env, ty, &b.path, b.span)?;
            let mut b = b.clone();
            b.operation = Some(op.id);
            for s in &mut b.sources {
                source(program, env, params, s, b.span)?;
            }
            for suffix in alternatives(&op.result) {
                let mut part = b.clone();
                let names = suffix
                    .iter()
                    .map(|tag| format!("{tag:?}"))
                    .collect::<Vec<_>>();
                part.path.extend(names.clone());
                for s in &mut part.sources {
                    if !s.operation.is_empty()
                        && operation(program, env, params[s.param], &s.operation, b.span)?.result
                            == op.result
                    {
                        s.operation.extend(names.clone());
                    }
                }
                if parts
                    .iter()
                    .any(|p: &LendingBound| p.path == part.path && p.growth == part.growth)
                {
                    return Err(invalid(b.span, "overlapping lending bounds"));
                }
                parts.push(part);
            }
        }
        resolved.0.insert(input, parts);
    }
    Ok(resolved)
}

fn resolve_sources(
    program: &CheckedProgram,
    env: &GenericParams,
    params: &[&Type],
    result: &Type,
    span: Span,
    sources: &mut Vec<DependencySource>,
) -> Result<()> {
    for mut s in std::mem::take(sources) {
        source(program, env, params, &mut s, span)?;
        if s.operation.len() != 1
            || !s.component.is_empty()
            || operation(program, env, params[s.param], &s.operation, span)?.result != *result
        {
            sources.push(s);
            continue;
        }
        for suffix in alternatives(result) {
            let mut part = s.clone();
            for tag in suffix {
                part.component
                    .extend([LoanProjection::Variant(tag), LoanProjection::Field(0)]);
                part.operation.push(format!("{tag:?}"));
            }
            sources.push(part);
        }
    }
    Ok(())
}

fn validate_inputs(
    program: &CheckedProgram,
    env: &GenericParams,
    params: &mut [CheckedParam],
) -> Result<()> {
    for p in params.iter_mut() {
        validate_type(program, env, &mut p.ty, p.span)?;
    }
    if params
        .iter()
        .any(|p| p.writeback_sources().any(|s| !s.operation.is_empty()))
    {
        let types = params.iter().map(|p| p.ty.clone()).collect::<Vec<_>>();
        let refs = types.iter().collect::<Vec<_>>();
        for p in params {
            for s in p
                .writeback_from
                .iter_mut()
                .chain(p.regions.iter_mut().flat_map(|g| &mut g.writeback_from))
            {
                source(program, env, &refs, s, p.span)?;
            }
        }
    }
    Ok(())
}

pub(super) fn callable(
    program: &CheckedProgram,
    env: &GenericParams,
    sig: &mut CallableSignature,
    span: Span,
) -> Result<()> {
    for (_, ty) in &mut sig.params {
        validate_type(program, env, ty, span)?;
    }
    validate_type(program, env, &mut sig.result, span)?;
    let params = sig.params.iter().map(|p| &p.1).collect::<Vec<_>>();
    resolve_sources(
        program,
        env,
        &params,
        &sig.result,
        span,
        &mut sig.effects.from,
    )?;
    for s in sig.effects.writes.values_mut().flatten() {
        source(program, env, &params, s, span)?;
    }
    sig.effects.lending = resolve(program, env, &params, &sig.result, &sig.effects.lending)?;
    Ok(())
}

fn validate_type(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &mut Type,
    span: Span,
) -> Result<()> {
    match ty {
        Type::Callable(sig) | Type::FnPointer(sig) => {
            callable(program, env, sig, span)?;
        }
        _ => {
            let mut error = Ok(());
            *ty = ty.map_children(|nested| {
                let mut child = nested.clone();
                if error.is_ok() {
                    error = validate_type(program, env, &mut child, span);
                }
                child
            });
            error?;
        }
    }
    Ok(())
}

fn validate_fields(
    program: &CheckedProgram,
    env: &GenericParams,
    fields: &mut [CheckedField],
) -> Result<()> {
    for f in fields {
        validate_type(program, env, &mut f.ty, f.span)?;
    }
    Ok(())
}

pub(super) fn validate(checker: &mut Checker<'_>) -> Result<()> {
    // These signatures were collected before the method registry existed.
    // Resolve stored copies too, even when no body reads the field or alias.
    let program = &mut checker.checked;
    for id in program.aliases.keys().copied().collect::<Vec<_>>() {
        let alias = &program.aliases[&id];
        let mut target = alias.target.clone();
        validate_type(program, &alias.generics, &mut target, alias.span)?;
        program.aliases.get_mut(&id).unwrap().target = target;
    }
    for i in 0..program.structs.len() {
        let item = &program.structs[i];
        let mut fields = item.fields.clone();
        validate_fields(program, &item.generics, &mut fields)?;
        program.structs[i].fields = fields;
    }
    for i in 0..program.enums.len() {
        let item = &program.enums[i];
        let mut variants = item.variants.clone();
        for variant in &mut variants {
            match &mut variant.payload {
                VariantPayload::Unit => (),
                VariantPayload::Tuple(types) => {
                    for ty in types {
                        validate_type(program, &item.generics, ty, variant.span)?;
                    }
                }
                VariantPayload::Record(fs) => validate_fields(program, &item.generics, fs)?,
            }
        }
        program.enums[i].variants = variants;
    }
    for i in 0..checker.checked.traits.len() {
        let scope = checker.trait_scope_env(TraitId(i));
        let program = &checker.checked;
        let mut methods = program.traits[i].methods.clone();
        for m in &mut methods {
            let mut env = scope.generics.clone();
            env.params.extend(m.generics.params.clone());
            env.predicates.extend(m.generics.predicates.clone());
            for p in &mut m.generics.params {
                if let Some((_, sig)) = &mut p.callable {
                    callable(program, &env, sig, m.span)?;
                }
            }
            if let Some(err) = &mut m.result_header_err {
                validate_type(program, &env, err, m.span)?;
            }
            validate_inputs(program, &env, &mut m.params)?;
            validate_type(program, &env, &mut m.return_ty, m.span)?;
            let params = m.params.iter().map(|p| &p.ty).collect::<Vec<_>>();
            m.lending = resolve(program, &env, &params, &m.return_ty, &m.lending)?;
            let result = m.result_header_err.as_ref().map_or_else(
                || m.return_ty.clone(),
                |e| Type::result(m.return_ty.clone(), e.clone()),
            );
            resolve_sources(program, &env, &params, &result, m.span, &mut m.from_sources)?;
            receiver_sources(&m.params, &result, &mut m.from_sources);
        }
        checker.checked.traits[i].methods = methods;
    }
    let program = &mut checker.checked;
    for id in 0..program.functions.len() {
        let f = &program.functions[id];
        // A direct callable return stores its signature on the opaque slot,
        // not in the return type's children.
        if let Type::Opaque(slot, _) = &f.return_ty
            && let Some(mut sig) = program.opaques[slot.0].callable.clone()
        {
            callable(program, &f.generics, &mut sig, f.span)?;
            program.opaques[slot.0].callable = Some(sig);
        }
        let mut inputs = f.params.clone();
        validate_inputs(program, &f.generics, &mut inputs)?;
        let mut err = f.result_header_err.clone();
        if let Some(ty) = &mut err {
            validate_type(program, &f.generics, ty, f.span)?;
        }
        let mut ret = f.return_ty.clone();
        validate_type(program, &f.generics, &mut ret, f.span)?;
        let mut generics = f.generics.clone();
        for p in &mut generics.params {
            if let Some((_, sig)) = &mut p.callable {
                callable(program, &f.generics, sig, f.span)?;
            }
        }
        let params = inputs.iter().map(|p| &p.ty).collect::<Vec<_>>();
        let mut sources = f.from_sources.clone();
        resolve_sources(
            program,
            &generics,
            &params,
            &f.call_type(),
            f.span,
            &mut sources,
        )?;
        let lending = resolve(program, &generics, &params, &ret, &f.lending)?;
        receiver_sources(&inputs, &f.call_type(), &mut sources);
        let f = &mut program.functions[id];
        f.from_sources = sources;
        f.lending = lending;
        f.params = inputs;
        f.result_header_err = err;
        f.return_ty = ret;
        f.generics = generics;
    }
    for imp in &program.impls {
        for (name, id) in &imp.methods {
            let f = &program.functions[id.0];
            let Some(m) = program.traits[imp.trait_ref.trait_id.0]
                .methods
                .iter()
                .find(|m| &m.name == name)
            else {
                continue;
            };
            if m.lending.0.is_empty() && f.lending.0.is_empty() {
                continue;
            }
            // Compare the resolved operations in the implementation's binders,
            // just as for the parameter and result types in the header.
            let mut sub = vec![imp.target_ty.clone()];
            sub.extend_from_slice(&imp.trait_ref.args);
            sub.extend(
                f.generics
                    .params
                    .iter()
                    .enumerate()
                    .skip(imp.generics.params.len())
                    .map(|(i, p)| p.argument(i)),
            );
            let mut expected = m.lending.clone();
            for bound in expected.0.values_mut().flatten() {
                bound.map_types(&mut |t| t.substitute_and_normalize(program, &f.generics, &sub));
            }
            if !expected.accepts(&f.lending) {
                return Err(invalid(
                    f.span,
                    format!("impl method {name} lending contract does not match trait requirement"),
                ));
            }
        }
    }
    Ok(())
}
