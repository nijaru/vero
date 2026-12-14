//! Lower checked std.net primitives to the hosted socket ABI.

use super::{Function, Type, UNIT, Value, VariantId};
use crate::checked::{CheckedArgument, IoErrorTag, NetOp};

pub(super) const DECLARATIONS: &str = r#"  llvm.func @__vero_net_parse(!llvm.ptr, i64, !llvm.ptr) -> i32
  llvm.func @__vero_net_format(!llvm.ptr, !llvm.ptr, i64) -> i64
  llvm.func @__vero_net_bind(!llvm.ptr, i1, !llvm.ptr) -> i32
  llvm.func @__vero_net_connect(!llvm.ptr, !llvm.ptr) -> i32
  llvm.func @__vero_net_addr(i32, i1, !llvm.ptr) -> i32
  llvm.func @__vero_net_accept(i32, !llvm.ptr, !llvm.ptr) -> i32
  llvm.func @__vero_net_read(i32, !llvm.ptr, i64, !llvm.ptr) -> i32
  llvm.func @__vero_net_write(i32, !llvm.ptr, i64, i1, !llvm.ptr) -> i32
  llvm.func @__vero_net_send_to(i32, !llvm.ptr, i64, !llvm.ptr, !llvm.ptr) -> i32
  llvm.func @__vero_net_recv_from(i32, !llvm.ptr, i64, !llvm.ptr, !llvm.ptr) -> i32
  llvm.func @__vero_net_close(!llvm.ptr) -> i32
"#;

