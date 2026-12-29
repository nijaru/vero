use super::{
    Entry, ModuleEmitter, NativeProgram, host_legalize, indirect, layout_of, param_abi_ty,
};
use crate::checked::CheckedExprKind as Expr;
use crate::checked::*;
use crate::diag::Result;
use crate::diag::SourceMap;
use std::collections::{BTreeMap, BTreeSet};
// A specialized traversal can live in a different unit from its mapper
// and reducer. Give LLVM the same small arithmetic expressions it would
// see in a direct loop. Bound duplication; don't chase calls or import
// arbitrary single-expression bodies (which can contain whole loops).
fn scalar_leaf(f: &crate::checked::CheckedFunction) -> bool {
    use crate::checked::BuiltinOp as Op;
    fn small(e: &CheckedExpr, depth: u8) -> bool {
        if e.ty.integer_layout().is_none() && !matches!(e.ty, Type::Bool | Type::F32 | Type::F64) {
            return false;
        }
        match &e.kind {
            Expr::Literal(_) => true,
            // Only fixed offsets, never indexing, columns or box indirection.
            Expr::Place(p) => {
                p.projections.len() <= 2
                    && p.projections
                        .iter()
                        .all(|p| matches!(p, Projection::Field(_)))
            }
            _ if depth == 0 => false,
            Expr::Unary(_, x) => small(x, depth - 1),
            Expr::Binary(_, x, y) => small(x, depth - 1) && small(y, depth - 1),
            Expr::Call(
                CallTarget::Builtin(
                    Op::Integer(_)
                    | Op::Simd(crate::checked::SimdOp::Widen | crate::checked::SimdOp::RoundTo)
                    | Op::Min
                    | Op::Max
                    | Op::MulAdd,
                ),
                args,
            ) => args.iter().all(|a| small(&a.value, depth - 1)),
            _ => false,
        }
    }
    // A named mapper returns explicitly; an expression closure has a tail.
    let expression = match (f.body.statements.as_slice(), f.body.tail.as_deref()) {
        ([], Some(e)) | ([CheckedStmt::Expression(e)], None) => e,
        _ => return false,
    };
    let result = match &expression.kind {
        Expr::Transfer {
            exit: crate::checked::Exit::Return,
            value: Some(value),
            ..
        } => value.as_ref(),
        _ if f.body.statements.is_empty() => expression,
        _ => return false,
    };
    f.params.len() <= 3
        && matches!(
            f.body.cleanup.as_slice(),
            [] | [crate::checked::CleanupStep::ProtectOutgoing]
        )
        && small(result, 2)
}

