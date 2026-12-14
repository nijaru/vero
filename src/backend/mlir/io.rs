use super::{Function, Type, UNIT, Value, VariantId};
use crate::checked::{CheckedArgument, IoErrorTag, IoOp};

pub(super) const DECLARATIONS: &str = r#"  llvm.func @__vero_file_open(!llvm.ptr, i64, i32, !llvm.ptr) -> i32
  llvm.func @__vero_file_open_detailed(!llvm.ptr, i64, i1, !llvm.ptr) -> i32
  llvm.func @__vero_file_seek(i64, i32, i64, !llvm.ptr) -> i32
  llvm.func @__vero_file_read(i64, !llvm.ptr, i64, !llvm.ptr) -> i32
  llvm.func @__vero_file_write(i64, !llvm.ptr, i64) -> i32
  llvm.func @__vero_file_flush(i64) -> i32
  llvm.func @__vero_file_sync_all(i64) -> i32
  llvm.func @__vero_file_close(!llvm.ptr) -> i32
  llvm.func @__vero_file_drop(!llvm.ptr)
  llvm.func @__vero_file_lines(i64, i64) -> !llvm.ptr
  llvm.func @__vero_lines_next(!llvm.ptr, !llvm.ptr, !llvm.ptr) -> i32
  llvm.func @__vero_lines_drop(!llvm.ptr)
  llvm.func @__vero_stdin_read(!llvm.ptr, i64, !llvm.ptr) -> i32
  llvm.func @__vero_stdin_lines(i64) -> !llvm.ptr
  llvm.func @__vero_standard_write(i32, !llvm.ptr, i64) -> i32
"#;

