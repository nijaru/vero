//! Execution domains and arithmetic requirements of concrete instances.
use super::*;
use crate::checked::{ComputeOp, HashPlan, ReorderOp, gpu::GpuOp};
use crate::mir::{Body, InstKind, MirBuiltinOp, MirCallTarget, MirConstantValue, MirTy};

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
            MirCallTarget::Builtin(MirBuiltinOp::MapEntryFactory { dispatch, direct }) => {
                out.extend(direct);
                if let Some((a, b)) = dispatch {
                    out.extend([*a, *b])
                }
            }
            MirCallTarget::Builtin(MirBuiltinOp::Checked(op)) => match op {
                BuiltinOp::Compute(ComputeOp::MapToHost { map }) => {
                    out.extend(map);
                    compute.extend(map)
                }
                BuiltinOp::Compute(ComputeOp::MapReduce { map, reduce }) => {
                    out.extend(map);
                    out.extend(reduce);
                    compute.extend(map);
                    compute.extend(reduce)
                }
                BuiltinOp::Gpu(GpuOp::Tabulate(f))
                | BuiltinOp::DisplayScalar(f)
                | BuiltinOp::WriteSink(f)
                | BuiltinOp::Traverse { visit: f, .. }
                | BuiltinOp::HashTraverse { visit: f, .. }
                | BuiltinOp::SimdChunksVisit { visit: f, .. }
                | BuiltinOp::SequenceReorder(ReorderOp::Sort(_, f) | ReorderOp::SortBy(_, f)) => {
                    out.extend(f)
                }
                BuiltinOp::Print { write, renders, .. } => {
                    out.extend(write);
                    out.extend(renders)
                }
                BuiltinOp::Map(_, Some(d)) | BuiltinOp::Set(_, Some(d)) => {
                    out.extend([d.hash, d.equal])
                }
                BuiltinOp::HashTableEqual(Some((key, value))) => {
                    out.insert(*key);
                    out.extend(value)
                }
                BuiltinOp::Hash(plan) => match plan {
                    HashPlan::Fields(fs) => out.extend(fs),
                    HashPlan::Sum {
                        tag_writer,
                        variants,
                    } => {
                        out.insert(*tag_writer);
                        out.extend(variants.iter().flatten())
                    }
                    HashPlan::Array(f) | HashPlan::Leaf(f) | HashPlan::Box(f) => {
                        out.insert(*f);
                    }
                },
                _ => (),
            },
            _ => (),
        }
    }
    out
}
fn arithmetic(b: &Body<Type, Specialized>) -> bool {
    let f32 = |t: &Type| *t == Type::F32 || matches!(t,Type::Simd(e,_) if **e==Type::F32);
    let value = |v| matches!(&b.values[v].ty,MirTy::Value(t)|MirTy::PlaceRef(t) if f32(t));
    b.blocks
        .iter()
        .flat_map(|bb| &bb.instructions)
        .any(|i| match i.kind {
            InstKind::Binary(_, v, _) | InstKind::Unary(_, v) => value(v),
            InstKind::Store(s) => {
                let s = &b.semantics.stores[s];
                s.op.is_some() && value(s.value)
            }
            InstKind::Call(id) => {
                let p = &b.semantics.calls[id];
                matches!(
                    p.target,
                    MirCallTarget::Builtin(MirBuiltinOp::Checked(
                        BuiltinOp::Math(_)
                            | BuiltinOp::Simd(_)
                            | BuiltinOp::MulAdd
                            | BuiltinOp::Min
                            | BuiltinOp::Max
                    ))
                ) && (f32(&p.return_ty) || p.args.iter().any(|a| value(a.value)))
            }
            _ => false,
        })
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
        if arithmetic(&b.0) {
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
