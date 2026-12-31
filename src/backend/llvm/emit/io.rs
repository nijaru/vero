use super::runtime::*;
use super::*;
use crate::checked::{IoErrorTag, IoOp};
impl Host<'_, '_> {
    fn line_limit(&mut self, arg: &Operand) -> Option<Value> {
        let value = self.expr(arg)?;
        let present = self.tag_is(&value, VariantId::Some);
        // No record can exceed the largest representable byte count.
        self.choose(
            &present,
            &LlvmType::I64,
            |this| Some(this.payload(&value, &arg.ty, VariantId::Some)),
            |this| Some(this.int(&LlvmType::I64, -1)),
        )
    }

    pub(super) fn io_operation(&mut self, op: IoOp, args: &[Argument], ty: &Type) -> Option<Value> {
        let receiver = || &args[0].value;
        match op {
            IoOp::StandardStream => Some(self.zero(&self.ty(ty))),
            IoOp::StdinRead => {
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let out = self.io_slot(&LlvmType::I64);
                let status = self.call(
                    "__vero_stdin_read",
                    &[ptr, len, out.clone()],
                    &LlvmType::I32,
                );
                self.io_result(ty, &status, IoErrorTag::Read, |this| {
                    Some(this.load(&out, &LlvmType::I64))
                })
            }
            IoOp::StdinLines => {
                let limit = self.line_limit(&args[1].value)?;
                let crlf = self.expr(&args[2].value)?;
                let crlf = self.cast("zext", &crlf, &LlvmType::I32);
                Some(self.call("__vero_stdin_lines", &[limit, crlf], PTR))
            }
            IoOp::StandardWrite { stderr } => {
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let fd = self.int(&LlvmType::I32, if stderr { 2 } else { 1 });
                let status = self.call("__vero_standard_write", &[fd, ptr, len], &LlvmType::I32);
                self.io_result(ty, &status, IoErrorTag::Write, |_| None)
            }
            // Like print, standard streams write straight to the descriptor.
            IoOp::StandardFlush => Some(self.sum(ty, VariantId::Ok, &[])),
            IoOp::Open(mode) => {
                let path = self.expr(receiver())?;
                let (ptr, len) = self.view_parts(&path);
                let out = self.io_slot(&LlvmType::I64);
                let mode = self.int(&LlvmType::I32, mode as i32);
                let status = self.call(
                    "__vero_fs_open",
                    &[ptr, len, mode, out.clone()],
                    &LlvmType::I32,
                );
                self.host_outcome(ty, &status, |this| Some(this.load(&out, &LlvmType::I64)))
            }
            IoOp::Read if let Type::Enum(id, _) = args[1].value.ty => {
                // Position reads use SeekFrom; all three cases carry an int.
                let handle = self.expr(receiver())?;
                let pos = &args[1].value;
                let value = self.expr(pos)?;
                let origin = self.extract(&value, 0, &LlvmType::I32);
                let offset = self.payload(&value, &pos.ty, VariantId::Enum(id, 0));
                let out = self.io_slot(&LlvmType::I64);
                let status = self.call(
                    "__vero_file_seek",
                    &[handle, origin, offset, out.clone()],
                    &LlvmType::I32,
                );
                self.host_outcome(ty, &status, |this| Some(this.load(&out, &LlvmType::I64)))
            }
            IoOp::Read => {
                let handle = self.expr(receiver())?;
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let out = self.io_slot(&LlvmType::I64);
                let status = self.call(
                    "__vero_file_read",
                    &[handle, ptr, len, out.clone()],
                    &LlvmType::I32,
                );
                self.io_result(ty, &status, IoErrorTag::Read, |this| {
                    Some(this.load(&out, &LlvmType::I64))
                })
            }
            IoOp::Write => {
                let handle = self.expr(receiver())?;
                let buffer = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buffer);
                let status = self.call("__vero_file_write", &[handle, ptr, len], &LlvmType::I32);
                self.io_result(ty, &status, IoErrorTag::Write, |_| None)
            }
            IoOp::Flush | IoOp::SyncAll => {
                let (symbol, error) = if op == IoOp::Flush {
                    ("__vero_file_flush", IoErrorTag::Write)
                } else {
                    ("__vero_file_sync_all", IoErrorTag::Sync)
                };
                let handle = self.expr(receiver())?;
                let status = self.call(symbol, &[handle], &LlvmType::I32);
                self.io_result(ty, &status, error, |_| None)
            }
            IoOp::Close => {
                let slot = self.address(receiver())?;
                let status = self.call("__vero_file_close", &[slot], &LlvmType::I32);
                self.io_result(ty, &status, IoErrorTag::Close, |_| None)
            }
            IoOp::DropFile => {
                let slot = self.address(receiver())?;
                Some(self.call("__vero_file_drop", &[slot], UNIT))
            }
            IoOp::Lines => {
                let handle = self.expr(receiver())?;
                let limit = self.line_limit(&args[1].value)?;
                let crlf = self.expr(&args[2].value)?;
                let crlf = self.cast("zext", &crlf, &LlvmType::I32);
                Some(self.call("__vero_file_lines", &[handle, limit, crlf], PTR))
            }
            IoOp::NextLine => {
                let cursor = self.expr(receiver())?;
                let ptr = self.io_slot(PTR);
                let len = self.io_slot(&LlvmType::I64);
                let status = self.call(
                    "__vero_lines_next",
                    &[cursor, ptr.clone(), len.clone()],
                    &LlvmType::I32,
                );
                let Type::Result { ok, .. } = ty else {
                    unreachable!()
                };
                self.io_outcome(
                    ty,
                    &status,
                    |this| {
                        let len = this.load(&len, &LlvmType::I64);
                        let eof = this.int(&LlvmType::I64, -1);
                        let present = this.icmp("ne", &len, &eof);
                        this.choose(
                            &present,
                            &this.ty(ok),
                            |this| {
                                let ptr = this.load(&ptr, PTR);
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
                            (3, IoErrorTag::InvalidUtf8),
                            (4, IoErrorTag::Cancelled),
                        ] {
                            let code = this.int(&LlvmType::I32, code);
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

    pub(super) fn io_slot(&mut self, ir: &LlvmType) -> Value {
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
            let default = this.sum(err, VariantId::Enum(id, error as usize), &[]);
            let cancelled_code = this.int(&LlvmType::I32, IoErrorTag::Cancelled as i32 + 1);
            let is_cancelled = this.icmp("eq", status, &cancelled_code);
            let cancelled = this.sum(
                err,
                VariantId::Enum(id, IoErrorTag::Cancelled as usize),
                &[],
            );
            this.select(&is_cancelled, &cancelled, &default)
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
        let zero = self.int(&LlvmType::I32, 0);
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
