//! Struct-of-arrays storage. Publish new columns only after every reservation succeeds.
use super::super::layout::LlvmLayout;
use super::buffer::int;
use super::traverse::Callback;
use super::*;
use crate::checked::{ListOp, ParamIntent, TableKind, TableOp};

struct Column {
    data: LlvmVal,
    elem: LlvmLayout,
    ty: Type,
}
pub(super) struct Table {
    columns: Vec<Column>,
    len: LlvmVal,
    cap: Option<LlvmVal>,
    ir: LlvmType,
    row: LlvmType,
}
impl Table {
    pub(super) fn load(
        program: &CheckedProgram,
        f: &mut LlvmFunction,
        bb: usize,
        ty: &Type,
        v: &LlvmVal,
    ) -> Self {
        let Type::Table(kind, row) = ty else {
            unreachable!()
        };
        let Type::Struct(id, _) = row.as_ref() else {
            unreachable!()
        };
        let cap = (*kind == TableKind::Owned).then(|| f.extractvalue(bb, v, 1, LlvmType::I64));
        let start = 1 + usize::from(cap.is_some());
        let columns = program.structs[id.0]
            .fields
            .iter()
            .enumerate()
            .map(|(i, field)| Column {
                data: f.extractvalue(bb, v, start + i, LlvmType::Ptr),
                elem: layout_of(program, &field.ty),
                ty: field.ty.clone(),
            })
            .collect();
        Self {
            columns,
            cap,
            len: f.extractvalue(bb, v, 0, LlvmType::I64),
            ir: v.ty.clone(),
            row: layout_of(program, row).ty,
        }
    }
    fn read(&self, f: &mut LlvmFunction, bb: usize, index: &LlvmVal) -> LlvmVal {
        let mut row = LlvmVal::zero(self.row.clone());
        for (i, c) in self.columns.iter().enumerate() {
            let ptr = f.gep_elem(bb, &c.elem.ty, &c.data, index);
            let field = f.load(bb, &ptr, c.elem.ty.clone());
            row = f.insertvalue(bb, &row, &field, i);
        }
        row
    }
    fn write(&self, f: &mut LlvmFunction, bb: usize, index: &LlvmVal, row: &LlvmVal) {
        for (i, c) in self.columns.iter().enumerate() {
            let ptr = f.gep_elem(bb, &c.elem.ty, &c.data, index);
            let field = f.extractvalue(bb, row, i, c.elem.ty.clone());
            f.store(bb, &field, &ptr);
        }
    }
    fn view(
        &self,
        f: &mut LlvmFunction,
        bb: usize,
        ty: LlvmType,
        n: &LlvmVal,
        start: Option<&LlvmVal>,
    ) -> LlvmVal {
        let mut view = f.insertvalue(bb, &LlvmVal::zero(ty), n, 0);
        for (i, c) in self.columns.iter().enumerate() {
            let data = if let Some(offset) = start {
                f.gep_elem(bb, &c.elem.ty, &c.data, offset)
            } else {
                c.data.clone()
            };
            view = f.insertvalue(bb, &view, &data, i + 1);
        }
        view
    }
    fn free(&self, module: &mut ModuleEmitter, f: &mut LlvmFunction, bb: usize) {
        for c in &self.columns {
            if c.elem.size != 0 {
                module.free_storage(f, bb, &c.data, self.cap.as_ref().unwrap(), &c.elem);
            }
        }
    }
    fn destructors(&self, module: &mut ModuleEmitter) -> Result<Vec<(usize, String)>> {
        let mut drops = Vec::new();
        for (i, c) in self.columns.iter().enumerate().rev() {
            if let Some(glue) = module.glue(&c.ty)? {
                drops.push((i, glue))
            }
        }
        Ok(drops)
    }
    fn drop_rows(
        &self,
        f: &mut LlvmFunction,
        cur: &mut usize,
        count: &LlvmVal,
        drops: &[(usize, String)],
    ) {
        if drops.is_empty() {
            return;
        }
        let last = f.binop(*cur, "sub", &self.len, &int(1));
        f.counted(cur, count, |f, bb, i, _| {
            let index = f.binop(*bb, "sub", &last, i);
            for (j, glue) in drops {
                let c = &self.columns[*j];
                let ptr = f.gep_elem(*bb, &c.elem.ty, &c.data, &index);
                f.call(*bb, &format!("@{glue}"), &[ptr], LlvmType::Void);
            }
        });
    }
    pub(super) fn destroy(
        &self,
        module: &mut ModuleEmitter,
        f: &mut LlvmFunction,
        cur: &mut usize,
        release: bool,
    ) -> Result<()> {
        self.drop_rows(f, cur, &self.len, &self.destructors(module)?);
        if release {
            self.free(module, f, *cur)
        }
        Ok(())
    }
    pub(super) fn visit(
        &self,
        module: &mut ModuleEmitter,
        f: &mut LlvmFunction,
        cur: &mut usize,
        intent: ParamIntent,
        callback: &Callback,
    ) -> Result<()> {
        let taking = intent == ParamIntent::Take;
        let drops = if taking {
            self.destructors(module)?
        } else {
            vec![]
        };
        let tmp = f.alloca(&self.row);
        f.counted(cur, &self.len, |f, bb, i, end| {
            let row = self.read(f, *bb, i);
            let arg = if taking {
                row
            } else {
                f.store(*bb, &row, &tmp);
                tmp.clone()
            };
            let v = callback.call(module, f, *bb, &[arg]);
            let tag = f.extractvalue(*bb, &v, 0, LlvmType::I32);
            if intent == ParamIntent::Mut {
                let updated = f.load(*bb, &tmp, self.row.clone());
                self.write(f, *bb, i, &updated);
            }
            let stop = f.icmp(*bb, "eq", &tag, &LlvmVal::int(32, 1));
            let step = f.add_fresh_block("advance");
            if !drops.is_empty() {
                let mut cleanup = f.add_fresh_block("cleanup");
                f.branch_if(*bb, &stop, cleanup, step);
                let last = f.binop(cleanup, "sub", &self.len, &int(1));
                let count = f.binop(cleanup, "sub", &last, i);
                self.drop_rows(f, &mut cleanup, &count, &drops);
                f.branch(cleanup, end);
            } else {
                f.branch_if(*bb, &stop, end, step);
            }
            *bb = step;
        });
        if taking {
            self.free(module, f, *cur)
        }
        Ok(())
    }
}
impl FnEmitter<'_, '_> {
    fn reserve_columns(
        &mut self,
        cur: &mut usize,
        owner: &LlvmVal,
        old: &Table,
        n: &LlvmVal,
    ) -> LlvmVal {
        let cap = old.cap.as_ref().unwrap();
        let required = self.func.binop(*cur, "add", &old.len, n);
        let grow = self.func.icmp(*cur, "ugt", &required, cap);
        self.when(cur, &grow, LlvmVal::bool(true), |this, bb| {
            let stride = old
                .columns
                .iter()
                .map(|c| c.elem.size)
                .max()
                .unwrap_or(0)
                .max(1);
            let max = int(i64::MAX as u64 / stride);
            let fits = this.func.icmp(*bb, "ule", &required, &max);
            let twice = this.func.binop(*bb, "add", cap, cap);
            let bigger = this.func.icmp(*bb, "ugt", &twice, &required);
            let valid = this.func.icmp(*bb, "ule", &twice, &max);
            let double = this.func.binop(*bb, "and", &bigger, &valid);
            let next = this.func.select(*bb, &double, &twice, &required);
            let refuse = this.func.add_fresh_block("refuse");
            let mut failure = refuse;
            let begin = this.func.add_fresh_block("stage");
            this.func.branch_if(*bb, &fits, begin, refuse);
            *bb = begin;
            let mut staged = Vec::new();
            for c in &old.columns {
                if c.elem.size == 0 {
                    this.module.llvm.box_sentinels.insert(c.elem.align);
                    staged.push(LlvmVal::global_sym(format!("box_zst_{}", c.elem.align)));
                    continue;
                }
                let bytes = this.func.binop(*bb, "mul", &next, &int(c.elem.size));
                let ptr = this.runtime_call(
                    *bb,
                    "__vero_alloc",
                    &[bytes, int(c.elem.align)],
                    LlvmType::Ptr,
                );
                let ok = this.func.icmp(*bb, "ne", &ptr, &LlvmVal::null_ptr());
                let more = this.func.add_fresh_block("stage");
                this.func.branch_if(*bb, &ok, more, failure);
                *bb = more;
                let release = this.func.add_fresh_block("rollback");
                this.module
                    .free_storage(&mut this.func, release, &ptr, &next, &c.elem);
                this.func.branch(release, failure);
                failure = release;
                staged.push(ptr);
            }
            for (c, p) in old.columns.iter().zip(&staged) {
                this.copy_items(*bb, p, &c.data, &old.len, c.elem.size);
            }
            old.free(this.module, &mut this.func, *bb);
            for (i, p) in staged.iter().enumerate() {
                this.func.set_field(*bb, owner, &old.ir, i + 2, p);
            }
            this.func.set_field(*bb, owner, &old.ir, 1, &next);
            let done = this.func.add_fresh_block("reserved");
            this.func.branch(*bb, done);
            this.func.branch(refuse, done);
            let incoming = vec![
                ("true".into(), this.func.blocks[*bb].label.clone()),
                ("false".into(), this.func.blocks[refuse].label.clone()),
            ];
            let name = this.func.fresh("accepted");
            this.func.blocks[done].phis.push(LlvmPhi {
                result: name.clone(),
                ty: LlvmType::I1,
                incoming,
            });
            *bb = done;
            LlvmVal::local(LlvmType::I1, name)
        })
    }
    pub(super) fn table_capacity(
        &mut self,
        cur: &mut usize,
        op: ListOp,
        ty: &Type,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> Result<Option<LlvmVal>> {
        let construct = op == ListOp::WithCapacity;
        let id = args[0].value;
        let v = if construct {
            LlvmVal::zero(layout_of(self.module.program, ty).ty)
        } else {
            self.operand(*cur, id)
        };
        let table = Table::load(self.module.program, &mut self.func, *cur, ty, &v);
        let owner = if construct {
            self.spill(*cur, &v)
        } else {
            self.val(id)
        };
        if op == ListOp::Clear {
            self.func.store(*cur, &int(0), &owner);
            table.destroy(self.module, &mut self.func, cur, false)?;
            return Ok(None);
        }
        if !construct && args.len() == 1 {
            return Ok(table.cap);
        }
        let n = self.operand(*cur, args.last().unwrap().value);
        let valid = self.func.icmp(*cur, "sge", &n, &int(0));
        self.emit_require(cur, &valid, span, "negative collection capacity");
        let ok = self.reserve_columns(cur, &owner, &table, &n);
        let no = self.refused(*cur, ret, None);
        let value = construct.then(|| self.func.load(*cur, &owner, table.ir));
        let yes = self.emit_sum(*cur, ret, VariantId::Ok, value.as_slice());
        Ok(Some(self.func.select(*cur, &ok, &yes, &no)))
    }
    pub(super) fn table_op(
        &mut self,
        cur: &mut usize,
        op: TableOp,
        args: &[crate::mir::CallArg],
        ret: &Type,
        span: Span,
    ) -> LlvmVal {
        let id = args[0].value;
        let ty = self.argument_ty(id).clone();
        let owner = self.val(id);
        let v = self.operand(*cur, id);
        let table = Table::load(self.module.program, &mut self.func, *cur, &ty, &v);
        let ir = layout_of(self.module.program, ret).ty;
        if matches!(op, TableOp::Span | TableOp::SpanMut) {
            return table.view(&mut self.func, *cur, ir, &table.len, None);
        }
        let arg = self.operand(*cur, args[1].value);
        match op {
            TableOp::SplitAt => {
                let ok = self.func.icmp(*cur, "ule", &arg, &table.len);
                self.emit_require(cur, &ok, span, "table split index out of bounds");
                let n = self.func.binop(*cur, "sub", &table.len, &arg);
                let Type::Tuple(parts) = ret else {
                    unreachable!()
                };
                let view = layout_of(self.module.program, &parts[0]).ty;
                let left = table.view(&mut self.func, *cur, view.clone(), &arg, None);
                let right = table.view(&mut self.func, *cur, view, &n, Some(&arg));
                let tuple = self.func.insertvalue(*cur, &LlvmVal::zero(ir), &left, 0);
                self.func.insertvalue(*cur, &tuple, &right, 1)
            }
            TableOp::SwapRemove => {
                let ok = self.func.icmp(*cur, "ult", &arg, &table.len);
                self.emit_require(cur, &ok, span, "table removal index out of bounds");
                let last = self.func.binop(*cur, "sub", &table.len, &int(1));
                let removed = table.read(&mut self.func, *cur, &arg);
                let row = table.read(&mut self.func, *cur, &last);
                table.write(&mut self.func, *cur, &arg, &row);
                self.func.store(*cur, &last, &owner);
                removed
            }
            TableOp::PushRecover => {
                let ok = self.reserve_columns(cur, &owner, &table, &int(1));
                let no = self.refused(*cur, ret, Some(&arg));
                self.when(cur, &ok, no, |this, bb| {
                    let v = this.func.load(*bb, &owner, table.ir);
                    let table = Table::load(this.module.program, &mut this.func, *bb, &ty, &v);
                    table.write(&mut this.func, *bb, &table.len, &arg);
                    let n = this.func.binop(*bb, "add", &table.len, &int(1));
                    this.func.store(*bb, &n, &owner);
                    this.emit_sum(*bb, ret, VariantId::Ok, &[])
                })
            }
            _ => unreachable!(),
        }
    }
}
