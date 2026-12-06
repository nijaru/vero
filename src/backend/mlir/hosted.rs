//! Lower checked hosted primitives to the native runtime ABI.

use super::{Function, Span, Type, UNIT, Value, VariantId, layout};
use crate::checked::{CheckedArgument, FsChange, FsProbe, HostedOp};

const PTR: &str = "!llvm.ptr";

pub(super) const DECLARATIONS: &str = r#"  llvm.func @__vero_fs_write(!llvm.ptr, i64, !llvm.ptr, i64) -> i32
  llvm.func @__vero_fs_exists(!llvm.ptr, i64) -> i1
  llvm.func @__vero_fs_is_file(!llvm.ptr, i64) -> i1
  llvm.func @__vero_fs_is_dir(!llvm.ptr, i64) -> i1
  llvm.func @__vero_fs_create_dir(!llvm.ptr, i64) -> i32
  llvm.func @__vero_fs_create_dir_all(!llvm.ptr, i64) -> i32
  llvm.func @__vero_fs_remove_file(!llvm.ptr, i64) -> i32
  llvm.func @__vero_fs_remove_dir(!llvm.ptr, i64) -> i32
  llvm.func @__vero_fs_rename(!llvm.ptr, i64, !llvm.ptr, i64) -> i32
  llvm.func @__vero_fs_read_dir(!llvm.ptr, i64, i64, !llvm.ptr) -> i32
  llvm.func @__vero_fs_file_size(!llvm.ptr, i64, !llvm.ptr) -> i32
  llvm.func @__vero_path_join(!llvm.ptr, i64, !llvm.ptr, i64) -> !llvm.ptr
  llvm.func @__vero_path_component(!llvm.ptr, i64, i32, !llvm.ptr) -> i1
  llvm.func @__vero_path_is_absolute(!llvm.ptr, i64) -> i1
  llvm.func @__vero_env_get_var(!llvm.ptr, i64) -> !llvm.ptr
  llvm.func @__vero_env_current_dir(!llvm.ptr) -> i32
  llvm.func @__vero_env_temp_dir() -> !llvm.ptr
  llvm.func @__vero_command_new(!llvm.ptr, i64) -> !llvm.ptr
  llvm.func @__vero_command_arg(!llvm.ptr, !llvm.ptr, i64)
  llvm.func @__vero_command_output(!llvm.ptr, i64, i64, !llvm.ptr) -> i32
  llvm.func @__vero_command_drop(!llvm.ptr)
  llvm.func @__vero_process_exit(i32)
"#;

