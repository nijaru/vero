//! Execution domains and arithmetic requirements of concrete instances.
use super::*;
use crate::checked::ComputeOp;
use crate::mir::{Body, InstKind, MirBuiltinOp, MirCallTarget, MirConstantValue};

type Set = BTreeSet<FnId>;
pub(crate) fn callees(b: &Body<Type, Specialized>, compute: &mut Set) -> Set {
    let mut out = Set::new();
    for c in b.semantics.constants.iter() {
        if let MirConstantValue::FunctionAddress { id, .. } = c.value {
            out.insert(id);
        }
    }
    for inst in b.blocks.iter().flat_map(|b| &b.instructions) {
        if let InstKind::Spawn { direct, .. } = inst.kind {
            out.insert(direct);
        }
    }
    for c in b.semantics.calls.iter() {
        match &c.target {
            MirCallTarget::Function { id, .. } => {
                out.insert(*id);
            }
            MirCallTarget::Callable { direct, .. } => out.extend(direct),
            MirCallTarget::Builtin(op) => {
                let kernel = matches!(
                    op,
                    MirBuiltinOp::Checked(BuiltinOp::Compute(
                        ComputeOp::MapToHost { .. } | ComputeOp::MapReduce { .. }
                    ))
                );
                op.visit_callees(|id| {
                    out.insert(id);
                    if kernel {
                        compute.insert(id);
                    }
                });
            }
            _ => (),
        }
    }
    out
}
fn reachable(graph: &[Set], roots: Set, excluded: &Set) -> Set {
    let mut found = Set::new();
    let mut work: Vec<_> = roots.into_iter().collect();
    while let Some(id) = work.pop() {
        if !excluded.contains(&id) && found.insert(id) {
            work.extend(&graph[id.0])
        }
    }
    found
}
pub(super) fn classify(
    m: &mut MirModule<Type, Specialized>,
    p: &mut CheckedProgram,
    exports: &Set,
    drops: &BTreeMap<Type, FnId>,
    debug: &DebugHooks,
    tables: &[Vtable],
) {
    let mut host = exports.clone();
    host.extend(p.entry);
    host.extend(drops.values());
    for (sink, hooks) in debug {
        host.extend(sink);
        host.extend(hooks.values())
    }
    for t in tables {
        for method in &t.methods {
            match method {
                VtableEntry::Invoke { direct, .. } => host.extend(direct),
                VtableEntry::Method(f, _) => {
                    host.insert(*f);
                }
            }
        }
    }
    let mut device = p.gpu.kernels.keys().copied().collect();
    let mut strict = Set::new();
    let mut graph = vec![Set::new(); p.functions.len()];
    let mut callers = graph.clone();
    for test in m.tests.values() {
        host.extend(callees(&test.0, &mut device))
    }
    for (&id, b) in &m.functions {
        if p.functions[id.0].boundary == FunctionBoundary::CExport {
            host.insert(id);
        }
        graph[id.0] = callees(&b.0, &mut device);
        for callee in &graph[id.0] {
            callers[callee.0].insert(id);
        }
        if b.0.strict_f32() {
            strict.insert(id);
        }
    }
    m.device_functions = reachable(&graph, device, &Set::new());
    host.retain(|id| !p.gpu.device_functions.contains(id));
    m.host_functions = reachable(&graph, host, &p.gpu.device_functions);
    m.host_functions.retain(|id| m.functions.contains_key(id));
    p.gpu.strict_functions = reachable(&callers, strict, &Set::new());
    for (id, k) in &mut p.gpu.kernels {
        k.strict_f32 = p.gpu.strict_functions.contains(id);
    }
}
