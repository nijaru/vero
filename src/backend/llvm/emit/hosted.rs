use super::runtime::*;
use super::*;
use crate::checked::{FsChange, FsProbe, HostedOp};
impl Host<'_, '_> {
    pub(super) fn host_operation(
        &mut self,
        op: HostedOp,
        args: &[Argument],
        ty: &Type,
    ) -> Option<Value> {
        use HostedOp::*;
        match op {
            WriteFile => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let [d, dn] = self.host_view_arg(args, 1)?;
                let atomic = self.expr(&args[2].value)?;
                let operands = [p, n, d, dn];
                let status = self.choose(
                    &atomic,
                    &LlvmType::I32,
                    |this| Some(this.call("__vero_fs_write_atomic", &operands, &LlvmType::I32)),
                    |this| Some(this.call("__vero_fs_write", &operands, &LlvmType::I32)),
                )?;
                self.host_outcome(ty, &status, |_| None)
            }
            Change(FsChange::CreateDir) => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let parents = self.expr(&args[1].value)?;
                let operands = [p, n];
                let status = self.choose(
                    &parents,
                    &LlvmType::I32,
                    |this| Some(this.call("__vero_fs_create_dir_all", &operands, &LlvmType::I32)),
                    |this| Some(this.call("__vero_fs_create_dir", &operands, &LlvmType::I32)),
                )?;
                self.host_outcome(ty, &status, |_| None)
            }
            Change(change) => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let mut operands = vec![p, n];
                if matches!(change, FsChange::Rename) {
                    operands.extend(self.host_view_arg(args, 1)?);
                }
                let symbol = match change {
                    FsChange::RemoveFile => "__vero_fs_remove_file",
                    FsChange::RemoveDir => "__vero_fs_remove_dir",
                    FsChange::Rename => "__vero_fs_rename",
                    FsChange::CreateDir => unreachable!(),
                };
                let status = self.call(symbol, &operands, &LlvmType::I32);
                self.host_outcome(ty, &status, |_| None)
            }
            SyncDir => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let status = self.call("__vero_fs_sync_dir", &[p, n], &LlvmType::I32);
                self.host_outcome(ty, &status, |_| None)
            }
            Probe(probe) => {
                let symbol = match probe {
                    FsProbe::Exists => "__vero_fs_exists",
                    FsProbe::IsFile => "__vero_fs_is_file",
                    FsProbe::IsDir => "__vero_fs_is_dir",
                };
                let args = self.host_view_arg(args, 0)?;
                Some(self.call(symbol, &args, &LlvmType::I1))
            }
            ReadFile { .. }
            | ReadDir
            | FileSize
            | Metadata
            | CurrentDir
            | TempDir
            | CommandOutput
            | CommandStreamStart
            | CommandStreamFinish => {
                let (symbol, mut operands) = match op {
                    ReadFile { text } => {
                        let [p, n] = self.host_view_arg(args, 0)?;
                        let max = self.expr(&args[1].value)?;
                        let text = self.int(&LlvmType::I1, i32::from(text));
                        ("__vero_fs_read", vec![p, n, max, text])
                    }
                    ReadDir => {
                        let [p, n] = self.host_view_arg(args, 0)?;
                        let max_entries = self.expr(&args[1].value)?;
                        ("__vero_fs_read_dir", vec![p, n, max_entries])
                    }
                    FileSize => ("__vero_fs_file_size", self.host_view_arg(args, 0)?.into()),
                    Metadata => ("__vero_fs_metadata", self.host_view_arg(args, 0)?.into()),
                    CurrentDir => ("__vero_env_current_dir", vec![]),
                    TempDir => ("__vero_env_temp_dir", vec![]),
                    CommandOutput => {
                        let command = self.expr(&args[0].value)?;
                        let handle = self.extract(&command, 0, PTR);
                        let limit = self.expr(&args[1].value)?;
                        if args.len() == 2 {
                            ("__vero_command_status", vec![handle, limit])
                        } else {
                            let timeout_ms = self.expr(&args[2].value)?;
                            ("__vero_command_output", vec![handle, limit, timeout_ms])
                        }
                    }
                    CommandStreamStart | CommandStreamFinish => {
                        let owner = self.expr(&args[0].value)?;
                        let handle = self.extract(&owner, 0, PTR);
                        if matches!(op, CommandStreamStart) {
                            let timeout_ms = self.expr(&args[1].value)?;
                            ("__vero_command_stream_start", vec![handle, timeout_ms])
                        } else {
                            ("__vero_command_stream_finish", vec![handle])
                        }
                    }
                    _ => unreachable!(),
                };
                let Type::Result { ok, .. } = ty else {
                    unreachable!("fallible hosted primitive")
                };
                let ir = self.ty(ok);
                let out = self.io_slot(&ir);
                operands.push(out.clone());
                let status = self.call(symbol, &operands, &LlvmType::I32);
                self.host_outcome(ty, &status, |this| Some(this.load(&out, &ir)))
            }
            OpenDirEntries | OpenRawDirEntries | CommandNew => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let out = self.io_slot(PTR);
                let mut operands = vec![p, n];
                let symbol = match op {
                    CommandNew => {
                        operands.extend(self.host_view_arg(args, 1)?);
                        "__vero_command_new"
                    }
                    OpenRawDirEntries => "__vero_dir_entries_bytes_open",
                    _ => "__vero_dir_entries_open",
                };
                operands.push(out.clone());
                let status = self.call(symbol, &operands, &LlvmType::I32);
                let Type::Result { ok, .. } = ty else {
                    unreachable!("fallible hosted handle construction")
                };
                self.host_outcome(ty, &status, |this| {
                    let handle = this.load(&out, PTR);
                    let wrapper = this.zero(&this.ty(ok));
                    Some(this.insert(&wrapper, 0, &handle))
                })
            }
            NextDirEntry | NextDirEntryWithKind => {
                let cursor = self.expr(&args[0].value)?;
                let handle = self.extract(&cursor, 0, PTR);
                let out = self.io_slot(&view_ty());
                let kind = if matches!(op, NextDirEntryWithKind) {
                    self.io_slot(&LlvmType::I32)
                } else {
                    self.zero(PTR)
                };
                let status = self.call(
                    "__vero_dir_entries_next",
                    &[handle, out.clone(), kind.clone()],
                    &LlvmType::I32,
                );
                let Type::Result { ok, .. } = ty else {
                    unreachable!("fallible directory step")
                };
                self.host_outcome(ty, &status, |this| {
                    let name = this.load(&out, &view_ty());
                    let (_, len) = this.view_parts(&name);
                    // An empty name denotes EOF; no directory entry can have one.
                    let zero = this.int(&LlvmType::I64, 0);
                    let present = this.icmp("ne", &len, &zero);
                    this.choose(
                        &present,
                        &this.ty(ok),
                        |this| {
                            let item = if matches!(op, NextDirEntryWithKind) {
                                let Type::Option(pair) = &**ok else {
                                    unreachable!()
                                };
                                let Type::Tuple(fields) = &**pair else {
                                    unreachable!()
                                };
                                let tag = this.load(&kind, &LlvmType::I32);
                                let value = this.zero(&this.ty(&fields[1]));
                                let value = this.insert(&value, 0, &tag);
                                let pair = this.zero(&this.ty(pair));
                                let pair = this.insert(&pair, 0, &name);
                                this.insert(&pair, 1, &value)
                            } else {
                                name
                            };
                            Some(this.sum(ok, VariantId::Some, &[(0, item)]))
                        },
                        |this| Some(this.sum(ok, VariantId::None, &[])),
                    )
                })
            }
            DropDirEntries => {
                let cursor = self.expr(&args[0].value)?;
                let handle = self.extract(&cursor, 0, PTR);
                Some(self.call("__vero_dir_entries_drop", &[handle], UNIT))
            }
            EnvGetVar => {
                let [p, n] = self.host_view_arg(args, 0)?;
                let out = self.io_slot(PTR);
                let status = self.call("__vero_env_get_var", &[p, n, out.clone()], &LlvmType::I32);
                let Type::Result { ok, .. } = ty else {
                    unreachable!("fallible environment lookup")
                };
                self.host_outcome(ty, &status, |this| {
                    let text = this.load(&out, PTR);
                    let null = this.zero(PTR);
                    let found = this.icmp("ne", &text, &null);
                    this.choose(
                        &found,
                        &this.ty(ok),
                        |this| Some(this.sum(ok, VariantId::Some, &[(0, text)])),
                        |this| Some(this.sum(ok, VariantId::None, &[])),
                    )
                })
            }
            CommandArg | CommandDrop | CommandStreamDrop | CommandStreamStop => {
                let wrapper = self.expr(&args[0].value)?;
                let handle = self.extract(&wrapper, 0, PTR);
                match op {
                    CommandArg => {
                        let [p, n] = self.host_view_arg(args, 1)?;
                        let status = match args.get(2) {
                            None => {
                                self.call("__vero_command_stdin", &[handle, p, n], &LlvmType::I32)
                            }
                            Some(arg) if arg.value.ty == Type::Bool => {
                                let cwd = self.expr(&arg.value)?;
                                self.call(
                                    "__vero_command_arg",
                                    &[handle, p, n, cwd],
                                    &LlvmType::I32,
                                )
                            }
                            Some(_) => {
                                let [q, m] = self.host_view_arg(args, 2)?;
                                self.call(
                                    "__vero_command_env",
                                    &[handle, p, n, q, m],
                                    &LlvmType::I32,
                                )
                            }
                        };
                        self.host_outcome(ty, &status, |_| None)
                    }
                    CommandDrop => Some(self.call("__vero_command_drop", &[handle], UNIT)),
                    CommandStreamDrop => {
                        Some(self.call("__vero_command_stream_drop", &[handle], UNIT))
                    }
                    CommandStreamStop => {
                        let status =
                            self.call("__vero_command_stream_stop", &[handle], &LlvmType::I32);
                        self.host_outcome(ty, &status, |_| None)
                    }
                    _ => unreachable!(),
                }
            }
            CommandStreamNext => {
                let owner = self.expr(&args[0].value)?;
                let handle = self.extract(&owner, 0, PTR);
                let channel = self.io_slot(&LlvmType::I32);
                let view = self.io_slot(&view_ty());
                let status = self.call(
                    "__vero_command_stream_next",
                    &[handle, channel.clone(), view.clone()],
                    &LlvmType::I32,
                );
                let Type::Result { ok, .. } = ty else {
                    unreachable!()
                };
                let Type::Option(batch) = &**ok else {
                    unreachable!()
                };
                let Type::Tuple(fields) = &**batch else {
                    unreachable!()
                };
                self.host_outcome(ty, &status, |this| {
                    let tag = this.load(&channel, &LlvmType::I32);
                    let eof = this.int(&LlvmType::I32, -1);
                    let found = this.icmp("ne", &tag, &eof);
                    this.choose(
                        &found,
                        &this.ty(ok),
                        |this| {
                            let channel = this.zero(&this.ty(&fields[0]));
                            let channel = this.insert(&channel, 0, &tag);
                            let view = this.load(&view, &view_ty());
                            let pair = this.zero(&this.ty(batch));
                            let pair = this.insert(&pair, 0, &channel);
                            let pair = this.insert(&pair, 1, &view);
                            Some(this.sum(ok, VariantId::Some, &[(0, pair)]))
                        },
                        |this| Some(this.sum(ok, VariantId::None, &[])),
                    )
                })
            }
            ProcessSuccess => {
                let output = self.expr(&args[0].value)?;
                let status = self.extract(&output, 0, &LlvmType::I32);
                let zero = self.int(&LlvmType::I32, 0);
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

    fn host_view_arg(&mut self, args: &[Argument], index: usize) -> Option<[Value; 2]> {
        let arg = self.expr(&args[index].value)?;
        let (ptr, len) = self.view_parts(&arg);
        Some([ptr, len])
    }

    pub(super) fn host_outcome(
        &mut self,
        ty: &Type,
        status: &Value,
        success: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        self.io_outcome(ty, status, success, |this, err, id| {
            debug_assert_eq!(id, this.module.program.builtins.io_error_enum);
            // Runtime errors are encoded as the unit variant's tag plus one.
            let one = this.int(&LlvmType::I32, 1);
            let tag = this.op("sub", status, &one);
            let error = this.zero(&this.ty(err));
            this.insert(&error, 0, &tag)
        })
    }
}
