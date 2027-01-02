//! GPU source emission from verified structured MIR. Host admission,
//! device access and participation have already been checked, including calls.
use crate::checked::gpu::{GpuOp, GpuType};
use crate::checked::*;
use crate::diag::{DiagClass, Diagnostic, Result, Span};
use crate::mir::{
    AggregateKind, BlockId, Body, CallPlan, DeviceInst, Edge, Inst, InstKind, LocalKind,
    MirBuiltinOp, MirCallTarget, MirConstantValue, MirModule, MirTy, ObligationOp, PlaceId,
    PlaceProjection, Region, RegionTree, RepeatLen, Specialized, StoreTarget, Structure,
    Terminator, ValueId, ValueProjection,
};
use std::collections::BTreeMap;
use std::fmt::Write;
type Module = MirModule<Type, Specialized>;

const PRELUDE: &str = r#"
using vero_i8 = signed char;
static_assert(sizeof(long) == 8, "Vero GPU i64 ABI");
struct Context { uint3 group; uint3 lane; uint3 groups; uint3 block; };
template<class T> struct DeviceView { VERO_DEVICE T *data; long len; };
template<class T, ulong N> struct Lanes { T data[N]; };
template<class T> VERO_FN T vero_read(DeviceView<T> v, long i) {
    return (i >= 0 && i < v.len) ? v.data[i] : T{};
}
template<class T> VERO_FN void vero_write(DeviceView<T> v, long i, T x) {
    if (i >= 0 && i < v.len) v.data[i] = x;
}
template<class T, ulong N> VERO_FN Lanes<T, N> splat(T x) {
    Lanes<T, N> result;
    for (ulong i = 0; i < N; ++i) result.data[i] = x;
    return result;
}
struct IndexOption { uint tag; long index; };
VERO_FN ulong mask_bits(bool mask) { return ulong(mask); }
template<ulong N> VERO_FN ulong mask_bits(Lanes<bool, N> mask) {
    ulong bits = 0;
    for (ulong i = 0; i < N; ++i) bits |= ulong(mask.data[i]) << i;
    return bits;
}
template<class T> VERO_FN T masked_load(DeviceView<T> v, long base, bool mask, T fallback) {
    return mask ? vero_read(v, base) : fallback;
}
template<class T> VERO_FN void masked_store(DeviceView<T> v, long base, bool mask, T value) {
    if (mask) vero_write(v, base, value);
}
template<class T, ulong N> VERO_FN Lanes<T, N> masked_load(DeviceView<T> v, long base, Lanes<bool, N> mask, Lanes<T, N> fallback) {
    for (ulong i = 0; i < N; ++i)
        if (mask.data[i]) fallback.data[i] = vero_read(v, base + long(i));
    return fallback;
}
template<class T, ulong N> VERO_FN void masked_store(DeviceView<T> v, long base, Lanes<bool, N> mask, Lanes<T, N> value) {
    for (ulong i = 0; i < N; ++i)
        if (mask.data[i]) vero_write(v, base + long(i), value.data[i]);
}
"#;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Dialect {
    Metal,
    Cuda,
}

impl Dialect {
    pub(super) fn for_target(triple: &str) -> Option<Self> {
        if triple.contains("darwin") || triple.contains("apple-macos") {
            Some(Self::Metal)
        } else if triple.contains("linux") {
            Some(Self::Cuda)
        } else if triple.is_empty() {
            Some(if cfg!(target_os = "linux") {
                Self::Cuda
            } else {
                Self::Metal
            })
        } else {
            None
        }
    }

    fn binding(self, ty: &str, name: &str, index: usize, buffer: bool) -> String {
        match (self, buffer) {
            (Self::Metal, true) => format!("device {ty}* {name} [[buffer({index})]]"),
            (Self::Metal, false) => format!("constant {ty}& {name} [[buffer({index})]]"),
            (Self::Cuda, true) => format!("{ty}* {name}"),
            (Self::Cuda, false) => format!("{ty} {name}"),
        }
    }

    fn sizes(self) -> &'static str {
        match self {
            Self::Metal => "constant long* sizes [[buffer(0)]]",
            Self::Cuda => "const long* sizes",
        }
    }
}

pub(super) fn source(
    program: &CheckedProgram,
    mir: &Module,
    kernel: FnId,
    dialect: Dialect,
) -> Result<String> {
    let f = &program.functions[kernel.0];
    let [rows, cols] = program.gpu.kernels[&kernel]
        .shape
        .each_ref()
        .map(|d| d.as_const_integer().expect("specialized GPU shape"));
    let mut m = Shader::new(program, mir, dialect);
    let entry = m.function(kernel, false)?;
    let mut signature = vec![dialect.sizes().to_owned()];
    let mut args = vec!["true".to_owned()];
    for (i, p) in f.params.iter().enumerate().skip(1) {
        let name = format!("a{i}");
        if let Some((GpuType::Span | GpuType::MutSpan, [t])) = program.gpu.descriptor(&p.ty) {
            let ty = m.transfer_type(t, p.span)?;
            signature.push(dialect.binding(&ty, &name, i, true));
            args.push(format!("DeviceView<{ty}>{{{name}, sizes[{}]}}", i - 1));
        } else {
            let ty = m.transfer_type(&p.ty, p.span)?;
            signature.push(dialect.binding(&ty, &name, i, false));
            args.push(name);
        }
    }
    let block = match dialect {
        Dialect::Metal => format!("uint3{{{cols}, {rows}, 1}}"),
        Dialect::Cuda => "uint3{blockDim.x, blockDim.y, blockDim.z}".into(),
    };
    let body = format!(
        "  VERO_SHARED ulong scratch[{}];\n  Context ctx{{g, l, n, {block}}};\n  {entry}(ctx, scratch, {});\n",
        m.scratch.max(1),
        args.join(", ")
    );
    Ok(m.entry(signature, &body))
}