// Only the compiler-provided operator witnesses, never user trait bodies.
pub(super) fn mask_operator(f: &crate::checked::CheckedFunction) -> bool {
    f.is_builtin
        && matches!(f.return_ty, Type::Mask(_) | Type::Bool)
        && matches!(
            f.body.tail.as_deref().map(|e| &e.kind),
            Some(Expr::Binary(..) | Expr::Unary(..))
        )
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

fn collect_callee(id: FnId, out: &mut BTreeSet<usize>, count: usize) {
    if id.0 < count {
        out.insert(id.0);
    }
}

fn collect_projection(projection: &Projection, out: &mut BTreeSet<usize>, count: usize) {
    if let Projection::Index(index) = projection {
        collect_expr(index, out, count);
    }
}

fn collect_condition(condition: &CheckedCondition, out: &mut BTreeSet<usize>, count: usize) {
    match condition {
        CheckedCondition::Value(expr) | CheckedCondition::Let(_, expr) => {
            collect_expr(expr, out, count)
        }
        CheckedCondition::Comptime(predicate) => {
            if let crate::checked::ComptimePredicate::Scalar(expr) = predicate {
                collect_expr(expr, out, count);
            }
        }
    }
}

fn collect_block(block: &CheckedBlock, out: &mut BTreeSet<usize>, count: usize) {
    for statement in &block.statements {
        match statement {
            CheckedStmt::Bind {
                value, otherwise, ..
            } => {
                collect_expr(value, out, count);
                if let Some(otherwise) = otherwise {
                    collect_block(otherwise, out, count);
                }
            }
            CheckedStmt::Assign { place, value, .. } => {
                for projection in &place.projections {
                    collect_projection(projection, out, count);
                }
                collect_expr(value, out, count);
            }
            CheckedStmt::Defer(_, expr)
            | CheckedStmt::Yield(expr)
            | CheckedStmt::YieldIfPresent(expr)
            | CheckedStmt::Expression(expr) => collect_expr(expr, out, count),
        }
    }
    if let Some(tail) = &block.tail {
        collect_expr(tail, out, count);
    }
}

fn collect_expr(expr: &CheckedExpr, out: &mut BTreeSet<usize>, count: usize) {
    match &expr.kind {
        Expr::Literal(_) | Expr::Const(_) | Expr::ConstParam(_) | Expr::ConstValue(_) => {}
        Expr::Place(place) => {
            for projection in &place.projections {
                collect_projection(projection, out, count);
            }
        }
        Expr::Block(block) => collect_block(block, out, count),
        Expr::Scope { deadline, body, .. } => {
            if let Some(deadline) = deadline {
                collect_expr(deadline, out, count);
            }
            collect_block(body, out, count);
        }
        Expr::Spawn {
            registrar,
            task,
            direct,
        } => {
            collect_callee(*direct, out, count);
            collect_expr(registrar, out, count);
            collect_expr(task, out, count);
        }
        Expr::Tuple(values) | Expr::Array(values) => {
            for value in values {
                collect_expr(value, out, count);
            }
        }
        Expr::Repeat(value, _) => collect_expr(value, out, count),
        Expr::Record(_, fields) | Expr::Variant(_, fields) => {
            for (_, value) in fields {
                collect_expr(value, out, count);
            }
        }
        Expr::Project(value, projection) => {
            collect_expr(value, out, count);
            collect_projection(projection, out, count);
        }
        Expr::Call(target, args) => {
            match target {
                CallTarget::Function(id, _) => collect_callee(*id, out, count),
                CallTarget::Callable { callee, direct, .. } => {
                    collect_expr(callee, out, count);
                    if let Some(id) = direct {
                        collect_callee(*id, out, count);
                    }
                }
                _ => {}
            }
            for arg in args {
                collect_expr(&arg.value, out, count);
            }
        }
        Expr::Closure(captures) => {
            for capture in captures {
                collect_expr(&capture.value, out, count);
            }
        }
        Expr::FunctionAddress(id, _) => collect_callee(*id, out, count),
        Expr::Unary(_, value) => collect_expr(value, out, count),
        Expr::Binary(_, lhs, rhs) => {
            collect_expr(lhs, out, count);
            collect_expr(rhs, out, count);
        }
        Expr::Range { start, end, .. } => {
            for value in [start, end].into_iter().flatten() {
                collect_expr(value, out, count);
            }
        }
        Expr::Propagate { value, .. } => collect_expr(value, out, count),
        Expr::Catch(value, arm) => {
            collect_expr(value, out, count);
            if let Some(guard) = &arm.guard {
                collect_expr(guard, out, count);
            }
            collect_expr(&arm.body, out, count);
        }
        Expr::Coalesce(lhs, rhs) => {
            collect_expr(lhs, out, count);
            collect_expr(rhs, out, count);
        }
        Expr::If(condition, then, otherwise, _) => {
            collect_condition(condition, out, count);
            collect_block(then, out, count);
            if let Some(otherwise) = otherwise {
                collect_expr(otherwise, out, count);
            }
        }
        Expr::WithProjection {
            accessor,
            args,
            body,
            otherwise,
            ..
        } => {
            collect_callee(*accessor, out, count);
            for arg in args {
                collect_expr(&arg.value, out, count);
            }
            collect_block(body, out, count);
            if let Some(otherwise) = otherwise {
                collect_expr(otherwise, out, count);
            }
        }
        Expr::Match(scrutinee, arms) => {
            collect_expr(scrutinee, out, count);
            for arm in arms {
                if let Some(guard) = &arm.guard {
                    collect_expr(guard, out, count);
                }
                collect_expr(&arm.body, out, count);
            }
        }
        Expr::Loop(_, head, body, _) => {
            match head.as_ref() {
                CheckedLoopHead::Loop => {}
                CheckedLoopHead::While(condition) | CheckedLoopHead::Cursor(condition) => {
                    collect_condition(condition, out, count)
                }
                CheckedLoopHead::For(_, expr) | CheckedLoopHead::ComptimeFor(_, expr) => {
                    collect_expr(expr, out, count)
                }
                CheckedLoopHead::Expanded(blocks) => {
                    for block in blocks {
                        collect_block(block, out, count);
                    }
                }
            }
            collect_block(body, out, count);
        }
        Expr::Transfer { value, .. } => {
            if let Some(value) = value {
                collect_expr(value, out, count);
            }
        }
    }
}

pub(super) fn call_graph(program: &CheckedProgram) -> Vec<BTreeSet<usize>> {
    let count = program.functions.len();
    let mut edges = vec![BTreeSet::new(); count];
    for (index, function) in program.functions.iter().enumerate() {
        collect_block(&function.body, &mut edges[index], count);
    }
    edges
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

    let edges = call_graph(program);
    let cyclic = cyclic_functions(&edges);
    let owners = recursive_unit_owners(program, &edges, &cyclic);
    // Default to the defining file except where a recursive caller needs
    // visibility into helpers borrowing its stack slots.
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, function) in program.functions.iter().enumerate() {
        if program.gpu.device_functions.contains(&FnId(index))
            || function.boundary == FunctionBoundary::CImport
            || function.accessor.is_some()
        {
            continue;
        }
        let file = program.functions[owners[index]].span.file;
        let key = if file.0 == u32::MAX {
            "builtin".to_owned()
        } else {
            sources.get(file).path.display().to_string()
        };
        groups.entry(key).or_default().push(index);
    }
    if groups.len() <= 1 {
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
    let symbols = stable_fn_symbols(program, sources);
    let new_unit = || {
        ModuleEmitter::new(
            native,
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
                let f = &program.functions[id.0];
                mask_operator(f)
                    || ((inline_leaves || unit.callbacks.contains(id)) && scalar_leaf(f))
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
    glue.emit_entry(&mir, entry)?;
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
