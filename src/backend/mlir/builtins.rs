use super::{
    BinaryOp, Function, Span, Type, Value, VariantId, deque::Ring, indirect, layout, numeric,
};
use crate::checked::{
    Acquisition, BuiltinOp, CheckedArgument, CheckedExpr, CheckedParam, FnId, ListOp, LocalId,
    ParamIntent,
};

enum TraversalSource {
    Range(Value),
    Stored(TraversalStorage),
}

enum TraversalStorage {
    Linear { base: Value, len: Value },
    Ring(Ring),
}

impl<'p> Function<'_, 'p> {
    /// Preserve source evaluation order before selecting ABI operand slots.
    pub(super) fn intrinsic_operands(&mut self, args: &'p [CheckedArgument]) -> Option<Vec<Value>> {
        let mut values = vec![None; args.len()];
        for arg in args {
            values[arg.parameter] = Some(self.expr(&arg.value)?);
        }
        values.into_iter().collect()
    }

    pub(super) fn sequence(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        match &expr.ty {
            Type::Array { len, .. } => self.array_view(expr, len.array_length()),
            Type::List(_) => self.list_view(expr),
            _ => self.expr(expr),
        }
    }

    pub(super) fn builtin(
        &mut self,
        operation: &BuiltinOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use BuiltinOp::*;
        match operation {
            EmptyCollection => {
                return Some(if matches!(ty, Type::Pool(..)) {
                    self.empty_pool()
                } else {
                    self.zero(&self.ty(ty))
                });
            }
            Compute(op) => return self.compute_operation(*op, args, ty, span),
            Gpu(op) => return self.gpu_operation(*op, args, ty),
            IndexFrom | IndexTryFrom => return self.index_from(args, ty, span),
            IndexWiden => return self.expr(&args[0].value),
            Simd(op) => return self.simd_operation(*op, args, ty, span),
            Math(op) => return self.math_operation(*op, args, span),
            Raw(op) => return self.raw_operation(op, args, ty),
            Io(op) => return self.io_operation(*op, args, ty),
            Net(op) => return self.net_operation(*op, args, ty),
            Hosted(op) => return self.host_operation(*op, args, ty),
            Report => {
                let mut problem = None;
                let mut context = None;
                for arg in args {
                    let value = self.read_operand(&arg.value)?;
                    if arg.parameter == 0 {
                        problem = Some((value, &arg.value.ty));
                    } else {
                        context = Some(value);
                    }
                }
                let (value, ty) = problem.unwrap();
                self.report(&value, ty, context);
                return Some(self.unit());
            }
            Print { .. } => return self.print(operation, args),
            DisplayScalar(write) if args.len() == 3 => {
                return self.debug_to(write.unwrap(), args, ty);
            }
            DisplayScalar(write) => return self.display_scalar(write.unwrap(), args, ty),
            WriteSink(write) => return self.write_sink(write.unwrap(), args, ty),
            Text(op) => return self.text_operation(*op, args, ty, span),
            HashTableEqual(dispatch) => {
                let (key, value) = dispatch.expect("specialized hash table equality");
                return self.hash_table_equal(args, key, value);
            }
            Set(op, dispatch) => return self.set_operation(*op, *dispatch, args, ty),
            MapView => return self.map_view(args, ty),
            HashTraverse {
                item,
                intent,
                visit,
            } => return self.hash_traverse(args, *item, *intent, *visit),
            ParseInt => return self.parse_number(args, ty, span),
            Trap => {
                self.trap(span, "explicit trap");
                return None;
            }
            Arena(op) => return self.arena_operation(*op, args, ty, span),
            Box(op) => return self.box_operation(*op, args, ty),
            List(op @ (ListOp::WithCapacity | ListOp::Reserve)) => {
                return self.capacity_operation(*op, args, ty, span);
            }
            List(op) => return self.list_operation(*op, args, ty, span),
            Deque(op) => return self.deque_operation(*op, args, ty),
            Map(op, dispatch) => return self.map_operation(*op, *dispatch, args, ty),
            Pool(op) => return self.pool_operation(*op, args, ty),
            Table(op) => return self.table_operation(*op, args, ty, span),
            Sync(op) => return self.sync_operation(*op, args, ty),
            Time(op) => return self.time_operation(*op, args, ty),
            _ => {}
        }
        let receiver = &args[0].value;
        let argument = || &args[1].value;
        let value = match operation {
            Compute(_)
            | Gpu(_)
            | GpuSubmit(..)
            | IndexFrom
            | IndexTryFrom
            | IndexWiden
            | Simd(_)
            | Math(_)
            | Raw(_)
            | Report
            | Print { .. }
            | Text(_)
            | Set(..)
            | HashTableEqual(..)
            | MapView
            | HashTraverse { .. }
            | ParseInt
            | Trap
            | DisplayScalar(_)
            | WriteSink(_)
            | Io(_)
            | Net(_)
            | Hosted(_)
            | Arena(_)
            | Box(_)
            | EmptyCollection
            | List(_)
            | Deque(_)
            | Map(..)
            | Pool(_)
            | Table(_)
            | Sync(_)
            | Time(_) => {
                unreachable!()
            }
            TraverseAdapter(id) => {
                let callee = &self.module.program.functions[id.0];
                let mut captures = Vec::new();
                let mut visitor = None;
                for arg in args {
                    if arg.parameter == 0 {
                        let env = self.address(&arg.value)?;
                        captures = self.closure_operands(&env, &arg.value.ty, *id);
                    } else {
                        visitor = Some(if indirect(&callee.params[2]) {
                            self.address(&arg.value)?
                        } else {
                            self.expr(&arg.value)?
                        });
                    }
                }
                captures.extend(visitor);
                let ret = callee.call_type();
                let value = self.call_fn(*id, &captures, &self.ty(&ret));
                return self.adapt_call_result(value, ret, ty);
            }
            ScopeCancel => return self.scope_query(receiver, false),
            ScopeIsCancelled => return self.scope_query(receiver, true),
            TaskJoin => return self.task_join(receiver, ty),
            Hash(plan) => return self.hash(plan, args),
            HasherWrite => return self.hasher_write(args),
            Traverse { intent, visit } => return self.traverse(args, *intent, *visit, ty),
            SequenceReorder(crate::checked::ReorderOp::Swap) if args.len() == 2 => {
                // Whole-place exchange transfers owners without an intermediate
                // drop. replace takes the second operand instead of writing back.
                let dst = self.address(receiver)?;
                let old = self.load(&dst, &self.ty(&receiver.ty));
                if args[1].acquisition == Acquisition::Mut {
                    let src = self.address(argument())?;
                    let value = self.load(&src, &old.ir);
                    self.store(&dst, &value);
                    self.store(&src, &old);
                    self.unit()
                } else {
                    let value = self.expr(argument())?;
                    self.store(&dst, &value);
                    old
                }
            }
            SequenceReorder(op) => return self.sequence_reorder(*op, args, ty),
            Assert => {
                let valid = self.expr(receiver)?;
                self.require(&valid, span, "assertion failed");
                self.unit()
            }
            Drop => {
                let owner = self.expr(receiver)?;
                self.drop_value(&owner, &receiver.ty);
                self.unit()
            }
            Integer(op) if matches!(ty, Type::Result { .. }) => {
                use crate::checked::IntegerOp::*;
                let op = match op {
                    WrappingAdd => BinaryOp::Add,
                    WrappingSub => BinaryOp::Sub,
                    WrappingMul => BinaryOp::Mul,
                    _ => unreachable!("checked recoverable arithmetic"),
                };
                let a = self.expr(receiver)?;
                let b = self.expr(argument())?;
                let (value, overflow) = self.integer_with_overflow(op, &receiver.ty, &a, &b);
                let valid = self.invert(&overflow);
                return self
                    .checked_builtin(&valid, true, ty, span, "integer overflow", |_, _| value);
            }
            Integer(op) => {
                let a = self.expr(receiver)?;
                let b = if args.len() == 2 {
                    Some(self.expr(argument())?)
                } else {
                    None
                };
                self.integer_operation(*op, ty, &a, b.as_ref())
            }
            Min | Max => {
                let a = self.expr(receiver)?;
                let b = self.expr(argument())?;
                let op = if matches!(operation, Min) {
                    BinaryOp::Lt
                } else {
                    BinaryOp::Gt
                };
                let first = self.binary(op, &receiver.ty, &a, &b, span);
                self.select(&first, &a, &b)
            }
            Len | IsEmpty => {
                let len = match &receiver.ty {
                    Type::Array { len, .. } => {
                        self.address(receiver)?;
                        self.int("i64", len.array_length())
                    }
                    Type::Pool(..) => {
                        let pool = self.address(receiver)?;
                        self.pool_len(&pool)
                    }
                    Type::Table(..) => {
                        let table = self.address(receiver)?;
                        let ir = self.ty(&receiver.ty);
                        let count = self.gep(&table, &ir, "0, 0", "");
                        self.load(&count, "i64")
                    }
                    Type::Deque(_) => {
                        let address = self.address(receiver)?;
                        let deque = self.load(&address, layout::DEQUE);
                        self.extract(&deque, super::deque::LEN, "i64")
                    }
                    // Set wraps a map as its only field.
                    Type::Map { .. } | Type::Struct(..) => {
                        let map = self.address(receiver)?;
                        let count = self.gep(&map, layout::MAP, "0, 1", "");
                        self.load(&count, "i64")
                    }
                    _ => {
                        let view = self.sequence(receiver)?;
                        self.extract(&view, 1, "i64")
                    }
                };
                if matches!(operation, IsEmpty) {
                    let zero = self.int("i64", 0);
                    self.icmp("eq", &len, &zero)
                } else {
                    len
                }
            }
            Span | SpanMut | BytesView => self.sequence(receiver)?,
            Convert { target, fallible } => {
                let value = self.expr(receiver)?;
                let wide = self.extend(&value, "i128", numeric::signed(&receiver.ty));
                let (min, max) = target.integer_bounds().unwrap();
                let min = self.int("i128", min);
                let max = self.int("i128", max);
                let above = self.icmp("sge", &wide, &min);
                let below = self.icmp("sle", &wide, &max);
                let valid = self.op("and", &above, &below);
                let converted = self.cast("trunc", &wide, &self.ty(target));
                return self.checked_builtin(
                    &valid,
                    *fallible,
                    ty,
                    span,
                    "integer conversion out of range",
                    |_, _| converted,
                );
            }
            ToBits if receiver.ty == Type::Bool => {
                let mask = self.expr(receiver)?;
                self.cast("zext", &mask, "i64")
            }
            ToBits if let Type::Mask(n) = &receiver.ty => {
                let mask = self.expr(receiver)?;
                self.mask_bits(&mask, n.array_length())
            }
            RoundFrom { .. }
            | FloatTryFrom { .. }
            | FloatToIntExact { .. }
            | TruncFromFloat { .. }
            | ToBits
            | FromBits
            | MulAdd => {
                return self.float_builtin(operation, args, ty, span);
            }
            Get => {
                let view = self.sequence(receiver)?;
                let index = self.expr(argument())?;
                let (ptr, len) = self.view_parts(&view);
                let valid = self.icmp("ult", &index, &len);
                let elem = receiver.ty.element().unwrap_or(&Type::U8);
                return self.choose(
                    &valid,
                    &self.ty(ty),
                    |this| {
                        let address = this.element_ptr(&ptr, &this.ty(elem), &index);
                        let value = this.load(&address, &this.ty(elem));
                        Some(this.sum(ty, VariantId::Some, &[(0, value)]))
                    },
                    |this| Some(this.sum(ty, VariantId::None, &[])),
                );
            }
            SpanInspect => {
                let view = self.sequence(receiver)?;
                let index = self.expr(argument())?;
                let (ptr, len) = self.view_parts(&view);
                let valid = self.icmp("ult", &index, &len);
                let elem = receiver.ty.element().unwrap();
                let zst = layout::of(self.module.program, elem).size == 0;
                return self.choose(
                    &valid,
                    "!llvm.ptr",
                    |this| {
                        let ir = this.ty(elem);
                        if zst {
                            Some(this.slot(&ir))
                        } else {
                            Some(this.element_ptr(&ptr, &ir, &index))
                        }
                    },
                    |this| Some(this.zero("!llvm.ptr")),
                );
            }
            Slice { fallible } => {
                let view = self.sequence(receiver)?;
                let range = self.expr(argument())?;
                return self.slice(&view, &range, &receiver.ty, ty, span, *fallible);
            }
            SplitAt => {
                let view = self.sequence(receiver)?;
                let index = self.expr(argument())?;
                let (ptr, len) = self.view_parts(&view);
                let valid = self.icmp("ule", &index, &len);
                self.require(&valid, span, "split index out of bounds");
                let left = self.view(&ptr, &index);
                let right_ptr =
                    self.element_ptr(&ptr, &self.ty(receiver.ty.element().unwrap()), &index);
                let right_len = self.op("sub", &len, &index);
                let right = self.view(&right_ptr, &right_len);
                let tuple = self.zero(&self.ty(ty));
                let tuple = self.insert(&tuple, 0, &left);
                self.insert(&tuple, 1, &right)
            }
            IntegerBytes { width, little } => {
                let value = self.expr(receiver)?;
                let mut bytes = self.zero(&self.ty(ty));
                for i in 0..*width {
                    let byte = if *width == 1 {
                        value.clone()
                    } else {
                        let shift = self.int(&value.ir, 8 * i);
                        let shifted = self.op("lshr", &value, &shift);
                        self.cast("trunc", &shifted, "i8")
                    };
                    let index = if *little { i } else { width - 1 - i };
                    bytes = self.insert(&bytes, usize::from(index), &byte);
                }
                bytes
            }
            ReadEndian {
                width,
                little,
                fallible,
            } => {
                let view = self.sequence(receiver)?;
                let offset = self.expr(argument())?;
                let (ptr, len) = self.view_parts(&view);
                let count = self.int("i64", width);
                // Lengths are nonnegative i64s; subtracting the small fixed
                // width cannot overflow. Never form offset + width to check it.
                let zero = self.int("i64", 0);
                let nonnegative = self.icmp("sge", &offset, &zero);
                let enough = self.icmp("sge", &len, &count);
                let last = self.op("sub", &len, &count);
                let within = self.icmp("sle", &offset, &last);
                let bounds = self.op("and", &enough, &within);
                let valid = self.op("and", &nonnegative, &bounds);
                return self.checked_builtin(
                    &valid,
                    *fallible,
                    ty,
                    span,
                    "endian read out of bounds",
                    |this, _| this.read_bytes(&ptr, &offset, *width, *little),
                );
            }
        };
        Some(value)
    }

    fn traverse(
        &mut self,
        args: &'p [CheckedArgument],
        intent: ParamIntent,
        visit: Option<FnId>,
        ty: &Type,
    ) -> Option<Value> {
        let mut sequence = None;
        let mut owner = None;
        let mut owned_list = None;
        let mut callback = None;
        for arg in args {
            if arg.parameter == 0 {
                sequence = Some(if matches!(arg.value.ty, Type::Range(_)) {
                    TraversalSource::Range(self.expr(&arg.value)?)
                } else if matches!(arg.value.ty, Type::Deque(_)) {
                    let deque = if intent == ParamIntent::Take {
                        let value = self.expr(&arg.value)?;
                        let ptr = self.spill(&value);
                        owner = self.own_temporary(&ptr, &arg.value.ty);
                        value
                    } else {
                        let ptr = self.address(&arg.value)?;
                        self.load(&ptr, layout::DEQUE)
                    };
                    let ring = self.deque_ring(&deque);
                    TraversalSource::Stored(TraversalStorage::Ring(ring))
                } else if let Type::Array { len, .. } = &arg.value.ty {
                    let ptr = if intent == ParamIntent::Take {
                        let value = self.expr(&arg.value)?;
                        let ptr = self.spill(&value);
                        owner = self.own_temporary(&ptr, &arg.value.ty);
                        ptr
                    } else if arg.acquisition == Acquisition::Copy {
                        let value = self.expr(&arg.value)?;
                        self.spill(&value)
                    } else {
                        self.address(&arg.value)?
                    };
                    TraversalSource::Stored(TraversalStorage::Linear {
                        base: ptr,
                        len: self.int("i64", len.array_length()),
                    })
                } else {
                    let view =
                        if intent == ParamIntent::Take && matches!(arg.value.ty, Type::List(_)) {
                            let list = self.expr(&arg.value)?;
                            let ptr = self.spill(&list);
                            owner = self.own_temporary(&ptr, &arg.value.ty);
                            owned_list = Some(list.clone());
                            list
                        } else {
                            self.sequence(&arg.value)?
                        };
                    let (base, len) = self.view_parts(&view);
                    TraversalSource::Stored(TraversalStorage::Linear { base, len })
                });
            } else {
                callback = Some(if visit.is_some() {
                    self.address(&arg.value)?
                } else {
                    self.read_operand(&arg.value)?
                });
            }
        }
        let callback = callback.unwrap();
        self.relinquish(owner);
        let source = &args.iter().find(|arg| arg.parameter == 0).unwrap().value;
        let visitor = &args.iter().find(|arg| arg.parameter == 1).unwrap().value;
        let ret = if let Some(id) = visit {
            &self.module.program.functions[id.0].return_ty
        } else {
            &visitor.ty.indirect_signature().result
        };
        let Type::Enum(control, _) = ret else {
            unreachable!()
        };
        let control_ir = self.ty(ret);
        let stopped = |this: &mut Self, value: Value| {
            let result = if let Some(id) = visit {
                let mut operands = this.closure_operands(&callback, &visitor.ty, id);
                operands.push(value);
                this.call_fn(id, &operands, &control_ir)
            } else {
                this.indirect_callback(&callback, &visitor.ty, &[value], &control_ir)
            };
            this.tag_is(&result, VariantId::Enum(*control, 1))
        };
        match sequence.unwrap() {
            TraversalSource::Range(range) => {
                let first = self.extract(&range, 0, "i64");
                let cursor = self.spill(&first);
                let start = self.label();
                let advance = self.label();
                let end = self.label();
                self.jump(start);
                self.begin(start);
                let index = self.range_item(&range, &cursor, end);
                let done = stopped(self, index);
                self.conditional(&done, end, advance);
                self.begin(advance);
                self.advance_range(&range, &cursor, source.span, start, end);
                self.begin(end);
            }
            TraversalSource::Stored(storage) => {
                let len = match &storage {
                    TraversalStorage::Linear { len, .. } => len,
                    TraversalStorage::Ring(ring) => &ring.len,
                };
                let item = match &source.ty {
                    Type::Deque(elem) => elem,
                    ty => ty.element().unwrap(),
                };
                let ir = self.ty(item);
                let param = CheckedParam {
                    local: LocalId(0),
                    name: String::new(),
                    intent,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty: item.clone(),
                    span: source.span,
                };
                let drop_suffix =
                    intent == ParamIntent::Take && self.module.drop_id(item).is_some();
                let slot_at = |this: &mut Self, index: &Value| match &storage {
                    TraversalStorage::Linear { base, .. } => this.element_ptr(base, &ir, index),
                    TraversalStorage::Ring(ring) => this.deque_slot(ring, &ir, index),
                };
                self.counted_until(len, |this, index, end| {
                    let address = slot_at(this, &index);
                    let value = if indirect(&param) {
                        address
                    } else {
                        this.load(&address, &ir)
                    };
                    let stopped = stopped(this, value);
                    let advance = this.label();
                    if drop_suffix {
                        let cleanup = this.label();
                        this.conditional(&stopped, cleanup, advance);
                        this.begin(cleanup);
                        let one = this.int("i64", 1);
                        let next = this.op("add", &index, &one);
                        let remaining = this.op("sub", len, &next);
                        let last = this.op("sub", len, &one);
                        this.counted(&remaining, |this, offset| {
                            let reverse = this.op("sub", &last, &offset);
                            let slot = slot_at(this, &reverse);
                            this.drop_ptr(&slot, item);
                        });
                        this.jump(end);
                    } else {
                        this.conditional(&stopped, end, advance);
                    }
                    this.begin(advance);
                });
                if let Some(list) = owned_list {
                    self.free_list(&list, item);
                }
                if intent == ParamIntent::Take
                    && let TraversalStorage::Ring(ring) = storage
                {
                    self.free_deque(&ring, item);
                }
            }
        }
        let unit = self.unit();
        Some(if matches!(ty, Type::Result { .. }) {
            self.sum(ty, VariantId::Ok, &[(0, unit)])
        } else {
            unit
        })
    }

    fn capacity_operation(
        &mut self,
        op: ListOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        let construct = op == ListOp::WithCapacity;
        let query = !construct && args.len() == 1;
        let owner = if construct {
            match ty {
                Type::Result { ok, .. } => ok.as_ref(),
                _ => ty,
            }
        } else {
            &args[0].value.ty
        };
        if !query && matches!(owner, Type::List(_)) {
            return self.list_operation(op, args, ty, span);
        }
        let ptr = if construct {
            let empty = self.zero(&self.ty(owner));
            self.spill(&empty)
        } else {
            self.address(&args[0].value)?
        };
        let additional = if query {
            None
        } else {
            let n = self.expr(&args.last().unwrap().value)?;
            let zero = self.int("i64", 0);
            let valid = self.icmp("sge", &n, &zero);
            self.require(&valid, span, "negative collection capacity");
            Some(n)
        };
        let additional = additional.as_ref();
        let result = match owner {
            Type::List(_) => {
                let cap = self.gep(&ptr, layout::LIST, "0, 2", "");
                self.load(&cap, "i64")
            }
            Type::Deque(elem) => self.deque_capacity(&ptr, elem, additional),
            Type::Table(..) => self.table_capacity(&ptr, owner, additional),
            Type::Map { .. } => self.map_capacity(&ptr, owner, additional),
            Type::Struct(..) => self.map_capacity(
                &ptr,
                layout::field(self.module.program, owner, 0),
                additional,
            ),
            Type::Pool(_, item) => self.pool_capacity(&ptr, item, additional, construct),
            _ => unreachable!("checked capacity receiver"),
        };
        if query {
            return Some(result);
        }
        self.on_allocation(&result, ty, |this| {
            construct.then(|| this.load(&ptr, &this.ty(owner)))
        })
    }

    pub(super) fn allocation_refused(&mut self, err: &Type) -> Value {
        let refused = layout::variants(self.module.program, err)[0];
        self.sum(err, refused, &[])
    }

    /// Only commit after securing capacity or scratch storage.
    pub(super) fn on_allocation(
        &mut self,
        accepted: &Value,
        ty: &Type,
        commit: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        let Type::Result { err, .. } = ty else {
            unreachable!("allocation must report refusal")
        };
        self.choose(
            accepted,
            &self.ty(ty),
            |this| {
                let payload = commit(this).map(|value| (0, value));
                Some(this.sum(ty, VariantId::Ok, payload.as_slice()))
            },
            |this| {
                let error = this.allocation_refused(err);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    // Round up to a power of two (minimum four). Saturate unrepresentable
    // requests at 2^63 so the unsigned storage bound rejects them.
    pub(super) fn rounded_capacity(&mut self, required: &Value) -> Value {
        let one = self.int("i64", 1);
        let three = self.int("i64", 3);
        let last = self.op("sub", required, &one);
        let last = self.op("or", &last, &three);
        let zeros = self.value(
            "i64",
            format_args!(
                "\"llvm.intr.ctlz\"({}) <{{is_zero_poison = false}}> : (i64) -> i64",
                last.name
            ),
        );
        let top = self.int("i64", 1_u64 << 63);
        let shift = self.op("sub", &zeros, &one);
        let zero = self.int("i64", 0);
        let overflow = self.icmp("eq", &zeros, &zero);
        let shift = self.select(&overflow, &zero, &shift);
        self.op("lshr", &top, &shift)
    }

    pub(super) fn checked_builtin(
        &mut self,
        valid: &Value,
        fallible: bool,
        ty: &Type,
        span: Span,
        message: &str,
        success: impl FnOnce(&mut Self, &Type) -> Value,
    ) -> Option<Value> {
        if !fallible {
            self.require(valid, span, message);
            return Some(success(self, ty));
        }
        let Type::Result { ok, err } = ty else {
            unreachable!("checked fallible builtin")
        };
        self.choose(
            valid,
            &self.ty(ty),
            |this| {
                let value = success(this, ok);
                Some(this.sum(ty, VariantId::Ok, &[(0, value)]))
            },
            |this| {
                let error = this.sum(err, VariantId::None, &[]);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    fn slice(
        &mut self,
        view: &Value,
        range: &Value,
        source: &Type,
        ty: &Type,
        span: Span,
        fallible: bool,
    ) -> Option<Value> {
        let (ptr, len) = self.view_parts(view);
        let start = self.extract(range, 0, "i64");
        let stop = self.extract(range, 1, "i64");
        let inclusive = self.extract(range, 2, "i1");
        let open = self.extract(range, 3, "i1");
        let stop = self.select(&open, &len, &stop);
        let ordered = self.icmp("ule", &start, &stop);
        let half_open_ok = self.icmp("ule", &stop, &len);
        let inclusive_ok = self.icmp("ult", &stop, &len);
        let upper_ok = self.select(&inclusive, &inclusive_ok, &half_open_ok);
        let mut valid = self.op("and", &ordered, &upper_ok);
        let extra = self.extend(&inclusive, "i64", false);
        let end = self.op("add", &stop, &extra);
        if *source == Type::Str {
            // Never inspect a byte until both endpoints have passed the numeric check.
            valid = self.choose(
                &valid,
                "i1",
                |this| {
                    let a = this.call(
                        "__vero_str_boundary",
                        &[ptr.clone(), len.clone(), start.clone()],
                        "i32",
                    );
                    let b = this.call(
                        "__vero_str_boundary",
                        &[ptr.clone(), len.clone(), end.clone()],
                        "i32",
                    );
                    let both = this.op("and", &a, &b);
                    Some(this.cast("trunc", &both, "i1"))
                },
                |this| Some(this.boolean(false)),
            )?;
        }
        let elem = self.ty(source.element().unwrap_or(&Type::U8));
        self.checked_builtin(
            &valid,
            fallible,
            ty,
            span,
            "slice bounds out of range",
            |this, _| {
                let first = this.element_ptr(&ptr, &elem, &start);
                let count = this.op("sub", &end, &start);
                this.view(&first, &count)
            },
        )
    }

    fn read_bytes(&mut self, ptr: &Value, offset: &Value, width: u8, little: bool) -> Value {
        let ir = format!("i{}", width * 8);
        let mut value = self.int(&ir, 0);
        for i in 0..width {
            let delta = self.int("i64", i);
            let index = self.op("add", offset, &delta);
            let address = self.element_ptr(ptr, "i8", &index);
            let byte = self.load(&address, "i8");
            let byte = self.extend(&byte, &ir, false);
            let shift = self.int(&ir, 8 * if little { i } else { width - 1 - i });
            let byte = self.op("shl", &byte, &shift);
            value = self.op("or", &value, &byte);
        }
        value
    }
}