/// The runtime drives adjacent-pair passes until one subtree remains. The
/// first pass maps directly into pairs; no full mapped tensor is allocated.
pub(super) fn compute_source(
    program: &CheckedProgram,
    mir: &Module,
    dialect: Dialect,
    op: ComputeOp,
    input: &Type,
    output: &Type,
    span: Span,
) -> Result<String> {
    let mut shader = Shader::new(program, mir, dialect);
    let tin = shader.transfer_type(input, span)?;
    let tout = shader.transfer_type(output, span)?;
    let mut signature = vec![dialect.sizes().into()];
    let mut add = |ty: &str, name: &str, buffer| {
        signature.push(dialect.binding(ty, name, signature.len(), buffer))
    };
    add(&tin, "input", true);
    add(&tout, "output", true);
    if op == ComputeOp::HistogramU8 {
        return Ok(shader.entry(signature, HISTOGRAM));
    }
    let (map, reduce) = match op {
        ComputeOp::MapToHost { map: Some(map) } => (map, None),
        ComputeOp::MapReduce {
            map: Some(map),
            reduce: Some(reduce),
        } => (map, Some(reduce)),
        _ => return Err(unsupported(span)),
    };
    if reduce.is_some() {
        add(&tout, "previous", true);
        add("long", "count", false);
        add("uint", "stage", false);
        add(&tout, "seed", false);
    }
    let mut capture = 0;
    let mut callback = |id, arity| -> Result<String> {
        let function = shader.function(id, false)?;
        let mut args = vec!["ctx".into(), "scratch".into()];
        let f = &program.functions[id.0];
        for p in &f.params[..f.params.len() - arity] {
            let name = format!("cap{capture}");
            capture += 1;
            add(&shader.transfer_type(&p.ty, p.span)?, &name, false);
            args.push(name);
        }
        Ok(format!("{function}({}", args.join(", ")))
    };
    let mapper = callback(map, 1)?;
    let map_left = format!("{mapper}, input[j])");
    let mut body = String::from(
        "  Context ctx{g, l, n, uint3{256, 1, 1}};\n  ulong first = ulong(g.x) * 256 + l.x;\n  ulong step = ulong(n.x) * 256;\n",
    );
    if let Some(reduce) = reduce {
        let reducer = callback(reduce, 2)?;
        let combine = format!("{reducer}, left, right)");
        let seed_combine = format!("{reducer}, seed, left)");
        writeln!(
            body,
            r#"  VERO_SHARED ulong scratch[{}];
  ulong len = ulong(count);
  ulong pairs = (len + 1) / 2;
  for (ulong i = first; i < pairs; i += step) {{
    ulong j = 2 * i;
    {tout} left = (stage & 1u) ? {map_left} : previous[j];
    if (++j < len) {{
      {tout} right = (stage & 1u) ? {map_left} : previous[j];
      left = {combine};
    }}
    output[i] = (stage & 2u) ? {seed_combine} : left;
  }}"#,
            shader.scratch.max(1)
        )
        .unwrap();
    } else {
        writeln!(body, "  VERO_SHARED ulong scratch[{}];\n  for (ulong j = first; j < ulong(sizes[0]); j += step) output[j] = {map_left};", shader.scratch.max(1)).unwrap();
    }
    Ok(shader.entry(signature, &body))
}

const HISTOGRAM: &str = r#"  VERO_SHARED VERO_ATOMIC bins[256];
  ulong len = ulong(sizes[0]);
  ulong step = ulong(n.x) * 2048;
  uint lane = l.x;
  for (ulong base = ulong(g.x) * 2048; base < len; base += step) {
    vero_clear(bins[lane]);
    VERO_SYNC();
    for (uint off = lane; off < 2048 && base + off < len; off += 256)
      vero_inc(bins[input[base + off]]);
    VERO_SYNC();
    uint count = vero_count(bins[lane]);
    if (count != 0) vero_merge(output, lane, count);
    VERO_SYNC();
  }
"#;

struct Shader<'p> {
    mir: &'p Module,
    dialect: Dialect,
    program: &'p CheckedProgram,
    declarations: String,
    functions: String,
    aggregates: std::collections::BTreeMap<Type, String>,
    transfers: std::collections::BTreeSet<Type>,
    next: usize,
    scratch: u64,
}

fn unsupported(span: Span) -> Diagnostic {
    Diagnostic::new(
        "V0611",
        DiagClass::ImplementationLimit,
        "checked operation has no native GPU lowering",
    )
    .at(span)
}

impl<'p> Shader<'p> {
    fn new(program: &'p CheckedProgram, mir: &'p Module, dialect: Dialect) -> Self {
        Self {
            program,
            mir,
            dialect,
            declarations: String::new(),
            functions: String::new(),
            aggregates: Default::default(),
            transfers: Default::default(),
            next: 0,
            scratch: 0,
        }
    }

    fn entry(self, mut signature: Vec<String>, body: &str) -> String {
        use super::{cuda, metal};
        let (platform, qualifier, coordinates) = match self.dialect {
            Dialect::Metal => {
                signature.push(metal::COORDINATES.into());
                (metal::PRELUDE, "kernel", "")
            }
            Dialect::Cuda => (cuda::PRELUDE, "extern \"C\" __global__", cuda::COORDINATES),
        };
        format!(
            "{platform}{PRELUDE}{}{}\n{qualifier} void vero_kernel({}) {{\n{coordinates}{body}}}\n",
            self.declarations,
            self.functions,
            signature.join(", ")
        )
    }

    fn name(&mut self, prefix: &str) -> String {
        let id = self.next;
        self.next += 1;
        format!("{prefix}{id}")
    }

    fn transfer_type(&mut self, ty: &Type, span: Span) -> Result<String> {
        let abi = super::layout::layout_of(self.program, ty);
        if abi.size == 0 || abi.size > i64::MAX as u64 {
            return Err(unsupported(span));
        }
        let name = self.ty(ty, span)?;
        if self.transfers.insert(ty.clone()) {
            writeln!(self.declarations, "static_assert(sizeof({name}) == {} && alignof({name}) == {}, \"Vero GPU transfer ABI\");", abi.size, abi.align).unwrap();
        }
        Ok(name)
    }

    fn ty(&mut self, ty: &Type, span: Span) -> Result<String> {
        if let Some((kind, args)) = self.program.gpu.descriptor(ty) {
            return Ok(match kind {
                GpuType::Grid | GpuType::Block => "bool".into(),
                GpuType::Span | GpuType::MutSpan | GpuType::Partition => {
                    format!("DeviceView<{}>", self.ty(&args[0], span)?)
                }
                GpuType::Tile | GpuType::TileRow => {
                    format!("VERO_SHARED_PTR {}*", self.ty(&args[0], span)?)
                }
                _ => return Err(unsupported(span)),
            });
        }
        Ok(match ty {
            Type::Void | Type::Never => "void".into(),
            Type::Bool => "bool".into(),
            Type::Int | Type::I64 | Type::Index(_) => "long".into(),
            Type::UInt | Type::U64 => "ulong".into(),
            Type::I8 => "vero_i8".into(),
            Type::U8 => "uchar".into(),
            Type::I16 => "short".into(),
            Type::U16 => "ushort".into(),
            Type::I32 => "int".into(),
            Type::U32 => "uint".into(),
            Type::F32 => "float".into(),
            Type::F64 if self.dialect == Dialect::Cuda => "double".into(),
            Type::Mask(n) => format!("Lanes<bool, {}>", n.array_length()),
            Type::Simd(t, n) => format!("Lanes<{}, {}>", self.ty(t, span)?, n.array_length()),
            Type::Array { elem, len } => {
                format!("Lanes<{}, {}>", self.ty(elem, span)?, len.array_length())
            }
            Type::Range(t) => {
                return self.aggregate(
                    ty,
                    [t.as_ref(), t.as_ref(), &Type::Bool, &Type::Bool].into_iter(),
                    span,
                );
            }
            Type::Tuple(items) => return self.aggregate(ty, items.iter(), span),
            // Option[Index[N]] has a 32-bit tag followed by an aligned i64 payload.
            Type::Option(inner) if matches!(**inner, Type::Index(_)) => "IndexOption".into(),
            Type::Enum(..) | Type::Option(_) | Type::Result { .. } => {
                if let Some(name) = self.aggregates.get(ty) {
                    return Ok(name.clone());
                }
                let name = self.name("Sum");
                let abi = super::layout::layout_of(self.program, ty);
                let mut members = String::new();
                for variant in super::layout::variants(self.program, ty) {
                    let fields = super::layout::variant_fields(self.program, ty, variant);
                    if fields.is_empty() {
                        continue;
                    }
                    let tuple = Type::Tuple(fields.into_iter().cloned().collect());
                    writeln!(
                        members,
                        "  {} v{};",
                        self.ty(&tuple, span)?,
                        super::layout::variant_tag(variant)
                    )
                    .unwrap();
                }
                let payload = if members.is_empty() {
                    String::new()
                } else {
                    format!("union {{\n{members}}} payload;")
                };
                writeln!(
                    self.declarations,
                    "struct alignas({}) {name} {{ uint tag; {payload} }};",
                    abi.align
                )
                .unwrap();
                self.aggregates.insert(ty.clone(), name.clone());
                name
            }
            Type::Struct(id, _) => {
                return self.aggregate(
                    ty,
                    self.program.structs[id.0].fields.iter().map(|f| &f.ty),
                    span,
                );
            }
            _ => return Err(unsupported(span)),
        })
    }

