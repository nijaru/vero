use super::{
    Entry, ModuleEmitter, NativeProgram, host_legalize, indirect, layout_of, param_abi_ty,
};
use crate::checked::*;
use crate::diag::Result;
use crate::diag::SourceMap;
use crate::mir::{
    Body, InstKind, MirBuiltinOp, MirCallTarget, MirModule, PlaceProjection, Specialized,
    Terminator,
};
use std::collections::{BTreeMap, BTreeSet};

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

fn stable_fn_symbols(program: &CheckedProgram, sources: &SourceMap) -> Vec<String> {
    let mut symbols = vec![String::new(); program.functions.len()];
    let mut groups: BTreeMap<String, Vec<(u32, u32, usize)>> = BTreeMap::new();
    for (index, function) in program.functions.iter().enumerate() {
        let file = if function.span.file.0 == u32::MAX {
            "builtin".to_owned()
        } else {
            sources.get(function.span.file).path.display().to_string()
        };
        let params: Vec<String> = function
            .params
            .iter()
            .map(|p| param_abi_ty(program, p).to_string())
            .collect();
        let ret = layout_of(program, &function.call_type()).ty;
        // Closure display names contain a diagnostic byte offset. Group by
        // file and ABI instead; the ordinal below uses lexical order, never
        // the offset itself. The native index breaks ties between instances
        // of one literal whose distinct type arguments erase to the same ABI.
        let name = if function.name.starts_with("closure@") {
            "closure@"
        } else {
            &function.name
        };
        let base_key = format!("{file}::{name}({})::{ret}", params.join(","));
        let hash = crate::util::sha256_hex16(base_key.as_bytes());
        groups
            .entry(hash)
            .or_default()
            .push((function.span.start, function.span.end, index));
    }
    for (hash, mut entries) in groups {
        entries.sort_unstable();
        if entries.len() == 1 {
            symbols[entries[0].2] = format!("vero_f_{hash}");
        } else {
            for (ordinal, (_, _, index)) in entries.into_iter().enumerate() {
                symbols[index] = format!("vero_f_{hash}_{ordinal}");
            }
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
// Follow indirect-parameter edges transitively. Shared helpers connect
// roots so that each function still has exactly one definition.
fn recursive_unit_owners(
    program: &CheckedProgram,
    edges: &[BTreeSet<usize>],
    cyclic: &[bool],
) -> Vec<usize> {
    let mut neighbors = vec![Vec::new(); edges.len()];
    let roots = (0..edges.len()).filter(|&i| cyclic[i]);
    let mut pending: Vec<_> = roots.clone().collect();
    let mut seen = cyclic.to_vec();
    while let Some(caller) = pending.pop() {
        for &callee in &edges[caller] {
            if program.functions[callee].params.iter().any(indirect) {
                neighbors[caller].push(callee);
                neighbors[callee].push(caller);
                if !seen[callee] {
                    seen[callee] = true;
                    pending.push(callee);
                }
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
    // Iterative Tarjan: a long call chain must not consume the compiler's
    // stack. Each frame retains its next unvisited edge.
    let n = edges.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0; n];
    let mut active = vec![false; n];
    let mut cyclic = vec![false; n];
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
                    cyclic[w] |= multiple;
                    if w == v {
                        break;
                    }
                }
            }
        }
    }
    cyclic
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

pub(in crate::backend) fn lower_cgus_with_ffi(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
    inline_leaves: bool,
) -> Result<(Vec<(String, String)>, String)> {
    use crate::checked::FunctionBoundary;
    let program = &native.checked;
    let has_c_ffi = program.functions.iter().any(|f| {
        matches!(
            f.boundary,
            FunctionBoundary::CImport | FunctionBoundary::CExport
        )
    });
    if matches!(entry, Entry::Library) || has_c_ffi {
        let (text, c_source) = super::super::lower_native_to_llvm_ir_with_ffi(
            native,
            sources,
            entry,
            triple,
            data_layout,
        )?;
        return Ok((vec![("program".into(), text)], c_source));
    }

    let mir = super::super::verified(native)?;
    let edges = call_graph(mir, program.functions.len());
    let cyclic = cyclic_functions(&edges);
    let owners = recursive_unit_owners(program, &edges, &cyclic);
    // Default to the defining file except where a recursive caller needs
    // visibility into helpers borrowing its stack slots.
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &FnId(index) in &mir.host_functions {
        let file = program.functions[owners[index]].span.file;
        let key = if file.0 == u32::MAX {
            "builtin".to_owned()
        } else {
            sources.get(file).path.display().to_string()
        };
        groups.entry(key).or_default().push(index);
    }
    if groups.len() <= 1 {
        let (module, c_source) =
            super::emit_module(native, mir, sources, entry, triple, data_layout)?;
        return Ok((vec![("program".into(), module.render())], c_source));
    }

    let symbols = stable_fn_symbols(program, sources);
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
    for (i, (file, ids)) in groups.into_iter().enumerate() {
        let mut unit = new_unit();
        unit.glue_unit = Some(glue);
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
        let imports: Vec<_> = unit
            .referenced
            .difference(&defined)
            .copied()
            .filter(|id| {
                if !mir.host_functions.contains(id) {
                    return false;
                }
                mask_operator(program, mir, *id)
                    || ((inline_leaves || unit.callbacks.contains(id))
                        && scalar_leaf(&mir.functions[id].0))
            })
            .collect();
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
        let stem = format!("cgu_{i}_{}", crate::util::sha256_hex16(file.as_bytes()));
        units.push((stem, unit.finish_unit(&defined)));
    }
    glue.llvm.export_tables = true;
    glue.emit_vtables()?;
    glue.emit_entry(entry)?;
    let adapters = std::mem::take(&mut glue.ffi).c_source();
    units.push(("cgu_glue".into(), glue.finish_unit(&BTreeSet::new())));
    Ok((units, adapters))
}
impl ModuleEmitter<'_> {
    fn finish_unit(mut self, defined: &BTreeSet<FnId>) -> String {
        for id in self.referenced.difference(defined) {
            let f = &self.program.functions[id.0];
            self.llvm.declare(
                &self.symbols.unwrap()[id.0],
                layout_of(self.program, &f.call_type()).ty,
                f.params
                    .iter()
                    .map(|p| param_abi_ty(self.program, p))
                    .collect(),
                "",
            );
        }
        self.llvm.render()
    }
}