impl<'p> Function<'_, 'p> {
    pub(super) fn net_operation(
        &mut self,
        op: NetOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        use NetOp::*;
        let receiver = &args[0].value;
        if !matches!(op, V4 | Port | Flush) {
            self.module.net_runtime = true;
        }
        let payload = || match ty {
            Type::Result { ok, .. } => &**ok,
            _ => unreachable!("fallible socket primitive"),
        };
        match op {
            V4 => {
                let mut ip = self.int("i64", 0);
                for (index, arg) in args[..4].iter().enumerate() {
                    let byte = self.expr(&arg.value)?;
                    let byte = self.cast("zext", &byte, "i64");
                    let shift = self.int("i64", (3 - index as i64) * 8);
                    let byte = self.value(
                        "i64",
                        format_args!("arith.shli {}, {} : i64", byte.name, shift.name),
                    );
                    ip = self.value(
                        "i64",
                        format_args!("arith.ori {}, {} : i64", ip.name, byte.name),
                    );
                }
                let port = self.expr(&args[4].value)?;
                let port = self.cast("zext", &port, "i64");
                let addr = self.zero(&self.ty(ty));
                let addr = self.insert(&addr, 1, &ip);
                Some(self.insert(&addr, 2, &port))
            }
            Port => {
                let addr = self.expr(receiver)?;
                let meta = self.extract(&addr, 2, "i64");
                Some(self.cast("trunc", &meta, "i16"))
            }
            Parse => {
                let text = self.expr(receiver)?;
                let (ptr, len) = self.view_parts(&text);
                let ir = self.ty(payload());
                let out = self.io_slot(&ir);
                let status = self.call("__vero_net_parse", &[ptr, len, out.clone()], "i32");
                self.net_result(ty, &status, IoErrorTag::Argument, |this| {
                    Some(this.load(&out, &ir))
                })
            }
            Format => {
                let addr = self.address(receiver)?;
                let buf = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&buf);
                Some(self.call("__vero_net_format", &[addr, ptr, len], "i64"))
            }
            Bind { .. } | Connect => {
                let addr = self.address(receiver)?;
                let out = self.io_slot("i32");
                let status = if let Bind { tcp } = op {
                    let tcp = self.int("i1", i32::from(tcp));
                    self.call("__vero_net_bind", &[addr, tcp, out.clone()], "i32")
                } else {
                    self.call("__vero_net_connect", &[addr, out.clone()], "i32")
                };
                self.net_result(ty, &status, IoErrorTag::Open, |this| {
                    let fd = this.load(&out, "i32");
                    Some(this.net_product(payload(), &[fd]))
                })
            }
            Addr { peer } => {
                let resource = self.expr(receiver)?;
                let fd = self.extract(&resource, 0, "i32");
                let peer = self.int("i1", i32::from(peer));
                let ir = self.ty(payload());
                let out = self.io_slot(&ir);
                let status = self.call("__vero_net_addr", &[fd, peer, out.clone()], "i32");
                self.net_result(ty, &status, IoErrorTag::Read, |this| {
                    Some(this.load(&out, &ir))
                })
            }
            Accept => {
                let listener = self.expr(receiver)?;
                let fd = self.extract(&listener, 0, "i32");
                let Type::Tuple(fields) = payload() else {
                    unreachable!()
                };
                let addr_ir = self.ty(&fields[1]);
                let addr = self.io_slot(&addr_ir);
                let out = self.io_slot("i32");
                let status =
                    self.call("__vero_net_accept", &[fd, out.clone(), addr.clone()], "i32");
                self.net_result(ty, &status, IoErrorTag::Open, |this| {
                    let fd = this.load(&out, "i32");
                    let stream = this.net_product(&fields[0], &[fd]);
                    let addr = this.load(&addr, &addr_ir);
                    Some(this.net_product(payload(), &[stream, addr]))
                })
            }
            ReadInto | WriteAll | WriteSome | SendTo | RecvFrom => {
                let resource = self.expr(receiver)?;
                let fd = self.extract(&resource, 0, "i32");
                let data = self.expr(&args[1].value)?;
                let (ptr, len) = self.view_parts(&data);
                let count = self.io_slot("i64");
                let mut operands = vec![fd, ptr, len];
                let (runtime, error) = match op {
                    ReadInto => ("__vero_net_read", IoErrorTag::Read),
                    WriteAll | WriteSome => {
                        operands.push(self.int("i1", i32::from(op == WriteAll)));
                        ("__vero_net_write", IoErrorTag::Write)
                    }
                    SendTo => {
                        operands.push(self.address(&args[2].value)?);
                        ("__vero_net_send_to", IoErrorTag::Write)
                    }
                    RecvFrom => ("__vero_net_recv_from", IoErrorTag::Read),
                    _ => unreachable!(),
                };
                operands.push(count.clone());
                let addr = if op == RecvFrom {
                    let Type::Tuple(fields) = payload() else {
                        unreachable!()
                    };
                    let ir = self.ty(&fields[1]);
                    let slot = self.io_slot(&ir);
                    operands.push(slot.clone());
                    Some((slot, ir))
                } else {
                    None
                };
                let status = self.call(runtime, &operands, "i32");
                if op == WriteSome {
                    let Type::Tuple(fields) = ty else {
                        unreachable!()
                    };
                    let result = self.net_result(&fields[1], &status, error, |_| None)?;
                    let count = self.load(&count, "i64");
                    Some(self.net_product(ty, &[count, result]))
                } else {
                    self.net_result(ty, &status, error, |this| {
                        if op == WriteAll {
                            return None;
                        }
                        let count = this.load(&count, "i64");
                        if let Some((slot, ir)) = addr {
                            let addr = this.load(&slot, &ir);
                            Some(this.net_product(payload(), &[count, addr]))
                        } else {
                            Some(count)
                        }
                    })
                }
            }
            Flush => {
                // TCP has no Vero-side buffer; write success was OS acceptance.
                let resource = self.expr(receiver)?;
                let fd = self.extract(&resource, 0, "i32");
                let zero = self.int("i32", 0);
                let closed = self.icmp("slt", &fd, &zero);
                let status = self.cast("zext", &closed, "i32");
                self.net_result(ty, &status, IoErrorTag::Write, |_| None)
            }
            Close | Drop => {
                let resource = self.address(receiver)?;
                let fd = self.gep(&resource, &self.ty(&receiver.ty), "0, 0", "");
                let status = self.call("__vero_net_close", &[fd], "i32");
                if op == Drop {
                    Some(self.zero(UNIT))
                } else {
                    self.net_result(ty, &status, IoErrorTag::Close, |_| None)
                }
            }
        }
    }

    fn net_product(&mut self, ty: &Type, fields: &[Value]) -> Value {
        let zero = self.zero(&self.ty(ty));
        fields
            .iter()
            .enumerate()
            .fold(zero, |value, (i, field)| self.insert(&value, i, field))
    }

    fn net_result(
        &mut self,
        ty: &Type,
        status: &Value,
        fallback: IoErrorTag,
        success: impl FnOnce(&mut Self) -> Option<Value>,
    ) -> Option<Value> {
        self.io_outcome(ty, status, success, |this, err, id| {
            let cancel_status = this.int("i32", 2);
            let cancelled = this.icmp("eq", status, &cancel_status);
            let cancel = this.sum(
                err,
                VariantId::Enum(id, IoErrorTag::Cancelled as usize),
                &[],
            );
            let fallback = this.sum(err, VariantId::Enum(id, fallback as usize), &[]);
            let generic = this.select(&cancelled, &cancel, &fallback);
            // Status 1 is the operation fallback, 2 is cancellation. More
            // specific OS errors use the hosted tag-plus-one ABI.
            let detailed = this.icmp("ugt", status, &cancel_status);
            let one = this.int("i32", 1);
            let tag = this.op("sub", status, &one);
            let cause = this.insert(&fallback, 0, &tag);
            this.select(&detailed, &cause, &generic)
        })
    }
}
