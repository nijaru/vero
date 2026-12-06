//! Metal source emission from specialized checked expressions. Host admission,
//! device access and participation have already been checked, including calls.
use crate::checked::gpu::{GpuOp, GpuType};
use crate::checked::*;
use crate::diag::{DiagClass, Diagnostic, Result, Span};
use std::fmt::Write;

const PRELUDE: &str = r#"
#include <metal_stdlib>
#pragma clang fp contract(off)
using namespace metal;
struct Context { uint3 group; uint3 lane; uint3 groups; uint3 block; };
template<class T> struct DeviceView { device T *data; long len; };
template<class T, ulong N> struct Lanes { T data[N]; };
template<class T> inline T vero_read(DeviceView<T> v, long i) {
    return (i >= 0 && i < v.len) ? v.data[i] : T{};
}
template<class T> inline void vero_write(DeviceView<T> v, long i, T x) {
    if (i >= 0 && i < v.len) v.data[i] = x;
}
template<class T, ulong N> inline Lanes<T, N> splat(T x) {
    Lanes<T, N> result;
    for (ulong i = 0; i < N; ++i) result.data[i] = x;
    return result;
}
template<class T, ulong N> inline Lanes<T, N> masked_load(DeviceView<T> v, long base, Lanes<bool, N> mask, Lanes<T, N> fallback) {
    for (ulong i = 0; i < N; ++i)
        if (mask.data[i]) fallback.data[i] = vero_read(v, base + long(i));
    return fallback;
}
template<class T, ulong N> inline void masked_store(DeviceView<T> v, long base, Lanes<bool, N> mask, Lanes<T, N> value) {
    for (ulong i = 0; i < N; ++i)
        if (mask.data[i]) vero_write(v, base + long(i), value.data[i]);
}
"#;

pub(super) fn source(program: &CheckedProgram, kernel: FnId) -> Result<String> {
    let f = &program.functions[kernel.0];
    let [rows, cols] = program.gpu.kernels[&kernel].shape;
    let mut m = Metal {
        program,
        declarations: String::new(),
        functions: String::new(),
        tuples: Default::default(),
        next: 0,
        scratch: 0,
    };
    let entry = m.function(kernel, false)?;
    let mut signature = vec!["constant long* sizes [[buffer(0)]]".to_owned()];
    let mut args = vec!["true".to_owned()];
    for (i, p) in f.params.iter().enumerate().skip(1) {
        let name = format!("a{i}");
        if let Some((GpuType::Span | GpuType::MutSpan, [t])) = program.gpu.descriptor(&p.ty) {
            let ty = m.ty(t, p.span)?;
            signature.push(format!("device {ty}* {name} [[buffer({i})]]"));
            args.push(format!("DeviceView<{ty}>{{{name}, sizes[{}]}}", i - 1));
        } else {
            let ty = m.ty(&p.ty, p.span)?;
            signature.push(format!("constant {ty}& {name} [[buffer({i})]]"));
            args.push(name);
        }
    }
    signature.extend([
        "uint3 g [[threadgroup_position_in_grid]]".into(),
        "uint3 l [[thread_position_in_threadgroup]]".into(),
        "uint3 n [[threadgroups_per_grid]]".into(),
    ]);
    Ok(format!(
        "{PRELUDE}{}{}\nkernel void vero_kernel({}) {{\n  threadgroup ulong scratch[{}];\n  Context ctx{{g, l, n, uint3({cols}, {rows}, 1)}};\n  {entry}(ctx, scratch, {});\n}}\n",
        m.declarations,
        m.functions,
        signature.join(", "),
        m.scratch.max(1),
        args.join(", ")
    ))
}

struct Metal<'p> {
    program: &'p CheckedProgram,
    declarations: String,
    functions: String,
    tuples: std::collections::BTreeMap<Type, String>,
    next: usize,
    scratch: u64,
}

fn unsupported(span: Span) -> Diagnostic {
    Diagnostic::new(
        "V0611",
        DiagClass::ImplementationLimit,
        "checked operation has no Metal lowering",
    )
    .at(span)
}

impl<'p> Metal<'p> {
    fn name(&mut self, prefix: &str) -> String {
        let id = self.next;
        self.next += 1;
        format!("{prefix}{id}")
    }