impl<'p> Function<'_, 'p> {
    pub(super) fn io_operation(
        &mut self,
        op: IoOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        self.module.io_runtime = true;
        let receiver = || &args[0].value;
        match op {
            IoOp::StandardStream => Some(self.zero(&self.ty(ty))),
            IoOp::StdinRead => {
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let out = self.io_slot("i64");
                let status = self.call("__vero_stdin_read", &[ptr, len, out.clone()], "i32");
                self.io_result(ty, &status, IoErrorTag::Read, |this| {
                    Some(this.load(&out, "i64"))
                })
            }
            IoOp::StdinLines => {
                let limit = self.expr(&args[1].value)?;
                Some(self.call("__vero_stdin_lines", &[limit], "!llvm.ptr"))
            }
            IoOp::StandardWrite { stderr } => {
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let fd = self.int("i32", if stderr { 2 } else { 1 });
                let status = self.call("__vero_standard_write", &[fd, ptr, len], "i32");
                self.io_result(ty, &status, IoErrorTag::Write, |_| None)
            }
            // Like print, standard streams write straight to the descriptor.
            IoOp::StandardFlush => Some(self.sum(ty, VariantId::Ok, &[])),
            IoOp::Open(mode) => {
                let path = self.expr(receiver())?;
                let (ptr, len) = self.view_parts(&path);
                let out = self.io_slot("i64");
                if let Some(create) = args.get(1) {
                    let exclusive = self.expr(&create.value)?;
                    let status = self.call(
                        "__vero_file_open_detailed",
                        &[ptr, len, exclusive, out.clone()],
                        "i32",
                    );
                    return self.host_outcome(ty, &status, |this| Some(this.load(&out, "i64")));
                }
                let mode = self.int("i32", mode as i32);
                let status = self.call("__vero_file_open", &[ptr, len, mode, out.clone()], "i32");
                self.io_result(ty, &status, IoErrorTag::Open, |this| {
                    Some(this.load(&out, "i64"))
                })
            }
            IoOp::Read if let Type::Enum(id, _) = args[1].value.ty => {
                // Position reads use SeekFrom; all three cases carry an int.
                let handle = self.expr(receiver())?;
                let pos = &args[1].value;
                let value = self.expr(pos)?;
                let origin = self.extract(&value, 0, "i32");
                let offset = self.payload(&value, &pos.ty, VariantId::Enum(id, 0));
                let out = self.io_slot("i64");
                let status = self.call(
                    "__vero_file_seek",
                    &[handle, origin, offset, out.clone()],
                    "i32",
                );
                self.host_outcome(ty, &status, |this| Some(this.load(&out, "i64")))
            }
            IoOp::Read => {
                let handle = self.expr(receiver())?;
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let out = self.io_slot("i64");
                let status = self.call("__vero_file_read", &[handle, ptr, len, out.clone()], "i32");
                self.io_result(ty, &status, IoErrorTag::Read, |this| {
                    Some(this.load(&out, "i64"))
                })
            }
            IoOp::Write => {
                let handle = self.expr(receiver())?;
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let status = self.call("__vero_file_write", &[handle, ptr, len], "i32");
                self.io_result(ty, &status, IoErrorTag::Write, |_| None)
            }
            IoOp::Flush | IoOp::SyncAll => {
                let (symbol, error) = if op == IoOp::Flush {
                    ("__vero_file_flush", IoErrorTag::Write)
                } else {
                    ("__vero_file_sync_all", IoErrorTag::Sync)
                };
                let handle = self.expr(receiver())?;
                let status = self.call(symbol, &[handle], "i32");
                self.io_result(ty, &status, error, |_| None)
            }
            IoOp::Close => {
                let slot = self.address(receiver())?;
                let status = self.call("__vero_file_close", &[slot], "i32");
                self.io_result(ty, &status, IoErrorTag::Close, |_| None)
            }
            IoOp::DropFile => {
                let slot = self.address(receiver())?;
                Some(self.call("__vero_file_drop", &[slot], UNIT))
            }
            IoOp::Lines => {
                let handle = self.expr(receiver())?;
                let limit = self.expr(&args[1].value)?;
                Some(self.call("__vero_file_lines", &[handle, limit], "!llvm.ptr"))
            }
            IoOp::NextLine => {
                let cursor = self.expr(receiver())?;
                let ptr = self.io_slot("!llvm.ptr");
                let len = self.io_slot("i64");
                let status = self.call(
                    "__vero_lines_next",
                    &[cursor, ptr.clone(), len.clone()],
                    "i32",
                );
                let Type::Result { ok, .. } = ty else {
                    unreachable!()
                };
                self.io_outcome(
                    ty,
                    &status,
                    |this| {
                        let len = this.load(&len, "i64");
                        let eof = this.int("i64", -1);
                        let present = this.icmp("ne", &len, &eof);
                        this.choose(
                            &present,
                            &this.ty(ok),
                            |this| {
                                let ptr = this.load(&ptr, "!llvm.ptr");
                                let line = this.view(&ptr, &len);
                                Some(this.sum(ok, VariantId::Some, &[(0, line)]))
                            },
                            |this| Some(this.sum(ok, VariantId::None, &[])),
                        )
                    },
                    |this, err, id| {
                        let tag = |e: IoErrorTag| VariantId::Enum(id, e as usize);
                        let read = this.sum(err, tag(IoErrorTag::Read), &[]);
                        let mut cause = read;
                        for (code, kind) in [
                            (2, IoErrorTag::TooLarge),
                            (3, IoErrorTag::Argument),
                            (4, IoErrorTag::InvalidUtf8),
                        ] {
                            let code = this.int("i32", code);
                            let is_kind = this.icmp("eq", &status, &code);
                            let value = this.sum(err, tag(kind), &[]);
                            cause = this.select(&is_kind, &value, &cause);
                        }
                        cause
                    },
                )
            }
            IoOp::DropLines => {
                let cursor = self.expr(receiver())?;
                Some(self.call("__vero_lines_drop", &[cursor], UNIT))
            }
        }
    }

    pub(super) fn io_slot(&mut self, ir: &str) -> Value {
        // Runtime out-parameters are passed as Rust mutable references.
        let zero = self.zero(ir);
        self.spill(&zero)
    }

    pub(super) fn io_result(
        &mut self,
        ty: &Type,
        status: &Value,
        error: IoErrorTag,
        success: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        self.io_outcome(ty, status, success, |this, err, id| {
            let cause = this.sum(err, VariantId::Enum(id, error as usize), &[]);
            if matches!(error, IoErrorTag::Open) {
                let bad_path_status = this.int("i32", 2);
                let invalid = this.icmp("eq", status, &bad_path_status);
                let bad_path = this.sum(
                    err,
                    VariantId::Enum(id, IoErrorTag::InvalidPath as usize),
                    &[],
                );
                this.select(&invalid, &bad_path, &cause)
            } else {
                cause
            }
        })
    }

    pub(super) fn io_outcome(
        &mut self,
        ty: &Type,
        status: &Value,
        success: impl FnOnce(&mut Self) -> Option<Value>,
        error: impl FnOnce(&mut Self, &Type, crate::checked::EnumId) -> Value,
    ) -> Option<Value> {
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        let Type::Enum(id, _) = **err else {
            unreachable!()
        };
        let zero = self.int("i32", 0);
        let ok = self.icmp("eq", status, &zero);
        self.choose(
            &ok,
            &self.ty(ty),
            |this| {
                let payload = success(this);
                Some(match payload {
                    Some(value) => this.sum(ty, VariantId::Ok, &[(0, value)]),
                    None => this.sum(ty, VariantId::Ok, &[]),
                })
            },
            |this| {
                let cause = error(this, err, id);
                Some(this.sum(ty, VariantId::Err, &[(0, cause)]))
            },
        )
    }
}
