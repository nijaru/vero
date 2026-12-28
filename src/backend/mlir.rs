//! Textual LLVM-dialect lowering. Source lookup is limited to trap locations.

mod aggregate;
mod arena;
mod builtins;
mod call;
mod comptime;
mod compute;
mod debug;
mod deque;
mod drop;
mod erasure;
mod expr;
mod ffi;
mod float;
mod flow;
mod gpu;
mod hash;
mod hosted;
mod io;
mod list;
mod map;
mod math;
mod net;
mod numeric;
mod pattern;
mod place;
mod pool;
mod reorder;
mod scope;
mod set;
mod simd;
mod sync;
mod sync_chan;
mod table;
mod text;
mod time;

use super::layout::{self, RANGE, UNIT, VIEW};
use crate::checked::{
    Acquisition, BinaryOp, CallTarget, CheckedArgument, CheckedArm, CheckedBlock, CheckedCondition,
    CheckedExpr, CheckedExprKind as Expr, CheckedLocal, CheckedLoopHead, CheckedParam,
    CheckedPattern, CheckedPatternKind as Pattern, CheckedPlace, CheckedProgram, CheckedStmt,
    CleanupStep, Constant, DeferId, Exit, ExprId, FnId, LocalId, LoopId, ParamIntent, PoolKind,
    Projection, Type, UnaryOp, VariantId,
};
use crate::diag::{DiagClass, Diagnostic, Result, SourceMap, Span};
use crate::lower::{DropBody, NativeProgram};
use drop::{DropReadiness, Temporary};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub(super) enum Entry<'a> {
    Executable(FnId),
    Library,
    Tests(&'a [usize]),
}