    fn ty(&mut self, ty: &Type, span: Span) -> Result<String> {
        if let Some((kind, args)) = self.program.gpu.descriptor(ty) {
            return Ok(match kind {
                GpuType::Grid | GpuType::Block => "bool".into(),
                GpuType::Span | GpuType::MutSpan | GpuType::Partition => {
                    format!("DeviceView<{}>", self.ty(&args[0], span)?)
                }
                GpuType::Tile | GpuType::TileRow => {
                    format!("threadgroup {}*", self.ty(&args[0], span)?)
                }
                _ => return Err(unsupported(span)),
            });
        }
        Ok(match ty {
            Type::Void | Type::Never => "void".into(),
            Type::Bool => "bool".into(),
            Type::Int | Type::I64 | Type::Index(_) => "long".into(),
            Type::UInt | Type::U64 => "ulong".into(),
            Type::I8 => "char".into(),
            Type::U8 => "uchar".into(),
            Type::I16 => "short".into(),
            Type::U16 => "ushort".into(),
            Type::I32 => "int".into(),
            Type::U32 => "uint".into(),
            Type::F32 => "float".into(),
            Type::F64 => "double".into(),
            Type::Mask(n) => format!("Lanes<bool, {}>", n.array_length()),
            Type::Simd(t, n) => format!("Lanes<{}, {}>", self.ty(t, span)?, n.array_length()),
            Type::Array { elem, len } => {
                format!("Lanes<{}, {}>", self.ty(elem, span)?, len.array_length())
            }
            Type::Tuple(items) => {
                if let Some(name) = self.tuples.get(ty) {
                    return Ok(name.clone());
                }
                let name = self.name("Pair");
                let mut fields = String::new();
                for (i, t) in items.iter().enumerate() {
                    writeln!(fields, "  {} f{i};", self.ty(t, span)?).unwrap();
                }
                writeln!(self.declarations, "struct {name} {{\n{fields}}};").unwrap();
                self.tuples.insert(ty.clone(), name.clone());
                name
            }
            _ => return Err(unsupported(span)),
        })
    }

