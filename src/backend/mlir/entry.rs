//! Hosted entry lowering consumes the checked success and reporting policy.
use super::{Emitter, Module, PTR, Value};
use crate::ir::Ty;

impl<'m, 'p> Emitter<'m, 'p> {
    fn entry_status(&mut self, value: &Value, success: crate::ir::EntrySuccess) -> String {
        match success {
            crate::ir::EntrySuccess::Unit => self.constant(0),
            crate::ir::EntrySuccess::Integer => self.load(value),
        }
    }

    fn report_entry_message(&mut self, name: &str) {
        let global = self.module.literal(name.as_bytes());
        let address = self.op(format!("llvm.mlir.addressof @{global} : {PTR}"));
        let len = self.constant(name.len() as i64);
        self.rt("k_rt_entry_error", &[(&address, PTR), (&len, "i64")], None);
    }

    fn report_entry_error(&mut self, value: &Value, report: &crate::ir::EntryError) {
        if let Some(variants) = &report.variants {
            let tag = self.load_raw(&value.ptr, "i64");
            let done = self.label();
            for (index, variant) in variants.iter().enumerate() {
                let ordinal = self.constant(index as i64);
                let selected = self.cmp("eq", &tag, &ordinal);
                let yes = self.label();
                let next = self.label();
                self.cond(&selected, &yes, &next);
                self.mark(&yes);
                self.report_entry_message(&format!("{}.{}", report.name, variant));
                self.br(&done);
                self.mark(&next);
            }
            self.line("llvm.unreachable");
            self.mark(&done);
        } else {
            self.report_entry_message(&report.name);
        }
    }

    pub(super) fn main(module: &'m mut Module<'p>) -> String {
        let program = module.program;
        let entry = program.entry.as_ref().expect("checked hosted entry");
        let id = module.instances.root(entry.function);
        let instance = &module.instances.functions[id];
        let result_ty = instance.signature.result.clone();
        let span = instance.body.span;
        let mut this = Self::new(module, Ty::Integer(crate::ir::IntegerType::I64));
        this.span = Some(span);
        this.rt("k_rt_init", &[], None);
        let ctx = this.alloca("!llvm.struct<(i64, !llvm.ptr)>", 8);
        this.context = ctx.clone();
        let argc = this.op("arith.extsi %argc : i32 to i64");
        this.store_raw(&ctx, &argc, "i64");
        let argv_ptr = this.offset(&ctx, 8);
        this.store_raw(&argv_ptr, "%argv", PTR);
        let llvm = this.module.llvm(&result_ty);
        let returned = this
            .rt(&format!("k_fn_{id}"), &[(&ctx, PTR)], Some(&llvm))
            .unwrap();
        let value = this.materialize(&result_ty, &returned);
        let status = if let crate::ir::EntryOutput::Success(success) = entry.output {
            this.entry_status(&value, success)
        } else {
            let crate::ir::EntryOutput::Result {
                success,
                error: report,
            } = &entry.output
            else {
                unreachable!("checked result entry")
            };
            let Ty::Result(ok_ty, error_ty) = &result_ty else {
                unreachable!("checked result signature")
            };
            let tag = this.load_raw(&value.ptr, "i64");
            let zero = this.constant(0);
            let one = this.constant(1);
            let ok = this.label();
            let check_error = this.label();
            let error = this.label();
            let invalid = this.label();
            let test = this.cmp("eq", &tag, &zero);
            this.cond(&test, &ok, &check_error);
            this.mark(&check_error);
            let test = this.cmp("eq", &tag, &one);
            this.cond(&test, &error, &invalid);
            this.mark(&invalid);
            this.line("llvm.unreachable");
            this.mark(&error);
            if program.inhabited(error_ty) {
                let payload = this.payload(&value, error_ty);
                this.report_entry_error(&payload, report);
                this.cleanup();
                let exit = this.op("arith.constant 1 : i32");
                this.line(format!("llvm.return {exit} : i32"));
            } else {
                this.line("llvm.unreachable");
            }
            this.mark(&ok);
            let payload = this.payload(&value, ok_ty);
            this.entry_status(&payload, *success)
        };
        let zero = this.constant(0);
        let max = this.constant(255);
        let negative = this.cmp("slt", &status, &zero);
        let oversized = this.cmp("sgt", &status, &max);
        let invalid = this.op(format!("arith.ori {negative}, {oversized} : i1"));
        this.trap_if(&invalid, 5);
        this.cleanup();
        let status = this.op(format!("arith.trunci {status} : i64 to i32"));
        this.line(format!("llvm.return {status} : i32"));
        format!(
            "  llvm.func @main(%argc: i32, %argv: {PTR}) -> i32 {{\n{}{}  }}\n",
            this.entry, this.code
        )
    }
}