    fn aggregate<'a>(
        &mut self,
        ty: &Type,
        items: impl Iterator<Item = &'a Type>,
        span: Span,
    ) -> Result<String> {
        if let Some(name) = self.aggregates.get(ty) {
            return Ok(name.clone());
        }
        let name = self.name("Aggregate");
        let mut fields = String::new();
        for (i, t) in items.enumerate() {
            writeln!(fields, "  {} f{i};", self.ty(t, span)?).unwrap();
        }
        writeln!(self.declarations, "struct {name} {{\n{fields}}};").unwrap();
        self.aggregates.insert(ty.clone(), name.clone());
        Ok(name)
    }

    // Call-site instances have distinct bounded scratch. A tile returned by a
    // helper cannot be overwritten by a different call to the same helper.
    fn function(&mut self, id: FnId, reuse_scratch: bool) -> Result<String> {
        let f = &self.program.functions[id.0];
        let symbol = self.name("device_fn");
        let structured = crate::mir::device::legalize_device_body(
            self.program,
            self.mir
                .functions
                .get(&id)
                .ok_or_else(|| unsupported(f.span))?,
        )
        .map_err(|errors| {
            Diagnostic::invalid(
                "V0901",
                format!("device MIR verification failed: {errors:?}"),
            )
        })?;
        let body = &structured.0;
        let Structure::Structured(tree) = &body.structure else {
            return Err(unsupported(f.span));
        };
        let result = self.ty(&body.return_ty, f.span)?;
        let mut params = vec![
            "Context ctx".into(),
            "VERO_SHARED_PTR ulong* scratch".into(),
        ];
        params.resize(body.param_count + 2, String::new());
        for (local, p) in body.locals.iter_enumerated() {
            if let LocalKind::Param { index, intent } = p.kind {
                if intent.access() == ParamIntent::Mut
                    && self.program.gpu.kind(&p.ty) != Some(GpuType::MutSpan)
                {
                    return Err(unsupported(f.span));
                }
                params[index + 2] = format!("{} l{}", self.ty(&p.ty, f.span)?, local.0);
            }
        }
        let mut emit = Emit {
            metal: self,
            body,
            tree,
            span: f.span,
            code: String::new(),
            indent: 1,
            reuse_scratch,
            addresses: Default::default(),
            names: Default::default(),
            match_exit: None,
        };
        emit.declare()?;
        emit.path(body.entry, None, None)?;
        let body = emit.code;
        writeln!(
            self.functions,
            "VERO_FN {result} {symbol}({}) {{\n{body}}}",
            params.join(", ")
        )
        .unwrap();
        Ok(symbol)
    }
}

#[derive(Clone, Copy)]
struct LoopScope {
    header: BlockId,
    continuing: BlockId,
    merge: BlockId,
    latch: bool,
}

struct Emit<'m, 'p> {
    metal: &'m mut Shader<'p>,
    body: &'m Body<Type, Specialized>,
    tree: &'m RegionTree,
    span: Span,
    code: String,
    indent: usize,
    reuse_scratch: bool,
    addresses: BTreeMap<ValueId, PlaceId>,
    names: BTreeMap<ValueId, String>,
    match_exit: Option<(BlockId, Option<String>)>,
}

