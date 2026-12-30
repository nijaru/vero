use super::{
    Entry, ModuleEmitter, NativeProgram, fn_param_abi_ty, host_legalize, indirect, layout_of,
};
use crate::checked::*;
use crate::diag::Result;
use crate::diag::SourceMap;
use crate::mir::{
    Body, InstKind, MirBuiltinOp, MirCallTarget, MirModule, PlaceProjection, Specialized,
    Terminator,
};
use std::collections::{BTreeMap, BTreeSet};

mod cluster;

type Module = MirModule<Type, Specialized>;

// A specialized traversal can live in a different unit from its mapper
// and reducer. Give LLVM the same small arithmetic expressions it would
// see in a direct loop. Bound duplication; don't chase calls or import
// arbitrary single-expression bodies (which can contain whole loops).
fn scalar_leaf(body: &Body<Type, Specialized>) -> bool {
    if body.param_count > 3 || body.blocks.len() != 1 {
        return false;
    }
    let block = &body.blocks[body.entry];
    let Terminator::Return(Some(_)) = block.terminator else {
        return false;
    };
    let mut depth = vec![0u8; body.values.len()];
    for inst in &block.instructions {
        let Some(v) = inst.result else { return false };
        let Some(ty) = body.values[v].ty.as_value() else {
            return false;
        };
        if ty.integer_layout().is_none() && !matches!(ty, Type::Bool | Type::F32 | Type::F64) {
            return false;
        }
        let d = match inst.kind {
            InstKind::Constant(_) => 0,
            InstKind::Acquire(a) => {
                let path = &body.places[body.semantics.accesses[a].place].projections;
                if path.len() > 2 || !path.iter().all(|p| matches!(p, PlaceProjection::Field(_))) {
                    return false;
                }
                0
            }
            InstKind::Unary(_, x) => depth[x.0 as usize] + 1,
            InstKind::Binary(_, x, y) => depth[x.0 as usize].max(depth[y.0 as usize]) + 1,
            InstKind::Call(id) => {
                let call = &body.semantics.calls[id];
                if !matches!(
                    call.target,
                    MirCallTarget::Builtin(MirBuiltinOp::Checked(
                        BuiltinOp::Integer(_)
                            | BuiltinOp::Simd(SimdOp::Widen | SimdOp::RoundTo)
                            | BuiltinOp::Min
                            | BuiltinOp::Max
                            | BuiltinOp::MulAdd
                    ))
                ) {
                    return false;
                }
                call.args
                    .iter()
                    .map(|a| depth[a.value.0 as usize])
                    .max()
                    .unwrap_or(0)
                    + 1
            }
            _ => return false,
        };
        if d > 2 {
            return false;
        }
        depth[v.0 as usize] = d;
    }
    true
}

// Only the compiler-provided operator witnesses, never user trait bodies.
pub(super) fn mask_operator(program: &CheckedProgram, mir: &Module, id: FnId) -> bool {
    let body = &mir.functions[&id].0;
    program.functions[id.0].is_builtin
        && matches!(body.return_ty, Type::Mask(_) | Type::Bool)
        && body.blocks.iter().any(|block| {
            let Terminator::Return(Some(v)) = block.terminator else {
                return false;
            };
            block.instructions.iter().any(|inst| {
                inst.result == Some(v)
                    && matches!(inst.kind, InstKind::Binary(..) | InstKind::Unary(..))
            })
        })
}

fn stable_fn_symbols(mir: &Module, count: usize) -> Vec<String> {
    let mut symbols = vec![String::new(); count];
    let mut groups = BTreeMap::new();
    for &id in &mir.host_functions {
        let key = &mir.functions[&id].0.stable_key;
        let hash = key.symbol_hash();
        groups.entry(hash).or_insert_with(Vec::new).push((key, id));
    }
    for (hash, mut entries) in groups {
        entries.sort_by_key(|&(key, _)| key);
        let collision = entries.len() > 1;
        for (ordinal, (_, id)) in entries.into_iter().enumerate() {
            symbols[id.0] = if collision {
                format!("__vero_f_{hash}_{ordinal:016x}")
            } else {
                format!("__vero_f_{hash}")
            };
        }
    }
    symbols
}

