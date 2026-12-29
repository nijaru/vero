//! GPU source emission from specialized checked expressions. Host admission,
//! device access and participation have already been checked, including calls.
use crate::checked::gpu::{GpuOp, GpuType};
use crate::checked::*;
use crate::diag::{DiagClass, Diagnostic, Result, Span};
use std::fmt::Write;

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

pub(super) fn source(program: &CheckedProgram, kernel: FnId, dialect: Dialect) -> Result<String> {
    let f = &program.functions[kernel.0];
    let [rows, cols] = program.gpu.kernels[&kernel]
        .shape
        .each_ref()
        .map(|d| d.as_const_integer().expect("specialized GPU shape"));
    let mut m = Shader::new(program, dialect);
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
    dialect: Dialect,
    op: ComputeOp,
    input: &Type,
    output: &Type,
    span: Span,
) -> Result<String> {
    let mut shader = Shader::new(program, dialect);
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
    fn new(program: &'p CheckedProgram, dialect: Dialect) -> Self {
        Self {
            program,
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
            Type::Tuple(items) => return self.aggregate(ty, items.iter(), span),
            // Option[Index[N]] has a 32-bit tag followed by an aligned i64 payload.
            Type::Option(inner) if matches!(**inner, Type::Index(_)) => "IndexOption".into(),
            // Transport a checked sum by its native representation. Sum
            // construction and deconstruction additionally need tag lowering.
            Type::Enum(..) | Type::Option(_) | Type::Result { .. } => {
                if let Some(name) = self.aggregates.get(ty) {
                    return Ok(name.clone());
                }
                let name = self.name("Sum");
                let abi = super::layout::layout_of(self.program, ty);
                writeln!(
                    self.declarations,
                    "struct alignas({}) {name} {{ uchar payload[{}]; }};",
                    abi.align, abi.size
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
        let result = self.ty(&f.return_ty, f.span)?;
        let mut params = vec![
            "Context ctx".into(),
            "VERO_SHARED_PTR ulong* scratch".into(),
        ];
        for p in &f.params {
            if p.intent.access() == ParamIntent::Mut
                && self.program.gpu.kind(&p.ty) != Some(GpuType::MutSpan)
            {
                // Device descriptors share backing storage even by value.
                // Other mutable parameters require writeback, not a copy.
                return Err(unsupported(p.span));
            }
            params.push(format!("{} l{}", self.ty(&p.ty, p.span)?, p.local.0));
        }
        let mut emit = Emit {
            metal: self,
            f,
            code: String::new(),
            indent: 1,
            reuse_scratch,
        };
        emit.block(
            &f.body,
            if f.return_ty == Type::Void {
                Dest::Discard
            } else {
                Dest::Return
            },
        )?;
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
enum Dest<'a> {
    Discard,
    Set(&'a str),
    Return,
}

struct Emit<'m, 'p> {
    metal: &'m mut Shader<'p>,
    f: &'p CheckedFunction,
    code: String,
    indent: usize,
    reuse_scratch: bool,
}

impl Emit<'_, '_> {
    fn line(&mut self, text: impl std::fmt::Display) {
        writeln!(self.code, "{:width$}{text}", "", width = 2 * self.indent).unwrap();
    }

    fn temporary(&mut self, ty: &Type, at: Span, expr: &str) -> Result<String> {
        let name = self.metal.name("v");
        let ty = self.metal.ty(ty, at)?;
        self.line(format_args!("{ty} {name} = {expr};"));
        Ok(name)
    }

    fn deliver(&mut self, dest: Dest<'_>, value: &str) {
        if value.is_empty() {
            return;
        }
        match dest {
            Dest::Set(target) => self.line(format_args!("{target} = {value};")),
            Dest::Return => self.line(format_args!("return {value};")),
            Dest::Discard => self.line(format_args!("(void)({value});")),
        }
    }

    fn block(&mut self, b: &CheckedBlock, dest: Dest<'_>) -> Result<()> {
        for s in &b.statements {
            match s {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise: None,
                } => {
                    let expr = self.expr(value)?;
                    self.bind(pattern, &expr)?;
                }
                CheckedStmt::Assign { place, op, value } => {
                    // The checked assignment prepares its payload before the destination.
                    let rhs = self.evaluated(value)?;
                    let lhs = self.place(place)?;
                    match lhs {
                        Place::Direct(name) => {
                            let rhs = op
                                .map_or(rhs.clone(), |op| self.binary(op, &place.ty, &name, &rhs));
                            self.line(format_args!("{name} = {rhs};"));
                        }
                        Place::Device(base, index) => {
                            let rhs = op.map_or(rhs.clone(), |op| {
                                self.binary(
                                    op,
                                    &place.ty,
                                    &format!("vero_read({base}, {index})"),
                                    &rhs,
                                )
                            });
                            let ty = self.metal.ty(&place.ty, place.span)?;
                            self.line(format_args!("vero_write({base}, {index}, {ty}({rhs}));"));
                        }
                    }
                }
                CheckedStmt::Expression(e) => {
                    let value = self.expr(e)?;
                    self.deliver(Dest::Discard, &value);
                    if e.ty == Type::Never {
                        return Ok(());
                    }
                }
                _ => return Err(unsupported(b.span)),
            }
        }
        if let Some(e) = &b.tail {
            let v = self.expr(e)?;
            self.deliver(dest, &v);
        }
        Ok(())
    }

    fn bind(&mut self, p: &CheckedPattern, from: &str) -> Result<()> {
        match &p.kind {
            CheckedPatternKind::Bind(id) => {
                let ty = self.metal.ty(&self.f.locals[id.0].ty, p.span)?;
                self.line(format_args!("{ty} l{} = {from};", id.0));
            }
            CheckedPatternKind::Tuple(items) => {
                for (i, p) in items.iter().enumerate() {
                    self.bind(p, &format!("{from}.f{i}"))?;
                }
            }
            CheckedPatternKind::Wildcard => self.deliver(Dest::Discard, from),
            _ => return Err(unsupported(p.span)),
        }
        Ok(())
    }

    fn place(&mut self, place: &CheckedPlace) -> Result<Place> {
        let mut root = format!("l{}", place.root.0);
        let mut ty = self.f.locals[place.root.0].ty.clone();
        for (i, part) in place.projections.iter().enumerate() {
            match (part, &ty) {
                (Projection::Field(i), Type::Tuple(items)) => {
                    root = format!("{root}.f{i}");
                    ty = items[*i].clone();
                }
                (Projection::Field(i), Type::Struct(id, _)) => {
                    root = format!("{root}.f{i}");
                    ty = self.metal.program.structs[id.0].fields[*i].ty.clone();
                }
                (Projection::Index(index), _) => {
                    let index = self.evaluated(index)?;
                    match self.metal.program.gpu.descriptor(&ty) {
                        Some((GpuType::Span | GpuType::MutSpan, _)) => {
                            return Ok(Place::Device(root, index));
                        }
                        Some((GpuType::Tile, [_, _, cols])) => {
                            root = format!("({root} + ({index}) * {})", cols.array_length());
                            if let Some(Projection::Index(col)) = place.projections.get(i + 1) {
                                let col = self.evaluated(col)?;
                                root = format!("({root})[{col}]");
                            }
                            return Ok(Place::Direct(root));
                        }
                        Some((GpuType::TileRow, _)) => {
                            return Ok(Place::Direct(format!("({root})[{index}]")));
                        }
                        _ => match ty {
                            Type::Array { elem, .. } => {
                                root = format!("{root}.data[{index}]");
                                ty = *elem;
                            }
                            _ => return Err(unsupported(place.span)),
                        },
                    }
                }
                _ => return Err(unsupported(place.span)),
            }
        }
        Ok(Place::Direct(root))
    }

    fn expr(&mut self, e: &CheckedExpr) -> Result<String> {
        use CheckedExprKind as E;
        let ty = &e.ty;
        let span = e.span;
        let code = match &e.kind {
            E::Literal(c) => self.literal(c, ty, span)?,
            E::Const(id) => self.literal(&self.metal.program.consts[id.0].value, ty, span)?,
            E::Place(p) => return Ok(self.place(p)?.read()),
            E::Tuple(items) | E::Array(items) => {
                let mut values = vec![];
                for item in items {
                    values.push(self.evaluated(item)?);
                }
                let fields = values.join(", ");
                let name = self.metal.ty(ty, span)?;
                if matches!(e.kind, E::Array(_)) {
                    format!("{name}{{{{{fields}}}}}")
                } else {
                    format!("{name}{{{fields}}}")
                }
            }
            E::Record(id, fields) => {
                let name = self.result(ty, span)?.ok_or_else(|| unsupported(span))?;
                if fields.len() != self.metal.program.structs[id.0].fields.len() {
                    return Err(unsupported(span));
                }
                for (i, item) in fields {
                    let value = self.expr(item)?;
                    self.line(format_args!("{name}.f{i} = {value};"));
                }
                return Ok(name);
            }
            E::Project(base, p) => {
                let src = self.evaluated(base)?;
                match p {
                    Projection::Field(i)
                        if matches!(base.ty, Type::Tuple(_) | Type::Struct(..)) =>
                    {
                        format!("{src}.f{i}")
                    }
                    Projection::Index(index) => {
                        let index = self.evaluated(index)?;
                        match self.metal.program.gpu.descriptor(&base.ty) {
                            Some((GpuType::Span | GpuType::MutSpan, _)) => {
                                format!("vero_read({src}, {index})")
                            }
                            Some((GpuType::Tile, [_, _, c])) => {
                                format!("({src} + ({index}) * {})", c.array_length())
                            }
                            Some((GpuType::TileRow, _)) => format!("({src})[{index}]"),
                            _ if matches!(base.ty, Type::Array { .. }) => {
                                format!("{src}.data[{index}]")
                            }
                            _ => return Err(unsupported(span)),
                        }
                    }
                    _ => return Err(unsupported(span)),
                }
            }
            E::Unary(op, a) => {
                let a = self.evaluated(a)?;
                let metal = self.metal.dialect == Dialect::Metal;
                if metal && *op == UnaryOp::Negate && *ty == Type::F32 {
                    return Ok(format!("vero_fneg({a})"));
                }
                let op = match op {
                    UnaryOp::Negate => "-",
                    UnaryOp::BitNot if matches!(ty, Type::Bool | Type::Mask(_)) => "!",
                    UnaryOp::BitNot => "~",
                    UnaryOp::Not => "!",
                };
                if let Type::Simd(lane, n) = ty {
                    return self.map_lanes(ty, n.array_length(), span, |i| {
                        if metal && op == "-" && **lane == Type::F32 {
                            format!("vero_fneg({a}.data[{i}])")
                        } else {
                            format!("{op}{a}.data[{i}]")
                        }
                    });
                }
                if let Type::Mask(n) = ty {
                    return self
                        .map_lanes(ty, n.array_length(), span, |i| format!("{op}{a}.data[{i}]"));
                }
                format!("({op}({a}))")
            }
            E::Binary(op @ (BinaryOp::And | BinaryOp::Or), a, b) => {
                let initial = self.expr(a)?;
                let cond = self.temporary(&Type::Bool, span, &initial)?;
                let invert = if *op == BinaryOp::Or { "!" } else { "" };
                self.line(format_args!("if ({invert}{cond}) {{"));
                self.indent += 1;
                let right = self.expr(b)?;
                self.deliver(Dest::Set(&cond), &right);
                self.indent -= 1;
                self.line("}");
                return Ok(cond);
            }
            E::Binary(op, a, b) => {
                let left = self.evaluated(a)?;
                let right = self.evaluated(b)?;
                let dialect = self.metal.dialect;
                if let Type::Simd(lane, n) = ty {
                    return self.map_lanes(ty, n.array_length(), span, |i| {
                        operation(
                            dialect,
                            *op,
                            lane,
                            &format!("{left}.data[{i}]"),
                            &format!("{right}.data[{i}]"),
                        )
                    });
                }
                if let Type::Mask(n) = ty {
                    return self.map_lanes(ty, n.array_length(), span, |i| {
                        let l = format!("{left}.data[{i}]");
                        let r = format!("{right}.data[{i}]");
                        operation(dialect, *op, &Type::Bool, &l, &r)
                    });
                }
                self.binary(*op, &a.ty, &left, &right)
            }
            E::Block(b) => {
                let local = self.result(ty, span)?;
                self.line("{");
                self.indent += 1;
                self.block(b, local.as_deref().map_or(Dest::Discard, Dest::Set))?;
                self.indent -= 1;
                self.line("}");
                return Ok(local.unwrap_or_default());
            }
            E::Match(input, arms) if matches!(&input.ty, Type::Option(t) if matches!(**t, Type::Index(_))) =>
            {
                let value = self.evaluated(input)?;
                let local = self.result(ty, span)?;
                let dest = local.as_deref().map_or(Dest::Discard, Dest::Set);
                for (i, arm) in arms.iter().enumerate() {
                    if arm.guard.is_some() {
                        return Err(unsupported(arm.pattern.span));
                    }
                    // The checker proves exhaustiveness. Only the last arm is unconditional.
                    if i + 1 == arms.len() {
                        self.line(if i == 0 { "{" } else { "else {" });
                    } else {
                        let CheckedPatternKind::Variant(id, _) = arm.pattern.kind else {
                            return Err(unsupported(arm.pattern.span));
                        };
                        let tag = super::layout::variant_tag(id);
                        let prefix = if i == 0 { "" } else { "else " };
                        self.line(format_args!("{prefix}if ({value}.tag == {tag}u) {{"));
                    }
                    self.indent += 1;
                    match &arm.pattern.kind {
                        CheckedPatternKind::Variant(_, items) => {
                            for (_, p) in items {
                                self.bind(p, &format!("{value}.index"))?;
                            }
                        }
                        _ => self.bind(&arm.pattern, &value)?,
                    }
                    let body = self.expr(&arm.body)?;
                    self.deliver(dest, &body);
                    self.indent -= 1;
                    self.line("}");
                }
                return Ok(local.unwrap_or_default());
            }
            E::If(condition, yes, no, _) => {
                let CheckedCondition::Value(cond) = condition.as_ref() else {
                    return Err(unsupported(span));
                };
                let condition = self.expr(cond)?;
                let local = self.result(ty, span)?;
                let dest = local.as_deref().map_or(Dest::Discard, Dest::Set);
                self.line(format_args!("if ({condition}) {{"));
                self.indent += 1;
                self.block(yes, dest)?;
                self.indent -= 1;
                if let Some(no) = no {
                    self.line("} else {");
                    self.indent += 1;
                    let value = self.expr(no)?;
                    self.deliver(dest, &value);
                    self.indent -= 1;
                }
                self.line("}");
                return Ok(local.unwrap_or_default());
            }
            E::Transfer {
                exit: Exit::Return,
                value,
                ..
            } => {
                if let Some(e) = value {
                    let v = self.expr(e)?;
                    self.line(format_args!("return {v};"));
                } else {
                    self.line("return;");
                }
                return Ok(String::new());
            }
            E::Call(target, args) => return self.call(target, args, e),
            E::Loop(_, head, b, _) => {
                if let CheckedLoopHead::Expanded(iterations) = head.as_ref() {
                    for iter in iterations {
                        self.line("{");
                        self.indent += 1;
                        self.block(iter, Dest::Discard)?;
                        self.indent -= 1;
                        self.line("}");
                    }
                    return Ok(String::new());
                }
                let CheckedLoopHead::For(p, src) = head.as_ref() else {
                    return Err(unsupported(span));
                };
                let CheckedPatternKind::Bind(local) = p.kind else {
                    return Err(unsupported(p.span));
                };
                if let E::Range {
                    inclusive,
                    start: Some(start),
                    end: Some(end),
                } = &src.kind
                {
                    let lo = self.evaluated(start)?;
                    let hi = self.evaluated(end)?;
                    let ty = self.metal.ty(&start.ty, start.span)?;
                    let cmp = if *inclusive { "<=" } else { "<" };
                    let ind = format!("l{}", local.0);
                    self.line(format_args!(
                        "for ({ty} {ind} = {lo}; {ind} {cmp} {hi}; ++{ind}) {{"
                    ));
                    self.indent += 1;
                    let old = std::mem::replace(&mut self.reuse_scratch, true);
                    self.block(b, Dest::Discard)?;
                    self.reuse_scratch = old;
                    if *inclusive {
                        self.line(format_args!("if ({ind} == {hi}) break;"));
                    }
                    self.indent -= 1;
                    self.line("}");
                    return Ok(String::new());
                }
                let view = self.evaluated(src)?;
                // Cyclic partition: i = lane + k * total_lanes. Avoid overflow
                // in the final increment rather than forming an out-of-range i.
                let offset = self.metal.name("i");
                let lanes = self.metal.name("step");
                let ty = self.metal.ty(&self.f.locals[local.0].ty, p.span)?;
                self.line(format_args!("long {lanes} = long(ctx.groups.x) * long(ctx.groups.y) * long(ctx.block.x) * long(ctx.block.y);"));
                self.line(format_args!("for (long {offset} = ((long(ctx.group.y) * long(ctx.groups.x) + long(ctx.group.x)) * long(ctx.block.y) + long(ctx.lane.y)) * long(ctx.block.x) + long(ctx.lane.x); {offset} < {view}.len;) {{"));
                self.indent += 1;
                self.line(format_args!(
                    "VERO_LOCAL {ty} _value = vero_read({view}, {offset});"
                ));
                self.line(format_args!("VERO_LOCAL {ty}& l{} = _value;", local.0));
                self.block(b, Dest::Discard)?;
                self.line(format_args!("vero_write({view}, {offset}, _value);"));
                self.line(format_args!("if ({view}.len - {offset} <= {lanes}) break;"));
                self.line(format_args!("{offset} += {lanes};"));
                self.indent -= 1;
                self.line("}");
                return Ok(String::new());
            }
            _ => return Err(unsupported(span)),
        };
        Ok(code)
    }

    fn binary(&self, op: BinaryOp, ty: &Type, left: &str, right: &str) -> String {
        operation(self.metal.dialect, op, ty, left, right)
    }

    fn evaluated(&mut self, e: &CheckedExpr) -> Result<String> {
        let value = self.expr(e)?;
        self.temporary(&e.ty, e.span, &value)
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

    fn literal(&mut self, c: &Constant, ty: &Type, span: Span) -> Result<String> {
        Ok(match c {
            Constant::Bool(v) => v.to_string(),
            Constant::Integer(v) => {
                let bits = *v as u64;
                let dst = self.metal.ty(ty, span)?;
                format!("{dst}({bits}ul)")
            }
            Constant::Float(v) if *ty == Type::F32 => {
                format!("as_type<float>({}u)", (*v as f32).to_bits())
            }
            Constant::Float(v) => format!("as_type<double>({}ul)", v.to_bits()),
            _ => return Err(unsupported(span)),
        })
    }

    fn call(
        &mut self,
        target: &CallTarget,
        args: &[CheckedArgument],
        e: &CheckedExpr,
    ) -> Result<String> {
        let mut values = vec![String::new(); args.len()];
        for arg in args {
            if !matches!(arg.value.kind, CheckedExprKind::Closure(_)) {
                values[arg.parameter] = self.evaluated(&arg.value)?;
            }
        }
        let call = match target {
            CallTarget::Function(id, _) => {
                let function = self.metal.function(*id, self.reuse_scratch)?;
                format!(
                    "{function}(ctx, scratch{}{})",
                    if values.is_empty() { "" } else { ", " },
                    values.join(", ")
                )
            }
            CallTarget::Builtin(BuiltinOp::IndexWiden) => values.remove(0),
            CallTarget::Builtin(BuiltinOp::MulAdd) => {
                let fma = match (self.metal.dialect, &e.ty) {
                    (Dialect::Cuda, Type::F32) => "fmaf",
                    (Dialect::Metal, Type::F32) => "vero_fma",
                    _ => "fma",
                };
                format!("{fma}({})", values.join(", "))
            }
            CallTarget::Builtin(BuiltinOp::ToBits)
                if matches!(args[0].value.ty, Type::Bool | Type::Mask(_)) =>
            {
                format!("mask_bits({})", values[0])
            }
            CallTarget::Builtin(BuiltinOp::ToBits | BuiltinOp::FromBits) => {
                format!("as_type<{}>({})", self.metal.ty(&e.ty, e.span)?, values[0])
            }
            CallTarget::Builtin(BuiltinOp::Integer(op)) => {
                let dialect = self.metal.dialect;
                if let Type::Simd(lane, n) = &e.ty {
                    let dst = self.metal.ty(lane, e.span)?;
                    return self.map_lanes(&e.ty, n.array_length(), e.span, |i| {
                        let a = format!("{}.data[{i}]", values[0]);
                        let b = values.get(1).map(|v| format!("{v}.data[{i}]"));
                        integer_expr(dialect, *op, lane, &dst, &a, b.as_deref())
                    });
                }
                let dst = self.metal.ty(&e.ty, e.span)?;
                integer_expr(
                    dialect,
                    *op,
                    &e.ty,
                    &dst,
                    &values[0],
                    values.get(1).map(String::as_str),
                )
            }
            CallTarget::Builtin(BuiltinOp::SimdPreferredWidth(width)) => {
                format!("long({})", width.expect("specialized preferred_width"))
            }
            CallTarget::Builtin(BuiltinOp::Simd(op)) => {
                return self.simd(*op, args, &values, e);
            }
            CallTarget::Builtin(BuiltinOp::Gpu(op)) => {
                match op {
                    GpuOp::Groups | GpuOp::Index | GpuOp::Lane => {
                        let input = match op {
                            GpuOp::Groups => "groups",
                            GpuOp::Index => "group",
                            _ => "lane",
                        };
                        format!(
                            "{}{{long(ctx.{input}.x), long(ctx.{input}.y)}}",
                            self.metal.ty(&e.ty, e.span)?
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
                        let CheckedExprKind::Closure(captures) = &args[1].value.kind else {
                            return Err(unsupported(e.span));
                        };
                        let mut inputs = vec!["ctx".into(), "scratch".into()];
                        for c in captures {
                            inputs.push(self.evaluated(&c.value)?);
                        }
                        inputs.extend(["long(ctx.lane.y)".into(), "long(ctx.lane.x)".into()]);
                        let callback = self.metal.function(*id, self.reuse_scratch)?;
                        let Some((GpuType::Tile, [t, r, c])) =
                            self.metal.program.gpu.descriptor(&e.ty)
                        else {
                            return Err(unsupported(e.span));
                        };
                        let cols = c.array_length();
                        let cells = r
                            .array_length()
                            .checked_mul(cols)
                            .ok_or_else(|| unsupported(e.span))?;
                        let size = super::layout::layout_of(self.metal.program, t).size;
                        let words = cells
                            .checked_mul(size)
                            .ok_or_else(|| unsupported(e.span))?
                            .div_ceil(8);
                        let offset = self.metal.scratch;
                        self.metal.scratch = offset
                            .checked_add(words)
                            .ok_or_else(|| unsupported(e.span))?;
                        let name = self.metal.name("tile");
                        let ty = self.metal.ty(&e.ty, e.span)?;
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
                    _ => return Err(unsupported(e.span)),
                }
            }
            _ => return Err(unsupported(e.span)),
        };
        if e.ty == Type::Void {
            self.line(format_args!("{call};"));
            Ok(String::new())
        } else {
            self.temporary(&e.ty, e.span, &call)
        }
    }

    fn simd(
        &mut self,
        op: SimdOp,
        args: &[CheckedArgument],
        v: &[String],
        e: &CheckedExpr,
    ) -> Result<String> {
        let arg_ty = |i: usize| &args.iter().find(|a| a.parameter == i).unwrap().value.ty;
        match op {
            SimdOp::MaskFrom | SimdOp::FromArray => {
                return Ok(if matches!(e.ty, Type::Simd(..) | Type::Mask(_)) {
                    v[0].clone()
                } else {
                    format!("{}.data[0]", v[0])
                });
            }
            SimdOp::Widen | SimdOp::RoundTo => {
                return if let Type::Simd(dest, n) = &e.ty {
                    let lane = self.metal.ty(dest, e.span)?;
                    self.map_lanes(&e.ty, n.array_length(), e.span, |i| {
                        format!("static_cast<{lane}>({}.data[{i}])", v[0])
                    })
                } else {
                    Ok(format!(
                        "static_cast<{}>({})",
                        self.metal.ty(&e.ty, e.span)?,
                        v[0]
                    ))
                };
            }
            SimdOp::ToArray => {
                return if matches!(arg_ty(0), Type::Simd(..)) {
                    Ok(v[0].clone())
                } else {
                    self.map_lanes(&e.ty, 1, e.span, |_| v[0].clone())
                };
            }
            SimdOp::Splat => {
                return if let Type::Simd(t, n) = &e.ty {
                    Ok(format!(
                        "splat<{}, {}>({})",
                        self.metal.ty(t, e.span)?,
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
                return if e.ty == Type::Bool {
                    Ok(format!("({} > 0)", v[0]))
                } else if let Type::Mask(n) = &e.ty {
                    self.map_lanes(&e.ty, n.array_length(), e.span, |i| {
                        format!("((long){i} < {})", v[0])
                    })
                } else {
                    Err(unsupported(e.span))
                };
            }
            SimdOp::MaskFirst => {
                let none = super::layout::variant_tag(VariantId::None);
                let some = super::layout::variant_tag(VariantId::Some);
                if *arg_ty(0) == Type::Bool {
                    return Ok(format!("IndexOption{{{} ? {some}u : {none}u, 0L}}", v[0]));
                }
                let Type::Mask(n) = arg_ty(0) else {
                    return Err(unsupported(e.span));
                };
                let result = self.temporary(&e.ty, e.span, &format!("{{{none}u, 0L}}"))?;
                let i = self.metal.name("lane");
                self.line(format_args!(
                    "for (ulong {i} = 0; {i} < {}; ++{i}) if ({}.data[{i}]) {{ {result}.tag = {some}u; {result}.index = long({i}); break; }}",
                    n.array_length(), v[0]
                ));
                return Ok(result);
            }
            SimdOp::MaskCount => {
                return if *arg_ty(0) == Type::Bool {
                    Ok(format!("({} ? 1L : 0L)", v[0]))
                } else if let Type::Mask(n) = arg_ty(0) {
                    let acc = self.temporary(&Type::Int, e.span, "0L")?;
                    let i = self.metal.name("lane");
                    self.line(format_args!(
                        "for (ulong {i} = 0; {i} < {}; ++{i}) if ({}.data[{i}]) {acc} += 1L;",
                        n.array_length(),
                        v[0]
                    ));
                    Ok(acc)
                } else {
                    Err(unsupported(e.span))
                };
            }
            _ => {}
        }
        let (lane, n) = match arg_ty(usize::from(op == SimdOp::Select)) {
            Type::Simd(lane, n) => (lane.as_ref(), n),
            Type::Mask(n) if matches!(op, SimdOp::ReduceMin | SimdOp::ReduceMax) => {
                (&Type::Bool, n)
            }
            _ => return Err(unsupported(e.span)),
        };
        let n = n.array_length();
        let dialect = self.metal.dialect;
        match op {
            SimdOp::Compare(cmp) => self.map_lanes(&e.ty, n, e.span, |i| {
                operation(
                    dialect,
                    cmp,
                    lane,
                    &format!("{}.data[{i}]", v[0]),
                    &format!("{}.data[{i}]", v[1]),
                )
            }),
            SimdOp::Select => self.map_lanes(&e.ty, n, e.span, |i| {
                format!(
                    "{}.data[{i}] ? {}.data[{i}] : {}.data[{i}]",
                    v[0], v[1], v[2]
                )
            }),
            SimdOp::Replace => {
                let result = self.temporary(&e.ty, e.span, &v[0])?;
                self.line(format_args!("{result}.data[{}] = {};", v[1], v[2]));
                Ok(result)
            }
            SimdOp::ReduceSum
            | SimdOp::ReduceWrappingSum
            | SimdOp::ReduceMin
            | SimdOp::ReduceMax => {
                let result = self.temporary(&e.ty, e.span, &format!("{}.data[0]", v[0]))?;
                let i = self.metal.name("lane");
                let b = format!("{}.data[{i}]", v[0]);
                let expr = if op == SimdOp::ReduceWrappingSum {
                    let dst = self.metal.ty(lane, e.span)?;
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
                    if matches!(e.ty, Type::F32 | Type::F64) {
                        let bits = if e.ty == Type::F32 { "int" } else { "long" };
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
            _ => Err(unsupported(e.span)),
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