impl<'m> Emit<'m, '_> {
    fn line(&mut self, text: impl std::fmt::Display) {
        writeln!(self.code, "{:width$}{text}", "", width = 2 * self.indent).unwrap();
    }
    fn declare(&mut self) -> Result<()> {
        // Device captures preserve descriptors by value. Use the operand tuple
        // for both the SSA environment and its backing, not host capture addresses.
        let mut environments = BTreeMap::new();
        for inst in self.body.blocks.iter().flat_map(|b| &b.instructions) {
            match (inst.result, &inst.kind) {
                (Some(v), InstKind::MakeEnvironment(e)) => {
                    let plan = &self.body.semantics.environments[*e];
                    environments.insert(
                        v,
                        Type::Tuple(
                            plan.captures
                                .iter()
                                .map(|c| self.ty(c.value).clone())
                                .collect(),
                        ),
                    );
                }
                (Some(v), InstKind::AddressOf(p)) => {
                    self.addresses.insert(v, *p);
                }
                (Some(v), InstKind::Device(DeviceInst::TotalLanes)) => {
                    self.names.insert(v, format!("step{}", v.0));
                }
                _ => {}
            }
        }
        let mut backings = BTreeMap::new();
        for store in self.body.semantics.stores.iter() {
            if let StoreTarget::Place(p) = store.target
                && let Some(ty) = environments.get(&store.value)
                && self.body.places[p].projections.is_empty()
            {
                backings.insert(self.body.places[p].root, ty.clone());
            }
        }
        for (id, local) in self.body.locals.iter_enumerated() {
            if !matches!(local.kind, LocalKind::Param { .. })
                && !matches!(local.ty, Type::Void | Type::Never)
            {
                let ty = self
                    .metal
                    .ty(backings.get(&id).unwrap_or(&local.ty), self.span)?;
                self.line(format_args!("{ty} l{};", id.0));
            }
        }
        for inst in self.body.blocks.iter().flat_map(|b| &b.instructions) {
            if let (Some(v), InstKind::Acquire(a)) = (inst.result, &inst.kind) {
                let place = &self.body.places[self.body.semantics.accesses[*a].place];
                if place.projections.is_empty()
                    && let Some(ty) = backings.get(&place.root)
                {
                    environments.insert(v, ty.clone());
                }
            }
        }
        for (v, _) in self.body.values.iter_enumerated() {
            if !matches!(self.body.values[v].ty, MirTy::PlaceRef(_))
                && !matches!(self.ty(v), Type::Void | Type::Never)
            {
                let ty = environments.get(&v).unwrap_or_else(|| self.ty(v)).clone();
                let t = self.metal.ty(&ty, self.span)?;
                let name = self
                    .names
                    .entry(v)
                    .or_insert_with(|| format!("s{}", v.0))
                    .clone();
                self.line(format_args!("{t} {name};"));
            }
        }
        Ok(())
    }
    fn ty(&self, v: ValueId) -> &'m Type {
        match &self.body.values[v].ty {
            MirTy::Value(t) | MirTy::PlaceRef(t) => t,
            MirTy::PendingExit(spec) => self.body.semantics.pending_specs[*spec]
                .singleton_payload()
                .and_then(MirTy::as_value)
                .unwrap_or(&Type::Void),
            _ => unreachable!("device value"),
        }
    }
    fn value(&self, v: ValueId) -> Result<String> {
        if let Some(p) = self.addresses.get(&v) {
            return Ok(self.place(*p)?.read());
        }
        self.names
            .get(&v)
            .cloned()
            .ok_or_else(|| unsupported(self.span))
    }
    fn edge(&mut self, e: &Edge, stop: Option<BlockId>, scope: Option<LoopScope>) -> Result<()> {
        // Block arguments are parallel copies, even on a back edge.
        let mut copies = Vec::new();
        for (&param, &arg) in self.body.blocks[e.target].params.iter().zip(&e.arguments) {
            if self.ty(param) == &Type::Void {
                continue;
            }
            let src = self.value(arg)?;
            let tmp = self.metal.name("edge");
            self.line(format_args!("auto {tmp} = {src};"));
            copies.push((self.value(param)?, tmp));
        }
        for (dst, src) in copies {
            self.line(format_args!("{dst} = {src};"));
        }
        self.path(e.target, stop, scope)
    }
    fn path(
        &mut self,
        mut bb: BlockId,
        stop: Option<BlockId>,
        scope: Option<LoopScope>,
    ) -> Result<()> {
        loop {
            if let Some((exit, flag)) = &self.match_exit
                && *exit == bb
            {
                if let Some(flag) = flag {
                    self.line(format!("{flag} = true;"));
                }
                self.line("break;");
                return Ok(());
            }
            if Some(bb) == stop {
                return Ok(());
            }
            if let Some(s) = scope {
                if bb == s.merge {
                    if !s.latch {
                        self.line(format_args!("exit{} = true;", s.header.0));
                    }
                    self.line("break;");
                    return Ok(());
                }
                if !s.latch && bb == s.continuing {
                    self.line("break;");
                    return Ok(());
                }
                if s.latch && bb == s.header {
                    self.line("continue;");
                    return Ok(());
                }
            }
            let marker = self.tree.markers.get(&bb);
            if let Some(&Region::Loop {
                continuing, merge, ..
            }) = marker
                && !scope.is_some_and(|s| s.header == bb)
            {
                let old = std::mem::replace(&mut self.reuse_scratch, true);
                let s = LoopScope {
                    header: bb,
                    continuing,
                    merge,
                    latch: false,
                };
                self.line("for (;;) {");
                self.indent += 1;
                self.line(format_args!("bool exit{} = false;", bb.0));
                self.line("do {");
                self.indent += 1;
                self.path(bb, None, Some(s))?;
                self.indent -= 1;
                self.line("} while (false);");
                self.line(format_args!("if (exit{}) break;", bb.0));
                self.path(continuing, None, Some(LoopScope { latch: true, ..s }))?;
                self.indent -= 1;
                self.line("}");
                self.reuse_scratch = old;
                bb = merge;
                continue;
            }
            let block = &self.body.blocks[bb];
            for inst in &block.instructions {
                self.instruction(inst)?;
            }
            let merge = match marker {
                Some(Region::Selection { merge }) => Some(*merge),
                _ => None,
            };
            let end = merge.or(stop);
            match &block.terminator {
                Terminator::Goto(e) if let Some(join) = merge => {
                    // A successful arm skips the remaining pattern tests, even
                    // from inside a nested selection with its own failure join.
                    // In a loop, propagate a break/continue that left this
                    // match without reaching its join to the loop body.
                    let flag = scope.map(|_| self.metal.name("matched"));
                    if let Some(flag) = &flag {
                        self.line(format_args!("bool {flag} = false;"));
                    }
                    let outer = self.match_exit.replace((join, flag));
                    self.line("do {");
                    self.indent += 1;
                    self.edge(e, end, scope)?;
                    self.indent -= 1;
                    self.line("} while (false);");
                    if let Some((_, Some(flag))) = std::mem::replace(&mut self.match_exit, outer) {
                        self.line(format_args!("if (!{flag}) break;"));
                    }
                }
                Terminator::Goto(e) if e.arguments.is_empty() => {
                    bb = e.target;
                    continue;
                }
                Terminator::Goto(e) => return self.edge(e, stop, scope),
                Terminator::DispatchPending(id) => {
                    let plan = &self.body.semantics.dispatches[*id];
                    if let [arm] = &*plan.arms {
                        return self.edge(&arm.edge, stop, scope);
                    }
                    return Err(unsupported(self.span));
                }
                Terminator::Return(v) => {
                    if let Some(v) = v
                        && self.ty(*v) != &Type::Void
                    {
                        let val = self.value(*v)?;
                        self.line(format_args!("return {val};"));
                    } else {
                        self.line("return;");
                    }
                    return Ok(());
                }
                Terminator::Branch { condition, yes, no } => {
                    let cond = self.value(*condition)?;
                    self.line(format_args!("if ({cond}) {{"));
                    self.indent += 1;
                    self.edge(yes, end, scope)?;
                    self.indent -= 1;
                    self.line("} else {");
                    self.indent += 1;
                    self.edge(no, end, scope)?;
                    self.indent -= 1;
                    self.line("}");
                }
                Terminator::SwitchVariant {
                    value,
                    arms,
                    default,
                } => {
                    let val = self.value(*value)?;
                    for (i, arm) in arms.iter().enumerate() {
                        let prefix = if i == 0 { "" } else { "else " };
                        let tag = super::layout::variant_tag(arm.variant);
                        self.line(format_args!("{prefix}if ({val}.tag == {tag}u) {{"));
                        self.indent += 1;
                        self.edge(&arm.edge, end, scope)?;
                        self.indent -= 1;
                        self.line("}");
                    }
                    if let Some(e) = default {
                        self.line("else {");
                        self.indent += 1;
                        self.edge(e, end, scope)?;
                        self.indent -= 1;
                        self.line("}");
                    }
                }
                Terminator::Unreachable => {
                    self.line("__builtin_unreachable();");
                    return Ok(());
                }
                _ => return Err(unsupported(self.span)),
            }
            let Some(next) = merge else { return Ok(()) };
            bb = next;
        }
    }
    fn indexed(&self, base: String, ty: &Type, index: String) -> Place {
        match self.metal.program.gpu.descriptor(ty) {
            Some((GpuType::Span | GpuType::MutSpan | GpuType::Partition, _)) => {
                Place::Device(base, index)
            }
            Some((GpuType::Tile, [_, _, cols])) => {
                Place::Direct(format!("({base} + ({index}) * {})", cols.array_length()))
            }
            Some((GpuType::TileRow, _)) => Place::Direct(format!("({base})[{index}]")),
            _ => Place::Direct(format!("{base}.data[{index}]")),
        }
    }
    fn place(&self, id: PlaceId) -> Result<Place> {
        let p = &self.body.places[id];
        let mut ty = &self.body.locals[p.root].ty;
        let mut place = Place::Direct(format!("l{}", p.root.0));
        let mut row = false;
        for proj in &p.projections {
            let base = place.read();
            match proj {
                PlaceProjection::Field(i) => {
                    ty = match ty {
                        Type::Tuple(items) => &items[*i],
                        Type::Struct(id, _) => &self.metal.program.structs[id.0].fields[*i].ty,
                        _ => return Err(unsupported(self.span)),
                    };
                    place = Place::Direct(format!("{base}.f{i}"));
                }
                PlaceProjection::Index { index, .. } => {
                    let idx = self.value(*index)?;
                    if row {
                        place = Place::Direct(format!("({base})[{idx}]"));
                        row = false;
                        continue;
                    }
                    place = self.indexed(base, ty, idx);
                    ty = match ty {
                        Type::Simd(t, _) | Type::Array { elem: t, .. } => t,
                        Type::Mask(_) => &Type::Bool,
                        _ => match self.metal.program.gpu.descriptor(ty) {
                            Some((kind, [t, ..])) => {
                                row = kind == GpuType::Tile;
                                t
                            }
                            _ => return Err(unsupported(self.span)),
                        },
                    };
                }
                PlaceProjection::VariantPayload { variant, field } => {
                    place = Place::Direct(self.variant_field(ty, &base, *variant, *field));
                    ty = super::layout::variant_fields(self.metal.program, ty, *variant)[*field];
                }
                _ => return Err(unsupported(self.span)),
            }
        }
        Ok(place)
    }
    fn variant_field(&self, ty: &Type, val: &str, variant: VariantId, field: usize) -> String {
        if matches!(ty,Type::Option(t) if matches!(**t,Type::Index(_))) {
            format!("{val}.index")
        } else {
            format!(
                "{val}.payload.v{}.f{field}",
                super::layout::variant_tag(variant)
            )
        }
    }
    fn store(&mut self, place: Place, op: Option<BinaryOp>, value: ValueId) -> Result<()> {
        let mut rhs = self.value(value)?;
        if let Some(op) = op {
            let ty = self.ty(value);
            rhs = self.typed_binary(op, ty, ty, &place.clone().read(), &rhs)?;
        }
        match place {
            Place::Direct(dst) => self.line(format_args!("{dst} = {rhs};")),
            Place::Device(base, index) => {
                self.line(format_args!("vero_write({base}, {index}, {rhs});"))
            }
        }
        Ok(())
    }
    fn instruction(&mut self, i: &Inst) -> Result<()> {
        use InstKind as I;
        let span = self.body.source.span(i.origin);
        let body = self.body;
        let ty = match i.result.map(|v| &body.values[v].ty) {
            Some(MirTy::Value(t)) => t,
            Some(MirTy::PendingExit(spec)) => body.semantics.pending_specs[*spec]
                .singleton_payload()
                .and_then(MirTy::as_value)
                .unwrap_or(&Type::Void),
            _ => &Type::Void,
        };
        let sem = &self.body.semantics;
        let expr = match &i.kind {
            I::BeginExit { spec, payload, .. } if sem.pending_specs[*spec].is_singleton() => {
                if let Some(v) = payload {
                    self.value(*v)?
                } else {
                    return Ok(());
                }
            }
            I::ExtractPendingPayload { pending, .. } => self.value(*pending)?,
            I::Constant(c) => match sem.constants[*c].value {
                MirConstantValue::Unit => return Ok(()),
                MirConstantValue::Bool(x) => x.to_string(),
                MirConstantValue::Int(x) => format!("{}({}ul)", self.metal.ty(ty, span)?, x as u64),
                MirConstantValue::FloatBits { bits, is_f32: true } => {
                    format!("as_type<float>({bits}u)")
                }
                MirConstantValue::FloatBits { bits, .. } => format!("as_type<double>({bits}ul)"),
                _ => return Err(unsupported(span)),
            },
            I::Acquire(a) => self.place(sem.accesses[*a].place)?.read(),
            I::AddressOf(_)
            | I::Effect(
                ObligationOp::StorageDead { .. }
                | ObligationOp::DropLocal { .. }
                | ObligationOp::DropValue { .. },
            ) => return Ok(()),
            I::Store(s) => {
                let s = &sem.stores[*s];
                let p = match s.target {
                    StoreTarget::Place(p) => p,
                    StoreTarget::Address(v) => {
                        *self.addresses.get(&v).ok_or_else(|| unsupported(span))?
                    }
                };
                return self.store(self.place(p)?, s.op, s.value);
            }
            I::LoadIndex { base, index, .. } => self
                .indexed(
                    self.place(*base)?.read(),
                    &self.body.places[*base].ty,
                    self.value(*index)?,
                )
                .read(),
            I::StoreIndex {
                base, index, value, ..
            } => {
                return self.store(
                    self.indexed(self.value(*base)?, self.ty(*base), self.value(*index)?),
                    None,
                    *value,
                );
            }
            I::Aggregate(kind, fields) => {
                let values = fields
                    .iter()
                    .map(|&v| self.value(v))
                    .collect::<Result<Vec<_>>>()?;
                let name = self.metal.ty(ty, span)?;
                let args = values.join(", ");
                match kind {
                    AggregateKind::Array => format!("{name}{{{{{args}}}}}"),
                    AggregateKind::Repeat(RepeatLen::Concrete(n)) => format!(
                        "splat<{}, {n}>({args})",
                        self.metal.ty(&self.ty(fields[0]).clone(), span)?
                    ),
                    AggregateKind::Repeat(_) => return Err(unsupported(span)),
                    AggregateKind::Variant(v) => {
                        let tag = super::layout::variant_tag(*v);
                        if name == "IndexOption" {
                            format!(
                                "IndexOption{{{tag}u, {}}}",
                                values.first().map_or("0L", String::as_str)
                            )
                        } else {
                            let dst = self.value(i.result.unwrap())?;
                            self.line(format_args!("{dst} = {name}{{}};"));
                            self.line(format_args!("{dst}.tag = {tag}u;"));
                            for (field, val) in values.iter().enumerate() {
                                let lhs = self.variant_field(ty, &dst, *v, field);
                                self.line(format_args!("{lhs} = {val};"));
                            }
                            return Ok(());
                        }
                    }
                    _ => format!("{name}{{{args}}}"),
                }
            }
            I::Project { base, projection } => {
                let src = self.value(*base)?;
                let field = match projection {
                    ValueProjection::Field(n) | ValueProjection::TupleIndex(n) => *n,
                    ValueProjection::RangeStart => 0,
                    ValueProjection::RangeEnd => 1,
                    ValueProjection::RangeInclusive => 2,
                    ValueProjection::RangeOpen => 3,
                };
                if matches!(self.ty(*base), Type::Array { .. }) {
                    format!("{src}.data[{field}]")
                } else {
                    format!("{src}.f{field}")
                }
            }
            I::MakeEnvironment(e) => {
                let caps = sem.environments[*e]
                    .captures
                    .iter()
                    .map(|c| self.value(c.value))
                    .collect::<Result<Vec<_>>>()?;
                format!("{{{}}}", caps.join(", "))
            }
            I::IsVariant { value, variant } => format!(
                "({}.tag == {}u)",
                self.value(*value)?,
                super::layout::variant_tag(*variant)
            ),
            I::VariantField {
                value,
                variant,
                field,
            } => self.variant_field(self.ty(*value), &self.value(*value)?, *variant, *field),
            I::Device(DeviceInst::Barrier { .. }) => "VERO_SYNC()".into(),
            I::Device(DeviceInst::TotalLanes) => concat!(
                "long(ctx.groups.x) * long(ctx.groups.y) * ",
                "long(ctx.block.x) * long(ctx.block.y)"
            )
            .into(),
            I::Device(DeviceInst::GlobalLaneId) => concat!(
                "((long(ctx.group.y) * long(ctx.groups.x) + long(ctx.group.x)) * ",
                "long(ctx.block.y) + long(ctx.lane.y)) * long(ctx.block.x) + long(ctx.lane.x)"
            )
            .into(),
            I::Call(c) => self.call(&sem.calls[*c], span)?,
            I::Unary(op, x) => self.unary(*op, &self.value(*x)?, ty, span)?,
            I::Binary(op, a, b) => {
                let left = self.value(*a)?;
                let right = self.value(*b)?;
                self.typed_binary(*op, self.ty(*a), ty, &left, &right)?
            }
            _ => return Err(unsupported(span)),
        };
        if let Some(v) = i.result
            && ty != &Type::Void
        {
            let dst = self.value(v)?;
            self.line(format_args!("{dst} = {expr};"));
        } else {
            self.line(format_args!("{expr};"));
        }
        Ok(())
    }
    fn unary(&mut self, op: UnaryOp, a: &str, ty: &Type, span: Span) -> Result<String> {
        let metal = self.metal.dialect == Dialect::Metal;
        let symbol = match op {
            UnaryOp::Negate => "-",
            UnaryOp::BitNot if !matches!(ty, Type::Bool | Type::Mask(_)) => "~",
            _ => "!",
        };
        let apply = |t: &Type, x: &str| {
            if metal && op == UnaryOp::Negate && *t == Type::F32 {
                format!("vero_fneg({x})")
            } else {
                format!("({symbol}({x}))")
            }
        };
        match ty {
            Type::Simd(t, n) => self.map_lanes(ty, n.array_length(), span, |i| {
                apply(t, &format!("{a}.data[{i}]"))
            }),
            Type::Mask(n) => self.map_lanes(ty, n.array_length(), span, |i| {
                apply(&Type::Bool, &format!("{a}.data[{i}]"))
            }),
            _ => Ok(apply(ty, a)),
        }
    }
    fn captures(&self, v: ValueId) -> Result<Vec<String>> {
        let Type::Tuple(fields) = self.ty(v) else {
            return Err(unsupported(self.span));
        };
        let env = self.value(v)?;
        Ok((0..fields.len()).map(|i| format!("{env}.f{i}")).collect())
    }
    fn temporary(&mut self, ty: &Type, at: Span, expr: &str) -> Result<String> {
        let name = self.metal.name("v");
        let ty = self.metal.ty(ty, at)?;
        self.line(format_args!("{ty} {name} = {expr};"));
        Ok(name)
    }

    fn typed_binary(
        &mut self,
        op: BinaryOp,
        operand: &Type,
        result: &Type,
        left: &str,
        right: &str,
    ) -> Result<String> {
        let (lane, n) = match operand {
            Type::Simd(t, n) => (t.as_ref(), n),
            Type::Mask(n) => (&Type::Bool, n),
            _ => return Ok(self.binary(op, operand, left, right)),
        };
        let dialect = self.metal.dialect;
        self.map_lanes(result, n.array_length(), self.span, |i| {
            operation(
                dialect,
                op,
                lane,
                &format!("{left}.data[{i}]"),
                &format!("{right}.data[{i}]"),
            )
        })
    }

    fn binary(&self, op: BinaryOp, ty: &Type, left: &str, right: &str) -> String {
        operation(self.metal.dialect, op, ty, left, right)
    }

    fn map_lanes(
        &mut self,
        ty: &Type,
        n: u64,
        span: Span,
        op: impl FnOnce(&str) -> String,
    ) -> Result<String> {
        let result = self.result(ty, span)?.ok_or_else(|| unsupported(span))?;
        let i = self.metal.name("lane");
        let body = op(&i);
        self.line(format_args!(
            "for (ulong {i} = 0; {i} < {n}; ++{i}) {result}.data[{i}] = {body};"
        ));
        Ok(result)
    }

    fn result(&mut self, ty: &Type, span: Span) -> Result<Option<String>> {
        if matches!(ty, Type::Void | Type::Never) {
            return Ok(None);
        }
        let name = self.metal.name("value");
        let ty = self.metal.ty(ty, span)?;
        self.line(format_args!("{ty} {name};"));
        Ok(Some(name))
    }

    fn call(&mut self, call: &CallPlan<Type>, span: Span) -> Result<String> {
        let ty = &call.return_ty;
        let mut args = call.args.iter().collect::<Vec<_>>();
        args.sort_by_key(|a| a.parameter);
        let mut values = args
            .iter()
            .map(|a| self.value(a.value))
            .collect::<Result<Vec<_>>>()?;
        let target = match &call.target {
            MirCallTarget::Function { id, .. }
            | MirCallTarget::Callable {
                direct: Some(id), ..
            } => {
                let mut inputs = vec!["ctx".into(), "scratch".into()];
                if let MirCallTarget::Callable { callee, .. } = call.target {
                    inputs.extend(self.captures(callee)?);
                }
                inputs.extend(values);
                let function = self.metal.function(*id, self.reuse_scratch)?;
                return Ok(format!("{function}({})", inputs.join(", ")));
            }
            MirCallTarget::Builtin(MirBuiltinOp::Checked(op)) => op,
            _ => return Err(unsupported(span)),
        };
        Ok(match target {
            BuiltinOp::IndexWiden => values.remove(0),
            BuiltinOp::MulAdd => {
                let fma = match (self.metal.dialect, ty) {
                    (Dialect::Cuda, Type::F32) => "fmaf",
                    (Dialect::Metal, Type::F32) => "vero_fma",
                    _ => "fma",
                };
                format!("{fma}({})", values.join(", "))
            }
            BuiltinOp::ToBits if matches!(self.ty(args[0].value), Type::Bool | Type::Mask(_)) => {
                format!("mask_bits({})", values[0])
            }
            BuiltinOp::ToBits | BuiltinOp::FromBits => {
                format!("as_type<{}>({})", self.metal.ty(ty, span)?, values[0])
            }
            BuiltinOp::Integer(op) => {
                let dialect = self.metal.dialect;
                if let Type::Simd(lane, n) = ty {
                    let dst = self.metal.ty(lane, span)?;
                    return self.map_lanes(ty, n.array_length(), span, |i| {
                        let a = format!("{}.data[{i}]", values[0]);
                        let b = values.get(1).map(|v| format!("{v}.data[{i}]"));
                        integer_expr(dialect, *op, lane, &dst, &a, b.as_deref())
                    });
                }
                let dst = self.metal.ty(ty, span)?;
                integer_expr(
                    dialect,
                    *op,
                    ty,
                    &dst,
                    &values[0],
                    values.get(1).map(String::as_str),
                )
            }
            BuiltinOp::SimdPreferredWidth(width) => {
                format!("long({})", width.expect("specialized preferred_width"))
            }
            BuiltinOp::Simd(op) => {
                return self.simd(
                    *op,
                    &args
                        .iter()
                        .map(|a| self.ty(a.value).clone())
                        .collect::<Vec<_>>(),
                    &values,
                    ty,
                    span,
                );
            }
            BuiltinOp::Gpu(op) => {
                match op {
                    GpuOp::Groups | GpuOp::Index | GpuOp::Lane => {
                        let input = match op {
                            GpuOp::Groups => "groups",
                            GpuOp::Index => "group",
                            _ => "lane",
                        };
                        format!(
                            "{}{{long(ctx.{input}.x), long(ctx.{input}.y)}}",
                            self.metal.ty(ty, span)?
                        )
                    }
                    GpuOp::Block => "true".into(),
                    GpuOp::Len => format!("{}.len", values[0]),
                    GpuOp::AsSpan => values.remove(0),
                    GpuOp::Partition => values.remove(1),
                    GpuOp::Sync => "VERO_SYNC()".into(),
                    GpuOp::MaskedLoad | GpuOp::MaskedStore => {
                        let function = if *op == GpuOp::MaskedLoad {
                            "masked_load"
                        } else {
                            "masked_store"
                        };
                        format!("{function}({})", values.join(", "))
                    }
                    GpuOp::Tabulate(Some(id)) => {
                        let mut inputs = vec!["ctx".into(), "scratch".into()];
                        inputs.extend(self.captures(args[1].value)?);
                        inputs.extend(["long(ctx.lane.y)".into(), "long(ctx.lane.x)".into()]);
                        let callback = self.metal.function(*id, self.reuse_scratch)?;
                        let Some((GpuType::Tile, [t, r, c])) =
                            self.metal.program.gpu.descriptor(ty)
                        else {
                            return Err(unsupported(span));
                        };
                        let cols = c.array_length();
                        let cells = r
                            .array_length()
                            .checked_mul(cols)
                            .ok_or_else(|| unsupported(span))?;
                        let size = super::layout::layout_of(self.metal.program, t).size;
                        let words = cells
                            .checked_mul(size)
                            .ok_or_else(|| unsupported(span))?
                            .div_ceil(8);
                        let offset = self.metal.scratch;
                        self.metal.scratch =
                            offset.checked_add(words).ok_or_else(|| unsupported(span))?;
                        let name = self.metal.name("tile");
                        let ty = self.metal.ty(ty, span)?;
                        self.line(format_args!(
                            "{ty} {name} = reinterpret_cast<{ty}>(scratch + {offset});"
                        ));
                        if self.reuse_scratch {
                            // All lanes must finish reading the preceding iteration
                            // before this instance overwrites its scratch cells.
                            self.line("VERO_SYNC();");
                        }
                        self.line(format_args!("{name}[long(ctx.lane.y) * {cols} + long(ctx.lane.x)] = {callback}({});", inputs.join(", ")));
                        self.line("VERO_SYNC();");
                        return Ok(name);
                    }
                    _ => return Err(unsupported(span)),
                }
            }
            _ => return Err(unsupported(span)),
        })
    }

    fn simd(
        &mut self,
        op: SimdOp,
        args: &[Type],
        v: &[String],
        ty: &Type,
        span: Span,
    ) -> Result<String> {
        let arg_ty = |i: usize| &args[i];
        match op {
            SimdOp::MaskFrom | SimdOp::FromArray => {
                return Ok(if matches!(*ty, Type::Simd(..) | Type::Mask(_)) {
                    v[0].clone()
                } else {
                    format!("{}.data[0]", v[0])
                });
            }
            SimdOp::Widen | SimdOp::ExactOrTrap | SimdOp::RoundTo => {
                return if let Type::Simd(dest, n) = ty {
                    let lane = self.metal.ty(dest, span)?;
                    self.map_lanes(ty, n.array_length(), span, |i| {
                        format!("static_cast<{lane}>({}.data[{i}])", v[0])
                    })
                } else {
                    Ok(format!(
                        "static_cast<{}>({})",
                        self.metal.ty(ty, span)?,
                        v[0]
                    ))
                };
            }
            SimdOp::ToArray => {
                return if matches!(arg_ty(0), Type::Simd(..)) {
                    Ok(v[0].clone())
                } else {
                    self.map_lanes(ty, 1, span, |_| v[0].clone())
                };
            }
            SimdOp::Splat => {
                return if let Type::Simd(t, n) = ty {
                    Ok(format!(
                        "splat<{}, {}>({})",
                        self.metal.ty(t, span)?,
                        n.array_length(),
                        v[0]
                    ))
                } else {
                    Ok(v[0].clone())
                };
            }
            SimdOp::Compare(cmp) if !matches!(arg_ty(0), Type::Simd(..)) => {
                return Ok(operation(self.metal.dialect, cmp, arg_ty(0), &v[0], &v[1]));
            }
            SimdOp::Select if *arg_ty(0) == Type::Bool => {
                return Ok(format!("({} ? {} : {})", v[0], v[1], v[2]));
            }
            SimdOp::Extract => {
                return Ok(if matches!(arg_ty(0), Type::Simd(..) | Type::Mask(_)) {
                    format!("{}.data[{}]", v[0], v[1])
                } else {
                    v[0].clone()
                });
            }
            SimdOp::Replace if !matches!(arg_ty(0), Type::Simd(..)) => return Ok(v[2].clone()),
            SimdOp::ReduceSum
            | SimdOp::ReduceWrappingSum
            | SimdOp::ReduceMin
            | SimdOp::ReduceMax
                if !matches!(arg_ty(0), Type::Simd(..) | Type::Mask(_)) =>
            {
                return Ok(v[0].clone());
            }
            SimdOp::MaskPrefix => {
                return if *ty == Type::Bool {
                    Ok(format!("({} > 0)", v[0]))
                } else if let Type::Mask(n) = ty {
                    self.map_lanes(ty, n.array_length(), span, |i| {
                        format!("((long){i} < {})", v[0])
                    })
                } else {
                    Err(unsupported(span))
                };
            }
            SimdOp::MaskFirst => {
                let none = super::layout::variant_tag(VariantId::None);
                let some = super::layout::variant_tag(VariantId::Some);
                if *arg_ty(0) == Type::Bool {
                    return Ok(format!("IndexOption{{{} ? {some}u : {none}u, 0L}}", v[0]));
                }
                let Type::Mask(n) = arg_ty(0) else {
                    return Err(unsupported(span));
                };
                let result = self.temporary(ty, span, &format!("{{{none}u, 0L}}"))?;
                let i = self.metal.name("lane");
                self.line(format_args!(
                    "for (ulong {i} = 0; {i} < {}; ++{i}) if ({}.data[{i}]) {{ {result}.tag = {some}u; {result}.index = long({i}); break; }}",
                    n.array_length(),
                    v[0]
                ));
                return Ok(result);
            }
            SimdOp::MaskCount => {
                return if *arg_ty(0) == Type::Bool {
                    Ok(format!("({} ? 1L : 0L)", v[0]))
                } else if let Type::Mask(n) = arg_ty(0) {
                    let acc = self.temporary(&Type::Int, span, "0L")?;
                    let i = self.metal.name("lane");
                    self.line(format_args!(
                        "for (ulong {i} = 0; {i} < {}; ++{i}) if ({}.data[{i}]) {acc} += 1L;",
                        n.array_length(),
                        v[0]
                    ));
                    Ok(acc)
                } else {
                    Err(unsupported(span))
                };
            }
            _ => {}
        }
        let (lane, n) = match arg_ty(usize::from(op == SimdOp::Select)) {
            Type::Simd(lane, n) => (lane.as_ref(), n),
            Type::Mask(n) if matches!(op, SimdOp::ReduceMin | SimdOp::ReduceMax) => {
                (&Type::Bool, n)
            }
            _ => return Err(unsupported(span)),
        };
        let n = n.array_length();
        let dialect = self.metal.dialect;
        match op {
            SimdOp::Compare(cmp) => self.map_lanes(ty, n, span, |i| {
                operation(
                    dialect,
                    cmp,
                    lane,
                    &format!("{}.data[{i}]", v[0]),
                    &format!("{}.data[{i}]", v[1]),
                )
            }),
            SimdOp::Select => self.map_lanes(ty, n, span, |i| {
                format!(
                    "{}.data[{i}] ? {}.data[{i}] : {}.data[{i}]",
                    v[0], v[1], v[2]
                )
            }),
            SimdOp::Replace => {
                let result = self.temporary(ty, span, &v[0])?;
                self.line(format_args!("{result}.data[{}] = {};", v[1], v[2]));
                Ok(result)
            }
            SimdOp::ReduceSum
            | SimdOp::ReduceWrappingSum
            | SimdOp::ReduceMin
            | SimdOp::ReduceMax => {
                let result = self.temporary(ty, span, &format!("{}.data[0]", v[0]))?;
                let i = self.metal.name("lane");
                let b = format!("{}.data[{i}]", v[0]);
                let expr = if op == SimdOp::ReduceWrappingSum {
                    let dst = self.metal.ty(lane, span)?;
                    integer_expr(
                        dialect,
                        IntegerOp::WrappingAdd,
                        lane,
                        &dst,
                        &result,
                        Some(&b),
                    )
                } else if *lane == Type::Bool {
                    let combine = if op == SimdOp::ReduceMin {
                        BinaryOp::BitAnd
                    } else {
                        BinaryOp::BitOr
                    };
                    self.binary(combine, lane, &result, &b)
                } else if op == SimdOp::ReduceSum {
                    self.binary(BinaryOp::Add, lane, &result, &b)
                } else {
                    let comparison = if op == SimdOp::ReduceMin {
                        BinaryOp::Lt
                    } else {
                        BinaryOp::Gt
                    };
                    let cmp = binary(comparison);
                    let test = self.binary(comparison, lane, &result, &b);
                    let base = format!("{test} ? {result} : {b}");
                    if matches!(*ty, Type::F32 | Type::F64) {
                        let bits = if *ty == Type::F32 { "int" } else { "long" };
                        let eq = self.binary(BinaryOp::Eq, lane, &result, &b);
                        format!(
                            "{result} != {result} ? {result} : ({b} != {b} ? {b} : ({eq} ? (as_type<{bits}>({result}) {cmp} as_type<{bits}>({b}) ? {result} : {b}) : ({base})))"
                        )
                    } else {
                        base
                    }
                };
                self.line(format_args!(
                    "for (ulong {i} = 1; {i} < {n}; ++{i}) {result} = {expr};"
                ));
                Ok(result)
            }
            _ => Err(unsupported(span)),
        }
    }
}