pub(super) fn call_graph(mir: &Module, count: usize) -> Vec<BTreeSet<usize>> {
    let mut edges = vec![BTreeSet::new(); count];
    for id in &mir.host_functions {
        let body = &mir.functions[id].0;
        let callees = crate::lower::callees(body, &mut BTreeSet::new());
        edges[id.0].extend(callees.intersection(&mir.host_functions).map(|f| f.0));
    }
    edges
}

#[test]
fn builtin_callbacks_and_dispatch_are_host_edges() {
    use crate::mir::{BodyOwner, CallPlan, StructuredBody};
    let mut mir = Module::default();
    for i in 0..=6 {
        let id = FnId(i);
        mir.functions.insert(
            id,
            StructuredBody(Body::new(
                BodyOwner::Function {
                    id,
                    name: format!("f{i}"),
                },
                Type::Void,
                0,
            )),
        );
        if i != 6 {
            mir.host_functions.insert(id);
        }
    }
    let calls = &mut mir.functions.get_mut(&FnId(0)).unwrap().0.semantics.calls;
    for op in [
        BuiltinOp::Traverse {
            intent: ParamIntent::Read,
            visit: Some(FnId(1)),
        },
        BuiltinOp::HashTraverse {
            item: EntryVisit::Pair,
            intent: ParamIntent::Read,
            visit: Some(FnId(2)),
        },
        BuiltinOp::SimdChunksVisit {
            mutable: false,
            width: 4,
            visit: Some(FnId(3)),
        },
        BuiltinOp::Map(
            MapOp::Contains,
            Some(MapDispatch {
                hash: FnId(4),
                equal: FnId(5),
            }),
        ),
        BuiltinOp::DisplayScalar(Some(FnId(6))),
    ] {
        calls.push(CallPlan {
            target: MirCallTarget::Builtin(MirBuiltinOp::Checked(op)),
            args: Box::new([]),
            return_ty: Type::Void,
        });
    }
    assert_eq!(call_graph(&mir, 7)[0], BTreeSet::from([1, 2, 3, 4, 5]));
}

// An opaque call taking a local by address can keep its stack frame live
// across a later recursive call. Give LLVM the actual bodies to analyze;
// never promise nocapture or a tail call on the strength of a signature.
// Shared helpers connect roots so each function has one definition.
// Only the optimizing pipeline can propagate capture facts through a
// helper chain. At O0 keep the SCC and its direct helpers together without
// pulling in the rest of every subsystem reached through those helpers.
fn recursive_unit_owners(
    program: &CheckedProgram,
    edges: &[BTreeSet<usize>],
    cyclic: &[bool],
    components: &[usize],
    optimized: bool,
) -> Vec<usize> {
    let mut neighbors = vec![Vec::new(); edges.len()];
    for (node, &root) in components.iter().enumerate() {
        if node != root {
            neighbors[node].push(root);
            neighbors[root].push(node);
        }
    }
    let roots = (0..edges.len()).filter(|&i| cyclic[i]);
    let mut pending: Vec<_> = roots.clone().collect();
    let mut seen = cyclic.to_vec();
    while let Some(caller) = pending.pop() {
        for &callee in &edges[caller] {
            if program.functions[callee].params.iter().any(indirect) {
                neighbors[caller].push(callee);
                neighbors[callee].push(caller);
                if optimized && !seen[callee] {
                    pending.push(callee);
                }
                seen[callee] = true;
            }
        }
    }
    let mut owners: Vec<_> = (0..edges.len()).collect();
    for root in roots {
        pending.push(root);
        while let Some(node) = pending.pop() {
            if std::mem::take(&mut seen[node]) {
                owners[node] = root;
                pending.extend(&neighbors[node]);
            }
        }
    }
    owners
}

/// Functions that can call themselves again through direct static calls.
/// Outlining them keeps an inter-state call a sibling call: inlining one
/// member of a mutual pair into another leaves the call behind a phi exit
/// block, which blocks sibling-call code generation. A direct self-call
/// still loop-transforms in `opt`. Call semantics do not change; whether a
/// frame is reused remains LLVM's decision.
pub(super) fn cyclic_functions(edges: &[BTreeSet<usize>]) -> Vec<bool> {
    call_components(edges).0
}