pub(super) fn lower(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> Result<String> {
    lower_with_ffi(native, sources, entry, triple, data_layout).map(|(mlir, _)| mlir)
}

pub(super) fn lower_with_ffi(
    native: &NativeProgram,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> Result<(String, String)> {
    let program = &native.checked;
    let cyclic = cyclic_functions(&call_graph(program));
    let mut module = Module::new(
        native,
        sources,
        triple,
        matches!(entry, Entry::Tests(_)),
        false,
        None,
        &cyclic,
    );
    for (index, function) in program.functions.iter().enumerate() {
        if program.gpu.device_functions.contains(&FnId(index)) {
            continue;
        }
        use crate::checked::FunctionBoundary;
        match function.boundary {
            FunctionBoundary::CImport => continue,
            FunctionBoundary::CExport => module.export_c(FnId(index)),
            _ => {}
        }
        if function.accessor.is_some() {
            continue; // Activated inline at a checked projection site, never called by ABI.
        }
        let linkage =
            if matches!(entry, Entry::Library) && native.library_exports.contains(&FnId(index)) {
                ""
            } else {
                "internal "
            };
        module.emit_function(index, &format!("{linkage}@vero_fn_{index}"));
    }
    match entry {
        Entry::Executable(id) => module.main(id),
        Entry::Library => {}
        Entry::Tests(tests) => module.test_harness(tests),
    }
    let mut erasure_globals = String::new();
    module.emit_vtables(&native.vtables, &mut erasure_globals);
    module.emit_drop_glue();
    module.finish_module(triple, data_layout, &erasure_globals, &native.vtables, None)
}

pub(super) fn lower_cgus_with_ffi(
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
        let (text, c_source) = lower_with_ffi(native, sources, entry, triple, data_layout)?;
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
        let (text, c_source) = lower_with_ffi(native, sources, entry, triple, data_layout)?;
        return Ok((vec![("program".into(), text)], c_source));
    }

    let fn_symbols = stable_fn_symbols(program, sources);
    let mut entry_caps = EntryCapabilities::default();
    let mut units = Vec::with_capacity(groups.len() + 1);
    let mut all_drop_types = Vec::new();
    for (cgu_index, (group_name, fn_ids)) in groups.into_iter().enumerate() {
        let mut module = Module::new(
            native,
            sources,
            triple,
            matches!(entry, Entry::Tests(_)),
            true,
            Some(&fn_symbols),
            &cyclic,
        );
        let mut defined = BTreeSet::new();
        for index in fn_ids {
            defined.insert(FnId(index));
            let sym = format!("@{}", fn_symbols[index]);
            module.emit_function(index, &sym);
        }
        // Keep one linkable definition. Imported bodies participate in this
        // unit's content key, so editing an imported leaf invalidates its
        // optimized callers. At -O0 only expose primitive mask operators and
        // static callbacks so ordinary edits keep maximum object reuse.
        let imports: Vec<_> = module
            .referenced_fns
            .difference(&defined)
            .copied()
            .filter(|id| {
                let f = &program.functions[id.0];
                mask_operator(f)
                    || ((inline_leaves || module.direct_callbacks.contains(id)) && scalar_leaf(f))
            })
            .collect();
        for id in imports {
            defined.insert(id);
            module.emit_function(id.0, &format!("available_externally @{}", fn_symbols[id.0]));
        }
        entry_caps.include(&module.functions);
        all_drop_types.extend(module.drop_worklist.iter().cloned());
        let (text, _) = module.finish_module(
            triple,
            data_layout,
            "",
            &native.vtables,
            Some((&defined, false)),
        )?;
        let stem = format!(
            "cgu_{cgu_index}_{}",
            crate::util::sha256_hex16(group_name.as_bytes())
        );
        units.push((stem, text));
    }

    // Emit the glue CGU: entry point, vtables, and all drop glue definitions.
    let mut glue = Module::new(
        native,
        sources,
        triple,
        matches!(entry, Entry::Tests(_)),
        true,
        Some(&fn_symbols),
        &cyclic,
    );
    glue.entry_caps = entry_caps;
    for ty in &all_drop_types {
        let _ = glue.drop_id(ty);
    }
    match entry {
        Entry::Executable(id) => glue.main(id),
        Entry::Library => {}
        Entry::Tests(tests) => glue.test_harness(tests),
    }
    let mut erasure_globals = String::new();
    glue.emit_vtables(&native.vtables, &mut erasure_globals);
    glue.emit_drop_glue();
    let empty_defined = BTreeSet::new();
    let (glue_text, c_source) = glue.finish_module(
        triple,
        data_layout,
        &erasure_globals,
        &native.vtables,
        Some((&empty_defined, true)),
    )?;
    units.push(("cgu_glue".into(), glue_text));
    Ok((units, c_source))
}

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
fn mask_operator(f: &crate::checked::CheckedFunction) -> bool {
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
            .map(|p| parameter_abi(program, p))
            .collect();
        let ret = layout::of(program, &function.call_type()).ir;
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

impl<'p> Module<'p> {
    fn new(
        native: &'p NativeProgram,
        sources: &'p SourceMap,
        triple: &str,
        test_entry: bool,
        external_symbols: bool,
        fn_symbols: Option<&'p [String]>,
        cyclic: &'p [bool],
    ) -> Self {
        let program = &native.checked;
        Self {
            program,
            test_entry,
            drop_paths: &native.drop_paths,
            drop_hooks: &native.drop_hooks,
            debug_hooks: &native.debug_hooks,
            drop_ids: BTreeMap::new(),
            drop_worklist: Vec::new(),
            lowering_error: None,
            sources,
            globals: BTreeMap::new(),
            entry_caps: EntryCapabilities::default(),
            functions: String::new(),
            oversized: Cell::new(false),
            alloc: false,
            alloc_zeroed: false,
            box_zst: BTreeSet::new(),
            table_zst: false,
            arena_runtime: false,
            sync_runtime: false,
            hosted_sync_runtime: false,
            scope_runtime: false,
            affinity_runtime: false,
            task_entries: BTreeMap::new(),
            time_runtime: false,
            uses_pool_identity: false,
            io_runtime: false,
            net_runtime: false,
            host_runtime: false,
            gpu_runtime: false,
            cyclic,
            gpu_dialect: super::shader::Dialect::for_target(triple),
            ffi: ffi::Foreign::default(),
            external_symbols,
            fn_symbols,
            referenced_fns: BTreeSet::new(),
            direct_callbacks: BTreeSet::new(),
            referenced_drops: BTreeSet::new(),
            referenced_vtables: BTreeSet::new(),
        }
    }

    fn emit_function(&mut self, index: usize, symbol: &str) {
        let function = &self.program.functions[index];
        let ret = function.call_type();
        let mut emitter = Function::new(self, ret);
        if emitter.module.cyclic[index] {
            emitter.inline_attr = " attributes {passthrough = [\"noinline\"]}";
        } else if mask_operator(function) {
            emitter.inline_attr = " attributes {passthrough = [\"alwaysinline\"]}";
        }
        emitter.uses_unsafe = function.boundary != crate::checked::FunctionBoundary::Safe;
        emitter.locals(
            DropBody::Function(FnId(index)),
            &function.locals,
            &function.params,
            &function.once_captures,
        );
        emitter.block(&function.body);
        emitter.finish(symbol, &function.params);
    }

    pub(super) fn fn_symbol(&mut self, id: FnId) -> String {
        if let Some(symbols) = self.fn_symbols {
            self.referenced_fns.insert(id);
            symbols[id.0].clone()
        } else {
            format!("vero_fn_{}", id.0)
        }
    }

    pub(super) fn drop_symbol(&mut self, id: usize) -> String {
        if self.external_symbols {
            let sym = self.stable_drop_name(id);
            self.referenced_drops.insert(sym.clone());
            sym
        } else {
            format!("vero_drop_{id}")
        }
    }

    pub(super) fn drop_def_symbol(&self, id: usize) -> String {
        if self.external_symbols {
            format!("@{}", self.stable_drop_name(id))
        } else {
            format!("internal @vero_drop_{id}")
        }
    }

    fn stable_drop_name(&self, id: usize) -> String {
        let ty = &self.drop_worklist[id];
        let hash = crate::util::sha256_hex16(format!("{ty:?}").as_bytes());
        format!("vero_d_{hash}")
    }

    fn finish_module(
        self,
        triple: &str,
        data_layout: &str,
        erasure_globals: &str,
        vtables: &[crate::lower::Vtable],
        cgu: Option<(&BTreeSet<FnId>, bool)>,
    ) -> Result<(String, String)> {
        if let Some(diagnostic) = self.lowering_error {
            return Err(diagnostic);
        }
        if self.oversized.get() {
            return Err(Diagnostic::new(
                "V0607",
                DiagClass::ImplementationLimit,
                "native layout exceeds the addressable object size",
            ));
        }
        let mut text = format!(
            "module attributes {{llvm.target_triple = {triple:?}, llvm.data_layout = {data_layout:?}}} {{\n"
        );
        text.push_str(
            r#"  llvm.func @__vero_trap(!llvm.ptr, i64, !llvm.ptr, i64, i64, i64) attributes {passthrough = ["cold", "noreturn", "nounwind"]}
  llvm.func @__vero_io_init()
  llvm.func @__vero_test_confirm(i32, !llvm.ptr, i64)
  llvm.func @__vero_test_index() -> i64
  llvm.func @__vero_compare_bytes(!llvm.ptr, i64, !llvm.ptr, i64) -> i32
  llvm.func @__vero_str_boundary(!llvm.ptr, i64, i64) -> i32
  llvm.func @__vero_dealloc(!llvm.ptr, i64, i64)
  llvm.func @__vero_hash_write(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_report_append(!llvm.ptr, i64, i64, !llvm.ptr, i64) -> i64
  llvm.func @__vero_report_finish(!llvm.ptr, i64)
  llvm.func @__vero_report_status() -> i32
  llvm.func @__vero_debug_new() -> !llvm.ptr
  llvm.func @__vero_debug_append(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_debug_str(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_debug_u64(!llvm.ptr, i64, i32)
  llvm.func @__vero_debug_f64(!llvm.ptr, f64, i32)
  llvm.func @__vero_debug_finish(!llvm.ptr, i32)
"#,
        );
        text.push_str(text::DECLARATIONS);
        if self.arena_runtime {
            text.push_str(
                r#"  llvm.func @__vero_arena_new(i64) -> !llvm.ptr
  llvm.func @__vero_arena_alloc(!llvm.ptr, i64, i64) -> !llvm.ptr
  llvm.func @__vero_arena_reset(!llvm.ptr)
  llvm.func @__vero_arena_free(!llvm.ptr)
"#,
            );
        }
        if self.alloc {
            text.push_str("  llvm.func @__vero_alloc(i64, i64) -> !llvm.ptr\n");
        }
        if self.alloc_zeroed {
            text.push_str("  llvm.func @__vero_alloc_zeroed(i64, i64) -> !llvm.ptr\n");
        }
        if self.io_runtime {
            text.push_str(io::DECLARATIONS);
        }
        if self.net_runtime {
            text.push_str(net::DECLARATIONS);
        }
        if self.host_runtime {
            text.push_str(hosted::DECLARATIONS);
        }
        if self.gpu_runtime {
            text.push_str(gpu::RUNTIME);
        }
        if self.sync_runtime {
            text.push_str(sync::RUNTIME);
        }
        if self.hosted_sync_runtime {
            text.push_str(sync_chan::RUNTIME);
        }
        if self.scope_runtime {
            text.push_str(scope::RUNTIME);
        }
        if self.affinity_runtime {
            text.push_str(scope::AFFINITY_RUNTIME);
        }
        if self.time_runtime {
            text.push_str(time::RUNTIME);
        }
        if self.uses_pool_identity {
            text.push_str("  llvm.func @__vero_pool_next_id() -> i32\n");
            text.push_str("  llvm.func @__vero_pool_release_id(i32)\n");
        }
        if self.table_zst {
            text.push_str(
                "  llvm.mlir.global private @table_zst(0 : i64) {alignment = 8 : i64} : i64\n",
            );
        }
        if let Some((defined, is_glue)) = cgu {
            let symbols = self.fn_symbols.expect("CGU mode has fn_symbols");
            for &id in &self.referenced_fns {
                if defined.contains(&id) {
                    continue;
                }
                let f = &self.program.functions[id.0];
                let params = f
                    .params
                    .iter()
                    .map(|p| parameter_abi(self.program, p))
                    .collect::<Vec<_>>()
                    .join(", ");
                let ret_ir = layout::of(self.program, &f.call_type()).ir;
                let ret = abi_type(&ret_ir).map_or(String::new(), |ty| format!(" -> {ty}"));
                writeln!(text, "  llvm.func @{}({params}){ret}", symbols[id.0]).unwrap();
            }
            if !is_glue {
                for drop_sym in &self.referenced_drops {
                    writeln!(text, "  llvm.func @{drop_sym}(!llvm.ptr)").unwrap();
                }
                for &vtable_idx in &self.referenced_vtables {
                    let ir = format!(
                        "!llvm.array<{} x ptr>",
                        vtables[vtable_idx].methods.len() + 1
                    );
                    writeln!(
                        text,
                        "  llvm.mlir.global external constant @vero_vtable_{vtable_idx}() : {ir}"
                    )
                    .unwrap();
                }
            }
        }
        text.push_str(erasure_globals);
        self.emit_box_zst(&mut text);
        let mut globals = self.globals.into_iter().collect::<Vec<_>>();
        globals.sort_unstable_by_key(|(_, index)| *index);
        for (bytes, index) in globals {
            write!(
                text,
                "  llvm.mlir.global private constant @bytes_{index}(\""
            )
            .unwrap();
            for byte in &bytes {
                write!(text, "\\{byte:02X}").unwrap();
            }
            writeln!(text, "\") : !llvm.array<{} x i8>", bytes.len()).unwrap();
        }
        // Keep only used declarations, including address-taken runtime functions.
        let used: BTreeSet<_> = super::sysroot::references(&self.functions).collect();
        let mut text: String = text
            .split_inclusive('\n')
            .filter(|line| {
                !line.trim_start().starts_with("llvm.func @__vero_")
                    || line
                        .split_once('@')
                        .and_then(|(_, decl)| decl.split_once('('))
                        .is_some_and(|(name, _)| used.contains(name))
            })
            .collect();
        for declaration in self.ffi.declarations.values() {
            text.push_str(declaration);
        }
        text.push_str(&self.functions);
        text.push_str("}\n");
        Ok((text, self.ffi.c_source()))
    }
}

struct Module<'p> {
    test_entry: bool,
    program: &'p CheckedProgram,
    drop_paths: &'p BTreeMap<DropBody, crate::lower::DropPaths>,
    drop_hooks: &'p BTreeMap<Type, FnId>,
    debug_hooks: &'p crate::lower::DebugHooks,
    drop_ids: BTreeMap<Type, Option<usize>>,
    drop_worklist: Vec<Type>,
    lowering_error: Option<Diagnostic>,
    sources: &'p SourceMap,
    globals: BTreeMap<Vec<u8>, usize>,
    entry_caps: EntryCapabilities,
    functions: String,
    oversized: Cell<bool>,
    alloc: bool,
    alloc_zeroed: bool,
    box_zst: BTreeSet<u64>,
    table_zst: bool,
    arena_runtime: bool,
    sync_runtime: bool,
    hosted_sync_runtime: bool,
    scope_runtime: bool,
    affinity_runtime: bool,
    task_entries: BTreeMap<(FnId, Type), usize>,
    time_runtime: bool,
    uses_pool_identity: bool,
    io_runtime: bool,
    net_runtime: bool,
    host_runtime: bool,
    gpu_runtime: bool,
    cyclic: &'p [bool],
    gpu_dialect: Option<super::shader::Dialect>,
    ffi: ffi::Foreign,
    external_symbols: bool,
    fn_symbols: Option<&'p [String]>,
    referenced_fns: BTreeSet<FnId>,
    direct_callbacks: BTreeSet<FnId>,
    referenced_drops: BTreeSet<String>,
    referenced_vtables: BTreeSet<usize>,
}

#[derive(Clone)]
struct Value {
    name: String,
    ir: String,
}

struct LoopTarget {
    next: usize,
    end: usize,
    temporary_depth: usize,
}

struct Function<'m, 'p> {
    module: &'m mut Module<'p>,
    ret: Type,
    next_value: usize,
    next_label: usize,
    live: bool,
    incoming: BTreeSet<usize>,
    constants: BTreeMap<String, Value>,
    prologue: String,
    code: String,
    frame: Frame<'p>,
    inline_attr: &'static str,
    uses_unsafe: bool,
}

#[derive(Default)]
struct Frame<'p> {
    locals: Vec<Value>,
    local_types: &'p [CheckedLocal],
    indirect_slots: BTreeSet<crate::checked::LocalId>,
    defers: BTreeMap<DeferId, (&'p CheckedExpr, usize)>,
    gpu_scopes: Vec<(usize, Value)>,
    loops: BTreeMap<LoopId, LoopTarget>,
    suspension: Option<Suspension>,
    projections: Vec<ProjectionContinuation>,
    drop_readiness: Vec<Option<DropReadiness>>,
    temporaries: Vec<Temporary>,
    guard_inputs: BTreeMap<ExprId, std::ops::Range<usize>>,
    cancel_contexts: BTreeMap<ExprId, Value>,
}

struct PatternInput {
    value: Value,
    borrowed: Option<Value>,
    owned: Option<Value>,
    temporary: Option<usize>,
}
struct Suspension {
    result: Type,
    binding_ptr: Value,
    body: usize,
    site_selector: Value,
    sites: Vec<usize>,
    finished: usize,
}

struct ProjectionContinuation {
    binding: crate::checked::LocalId,
    selector: Value,
    resume: usize,
    arg_temporaries: std::ops::Range<usize>,
    // Each ordinary early exit has a static continuation containing the
    // remainder of that exit's checked cleanup and its original transfer.
    early: Vec<usize>,
}

/// Direct static callees in a checked body. Accessors count too; they are
/// not emitted, so a false cycle through one only adds `noinline`.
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

fn call_graph(program: &CheckedProgram) -> Vec<BTreeSet<usize>> {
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
fn cyclic_functions(edges: &[BTreeSet<usize>]) -> Vec<bool> {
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

fn abi_type(ir: &str) -> Option<&str> {
    (ir != UNIT).then_some(ir)
}

fn indirect(param: &CheckedParam) -> bool {
    indirect_input(param.intent, &param.ty)
}

fn indirect_input(intent: ParamIntent, ty: &Type) -> bool {
    !matches!(ty, Type::Dyn(_))
        && (intent.access() == ParamIntent::Mut
            || (intent.access() == ParamIntent::Read && read_indirect(ty)))
}

fn read_indirect(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Array { .. }
            | Type::Sync(crate::checked::SyncKind::Atomic, _)
            | Type::Tuple(_)
            | Type::Struct(..)
            | Type::Enum(..)
            | Type::Option(_)
            | Type::Result { .. }
            | Type::Map { .. }
            | Type::Table(crate::checked::TableKind::Owned, _)
            | Type::Pool(PoolKind::Pool, _)
            | Type::List(_)
            | Type::Deque(_)
            | Type::Box(_)
            | Type::Scope
            | Type::Arena
    )
}

fn parameter_abi(program: &CheckedProgram, param: &CheckedParam) -> String {
    input_abi(program, param.intent, &param.ty)
}

fn input_abi(program: &CheckedProgram, intent: ParamIntent, ty: &Type) -> String {
    if indirect_input(intent, ty) {
        "!llvm.ptr".into()
    } else {
        layout::of(program, ty).ir
    }
}

impl<'m, 'p> Function<'m, 'p> {
    fn new(module: &'m mut Module<'p>, ret: Type) -> Self {
        Self {
            module,
            ret,
            next_value: 0,
            next_label: 0,
            live: true,
            incoming: BTreeSet::new(),
            constants: BTreeMap::new(),
            prologue: String::new(),
            code: String::new(),
            frame: Frame::default(),
            inline_attr: "",
            uses_unsafe: false,
        }
    }

    fn finish(self, symbol: &str, params: &[CheckedParam]) {
        let allow_noalias = !self.uses_unsafe
            && !params
                .iter()
                .any(|p| contains_raw_ptr(self.module.program, &p.ty));
        let args = params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let abi = parameter_abi(self.module.program, p);
                let noalias = allow_noalias
                    && p.intent.access() == ParamIntent::Mut
                    && p.regions.is_empty()
                    && indirect(p)
                    && !contains_sync(self.module.program, &p.ty);
                if noalias {
                    format!("%arg{i}: {abi} {{llvm.noalias}}")
                } else {
                    format!("%arg{i}: {abi}")
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        self.finish_abi(symbol, &args);
    }

    fn allocate_locals(
        &mut self,
        body: DropBody,
        locals: &'p [CheckedLocal],
        params: &[CheckedParam],
        once_captures: &[LocalId],
    ) {
        self.frame.local_types = locals;
        let paths = self.module.drop_paths.get(&body);
        let mut arguments = vec![None; locals.len()];
        for (i, param) in params.iter().enumerate() {
            arguments[param.local.0] = Some((i, param));
        }
        for (index, (local, arg)) in locals.iter().zip(arguments).enumerate() {
            let id = LocalId(index);
            let saved_pointer = self.frame.indirect_slots.contains(&id);
            // Validate the layout even when the ABI supplies storage.
            let layout =
                (!local.borrowed && !saved_pointer).then(|| self.checked_layout(&local.ty));
            let owned = layout.is_some()
                && arg.is_none_or(|(_, param)| {
                    param.intent == ParamIntent::Take || once_captures.contains(&id)
                });
            let readiness = if owned {
                self.allocate_drop_readiness(&local.ty, paths.and_then(|p| p.get(&id)))
            } else {
                None
            };
            self.frame.drop_readiness.push(readiness);

            // An indirect argument already is the local's address. Projection
            // accessors instead save the pointer across suspension and re-entry.
            let slot = if let Some((i, param)) = arg
                && indirect(param)
                && !saved_pointer
            {
                Value {
                    name: format!("%arg{i}"),
                    ir: "!llvm.ptr".into(),
                }
            } else if let Some(layout) = layout {
                if layout.size >= 16
                    && layout.align < 16
                    && contains_simd(self.module.program, &local.ty)
                {
                    self.slot_aligned(&layout.ir, 16)
                } else {
                    self.slot(&layout.ir)
                }
            } else {
                self.slot("!llvm.ptr")
            };
            self.frame.locals.push(slot);
        }
    }

    fn locals(
        &mut self,
        body: DropBody,
        locals: &'p [CheckedLocal],
        params: &[CheckedParam],
        once_captures: &[LocalId],
    ) {
        self.allocate_locals(body, locals, params, once_captures);
        for (i, param) in params.iter().enumerate() {
            if !indirect(param) {
                let arg = Value {
                    name: format!("%arg{i}"),
                    ir: parameter_abi(self.module.program, param),
                };
                self.store(&self.frame.locals[param.local.0].clone(), &arg);
            }
            self.set_local_live(param.local, true);
        }
    }

    fn checked_layout(&self, ty: &Type) -> layout::Layout {
        let layout = layout::of(self.module.program, ty);
        if layout.size > i64::MAX as u64 {
            self.module.oversized.set(true);
        }
        layout
    }

    fn ty(&self, ty: &Type) -> String {
        self.checked_layout(ty).ir
    }

    pub(super) fn fn_symbol(&mut self, id: FnId) -> String {
        self.module.fn_symbol(id)
    }

    pub(super) fn call_fn(&mut self, id: FnId, args: &[Value], ret_ir: &str) -> Value {
        let sym = self.module.fn_symbol(id);
        self.call(&sym, args, ret_ir)
    }

    fn name(&mut self) -> String {
        let id = self.next_value;
        self.next_value += 1;
        format!("%v{id}")
    }

    fn emit(&mut self, op: impl std::fmt::Display) {
        assert!(self.live);
        writeln!(self.code, "    {op}").unwrap();
    }

    fn value(&mut self, ir: &str, op: impl std::fmt::Display) -> Value {
        let name = self.name();
        self.emit(format_args!("{name} = {op}"));
        Value {
            name,
            ir: ir.into(),
        }
    }

    fn slot(&mut self, ir: &str) -> Value {
        self.slot_with_alignment(ir, None)
    }

    fn slot_aligned(&mut self, ir: &str, alignment: u64) -> Value {
        self.slot_with_alignment(ir, Some(alignment))
    }

    fn slot_with_alignment(&mut self, ir: &str, alignment: Option<u64>) -> Value {
        let one = self.int("i64", 1).name;
        let ptr = self.name();
        if let Some(alignment) = alignment {
            writeln!(
                self.prologue,
                "    {ptr} = llvm.alloca {one} x {ir} {{alignment = {alignment} : i64}} : (i64) -> !llvm.ptr"
            )
            .unwrap();
        } else {
            writeln!(
                self.prologue,
                "    {ptr} = llvm.alloca {one} x {ir} : (i64) -> !llvm.ptr"
            )
            .unwrap();
        }
        Value {
            name: ptr,
            ir: "!llvm.ptr".into(),
        }
    }

    fn store(&mut self, ptr: &Value, value: &Value) {
        self.emit(format_args!(
            "llvm.store {}, {} : {}, !llvm.ptr",
            value.name, ptr.name, value.ir
        ));
    }

    fn load(&mut self, ptr: &Value, ir: &str) -> Value {
        self.value(
            ir,
            format_args!("llvm.load {} : !llvm.ptr -> {ir}", ptr.name),
        )
    }

    fn load_volatile(&mut self, ptr: &Value, ir: &str) -> Value {
        self.value(
            ir,
            format_args!("llvm.load volatile {} : !llvm.ptr -> {ir}", ptr.name),
        )
    }

    fn store_volatile(&mut self, ptr: &Value, value: &Value) {
        self.emit(format_args!(
            "llvm.store volatile {}, {} : {}, !llvm.ptr",
            value.name, ptr.name, value.ir
        ));
    }

    fn spill(&mut self, value: &Value) -> Value {
        let ptr = self.slot(&value.ir);
        self.store(&ptr, value);
        ptr
    }

    // Define each typed constant once in the entry block, even if its first
    // use is in a branch. Only operand-free operations can be hoisted here.
    fn constant(&mut self, ir: &str, op: impl std::fmt::Display) -> Value {
        let op = format!("{op} : {ir}");
        if let Some(value) = self.constants.get(&op) {
            return value.clone();
        }
        let value = Value {
            name: self.name(),
            ir: ir.into(),
        };
        writeln!(self.prologue, "    {} = {op}", value.name).unwrap();
        self.constants.insert(op, value.clone());
        value
    }

    fn int(&mut self, ir: &str, n: impl std::fmt::Display) -> Value {
        self.constant(ir, format_args!("llvm.mlir.constant({n} : {ir})"))
    }

    fn boolean(&mut self, value: bool) -> Value {
        self.int("i1", u8::from(value))
    }

    fn zero(&mut self, ir: &str) -> Value {
        self.constant(ir, "llvm.mlir.zero")
    }

    fn unit(&mut self) -> Value {
        self.zero(UNIT)
    }

    fn gep(&mut self, ptr: &Value, elem: &str, indices: &str, dynamic_types: &str) -> Value {
        self.value("!llvm.ptr", format_args!("llvm.getelementptr {}[{indices}] : (!llvm.ptr{dynamic_types}) -> !llvm.ptr, {elem}", ptr.name))
    }

    fn element_ptr(&mut self, ptr: &Value, elem: &str, index: &Value) -> Value {
        self.gep(ptr, elem, &index.name, &format!(", {}", index.ir))
    }

    // Disjoint initialized ranges. LLVM permits null pointers for a zero-length
    // memcpy; zero-sized elements need no storage even for a nonzero count.
    fn copy_elements(&mut self, dst: &Value, src: &Value, count: &Value, stride: u64) {
        if stride == 0 {
            return;
        }
        let stride = self.int("i64", stride);
        let size = self.op("mul", count, &stride);
        self.emit(format_args!(
            "\"llvm.intr.memcpy\"({}, {}, {}) <{{isVolatile = false}}> : (!llvm.ptr, !llvm.ptr, i64) -> ()",
            dst.name, src.name, size.name,
        ));
    }

    fn bytes(&mut self, bytes: &[u8]) -> (Value, Value) {
        let index = self.module.globals.len();
        let index = *self.module.globals.entry(bytes.to_vec()).or_insert(index);
        let ptr = self.constant(
            "!llvm.ptr",
            format_args!("llvm.mlir.addressof @bytes_{index}"),
        );
        let len = self.int("i64", bytes.len());
        (ptr, len)
    }

    fn call(&mut self, symbol: &str, args: &[Value], ret: &str) -> Value {
        self.emit_call(&format!("@{symbol}"), "", args, ret)
    }

    fn emit_call(&mut self, callee: &str, pointer_abi: &str, args: &[Value], ret: &str) -> Value {
        let values = args
            .iter()
            .map(|value| value.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let types = args
            .iter()
            .map(|value| value.ir.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        if let Some(ret) = abi_type(ret) {
            self.value(
                ret,
                format_args!("llvm.call {callee}({values}) : {pointer_abi}({types}) -> {ret}"),
            )
        } else {
            self.emit(format_args!(
                "llvm.call {callee}({values}) : {pointer_abi}({types}) -> ()"
            ));
            self.unit()
        }
    }

    fn label(&mut self) -> usize {
        let label = self.next_label;
        self.next_label += 1;
        label
    }

    fn begin(&mut self, label: usize) -> bool {
        self.begin_block(label, None)
    }

    fn begin_block(&mut self, label: usize, argument: Option<&Value>) -> bool {
        assert!(!self.live);
        self.live = self.incoming.contains(&label);
        if self.live {
            write!(self.code, "  ^bb{label}").unwrap();
            if let Some(arg) = argument {
                write!(self.code, "({}: {})", arg.name, arg.ir).unwrap();
            }
            self.code.push_str(":\n");
        }
        self.live
    }

    // Branch results travel on the incoming edge. Unit carries no data.
    fn joined(&mut self, label: usize, ir: &str) -> Option<Value> {
        let arg = abi_type(ir).map(|ir| Value {
            name: self.name(),
            ir: ir.into(),
        });
        self.begin_block(label, arg.as_ref())
            .then(|| arg.unwrap_or_else(|| self.unit()))
    }

    fn jump(&mut self, label: usize) {
        self.branch(label, None);
    }

    fn jump_with(&mut self, label: usize, value: &Value) {
        self.branch(label, abi_type(&value.ir).map(|_| value));
    }

    fn branch(&mut self, label: usize, argument: Option<&Value>) {
        if let Some(arg) = argument {
            self.emit(format_args!(
                "llvm.br ^bb{label}({} : {})",
                arg.name, arg.ir
            ));
        } else {
            self.emit(format_args!("llvm.br ^bb{label}"));
        }
        self.incoming.insert(label);
        self.live = false;
    }

    fn conditional(&mut self, condition: &Value, yes: usize, no: usize) {
        self.emit(format_args!(
            "llvm.cond_br {}, ^bb{yes}, ^bb{no}",
            condition.name
        ));
        self.incoming.extend([yes, no]);
        self.live = false;
    }

    fn unreachable(&mut self) {
        self.emit("llvm.unreachable");
        self.live = false;
    }

    fn ret(&mut self, value: &Value) {
        if abi_type(&value.ir).is_some() {
            self.emit(format_args!("llvm.return {} : {}", value.name, value.ir));
        } else {
            self.emit("llvm.return");
        }
        self.live = false;
    }

    fn trap(&mut self, span: Span, message: &str) {
        let (path, line, col) = if span.file.0 == u32::MAX {
            (b"<builtin>".as_slice(), 0, 0)
        } else {
            let source = self.module.sources.get(span.file);
            let (line, col) = source.position(span.start);
            (source.path.as_os_str().as_encoded_bytes(), line, col)
        };
        let (file, file_len) = self.bytes(path);
        let (msg, msg_len) = self.bytes(message.as_bytes());
        let line = self.int("i64", line);
        let col = self.int("i64", col);
        self.call(
            "__vero_trap",
            &[msg, msg_len, file, file_len, line, col],
            UNIT,
        );
        self.unreachable();
    }

    fn require(&mut self, valid: &Value, span: Span, message: &str) {
        let good = self.label();
        let bad = self.label();
        self.conditional(valid, good, bad);
        self.begin(bad);
        self.trap(span, message);
        self.begin(good);
    }

    fn finish_abi(self, symbol: &str, args: &str) {
        assert!(!self.live, "checked function must terminate");
        let result = self.ty(&self.ret);
        let result = abi_type(&result).map_or(String::new(), |ty| format!(" -> {ty}"));
        let attrs = self.inline_attr;
        writeln!(
            self.module.functions,
            "  llvm.func {symbol}({args}){result}{attrs} {{\n{}{}  }}",
            self.prologue, self.code
        )
        .unwrap();
    }
}

fn contains_raw_ptr(program: &CheckedProgram, ty: &Type) -> bool {
    any_type(program, ty, false, &|t| matches!(t, Type::RawPtr(..)))
}

fn contains_sync(program: &CheckedProgram, ty: &Type) -> bool {
    any_type(program, ty, false, &|t| matches!(t, Type::Sync(..)))
}

fn contains_simd(program: &CheckedProgram, ty: &Type) -> bool {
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

#[derive(Default)]
struct EntryCapabilities {
    env: bool,
    report: bool,
}

impl EntryCapabilities {
    fn include(&mut self, functions: &str) {
        for symbol in super::sysroot::references(functions) {
            self.env |= super::consumes_argv(symbol);
            self.report |= symbol.starts_with("__vero_report_");
        }
    }
}
