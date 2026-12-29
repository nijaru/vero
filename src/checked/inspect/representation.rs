use super::*;
use crate::mir::verify::{Verify, VerifyContext};
use crate::mir::{self, ConcreteTypeEnv, GenericTypeEnv};
use std::collections::BTreeMap;

#[derive(serde::Serialize)]
struct Entry {
    owner: String,
    name: String,
    stable_key: mir::StableBodyKey,
    phase: &'static str,
    mir: String,
}

pub(super) fn functions(
    program: &CheckedProgram,
    module: &CheckedModule,
    selection: Selection<'_>,
) -> Result<BTreeMap<FnId, String>> {
    if matches!(selection, Selection::Position { .. }) {
        return Err(Diagnostic::invalid(
            "V1020",
            "--mir and --llvm cannot select a position",
        ));
    }
    let names = module_function_names(program, module);
    let mut selected = BTreeMap::new();
    for &id in program.mir.functions.keys() {
        let f = &program.functions[id.0];
        if f.is_builtin || !module.files.contains(&f.span.file) {
            continue;
        }
        let owner = names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| function_name(program, id));
        let unqualified = function_name(program, id);
        if let Selection::Declaration(name) = selection
            && name != owner
            && name != unqualified
            && name != f.name
        {
            continue;
        }
        selected.insert(id, owner);
    }
    if let Selection::Declaration(name) = selection
        && selected.is_empty()
    {
        return Err(Diagnostic::invalid(
            "V1020",
            format!("no checked MIR declaration named {name}"),
        ));
    }
    if let Selection::Declaration(name) = selection
        && selected.len() > 1
    {
        let mut alternatives = selected.values().cloned().collect::<Vec<_>>();
        alternatives.sort();
        alternatives.dedup();
        return Err(Diagnostic::invalid(
            "V1020",
            format!(
                "ambiguous MIR declaration '{name}'; choose one of: {}",
                alternatives.join(", ")
            ),
        ));
    }
    Ok(selected)
}

pub(super) fn render(
    program: &CheckedProgram,
    module: &CheckedModule,
    selection: Selection<'_>,
    json: bool,
    opt: Option<u8>,
) -> Result<String> {
    let selected = functions(program, module, selection)?;
    let mut bodies = Vec::new();
    let phase = if opt.is_some() {
        "specialized"
    } else {
        "generic"
    };
    let mut push = |id: FnId, stable_key: mir::StableBodyKey, text| {
        bodies.push(Entry {
            owner: selected[&id].clone(),
            name: program.functions[id.0].name.clone(),
            stable_key,
            phase,
            mir: text,
        })
    };
    if opt.is_some() {
        // All host profiles share specialization and legalization. The profile
        // starts affecting code generation after this representation.
        let mut native =
            crate::util::time_phase("lower::specialize", || crate::lower::specialize(program))?;
        let env = ConcreteTypeEnv::new(&native.checked);
        for instance in native.mir.host_functions {
            if let Some(&id) = native.definitions.get(&instance)
                && selected.contains_key(&id)
            {
                let body = mir::host_legalize(native.mir.functions.remove(&instance).unwrap()).0;
                push(
                    id,
                    body.stable_key.clone(),
                    mir::fmt::dump_body(&body, &env),
                );
            }
        }
    } else {
        let env = GenericTypeEnv::new(program);
        let ctx = VerifyContext::structured(&env);
        for &id in selected.keys() {
            let body = &program.mir.functions[&id];
            body.verify(&ctx).map_err(|errors| {
                Diagnostic::invalid(
                    "V0901",
                    format!("invalid generic MIR for {:?}: {errors:?}", body.0.owner),
                )
            })?;
            push(
                id,
                body.0.stable_key.clone(),
                mir::fmt::dump_body(&body.0, &env),
            );
        }
    }
    bodies.sort_by(|a, b| (&a.owner, &a.stable_key).cmp(&(&b.owner, &b.stable_key)));
    if !json {
        return Ok(bodies.into_iter().map(|body| body.mir).collect());
    }
    let mut envelope = json!({"schema_version": 1, "compiler_revision": env!("VERO_COMPILER_FINGERPRINT"), "mode": phase, "bodies": bodies});
    if let Some(level) = opt {
        envelope["opt"] = level.into();
    }
    Ok(envelope.to_string())
}