fn call_components(edges: &[BTreeSet<usize>]) -> (Vec<bool>, Vec<usize>) {
    // Iterative Tarjan: a long call chain must not consume the compiler's
    // stack. Each frame retains its next unvisited edge.
    let n = edges.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut active = vec![false; n];
    let mut cyclic = vec![false; n];
    let mut components = vec![0; n];
    let mut stack = Vec::new();
    let mut frames = Vec::new();
    let mut next = 0;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        frames.push((root, edges[root].iter()));
        while let Some((v, children)) = frames.last_mut() {
            let v = *v;
            if index[v] == usize::MAX {
                index[v] = next;
                low[v] = next;
                next += 1;
                stack.push(v);
                active[v] = true;
            }
            if let Some(&w) = children.next() {
                if index[w] == usize::MAX {
                    frames.push((w, edges[w].iter()));
                } else if active[w] {
                    low[v] = low[v].min(index[w]);
                    cyclic[v] |= v == w;
                }
                continue;
            }
            frames.pop();
            if let Some(&(parent, _)) = frames.last() {
                low[parent] = low[parent].min(low[v]);
            }
            if low[v] == index[v] {
                let multiple = stack.last() != Some(&v);
                loop {
                    let w = stack.pop().unwrap();
                    active[w] = false;
                    components[w] = v;
                    cyclic[w] |= multiple;
                    if w == v {
                        break;
                    }
                }
            }
        }
    }
    (cyclic, components)
}

#[test]
fn only_recursive_components_are_cyclic() {
    let classify = |graph: &[&[usize]]| {
        let edges: Vec<_> = graph
            .iter()
            .map(|row| row.iter().copied().collect())
            .collect();
        cyclic_functions(&edges)
    };
    assert_eq!(classify(&[&[1, 2], &[2], &[]]), [false; 3]);
    assert_eq!(
        classify(&[&[0], &[2], &[1, 3], &[4], &[], &[2]]),
        [true, true, true, false, false, false]
    );
    assert_eq!(classify(&[&[1, 2], &[0], &[1]]), [true; 3]);
}

pub(super) fn contains_raw_ptr(program: &CheckedProgram, ty: &Type) -> bool {
    any_type(program, ty, false, &|t| matches!(t, Type::RawPtr(..)))
}

pub(super) fn contains_sync(program: &CheckedProgram, ty: &Type) -> bool {
    any_type(program, ty, false, &|t| matches!(t, Type::Sync(..)))
}

pub(super) fn contains_simd(program: &CheckedProgram, ty: &Type) -> bool {
    any_type(program, ty, true, &|t| matches!(t, Type::Simd(..)))
}

