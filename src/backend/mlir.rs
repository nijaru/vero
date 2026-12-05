//! Textual LLVM-dialect lowering. Source lookup is limited to trap locations.

mod builtins;
mod debug;
mod numeric;

use super::layout::{self, RANGE, UNIT, VIEW};
use crate::checked::{
    Acquisition, BinaryOp, CallTarget, CheckedArgument, CheckedArm, CheckedBlock, CheckedCondition,
    CheckedExpr, CheckedExprKind as Expr, CheckedLocal, CheckedLoopHead, CheckedParam,
    CheckedPattern, CheckedPatternKind as Pattern, CheckedPlace, CheckedProgram, CheckedStmt,
    CleanupStep, Constant, DeferId, Exit, FnId, LoopId, ParamIntent, Projection, Type, UnaryOp,
    VariantId,
};
use crate::diag::{SourceMap, Span};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

pub(super) enum Entry<'a> {
    Executable(FnId),
    Library,
    Tests(&'a [usize]),
}

pub(super) fn lower(
    program: &CheckedProgram,
    sources: &SourceMap,
    entry: Entry<'_>,
    triple: &str,
    data_layout: &str,
) -> Option<String> {
    let mut module = Module {
        program,
        sources,
        globals: BTreeMap::new(),
        functions: String::new(),
        oversized: Cell::new(false),
    };
    for (index, function) in program.functions.iter().enumerate() {
        let ret = function.call_type();
        let mut emitter = Function::new(&mut module, ret);
        emitter.locals(&function.locals, &function.params);
        emitter.block(&function.body);
        let linkage = if function.is_pub && matches!(entry, Entry::Library) {
            ""
        } else {
            "internal "
        };
        emitter.finish(&format!("{linkage}@vero_fn_{index}"), &function.params);
    }
    match entry {
        Entry::Executable(id) => module.main(id),
        Entry::Library => {}
        Entry::Tests(tests) => module.test_harness(tests),
    }
    if module.oversized.get() {
        return None;
    }
    let mut text = format!(
        "module attributes {{llvm.target_triple = {triple:?}, llvm.data_layout = {data_layout:?}}} {{\n"
    );
    text.push_str(
        r#"  llvm.func @__vero_trap(!llvm.ptr, i64, !llvm.ptr, i64, i64, i64)
  llvm.func @__vero_test_confirm(i32, !llvm.ptr, i64)
  llvm.func @__vero_test_index() -> i64
  llvm.func @__vero_compare_bytes(!llvm.ptr, i64, !llvm.ptr, i64) -> i32
  llvm.func @__vero_str_boundary(!llvm.ptr, i64, i64) -> i32
  llvm.func @__vero_debug_new() -> !llvm.ptr
  llvm.func @__vero_debug_append(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_debug_str(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_debug_u64(!llvm.ptr, i64, i32)
  llvm.func @__vero_debug_f64(!llvm.ptr, f64, i32)
  llvm.func @__vero_debug_finish(!llvm.ptr, i32)
"#,
    );
    let mut globals = module.globals.into_iter().collect::<Vec<_>>();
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
    text.push_str(&module.functions);
    text.push_str("}\n");
    Some(text)
}

struct Module<'p> {
    program: &'p CheckedProgram,
    sources: &'p SourceMap,
    globals: BTreeMap<Vec<u8>, usize>,
    functions: String,
    oversized: Cell<bool>,
}

#[derive(Clone)]
struct Value {
    name: String,
    ir: String,
}

#[derive(Clone)]
struct LoopTarget {
    next: usize,
    end: usize,
    result: Option<Value>,
}

struct Function<'m, 'p> {
    module: &'m mut Module<'p>,
    ret: Type,
    next_value: usize,
    next_label: usize,
    live: bool,
    incoming: BTreeSet<usize>,
    prologue: String,
    code: String,
    locals: Vec<Value>,
    local_types: &'p [CheckedLocal],
    defers: BTreeMap<DeferId, &'p CheckedExpr>,
    loops: BTreeMap<LoopId, LoopTarget>,
}

fn abi_type(ir: &str) -> Option<&str> {
    (ir != UNIT).then_some(ir)
}

fn indirect(param: &CheckedParam) -> bool {
    param.intent == ParamIntent::Mut
        || (param.intent == ParamIntent::Read
            && matches!(
                param.ty,
                Type::Array { .. }
                    | Type::Tuple(_)
                    | Type::Struct(..)
                    | Type::Enum(..)
                    | Type::Option(_)
                    | Type::Result { .. }
            ))
}

fn parameter_abi(program: &CheckedProgram, param: &CheckedParam) -> String {
    if indirect(param) {
        "!llvm.ptr".into()
    } else {
        layout::of(program, &param.ty).ir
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
            prologue: String::new(),
            code: String::new(),
            locals: Vec::new(),
            local_types: &[],
            defers: BTreeMap::new(),
            loops: BTreeMap::new(),
        }
    }

    fn finish(self, symbol: &str, params: &[CheckedParam]) {
        assert!(!self.live, "checked function must terminate");
        let args = params
            .iter()
            .enumerate()
            .map(|(i, p)| format!("%arg{i}: {}", parameter_abi(self.module.program, p)))
            .collect::<Vec<_>>()
            .join(", ");
        let result = self.ty(&self.ret);
        let result = abi_type(&result).map_or(String::new(), |ty| format!(" -> {ty}"));
        writeln!(
            self.module.functions,
            "  llvm.func {symbol}({args}){result} {{\n{}{}  }}",
            self.prologue, self.code
        )
        .unwrap();
    }

    fn locals(&mut self, locals: &'p [CheckedLocal], params: &[CheckedParam]) {
        self.local_types = locals;
        for local in locals {
            let ir = if local.borrowed {
                "!llvm.ptr".into()
            } else {
                self.ty(&local.ty)
            };
            let slot = self.slot(&ir);
            self.locals.push(slot);
        }
        for (i, param) in params.iter().enumerate() {
            let arg = Value {
                name: format!("%arg{i}"),
                ir: parameter_abi(self.module.program, param),
            };
            if indirect(param) {
                self.locals[param.local.0] = arg;
            } else {
                self.store(&self.locals[param.local.0].clone(), &arg);
            }
        }
    }

    fn ty(&self, ty: &Type) -> String {
        let layout = layout::of(self.module.program, ty);
        if layout.size > i64::MAX as u64 {
            self.module.oversized.set(true);
        }
        layout.ir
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
        let count = self.name();
        let ptr = self.name();
        writeln!(
            self.prologue,
            "    {count} = llvm.mlir.constant(1 : i64) : i64"
        )
        .unwrap();
        writeln!(
            self.prologue,
            "    {ptr} = llvm.alloca {count} x {ir} : (i64) -> !llvm.ptr"
        )
        .unwrap();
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

    fn spill(&mut self, value: &Value) -> Value {
        let ptr = self.slot(&value.ir);
        self.store(&ptr, value);
        ptr
    }

    fn int(&mut self, ir: &str, n: impl std::fmt::Display) -> Value {
        self.value(ir, format_args!("llvm.mlir.constant({n} : {ir}) : {ir}"))
    }

    fn boolean(&mut self, value: bool) -> Value {
        self.int("i1", u8::from(value))
    }

    fn zero(&mut self, ir: &str) -> Value {
        self.value(ir, format_args!("llvm.mlir.zero : {ir}"))
    }

    fn unit(&mut self) -> Value {
        self.zero(UNIT)
    }

    fn extract(&mut self, aggregate: &Value, index: usize, ir: &str) -> Value {
        self.value(
            ir,
            format_args!(
                "llvm.extractvalue {}[{index}] : {}",
                aggregate.name, aggregate.ir
            ),
        )
    }

    fn insert(&mut self, aggregate: &Value, index: usize, field: &Value) -> Value {
        self.value(
            &aggregate.ir,
            format_args!(
                "llvm.insertvalue {}, {}[{index}] : {}",
                field.name, aggregate.name, aggregate.ir
            ),
        )
    }

    fn gep(&mut self, ptr: &Value, elem: &str, indices: &str, dynamic_types: &str) -> Value {
        self.value("!llvm.ptr", format_args!("llvm.getelementptr {}[{indices}] : (!llvm.ptr{dynamic_types}) -> !llvm.ptr, {elem}", ptr.name))
    }

    fn element_ptr(&mut self, ptr: &Value, elem: &str, index: &Value) -> Value {
        self.gep(ptr, elem, &index.name, &format!(", {}", index.ir))
    }

    fn bytes(&mut self, bytes: &[u8]) -> (Value, Value) {
        let index = self.module.globals.len();
        let index = *self.module.globals.entry(bytes.to_vec()).or_insert(index);
        let ptr = self.value(
            "!llvm.ptr",
            format_args!("llvm.mlir.addressof @bytes_{index} : !llvm.ptr"),
        );
        let len = self.int("i64", bytes.len());
        (ptr, len)
    }

    fn call(&mut self, symbol: &str, args: &[Value], ret: &str) -> Value {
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
                format_args!("llvm.call @{symbol}({values}) : ({types}) -> {ret}"),
            )
        } else {
            self.emit(format_args!(
                "llvm.call @{symbol}({values}) : ({types}) -> ()"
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
        assert!(!self.live);
        self.live = self.incoming.contains(&label);
        if self.live {
            writeln!(self.code, "  ^bb{label}:").unwrap();
        }
        self.live
    }

    fn jump(&mut self, label: usize) {
        self.emit(format_args!("llvm.br ^bb{label}"));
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
        let source = self.module.sources.get(span.file);
        let (line, col) = source.position(span.start);
        let (file, file_len) = self.bytes(source.path.as_os_str().as_encoded_bytes());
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

    fn view(&mut self, ptr: &Value, len: &Value) -> Value {
        let value = self.zero(VIEW);
        let value = self.insert(&value, 0, ptr);
        self.insert(&value, 1, len)
    }

    fn view_parts(&mut self, value: &Value) -> (Value, Value) {
        (
            self.extract(value, 0, "!llvm.ptr"),
            self.extract(value, 1, "i64"),
        )
    }

    fn tag_is(&mut self, value: &Value, variant: VariantId) -> Value {
        let actual = self.extract(value, 0, "i32");
        let expected = self.int("i32", layout::tag(variant));
        self.icmp("eq", &actual, &expected)
    }

    fn payload_ptr(&mut self, value: &Value, sum_ir: &str) -> Value {
        self.gep(value, sum_ir, "0, 1", "")
    }

    fn sum(&mut self, ty: &Type, variant: VariantId, values: &[(usize, Value)]) -> Value {
        let ir = self.ty(ty);
        let zero = self.zero(&ir);
        let tag = self.int("i32", layout::tag(variant));
        let tagged = self.insert(&zero, 0, &tag);
        if values.is_empty() {
            return tagged;
        }
        let slot = self.spill(&tagged);
        let ptr = self.payload_ptr(&slot, &ir);
        let payload = layout::aggregate(
            layout::fields(self.module.program, ty, variant)
                .iter()
                .map(|ty| self.ty(ty)),
        );
        for (index, value) in values {
            let field = self.gep(&ptr, &payload, &format!("0, {index}"), "");
            self.store(&field, value);
        }
        self.load(&slot, &ir)
    }

    fn payload_field(
        &mut self,
        slot: &Value,
        sum_ty: &Type,
        variant: VariantId,
        index: usize,
    ) -> Value {
        let fields = layout::fields(self.module.program, sum_ty, variant);
        let field = self.payload_field_ptr(slot, sum_ty, variant, index);
        self.load(&field, &self.ty(fields[index]))
    }

    fn payload_field_ptr(
        &mut self,
        slot: &Value,
        sum_ty: &Type,
        variant: VariantId,
        index: usize,
    ) -> Value {
        let payload = layout::aggregate(
            layout::fields(self.module.program, sum_ty, variant)
                .iter()
                .map(|ty| self.ty(ty)),
        );
        let ptr = self.payload_ptr(slot, &self.ty(sum_ty));
        self.gep(&ptr, &payload, &format!("0, {index}"), "")
    }

    fn payload(&mut self, value: &Value, ty: &Type, variant: VariantId) -> Value {
        let slot = self.spill(value);
        self.payload_field(&slot, ty, variant, 0)
    }

    fn literal(&mut self, value: &Constant, ty: &Type) -> Value {
        let ir = self.ty(ty);
        match value {
            Constant::Integer(value) => self.int(&ir, value),
            Constant::Bool(value) => self.boolean(*value),
            Constant::Float(value) => {
                let bits = if *ty == Type::F32 {
                    self.int("i32", (*value as f32).to_bits())
                } else {
                    self.int("i64", value.to_bits())
                };
                self.cast("bitcast", &bits, &ir)
            }
            Constant::Str(value) => {
                let (ptr, len) = self.bytes(value.as_bytes());
                self.view(&ptr, &len)
            }
            Constant::Bytes(value) => {
                let (ptr, len) = self.bytes(value);
                self.view(&ptr, &len)
            }
        }
    }

    fn address(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        if let Expr::Place(place) = &expr.kind {
            self.place(place)
        } else {
            let value = self.expr(expr)?;
            Some(self.spill(&value))
        }
    }

    fn place(&mut self, place: &'p CheckedPlace) -> Option<Value> {
        let mut ptr = self.locals[place.root.0].clone();
        if self.local_types[place.root.0].borrowed {
            ptr = self.load(&ptr, "!llvm.ptr");
        }
        let mut ty = &self.local_types[place.root.0].ty;
        for projection in &place.projections {
            (ptr, ty) = self.project_ptr(ptr, ty, projection, place.span)?;
        }
        Some(ptr)
    }

    fn project_ptr(
        &mut self,
        ptr: Value,
        ty: &'p Type,
        projection: &'p Projection,
        span: Span,
    ) -> Option<(Value, &'p Type)> {
        match projection {
            Projection::Field(index) => {
                let ptr = self.gep(&ptr, &self.ty(ty), &format!("0, {index}"), "");
                Some((ptr, layout::field(self.module.program, ty, *index)))
            }
            Projection::Index(index) => {
                let index = self.expr(index)?;
                let (ptr, len, elem) = match ty {
                    Type::Array { elem, len } => (ptr, self.int("i64", len), elem.as_ref()),
                    Type::Span(elem) | Type::MutSpan(elem) => {
                        let view = self.load(&ptr, VIEW);
                        let (ptr, len) = self.view_parts(&view);
                        (ptr, len, elem.as_ref())
                    }
                    _ => unreachable!("checked index projection"),
                };
                let valid = self.icmp("ult", &index, &len);
                self.require(&valid, span, "index out of bounds");
                Some((self.element_ptr(&ptr, &self.ty(elem), &index), elem))
            }
        }
    }

    fn array_view(&mut self, expr: &'p CheckedExpr, len: u64) -> Option<Value> {
        let ptr = self.address(expr)?;
        let len = self.int("i64", len);
        Some(self.view(&ptr, &len))
    }

    fn function_call(&mut self, id: FnId, args: &'p [CheckedArgument]) -> Option<Value> {
        let callee = &self.module.program.functions[id.0];
        // Checked arguments are in evaluation order and carry their ABI parameter index.
        let mut ordered = Vec::with_capacity(args.len());
        for arg in args {
            let value = match (&arg.value.ty, arg.acquisition) {
                (Type::Array { len, .. }, Acquisition::Span | Acquisition::MutSpan) => {
                    let view = self.array_view(&arg.value, *len)?;
                    if callee.params[arg.parameter].intent == ParamIntent::Mut {
                        self.spill(&view)
                    } else {
                        view
                    }
                }
                (_, Acquisition::Read | Acquisition::Mut)
                    if indirect(&callee.params[arg.parameter]) =>
                {
                    self.address(&arg.value)?
                }
                _ => self.expr(&arg.value)?,
            };
            ordered.push((arg.parameter, value));
        }
        ordered.sort_unstable_by_key(|(parameter, _)| *parameter);
        let args = ordered
            .into_iter()
            .map(|(_, value)| value)
            .collect::<Vec<_>>();
        let ret = callee.call_type();
        let value = self.call(&format!("vero_fn_{}", id.0), &args, &self.ty(&ret));
        if ret == Type::Never {
            self.unreachable();
            None
        } else {
            Some(value)
        }
    }
}

impl<'p> Function<'_, 'p> {
    fn block(&mut self, block: &'p CheckedBlock) -> Option<Value> {
        for statement in &block.statements {
            self.statement(statement)?;
        }
        let value = match &block.tail {
            Some(tail) => self.expr(tail)?,
            None => self.unit(),
        };
        self.cleanup(&block.cleanup)?;
        if let Some(exit) = block.exit {
            self.transfer(exit, value);
            None
        } else {
            Some(value)
        }
    }

    fn statement(&mut self, statement: &'p CheckedStmt) -> Option<()> {
        match statement {
            CheckedStmt::Bind {
                pattern,
                value,
                otherwise,
            } => {
                let (value, address) = self.pattern_input(value)?;
                let yes = self.label();
                let no = self.label();
                self.pattern(pattern, &value, address.as_ref(), yes, no);
                if self.begin(no) {
                    if let Some(otherwise) = otherwise {
                        self.block(otherwise);
                        assert!(!self.live, "checked let-else must diverge");
                    } else {
                        self.unreachable();
                    }
                }
                self.begin(yes).then_some(())?;
            }
            CheckedStmt::Assign { place, op, value } => {
                let value = self.expr(value)?;
                let ptr = self.place(place)?;
                let value = if let Some(op) = op {
                    let previous = self.load(&ptr, &value.ir);
                    self.binary(*op, &place.ty, &previous, &value, place.span)
                } else {
                    value
                };
                self.store(&ptr, &value);
            }
            CheckedStmt::Defer(id, body) => {
                self.defers.insert(*id, body);
            }
            CheckedStmt::Expression(expr) => {
                self.expr(expr)?;
            }
        }
        Some(())
    }

    fn cleanup(&mut self, steps: &[CleanupStep]) -> Option<()> {
        for step in steps {
            match step {
                // Outgoing SSA values have already been captured. Current checked
                // affine types have structural storage only, with no destructor.
                CleanupStep::ProtectOutgoing
                | CleanupStep::DropInitialized(_)
                | CleanupStep::ReleaseArgument(_) => {}
                CleanupStep::RunDefer(id) => {
                    self.expr(self.defers[id])?;
                }
            }
        }
        Some(())
    }

    fn transfer(&mut self, exit: Exit, value: Value) {
        match exit {
            Exit::Return => self.ret(&value),
            Exit::ReturnOk | Exit::ReturnErr | Exit::Fail | Exit::ReturnNone => {
                let (variant, payload) = match exit {
                    Exit::ReturnOk => (VariantId::Ok, vec![(0, value)]),
                    Exit::ReturnNone => (VariantId::None, vec![]),
                    _ => (VariantId::Err, vec![(0, value)]),
                };
                let result = self.sum(&self.ret.clone(), variant, &payload);
                self.ret(&result);
            }
            Exit::Break(id) => {
                let destination = self.loops[&id].clone();
                if let Some(result) = &destination.result {
                    self.store(result, &value);
                }
                self.jump(destination.end);
            }
            Exit::Continue(id) => self.jump(self.loops[&id].next),
        }
    }

    fn expr(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        let ty = &expr.ty;
        let ir = self.ty(ty);
        let span = expr.span;
        let value = match &expr.kind {
            Expr::Literal(value) => self.literal(value, ty),
            Expr::Const(id) => self.literal(&self.module.program.consts[id.0].value, ty),
            Expr::Place(place) => {
                let ptr = self.place(place)?;
                self.load(&ptr, &ir)
            }
            Expr::Block(block) => return self.block(block),
            Expr::Tuple(items) | Expr::Array(items) => {
                let mut aggregate = self.zero(&ir);
                for (index, item) in items.iter().enumerate() {
                    let item = self.expr(item)?;
                    aggregate = self.insert(&aggregate, index, &item);
                }
                aggregate
            }
            Expr::Repeat(item, len) => {
                let item = self.expr(item)?;
                let count = self.int("i64", len);
                let result = self.slot(&ir);
                self.counted(&count, |this, index| {
                    let ptr = this.element_ptr(&result, &item.ir, &index);
                    this.store(&ptr, &item);
                });
                self.load(&result, &ir)
            }
            Expr::Record(_, items) => {
                let mut aggregate = self.zero(&ir);
                for (index, item) in items {
                    let item = self.expr(item)?;
                    aggregate = self.insert(&aggregate, *index, &item);
                }
                aggregate
            }
            Expr::Variant(variant, fields) => {
                let mut payload = Vec::with_capacity(fields.len());
                for (index, field) in fields {
                    payload.push((*index, self.expr(field)?));
                }
                self.sum(ty, *variant, &payload)
            }
            Expr::Project(value, projection) => {
                let ptr = self.address(value)?;
                let (ptr, _) = self.project_ptr(ptr, &value.ty, projection, span)?;
                self.load(&ptr, &ir)
            }
            Expr::Call(CallTarget::Function(id, _), args) => return self.function_call(*id, args),
            Expr::Call(CallTarget::TraitMethod { .. }, _) => {
                unreachable!("trait calls must be monomorphized before MLIR")
            }
            Expr::Call(CallTarget::Builtin(op), args) => return self.builtin(op, args, ty, span),
            Expr::Unary(op, operand) => {
                let value = self.expr(operand)?;
                self.unary(*op, &operand.ty, &value, span)
            }
            Expr::Binary(op @ (BinaryOp::And | BinaryOp::Or), left, right) => {
                let left = self.expr(left)?;
                return self.choose(
                    &left,
                    "i1",
                    |this| {
                        if *op == BinaryOp::And {
                            this.expr(right)
                        } else {
                            Some(left.clone())
                        }
                    },
                    |this| {
                        if *op == BinaryOp::Or {
                            this.expr(right)
                        } else {
                            Some(left.clone())
                        }
                    },
                );
            }
            Expr::Binary(op, left, right) => {
                let lhs = self.expr(left)?;
                let rhs = self.expr(right)?;
                self.binary(*op, &left.ty, &lhs, &rhs, span)
            }
            Expr::Range {
                inclusive,
                start,
                end,
            } => {
                let start = match start {
                    Some(start) => self.expr(start)?,
                    None => self.int("i64", 0),
                };
                let stop = match end {
                    Some(end) => self.expr(end)?,
                    None => self.int("i64", 0),
                };
                let value = self.zero(RANGE);
                let value = self.insert(&value, 0, &start);
                let value = self.insert(&value, 1, &stop);
                let closed = self.boolean(*inclusive);
                let value = self.insert(&value, 2, &closed);
                let open = self.boolean(end.is_none());
                self.insert(&value, 3, &open)
            }
            Expr::Propagate {
                value,
                failure,
                cleanup,
            } => {
                let sum = self.expr(value)?;
                let (good, bad) = match value.ty {
                    Type::Option(_) => (VariantId::Some, VariantId::None),
                    _ => (VariantId::Ok, VariantId::Err),
                };
                if let Some(exit) = failure {
                    let success = self.label();
                    let fail = self.label();
                    let valid = self.tag_is(&sum, good);
                    self.conditional(&valid, success, fail);
                    self.begin(fail);
                    let payload = if bad == VariantId::None {
                        self.unit()
                    } else {
                        self.payload(&sum, &value.ty, bad)
                    };
                    if self.cleanup(cleanup).is_some() {
                        self.transfer(*exit, payload);
                    }
                    self.begin(success);
                }
                self.payload(&sum, &value.ty, good)
            }
            Expr::Catch(value, handler) => {
                let (sum, address) = self.pattern_input(value)?;
                let success = self.tag_is(&sum, VariantId::Ok);
                return self.choose(
                    &success,
                    &ir,
                    |this| Some(this.payload(&sum, &value.ty, VariantId::Ok)),
                    |this| {
                        let error = this.payload(&sum, &value.ty, VariantId::Err);
                        let address = address
                            .as_ref()
                            .map(|ptr| this.payload_field_ptr(ptr, &value.ty, VariantId::Err, 0));
                        this.arms(
                            &error,
                            address.as_ref(),
                            std::slice::from_ref(handler.as_ref()),
                            &ir,
                        )
                    },
                );
            }
            Expr::Coalesce(left, right) => {
                let sum = self.expr(left)?;
                let exists = self.tag_is(&sum, VariantId::Some);
                return self.choose(
                    &exists,
                    &ir,
                    |this| Some(this.payload(&sum, &left.ty, VariantId::Some)),
                    |this| this.expr(right),
                );
            }
            Expr::If(condition, body, otherwise, cleanup) => {
                let yes = self.label();
                let no = self.label();
                self.condition(condition, yes, no)?;
                return self.join(
                    yes,
                    no,
                    &ir,
                    |this| {
                        let output = this.block(body)?;
                        this.cleanup(cleanup)?;
                        Some(output)
                    },
                    |this| match otherwise {
                        Some(otherwise) => this.expr(otherwise),
                        None => Some(this.unit()),
                    },
                );
            }
            Expr::Match(value, arms) => {
                let (value, address) = self.pattern_input(value)?;
                return self.arms(&value, address.as_ref(), arms, &ir);
            }
            Expr::Loop(id, head, body, cleanup) => {
                return self.iteration(*id, head, body, cleanup, &ir);
            }
            Expr::Transfer {
                exit,
                value,
                cleanup,
            } => {
                let payload = match value {
                    Some(value) => self.expr(value)?,
                    None => self.unit(),
                };
                self.cleanup(cleanup)?;
                self.transfer(*exit, payload);
                return None;
            }
        };
        Some(value)
    }

    fn choose(
        &mut self,
        condition: &Value,
        ir: &str,
        left: impl FnOnce(&mut Self) -> Option<Value>,
        right: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let yes = self.label();
        let no = self.label();
        self.conditional(condition, yes, no);
        self.join(yes, no, ir, left, right)
    }

    fn join(
        &mut self,
        yes: usize,
        no: usize,
        ir: &str,
        left: impl FnOnce(&mut Self) -> Option<Value>,
        right: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let end = self.label();
        let dest = self.slot(ir);
        if self.begin(yes)
            && let Some(value) = left(self)
        {
            self.store(&dest, &value);
            self.jump(end);
        }
        if self.begin(no)
            && let Some(value) = right(self)
        {
            self.store(&dest, &value);
            self.jump(end);
        }
        self.begin(end).then(|| self.load(&dest, ir))
    }

    fn condition(&mut self, condition: &'p CheckedCondition, yes: usize, no: usize) -> Option<()> {
        match condition {
            CheckedCondition::Value(expr) => {
                let value = self.expr(expr)?;
                self.conditional(&value, yes, no);
            }
            CheckedCondition::Let(pattern, expr) => {
                let (value, address) = self.pattern_input(expr)?;
                self.pattern(pattern, &value, address.as_ref(), yes, no);
            }
        }
        Some(())
    }

    fn pattern_input(&mut self, expr: &'p CheckedExpr) -> Option<(Value, Option<Value>)> {
        if expr.acquisition == Some(Acquisition::MatchRead) {
            let ptr = self.address(expr)?;
            let value = self.load(&ptr, &self.ty(&expr.ty));
            Some((value, Some(ptr)))
        } else {
            Some((self.expr(expr)?, None))
        }
    }

    fn pattern(
        &mut self,
        pattern: &'p CheckedPattern,
        value: &Value,
        address: Option<&Value>,
        yes: usize,
        no: usize,
    ) {
        match &pattern.kind {
            Pattern::Wildcard => self.jump(yes),
            Pattern::Bind(local) => {
                let binding = if self.local_types[local.0].borrowed {
                    address.expect("checked borrowed pattern has a backing place")
                } else {
                    value
                };
                self.store(&self.locals[local.0].clone(), binding);
                self.jump(yes);
            }
            Pattern::Literal(literal) => {
                let literal = self.literal(literal, &pattern.ty);
                let equals = self.binary(BinaryOp::Eq, &pattern.ty, value, &literal, pattern.span);
                self.conditional(&equals, yes, no);
            }
            Pattern::Variant(variant, fields) => {
                let matches = self.tag_is(value, *variant);
                let active = self.label();
                self.conditional(&matches, active, no);
                self.begin(active);
                let slot = self.spill(value);
                self.pattern_fields(
                    fields.iter().map(|(i, p)| (*i, p)),
                    yes,
                    no,
                    |this, index, _| {
                        let field = this.payload_field(&slot, &pattern.ty, *variant, index);
                        let address = address
                            .map(|ptr| this.payload_field_ptr(ptr, &pattern.ty, *variant, index));
                        (field, address)
                    },
                );
            }
            Pattern::Tuple(fields) => {
                self.pattern_fields(fields.iter().enumerate(), yes, no, |this, index, ty| {
                    let field = this.extract(value, index, &this.ty(ty));
                    let address =
                        address.map(|ptr| this.gep(ptr, &value.ir, &format!("0, {index}"), ""));
                    (field, address)
                });
            }
            Pattern::Record(_, fields) => {
                self.pattern_fields(
                    fields.iter().map(|(i, p)| (*i, p)),
                    yes,
                    no,
                    |this, index, ty| {
                        let field = this.extract(value, index, &this.ty(ty));
                        let address =
                            address.map(|ptr| this.gep(ptr, &value.ir, &format!("0, {index}"), ""));
                        (field, address)
                    },
                );
            }
        }
    }

    fn pattern_fields(
        &mut self,
        fields: impl Iterator<Item = (usize, &'p CheckedPattern)>,
        yes: usize,
        no: usize,
        field: impl Fn(&mut Self, usize, &Type) -> (Value, Option<Value>),
    ) {
        for (index, pattern) in fields {
            let (value, address) = field(self, index, &pattern.ty);
            let next = self.label();
            self.pattern(pattern, &value, address.as_ref(), next, no);
            self.begin(next);
        }
        self.jump(yes);
    }

    fn arms(
        &mut self,
        value: &Value,
        address: Option<&Value>,
        arms: &'p [CheckedArm],
        ir: &str,
    ) -> Option<Value> {
        let end = self.label();
        let dest = self.slot(ir);
        for arm in arms {
            let yes = self.label();
            let no = self.label();
            self.pattern(&arm.pattern, value, address, yes, no);
            if self.begin(yes) {
                if let Some(guard) = &arm.guard
                    && let Some(guard) = self.expr(guard)
                {
                    let body = self.label();
                    self.conditional(&guard, body, no);
                    self.begin(body);
                }
                if self.live
                    && let Some(result) = self.expr(&arm.body)
                    && self.cleanup(&arm.cleanup).is_some()
                {
                    self.store(&dest, &result);
                    self.jump(end);
                }
            }
            if !self.begin(no) {
                break;
            }
        }
        if self.live {
            self.unreachable();
        }
        self.begin(end).then(|| self.load(&dest, ir))
    }

    fn counted(&mut self, count: &Value, body: impl FnOnce(&mut Self, Value)) {
        let counter = self.slot("i64");
        let zero = self.int("i64", 0);
        self.store(&counter, &zero);
        let head = self.label();
        let step = self.label();
        let end = self.label();
        self.jump(head);
        self.begin(head);
        let index = self.load(&counter, "i64");
        let valid = self.icmp("ult", &index, count);
        self.conditional(&valid, step, end);
        self.begin(step);
        body(self, index.clone());
        if self.live {
            let one = self.int("i64", 1);
            let next = self.op("add", &index, &one);
            self.store(&counter, &next);
            self.jump(head);
        }
        self.begin(end);
    }

    fn iteration(
        &mut self,
        id: LoopId,
        head: &'p CheckedLoopHead,
        body: &'p CheckedBlock,
        cleanup: &[CleanupStep],
        ir: &str,
    ) -> Option<Value> {
        let start = self.label();
        let enter = self.label();
        let end = self.label();
        let advance = if matches!(head, CheckedLoopHead::For(..)) {
            self.label()
        } else {
            start
        };
        let result = self.slot(ir);
        let unit = self.unit();
        if ir == UNIT {
            self.store(&result, &unit);
        }
        let range = if let CheckedLoopHead::For(_, expr) = head {
            let value = self.expr(expr)?;
            let first = self.extract(&value, 0, "i64");
            let bound = self.extract(&value, 1, "i64");
            let inclusive = self.extract(&value, 2, "i1");
            let open = self.extract(&value, 3, "i1");
            let cursor = self.spill(&first);
            Some((cursor, bound, inclusive, open, expr.span))
        } else {
            None
        };
        self.loops.insert(
            id,
            LoopTarget {
                next: advance,
                end,
                result: (ir != UNIT).then(|| result.clone()),
            },
        );
        self.jump(start);
        self.begin(start);
        match head {
            CheckedLoopHead::Loop => self.jump(enter),
            CheckedLoopHead::While(condition) => {
                self.condition(condition, enter, end);
            }
            CheckedLoopHead::For(pattern, _) => {
                let (cursor, bound, inclusive, open, _) = range.as_ref().unwrap();
                let index = self.load(cursor, "i64");
                let before = self.icmp("slt", &index, bound);
                let at = self.icmp("eq", &index, bound);
                let last = self.op("and", inclusive, &at);
                let bounded = self.op("or", &before, &last);
                let valid = self.op("or", open, &bounded);
                let bind = self.label();
                self.conditional(&valid, bind, end);
                self.begin(bind);
                self.pattern(pattern, &index, None, enter, end);
            }
        }
        if self.begin(enter) && self.block(body).is_some() && self.cleanup(cleanup).is_some() {
            self.jump(advance);
        }
        if let Some((cursor, bound, inclusive, open, span)) = range
            && self.begin(advance)
        {
            let index = self.load(&cursor, "i64");
            let at = self.icmp("eq", &index, &bound);
            let last = self.op("and", &inclusive, &at);
            let closed = self.invert(&open);
            let done = self.op("and", &last, &closed);
            let increment = self.label();
            self.conditional(&done, end, increment);
            self.begin(increment);
            let one = self.int("i64", 1);
            let next = self.binary(BinaryOp::Add, &Type::Int, &index, &one, span);
            self.store(&cursor, &next);
            self.jump(start);
        }
        self.loops.remove(&id);
        self.begin(end).then(|| self.load(&result, ir))
    }
}