impl<'p> Function<'_, 'p> {
    pub(super) fn host_operation(
        &mut self,
        op: HostedOp,
        args: &'p [CheckedArgument],
        ty: &Type,
        span: Span,
    ) -> Option<Value> {
        use HostedOp::*;
        self.module.host_runtime = true;
        match op {
            PathJoin | TempDir => {
                let text = if matches!(op, PathJoin) {
                    let [a, n] = self.host_view_arg(args, 0)?;
                    let [b, m] = self.host_view_arg(args, 1)?;
                    self.call("__vero_path_join", &[a, n, b, m], PTR)
                } else {
                    self.call("__vero_env_temp_dir", &[], PTR)
                };
                let null = self.zero(PTR);
                let ok = self.icmp("ne", &text, &null);
                self.require(&ok, span, "text allocation refused");
                Some(text)
            }
            WriteFile | Change(_) => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let mut operands = vec![p, n];
                if matches!(op, WriteFile | Change(FsChange::Rename)) {
                    operands.extend(self.host_view_arg(args, 1)?);
                }
                let symbol = match op {
                    WriteFile => "__vero_fs_write",
                    Change(FsChange::CreateDir) => "__vero_fs_create_dir",
                    Change(FsChange::CreateDirAll) => "__vero_fs_create_dir_all",
                    Change(FsChange::RemoveFile) => "__vero_fs_remove_file",
                    Change(FsChange::RemoveDir) => "__vero_fs_remove_dir",
                    Change(FsChange::Rename) => "__vero_fs_rename",
                    _ => unreachable!(),
                };
                let status = self.call(symbol, &operands, "i32");
                self.host_outcome(ty, &status, |_| None)
            }
            Probe(_) | PathIsAbsolute => {
                let symbol = match op {
                    Probe(FsProbe::Exists) => "__vero_fs_exists",
                    Probe(FsProbe::IsFile) => "__vero_fs_is_file",
                    Probe(FsProbe::IsDir) => "__vero_fs_is_dir",
                    PathIsAbsolute => "__vero_path_is_absolute",
                    _ => unreachable!(),
                };
                let args = self.host_view_arg(args, 0)?;
                Some(self.call(symbol, &args, "i1"))
            }
            ReadDir | FileSize | CurrentDir | CommandOutput => {
                let (symbol, mut operands) = match op {
                    ReadDir => {
                        let [p, n] = self.host_view_arg(args, 0)?;
                        let max_entries = self.expr(&args[1].value)?;
                        ("__vero_fs_read_dir", vec![p, n, max_entries])
                    }
                    FileSize => ("__vero_fs_file_size", self.host_view_arg(args, 0)?.into()),
                    CurrentDir => ("__vero_env_current_dir", vec![]),
                    CommandOutput => {
                        let command = self.expr(&args[0].value)?;
                        let handle = self.extract(&command, 0, PTR);
                        let max_bytes = self.expr(&args[1].value)?;
                        let timeout_ms = self.expr(&args[2].value)?;
                        ("__vero_command_output", vec![handle, max_bytes, timeout_ms])
                    }
                    _ => unreachable!(),
                };
                let Type::Result { ok, .. } = ty else {
                    unreachable!("fallible hosted primitive")
                };
                let ir = self.ty(ok);
                let out = self.io_slot(&ir);
                operands.push(out.clone());
                let status = self.call(symbol, &operands, "i32");
                self.host_outcome(ty, &status, |this| Some(this.load(&out, &ir)))
            }
            PathComponent(part) => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let part = self.int("i32", part as i32);
                let out = self.io_slot(layout::VIEW);
                let found = self.call("__vero_path_component", &[p, n, part, out.clone()], "i1");
                self.choose(
                    &found,
                    &self.ty(ty),
                    |this| {
                        let view = this.load(&out, layout::VIEW);
                        Some(this.sum(ty, VariantId::Some, &[(0, view)]))
                    },
                    |this| Some(this.sum(ty, VariantId::None, &[])),
                )
            }
            EnvGetVar => {
                let args = self.host_view_arg(args, 0)?;
                let text = self.call("__vero_env_get_var", &args, PTR);
                let null = self.zero(PTR);
                let found = self.icmp("ne", &text, &null);
                self.choose(
                    &found,
                    &self.ty(ty),
                    |this| Some(this.sum(ty, VariantId::Some, &[(0, text)])),
                    |this| Some(this.sum(ty, VariantId::None, &[])),
                )
            }
            CommandNew => {
                let args = self.host_view_arg(args, 0)?;
                let handle = self.call("__vero_command_new", &args, PTR);
                let wrapper = self.zero(&self.ty(ty));
                Some(self.insert(&wrapper, 0, &handle))
            }
            CommandArg | CommandDrop => {
                let wrapper = self.expr(&args[0].value)?;
                let handle = self.extract(&wrapper, 0, PTR);
                if matches!(op, CommandArg) {
                    let [p, n] = self.host_view_arg(args, 1)?;
                    Some(self.call("__vero_command_arg", &[handle, p, n], UNIT))
                } else {
                    Some(self.call("__vero_command_drop", &[handle], UNIT))
                }
            }
            ProcessSuccess => {
                let output = self.expr(&args[0].value)?;
                let status = self.extract(&output, 0, "i32");
                let zero = self.int("i32", 0);
                Some(self.icmp("eq", &status, &zero))
            }
            Exit => {
                let status = self.expr(&args[0].value)?;
                self.call("__vero_process_exit", &[status], UNIT);
                self.unreachable();
                None
            }
        }
    }

    fn host_view_arg(&mut self, args: &'p [CheckedArgument], index: usize) -> Option<[Value; 2]> {
        let arg = self.expr(&args[index].value)?;
        let (ptr, len) = self.view_parts(&arg);
        Some([ptr, len])
    }

    fn host_outcome(
        &mut self,
        ty: &Type,
        status: &Value,
        success: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        self.io_outcome(ty, status, success, |this, err, id| {
            debug_assert_eq!(id, this.module.program.builtins.io_error_enum);
            // Runtime errors are encoded as the unit variant's tag plus one.
            let one = this.int("i32", 1);
            let tag = this.op("sub", status, &one);
            let error = this.zero(&this.ty(err));
            this.insert(&error, 0, &tag)
        })
    }
}