fn any_type(
    program: &CheckedProgram,
    root: &Type,
    inline_only: bool,
    predicate: &impl Fn(&Type) -> bool,
) -> bool {
    let mut pending = vec![root.clone()];
    let mut seen = BTreeSet::new();
    while let Some(ty) = pending.pop() {
        if !seen.insert(ty.clone()) {
            continue;
        }
        if predicate(&ty) {
            return true;
        }
        match ty {
            Type::Array { elem, .. }
            | Type::Option(elem)
            | Type::Simd(elem, _)
            | Type::Range(elem)
            | Type::Index(elem)
            | Type::Mask(elem) => pending.push(*elem),
            Type::Span(elem)
            | Type::MutSpan(elem)
            | Type::Mut(elem)
            | Type::List(elem)
            | Type::Deque(elem)
            | Type::Box(elem)
            | Type::ArenaVal(elem)
            | Type::Pool(_, elem)
            | Type::Table(_, elem)
            | Type::RawPtr(_, elem)
            | Type::Sync(_, elem)
            | Type::TaskHandle(elem)
                if !inline_only =>
            {
                pending.push(*elem);
            }
            Type::Map { key, value } if !inline_only => {
                pending.push(*key);
                pending.push(*value);
            }
            Type::Result { ok, err } => {
                pending.push(*ok);
                pending.push(*err);
            }
            Type::Tuple(items) => pending.extend(items),
            Type::Closure(shape) => {
                pending.extend(shape.fields.into_iter().map(|(_, field_ty)| field_ty));
            }
            Type::Struct(id, args) => {
                for field in &program.structs[id.0].fields {
                    pending.push(field.ty.substitute(&args));
                }
            }
            Type::Enum(id, args) => {
                for variant in &program.enums[id.0].variants {
                    match &variant.payload {
                        crate::checked::VariantPayload::Unit => {}
                        crate::checked::VariantPayload::Tuple(fields) => {
                            for field in fields {
                                pending.push(field.substitute(&args));
                            }
                        }
                        crate::checked::VariantPayload::Record(fields) => {
                            for field in fields {
                                pending.push(field.ty.substitute(&args));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    false
}

// LLVM hashes the entire supplying bitcode module for each import. Keep a
// cross-unit entry point separate from unrelated private siblings, without
// breaking mandatory recursive/stack-helper groups.
fn thin_partitions(
    groups: Vec<(String, Vec<usize>)>,
    edges: &[BTreeSet<usize>],
    owners: &[usize],
    symbols: &[String],
) -> Vec<(String, Vec<usize>)> {
    let mut home = vec![usize::MAX; edges.len()];
    for (unit, (_, ids)) in groups.iter().enumerate() {
        for &id in ids {
            home[id] = unit;
        }
    }
    let mut exposed = BTreeSet::new();
    for (id, calls) in edges.iter().enumerate() {
        for &callee in calls {
            if home[id] != home[callee] {
                exposed.insert(owners[callee]);
            }
        }
    }
    // Extracting an owner exposes its outgoing edges too. Each mandatory
    // group enters the worklist at most once, including through cycles.
    let mut outgoing = vec![Vec::new(); edges.len()];
    for (id, calls) in edges.iter().enumerate() {
        outgoing[owners[id]].extend(calls.iter().map(|&j| owners[j]));
    }
    let mut pending: Vec<_> = exposed.iter().copied().collect();
    while let Some(owner) = pending.pop() {
        for &callee in &outgoing[owner] {
            if exposed.insert(callee) {
                pending.push(callee);
            }
        }
    }
    let mut refined = Vec::new();
    for (_, ids) in groups {
        let mut parts = BTreeMap::new();
        for id in ids {
            let export = exposed.get(&owners[id]).copied();
            parts.entry(export).or_insert_with(Vec::new).push(id);
        }
        for (export, members) in parts {
            let name = if export.is_some() {
                format!("import_{}", symbols[members[0]])
            } else {
                cluster::stem(&members, symbols)
            };
            refined.push((name, members));
        }
    }
    refined.sort_by(|a, b| a.0.cmp(&b.0));
    refined
}

#[test]
fn thin_refinement_separates_newly_exposed_helpers() {
    let symbols = ["caller", "entry", "helper", "sibling"].map(String::from);
    let groups = vec![("old".into(), vec![1, 2, 3]), ("caller".into(), vec![0])];
    let edges = [
        BTreeSet::from([1]),
        BTreeSet::from([2]),
        BTreeSet::new(),
        BTreeSet::new(),
    ];
    let units = thin_partitions(groups, &edges, &[0, 1, 2, 3], &symbols);
    assert!(units.windows(2).all(|p| p[0].0 < p[1].0));
    assert!(units.contains(&(cluster::stem(&[3], &symbols), vec![3])));
    assert!(units.contains(&("import_helper".into(), vec![2])));
}

pub(in crate::backend) fn lower_cgus_with_ffi(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
    compiler: &crate::backend::NativeOptions,
    declaration: Option<FnId>,
) -> Result<(Vec<(String, String)>, String)> {
    use crate::backend::O2Mode;
    use crate::checked::FunctionBoundary;
    let opt = compiler.program_opt;
    let thinlto = compiler.o2_mode == O2Mode::ThinLto;
    let selected =
        |id: &FnId| declaration.is_none_or(|def| native.definitions.get(id) == Some(&def));
    let mir = super::super::verified(native)?;
    if !mir.host_functions.iter().any(selected) && declaration.is_some() {
        return Ok((vec![], String::new()));
    }
    let whole = |entry| {
        let (mut module, adapters) =
            super::emit_module(native, mir, sources, entry, triple, data_layout)?;
        if declaration.is_some() {
            let names = mir
                .host_functions
                .iter()
                .filter(|id| selected(id))
                .map(|id| format!("vero_fn_{}", id.0))
                .collect();
            module.select_definitions(&names);
        }
        Ok((vec![("program".into(), module.render())], adapters))
    };
    let program = &native.checked;
    let has_c_ffi = program.functions.iter().any(|f| {
        matches!(
            f.boundary,
            FunctionBoundary::CImport | FunctionBoundary::CExport
        )
    }) || mir
        .functions
        .values()
        .chain(mir.tests.values())
        .any(|body| {
            body.0.semantics.calls.iter().any(|call| {
                matches!(call.target, MirCallTarget::Callable { callee, direct: None }
                if body.0.values[callee].ty.as_value().is_some_and(|ty|
                    ty.indirect_signature().abi == crate::checked::CallableAbi::C))
            })
        });
    if compiler.o2_mode == O2Mode::Whole || matches!(entry, Entry::Library) || has_c_ffi {
        return whole(entry);
    }

    let edges = call_graph(mir, program.functions.len());
    let (cyclic, components) = call_components(&edges);
    let owners = recursive_unit_owners(program, &edges, &cyclic, &components, opt > 0);
    let symbols = stable_fn_symbols(mir, edges.len());
    let groups = cluster::partition(
        mir,
        &symbols,
        &edges,
        &owners,
        &cyclic,
        &native.closure_sites,
        opt,
    );
    if groups.len() <= 1 {
        return whole(entry);
    }

    let groups = if thinlto {
        thin_partitions(groups, &edges, &owners, &symbols)
    } else {
        groups
    };
    let inline_leaves = opt > 0;
    let new_unit = || {
        ModuleEmitter::new(
            native,
            mir,
            sources,
            matches!(entry, Entry::Tests(_)),
            triple,
            data_layout,
            &cyclic,
            Some(&symbols),
        )
    };
    let mut glue = Box::new(new_unit());
    let mut units = Vec::new();
    for (stem, ids) in groups {
        if !ids.iter().any(|&i| selected(&FnId(i))) {
            continue;
        }
        let mut unit = new_unit();
        unit.glue_unit = Some(glue);
        if opt == 0 {
            unit.llvm.trap_table = Some((format!("vero_sites_{stem}"), Vec::new()));
        }
        let mut defined = BTreeSet::new();
        for index in ids {
            let id = FnId(index);
            defined.insert(id);
            unit.emit_function(
                &symbols[index],
                "",
                &host_legalize(mir.functions[&id].clone()),
                Some(id),
            )?;
        }
        // Keep one linkable definition. Imported bodies participate in this
        // unit's content key, so editing an imported leaf invalidates its
        // optimized callers. At -O0 only expose primitive mask operators and
        // static callbacks so ordinary edits keep maximum object reuse.
        // ThinLTO instead imports from the combined index, never copied IR.
        let mut imports: Vec<_> = unit
            .referenced
            .difference(&defined)
            .copied()
            .filter(|id| {
                if thinlto || !mir.host_functions.contains(id) {
                    return false;
                }
                mask_operator(program, mir, *id)
                    || ((inline_leaves || unit.callbacks.contains(id))
                        && scalar_leaf(&mir.functions[id].0))
            })
            .collect();
        imports.sort_by_key(|id| &symbols[id.0]);
        for id in imports {
            defined.insert(id);
            unit.emit_function(
                &symbols[id.0],
                "available_externally ",
                &host_legalize(mir.functions[&id].clone()),
                Some(id),
            )?;
        }
        glue = unit.glue_unit.take().unwrap();
        glue.needs_args |= unit.llvm.consumes_argv();
        glue.reports |= unit.llvm.uses("__vero_report_");
        if declaration.is_some() {
            let names = defined
                .iter()
                .filter(|id| selected(id))
                .map(|id| symbols[id.0].clone())
                .collect();
            unit.llvm.select_definitions(&names);
        }
        units.push((stem, unit.finish_unit(&defined)));
        if let Some(table) = unit.llvm.trap_table
            && !table.1.is_empty()
        {
            glue.llvm.exported_trap_tables.push(table);
        }
    }
    if declaration.is_some() {
        return Ok((units, String::new()));
    }
    glue.llvm.export_tables = true;
    glue.emit_vtables()?;
    glue.emit_entry(entry)?;
    let adapters = std::mem::take(&mut glue.ffi).c_source();
    units.push(("cgu_glue".into(), glue.finish_unit(&BTreeSet::new())));
    Ok((units, adapters))
}
impl ModuleEmitter<'_> {
    fn finish_unit(&mut self, defined: &BTreeSet<FnId>) -> String {
        for id in self.referenced.difference(defined) {
            let f = &self.program.functions[id.0];
            self.llvm.declare(
                &self.symbols.unwrap()[id.0],
                layout_of(self.program, &f.call_type()).ty,
                f.params
                    .iter()
                    .map(|p| fn_param_abi_ty(self.program, f, p))
                    .collect(),
                "",
            );
        }
        self.llvm.render()
    }
}
