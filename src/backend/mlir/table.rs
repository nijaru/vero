//! Monomorphic structure-of-arrays storage. The row aggregate is used only
//! at the API boundary; each live field has exactly one owning column slot.

use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, ParamIntent, TableKind, TableOp};

const PTR: &str = "!llvm.ptr";

struct Column {
    slot: Value,
    data: Value,
    elem: layout::Layout,
}

impl<'p> Function<'_, 'p> {
    pub(super) fn table_operation(
        &mut self,
        op: TableOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use TableOp::*;
        let receiver = &args[0].value;
        let Type::Table(kind, row) = &receiver.ty else {
            unreachable!()
        };
        let table = self.address(receiver)?;
        let argument = if let Some(arg) = args.get(1) {
            Some(self.expr(&arg.value)?)
        } else {
            None
        };
        let ir = self.ty(&receiver.ty);
        let len_slot = self.gep(&table, &ir, "0, 0", "");
        let len = self.load(&len_slot, "i64");
        let fields = layout::row_fields(self.module.program, row);
        let columns = self.table_columns(&table, &ir, *kind, fields);
        match op {
            Span | SpanMut => Some(self.table_view(
                &self.ty(ty),
                &len,
                columns.iter().map(|col| col.data.clone()),
            )),
            SplitAt => {
                let mid = argument.unwrap();
                let valid = self.icmp("ule", &mid, &len);
                self.require(&valid, span, "table split index out of bounds");
                let right_len = self.op("sub", &len, &mid);
                // An owning table also stores capacity. Build each half
                // using the result view layout, not the receiver layout.
                let Type::Tuple(halves) = ty else {
                    unreachable!()
                };
                let view_ir = self.ty(&halves[0]);
                let left =
                    self.table_view(&view_ir, &mid, columns.iter().map(|col| col.data.clone()));
                let right_ptrs: Vec<_> = columns
                    .iter()
                    .map(|col| self.element_ptr(&col.data, &col.elem.ir, &mid))
                    .collect();
                let right = self.table_view(&view_ir, &right_len, right_ptrs);
                let tuple = self.zero(&self.ty(ty));
                let tuple = self.insert(&tuple, 0, &left);
                Some(self.insert(&tuple, 1, &right))
            }
            SwapRemove => {
                let index = argument.unwrap();
                let valid = self.icmp("ult", &index, &len);
                self.require(&valid, span, "table removal index out of bounds");
                let one = self.int("i64", 1);
                let last = self.op("sub", &len, &one);
                let mut outgoing = self.zero(&self.ty(ty));
                let mut removed = Vec::with_capacity(columns.len());
                for (i, col) in columns.iter().enumerate() {
                    let slot = self.element_ptr(&col.data, &col.elem.ir, &index);
                    let field = self.load(&slot, &col.elem.ir);
                    outgoing = self.insert(&outgoing, i, &field);
                    removed.push(slot);
                }
                if !columns.is_empty() {
                    let relocate = self.icmp("ne", &index, &last);
                    let copy = self.label();
                    let done = self.label();
                    self.conditional(&relocate, copy, done);
                    self.begin(copy);
                    for (col, slot) in columns.iter().zip(&removed) {
                        let end = self.element_ptr(&col.data, &col.elem.ir, &last);
                        let field = self.load(&end, &col.elem.ir);
                        self.store(slot, &field);
                    }
                    self.jump(done);
                    self.begin(done);
                }
                self.store(&len_slot, &last);
                Some(outgoing)
            }
            PushRecover => {
                let incoming = argument.unwrap();
                let cap_slot = self.gep(&table, &ir, "0, 1", "");
                let one = self.int("i64", 1);
                let accepted = self.table_reserve(&cap_slot, &len, &columns, &one);
                let insert = |this: &mut Self| {
                    for (i, col) in columns.iter().enumerate() {
                        let data = this.load(&col.slot, PTR);
                        let slot = this.element_ptr(&data, &col.elem.ir, &len);
                        let field = this.extract(&incoming, i, &col.elem.ir);
                        this.store(&slot, &field);
                    }
                    let one = this.int("i64", 1);
                    let incremented = this.op("add", &len, &one);
                    this.store(&len_slot, &incremented);
                };
                self.choose(
                    &accepted,
                    &self.ty(ty),
                    |this| {
                        insert(this);
                        Some(this.sum(ty, VariantId::Ok, &[]))
                    },
                    |this| Some(this.unaccepted_item(ty, &incoming)),
                )
            }
        }
    }

    // Assemble one row at a time, writing changed fields back even on an
    // early exit. The temporary never owns a borrowed row's fields.
    pub(super) fn visit_table(
        &mut self,
        table: &Value,
        ty: &Type,
        intent: ParamIntent,
        visit: impl FnOnce(&mut Self, Value) -> Value,
    ) {
        let Type::Table(kind, row) = ty else {
            unreachable!()
        };
        let ir = self.ty(ty);
        let len_slot = self.gep(table, &ir, "0, 0", "");
        let len = self.load(&len_slot, "i64");
        let fields = layout::row_fields(self.module.program, row);
        let columns = self.table_columns(table, &ir, *kind, fields);
        let row_ir = self.ty(row);
        let slot = self.slot(&row_ir);
        self.counted_until(&len, |this, index, end| {
            let mut value = this.zero(&row_ir);
            for (i, column) in columns.iter().enumerate() {
                let ptr = this.element_ptr(&column.data, &column.elem.ir, &index);
                let field = this.load(&ptr, &column.elem.ir);
                value = this.insert(&value, i, &field);
            }
            this.store(&slot, &value);
            let stopped = visit(this, slot.clone());
            if intent == ParamIntent::Mut {
                let updated = this.load(&slot, &row_ir);
                for (i, column) in columns.iter().enumerate() {
                    let ptr = this.element_ptr(&column.data, &column.elem.ir, &index);
                    let field = this.extract(&updated, i, &column.elem.ir);
                    this.store(&ptr, &field);
                }
            }
            let advance = this.label();
            if intent == ParamIntent::Take && this.module.drop_id(row).is_some() {
                let cleanup = this.label();
                this.conditional(&stopped, cleanup, advance);
                this.begin(cleanup);
                let one = this.int("i64", 1);
                let next = this.op("add", &index, &one);
                let count = this.op("sub", &len, &next);
                this.drop_last_rows(&columns, fields, &len, &count);
                this.jump(end);
            } else {
                this.conditional(&stopped, end, advance);
            }
            this.begin(advance);
        });
        if intent == ParamIntent::Take {
            let cap_slot = self.gep(table, &ir, "0, 1", "");
            let cap = self.load(&cap_slot, "i64");
            for column in &columns {
                self.table_free_column(column, &cap);
            }
        }
    }

    pub(super) fn table_column(&mut self, table: &Value, ty: &Type, index: usize) -> Value {
        let Type::Table(kind, _) = ty else {
            unreachable!()
        };
        let ir = self.ty(ty);
        let len_slot = self.gep(table, &ir, "0, 0", "");
        let len = self.load(&len_slot, "i64");
        let slot = self.table_column_slot(table, &ir, *kind, index);
        let ptr = self.load(&slot, PTR);
        self.view(&ptr, &len)
    }

    fn table_column_slot(
        &mut self,
        table: &Value,
        ir: &str,
        kind: TableKind,
        index: usize,
    ) -> Value {
        let offset = if kind == TableKind::Owned { 2 } else { 1 };
        self.gep(table, ir, &format!("0, {}", index + offset), "")
    }

    fn table_columns(
        &mut self,
        table: &Value,
        ir: &str,
        kind: TableKind,
        fields: &[crate::checked::CheckedField],
    ) -> Vec<Column> {
        fields
            .iter()
            .enumerate()
            .map(|(i, field)| {
                let slot = self.table_column_slot(table, ir, kind, i);
                Column {
                    data: self.load(&slot, PTR),
                    slot,
                    elem: layout::of(self.module.program, &field.ty),
                }
            })
            .collect()
    }

    fn table_view(
        &mut self,
        ir: &str,
        len: &Value,
        ptrs: impl IntoIterator<Item = Value>,
    ) -> Value {
        let out = self.zero(ir);
        let mut out = self.insert(&out, 0, len);
        for (i, ptr) in ptrs.into_iter().enumerate() {
            out = self.insert(&out, i + 1, &ptr);
        }
        out
    }

    pub(super) fn table_capacity(
        &mut self,
        table: &Value,
        owner: &Type,
        additional: Option<&Value>,
    ) -> Value {
        let Type::Table(TableKind::Owned, row) = owner else {
            unreachable!("checked owning table")
        };
        let ir = self.ty(owner);
        let cap = self.gep(table, &ir, "0, 1", "");
        let Some(n) = additional else {
            return self.load(&cap, "i64");
        };
        let len = self.load(table, "i64");
        let fields = layout::row_fields(self.module.program, row);
        let columns = self.table_columns(table, &ir, TableKind::Owned, fields);
        self.table_reserve(&cap, &len, &columns, n)
    }

    fn table_reserve(
        &mut self,
        cap_slot: &Value,
        len: &Value,
        columns: &[Column],
        additional: &Value,
    ) -> Value {
        let cap = self.load(cap_slot, "i64");
        let required = self.op("add", len, additional);
        let fits = self.icmp("ule", &required, &cap);
        self.choose(
            &fits,
            "i1",
            |this| Some(this.boolean(true)),
            |this| Some(this.table_grow(cap_slot, &cap, len, columns, &required)),
        )
        .unwrap()
    }

    fn table_grow(
        &mut self,
        cap_slot: &Value,
        cap: &Value,
        len: &Value,
        columns: &[Column],
        required: &Value,
    ) -> Value {
        let stride = columns
            .iter()
            .map(|col| col.elem.size)
            .max()
            .unwrap_or(0)
            .max(1);
        let max = self.int("i64", i64::MAX as u64 / stride);
        let fits = self.icmp("ule", required, &max);
        let doubled = self.op("add", cap, cap);
        let larger = self.icmp("ugt", &doubled, required);
        let valid = self.icmp("ule", &doubled, &max);
        let double = self.op("and", &larger, &valid);
        let new_cap = self.select(&double, &doubled, required);
        let accepted = self.slot("i1");
        let stage = self.label();
        let refuse = self.label();
        let done = self.label();
        self.conditional(&fits, stage, refuse);
        self.begin(stage);
        let mut failure = refuse;
        let mut staged = Vec::with_capacity(columns.len());
        let mut releases = Vec::new();
        for col in columns {
            if col.elem.size == 0 {
                // A properly aligned address for zero-byte loads and Drop
                // receivers. No column storage must be allocated or freed.
                self.module.table_zst = true;
                staged.push(self.value(
                    PTR,
                    format_args!("llvm.mlir.addressof @table_zst : !llvm.ptr"),
                ));
                continue;
            }
            self.module.alloc = true;
            let (size, align) = self.table_buffer_layout(&new_cap, &col.elem);
            let data = self.call("__vero_alloc", &[size.clone(), align.clone()], PTR);
            let null = self.zero(PTR);
            let allocated = self.icmp("ne", &data, &null);
            let next = self.label();
            self.conditional(&allocated, next, failure);
            self.begin(next);
            // Failure of the *next* column owns this reservation, too.
            let release = self.label();
            releases.push((release, [data.clone(), size, align], failure));
            failure = release;
            staged.push(data);
        }
        // Commit only after the last reservation succeeds. Byte copies move
        // fields without running Drop; old buffers cease to own any rows.
        for (col, new) in columns.iter().zip(&staged) {
            self.copy_elements(new, &col.data, len, col.elem.size);
        }
        for col in columns {
            self.table_free_column(col, cap);
        }
        for (col, new) in columns.iter().zip(&staged) {
            self.store(&col.slot, new);
        }
        self.store(cap_slot, &new_cap);
        let yes = self.boolean(true);
        self.store(&accepted, &yes);
        self.jump(done);
        // Each refusal lands at the last successful reservation, then walks
        // the release ladder. None of these edges touch the published table.
        for (release, args, previous) in releases.into_iter().rev() {
            if self.begin(release) {
                self.call("__vero_dealloc", &args, UNIT);
                self.jump(previous);
            }
        }
        self.begin(refuse);
        let no = self.boolean(false);
        self.store(&accepted, &no);
        self.jump(done);
        self.begin(done);
        self.load(&accepted, "i1")
    }

    fn table_buffer_layout(&mut self, count: &Value, elem: &layout::Layout) -> (Value, Value) {
        let stride = self.int("i64", elem.size);
        let size = self.op("mul", count, &stride);
        let align = self.int("i64", elem.align);
        (size, align)
    }

    fn table_free_column(&mut self, column: &Column, cap: &Value) {
        if column.elem.size != 0 {
            let (size, align) = self.table_buffer_layout(cap, &column.elem);
            self.call("__vero_dealloc", &[column.data.clone(), size, align], UNIT);
        }
    }

    pub(super) fn clear_table(&mut self, table: &Value, ty: &Type, row: &Type) {
        self.destroy_table(table, ty, row, false);
    }

    pub(super) fn drop_table(&mut self, table: &Value, ty: &Type, row: &Type) {
        self.destroy_table(table, ty, row, true);
    }

    fn destroy_table(&mut self, table: &Value, ty: &Type, row: &Type, release: bool) {
        let ir = self.ty(ty);
        let fields = layout::row_fields(self.module.program, row);
        let columns = self.table_columns(table, &ir, TableKind::Owned, fields);
        let len_slot = self.gep(table, &ir, "0, 0", "");
        let len = self.load(&len_slot, "i64");
        if !release {
            let zero = self.int("i64", 0);
            self.store(&len_slot, &zero);
        }
        self.drop_last_rows(&columns, fields, &len, &len);
        if release {
            let cap_slot = self.gep(table, &ir, "0, 1", "");
            let cap = self.load(&cap_slot, "i64");
            for col in &columns {
                self.table_free_column(col, &cap);
            }
        }
    }

    fn drop_last_rows(
        &mut self,
        columns: &[Column],
        fields: &[crate::checked::CheckedField],
        len: &Value,
        count: &Value,
    ) {
        let destructors: Vec<_> = columns
            .iter()
            .zip(fields)
            .rev()
            .filter(|(_, field)| self.module.drop_id(&field.ty).is_some())
            .collect();
        if !destructors.is_empty() {
            let one = self.int("i64", 1);
            let last = self.op("sub", len, &one);
            self.counted(count, |this, index| {
                let reverse = this.op("sub", &last, &index);
                for (col, field) in &destructors {
                    let ptr = this.element_ptr(&col.data, &col.elem.ir, &reverse);
                    this.drop_ptr(&ptr, &field.ty);
                }
            });
        }
    }
}