fn integer_expr(
    dialect: Dialect,
    op: IntegerOp,
    ty: &Type,
    dst: &str,
    a: &str,
    b: Option<&str>,
) -> String {
    use IntegerOp::*;
    let (signed, width) = ty.integer_layout().unwrap();
    let bits = match width {
        8 => "uchar",
        16 => "ushort",
        32 => "uint",
        _ => "ulong",
    };
    // Narrow unsigned operands otherwise promote to signed int before multiplication.
    let work = if width == 64 { "ulong" } else { "uint" };
    if op == CountOnes {
        let count = match dialect {
            Dialect::Cuda if width == 64 => "__popcll",
            Dialect::Cuda => "__popc",
            Dialect::Metal => "popcount",
        };
        return format!("{dst}({count}({work}({bits}({a}))))");
    }
    let b = b.expect("checked binary integer operation");
    let token = match op {
        WrappingAdd => "+",
        WrappingSub => "-",
        WrappingMul => "*",
        WrappingShl => "<<",
        WrappingShr => ">>",
        CountOnes => unreachable!(),
    };
    let right = if matches!(op, WrappingShl | WrappingShr) {
        format!("({work}({b}) & {}u)", width - 1)
    } else {
        format!("{work}({b})")
    };
    if signed && op == WrappingShr {
        return format!("{dst}(({a}) >> {right})");
    }
    format!("as_type<{dst}>({bits}({work}({a}) {token} {right}))")
}