    // Call-site instances have distinct bounded scratch. A tile returned by a
    // helper cannot be overwritten by a different call to the same helper.
    fn function(&mut self, id: FnId, reuse_scratch: bool) -> Result<String> {
        let f = &self.program.functions[id.0];
        let symbol = self.name("device_fn");
        let result = self.ty(&f.return_ty, f.span)?;
        let mut params = vec!["Context ctx".into(), "threadgroup ulong* scratch".into()];
        for p in &f.params {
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
            "inline {result} {symbol}({}) {{\n{body}}}",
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
    metal: &'m mut Metal<'p>,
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
                                .map_or(rhs.clone(), |op| format!("({name} {} {rhs})", binary(op)));
                            self.line(format_args!("{name} = {rhs};"));
                        }
                        Place::Device(base, index) => {
                            let rhs = op.map_or(rhs.clone(), |op| {
                                format!("(vero_read({base}, {index}) {} {rhs})", binary(op))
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
                        _ => return Err(unsupported(place.span)),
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
            E::Project(base, p) => {
                let src = self.evaluated(base)?;
                match p {
                    Projection::Field(i) if matches!(base.ty, Type::Tuple(_)) => {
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
                            _ => return Err(unsupported(span)),
                        }
                    }
                    _ => return Err(unsupported(span)),
                }
            }
            E::Unary(op, a) => {
                let a = self.evaluated(a)?;
                let op = match op {
                    UnaryOp::Negate => "-",
                    UnaryOp::BitNot => "~",
                    UnaryOp::Not => "!",
                };
                if let Type::Simd(_, n) = ty {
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
                let op = binary(*op);
                if let Type::Simd(_, n) = ty {
                    return self.map_lanes(ty, n.array_length(), span, |i| {
                        format!("{left}.data[{i}] {op} {right}.data[{i}]")
                    });
                }
                format!("({left} {op} {right})")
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
                    "thread {ty} _value = vero_read({view}, {offset});"
                ));
                self.line(format_args!("thread {ty}& l{} = _value;", local.0));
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
            CallTarget::Builtin(BuiltinOp::RoundFrom { .. }) => {
                format!("{}({})", self.metal.ty(&e.ty, e.span)?, values[0])
            }
            CallTarget::Builtin(BuiltinOp::MulAdd) => format!("fma({})", values.join(", ")),
            CallTarget::Builtin(BuiltinOp::ToBits | BuiltinOp::FromBits) => {
                format!("as_type<{}>({})", self.metal.ty(&e.ty, e.span)?, values[0])
            }
            CallTarget::Builtin(BuiltinOp::WrappingAdd) => {
                let dst = self.metal.ty(&e.ty, e.span)?;
                wrapping_add(&e.ty, &dst, &values[0], &values[1])
            }
            CallTarget::Builtin(BuiltinOp::Simd(op))
                if !matches!(op, SimdOp::MaskFrom | SimdOp::Splat) =>
            {
                return self.simd(*op, args, &values, e);
            }
            CallTarget::Builtin(BuiltinOp::Simd(SimdOp::MaskFrom)) => values.remove(0),
            CallTarget::Builtin(BuiltinOp::Simd(SimdOp::Splat)) => {
                let Type::Simd(t, n) = &e.ty else {
                    return Err(unsupported(e.span));
                };
                format!(
                    "splat<{}, {}>({})",
                    self.metal.ty(t, e.span)?,
                    n.array_length(),
                    values[0]
                )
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
                    GpuOp::Sync => "threadgroup_barrier(mem_flags::mem_threadgroup)".into(),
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
                        let size = super::layout::of(self.metal.program, t).size;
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
                            self.line("threadgroup_barrier(mem_flags::mem_threadgroup);");
                        }
                        self.line(format_args!("{name}[long(ctx.lane.y) * {cols} + long(ctx.lane.x)] = {callback}({});", inputs.join(", ")));
                        self.line("threadgroup_barrier(mem_flags::mem_threadgroup);");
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
        let Type::Simd(lane, n) = &args
            .iter()
            .find(|a| a.parameter == usize::from(op == SimdOp::Select))
            .unwrap()
            .value
            .ty
        else {
            return Err(unsupported(e.span));
        };
        let n = n.array_length();
        match op {
            SimdOp::Compare(cmp) => self.map_lanes(&e.ty, n, e.span, |i| {
                format!("{}.data[{i}] {} {}.data[{i}]", v[0], binary(cmp), v[1])
            }),
            SimdOp::Select => self.map_lanes(&e.ty, n, e.span, |i| {
                format!(
                    "{}.data[{i}] ? {}.data[{i}] : {}.data[{i}]",
                    v[0], v[1], v[2]
                )
            }),
            SimdOp::Extract => Ok(format!("{}.data[{}]", v[0], v[1])),
            SimdOp::Replace => {
                let result = self.temporary(&e.ty, e.span, &v[0])?;
                self.line(format_args!("{result}.data[{}] = {};", v[1], v[2]));
                Ok(result)
            }
            SimdOp::WrappingAdd => {
                let ty = self.metal.ty(lane, e.span)?;
                self.map_lanes(&e.ty, n, e.span, |i| {
                    wrapping_add(
                        lane,
                        &ty,
                        &format!("{}.data[{i}]", v[0]),
                        &format!("{}.data[{i}]", v[1]),
                    )
                })
            }
            SimdOp::ReduceSum | SimdOp::ReduceMin | SimdOp::ReduceMax => {
                let result = self.temporary(&e.ty, e.span, &format!("{}.data[0]", v[0]))?;
                let i = self.metal.name("lane");
                let b = format!("{}.data[{i}]", v[0]);
                let expr = if op == SimdOp::ReduceSum {
                    format!("{result} + {b}")
                } else {
                    let cmp = if op == SimdOp::ReduceMin { "<" } else { ">" };
                    let base = format!("{result} {cmp} {b} ? {result} : {b}");
                    if matches!(e.ty, Type::F32 | Type::F64) {
                        let bits = if e.ty == Type::F32 { "int" } else { "long" };
                        format!(
                            "{result} != {result} ? {result} : ({b} != {b} ? {b} : ({result} == {b} ? (as_type<{bits}>({result}) {cmp} as_type<{bits}>({b}) ? {result} : {b}) : ({base})))"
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

fn wrapping_add(ty: &Type, dst: &str, a: &str, b: &str) -> String {
    let unsigned = match ty {
        Type::I8 | Type::U8 => "uchar",
        Type::I16 | Type::U16 => "ushort",
        Type::I32 | Type::U32 => "uint",
        _ => "ulong",
    };
    format!("as_type<{dst}>({unsigned}({unsigned}({a}) + {unsigned}({b})))")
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