#[derive(Clone)]
enum Place {
    Direct(String),
    Device(String, String),
}
impl Place {
    fn read(self) -> String {
        match self {
            Self::Direct(name) => name,
            Self::Device(base, index) => format!("vero_read({base}, {index})"),
        }
    }
}

fn operation(dialect: Dialect, op: BinaryOp, ty: &Type, a: &str, b: &str) -> String {
    if *ty == Type::Bool && matches!(op, BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor) {
        return format!("bool(uint({a}) {} uint({b}))", binary(op));
    }
    if dialect == Dialect::Metal && *ty == Type::F32 {
        return match op {
            BinaryOp::Add => format!("vero_fadd({a}, {b})"),
            BinaryOp::Sub => format!("vero_fsub({a}, {b})"),
            BinaryOp::Mul => format!("vero_fmul({a}, {b})"),
            BinaryOp::Div => format!("vero_fdiv({a}, {b})"),
            BinaryOp::Eq => format!("vero_feq({a}, {b})"),
            BinaryOp::Ne => format!("(!vero_feq({a}, {b}))"),
            BinaryOp::Lt => format!("vero_flt({a}, {b})"),
            BinaryOp::Gt => format!("vero_flt({b}, {a})"),
            BinaryOp::Le => format!("(vero_flt({a}, {b}) || vero_feq({a}, {b}))"),
            BinaryOp::Ge => format!("(vero_flt({b}, {a}) || vero_feq({a}, {b}))"),
            _ => unreachable!("checked floating point operation"),
        };
    }
    format!("({a} {} {b})", binary(op))
}

fn binary(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Rem => "%",
        BinaryOp::And => "&&",
        BinaryOp::Or => "||",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::Shl => "<<",
        BinaryOp::Shr => ">>",
        BinaryOp::BitAnd => "&",
        BinaryOp::BitOr => "|",
        BinaryOp::BitXor => "^",
    }
}
