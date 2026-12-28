//! Host lowering for GPU descriptors, admission, and completion.
use super::*;
use crate::checked::gpu::{Admission, GpuOp, GpuType};

const PTR: &str = "!llvm.ptr";
pub(super) const ARG: &str = "!llvm.struct<(ptr, ptr, i64)>";
const ARTIFACTS: &str = "!llvm.struct<(ptr, i64, ptr, i64)>";
pub(super) const RUNTIME: &str = r#"  llvm.func @__vero_gpu_open(!llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_gpu_buffer(!llvm.ptr, i64, i64, !llvm.ptr, i32, !llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_gpu_download(!llvm.ptr, !llvm.ptr, i64, !llvm.ptr, i64, !llvm.ptr, !llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_gpu_submit(!llvm.ptr, i64, i64, i64, i64, !llvm.ptr, i64, !llvm.ptr, !llvm.ptr, i64, i64, i32, !llvm.ptr, !llvm.ptr) -> !llvm.ptr
  llvm.func @__vero_gpu_drain(!llvm.ptr, i32)
  llvm.func @__vero_gpu_wait(!llvm.ptr) -> i32
  llvm.func @__vero_gpu_drop(!llvm.ptr, i32)
  llvm.func @__vero_gpu_discover() -> i64
  llvm.func @__vero_gpu_compute(i64, i32, !llvm.ptr, i64, i64, !llvm.ptr, i64, !llvm.ptr, !llvm.ptr, i64, !llvm.ptr, i32) -> i32
"#;

impl<'p> Function<'_, 'p> {
    pub(super) fn gpu_operation(
        &mut self,
        op: GpuOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        self.module.gpu_runtime |= !matches!(op, GpuOp::Linear | GpuOp::Tiled);
        let mut ordered = Vec::with_capacity(args.len());
        for a in args {
            let value = if matches!(a.acquisition, Acquisition::Span | Acquisition::MutSpan) {
                self.sequence(&a.value)?
            } else if self
                .module
                .program
                .gpu
                .kind(&a.value.ty)
                .is_some_and(GpuType::owns_resource)
                && a.acquisition != Acquisition::Move
            {
                let ptr = self.address(&a.value)?;
                self.load(&ptr, &self.ty(&a.value.ty))
            } else {
                self.expr(&a.value)?
            };
            ordered.push((a.parameter, value));
        }
        ordered.sort_by_key(|(p, _)| *p);
        let v: Vec<_> = ordered.into_iter().map(|(_, v)| v).collect();
        match op {
            GpuOp::Linear | GpuOp::Tiled => {
                let out = self.zero(&self.ty(ty));
                let groups = if op == GpuOp::Linear {
                    let shape = self.zero("!llvm.struct<(i64, i64)>");
                    let one = self.int("i64", 1);
                    let shape = self.insert(&shape, 0, &v[0]);
                    self.insert(&shape, 1, &one)
                } else {
                    v[0].clone()
                };
                Some(self.insert(&out, 0, &groups))
            }
            GpuOp::Span | GpuOp::SpanMut | GpuOp::AsSpan => {
                let (ptr, len) = self.view_parts(&v[0]);
                let out = self.zero(&self.ty(ty));
                let out = self.insert(&out, 0, &ptr);
                Some(self.insert(&out, 1, &len))
            }
            GpuOp::Len => Some(self.extract(&v[0], 1, "i64")),
            GpuOp::Wait => {
                let handle = self.extract(&v[0], 0, PTR);
                let status = self.call("__vero_gpu_wait", &[handle], "i32");
                self.gpu_result(ty, status, None)
            }
            GpuOp::Open => {
                let status = self.slot("i32");
                let ptr = self.call("__vero_gpu_open", std::slice::from_ref(&status), PTR);
                self.gpu_resource(ty, status, ptr, None)
            }
            GpuOp::Upload | GpuOp::Zeroed | GpuOp::Filled => {
                let Type::Result { ok, .. } = ty else {
                    unreachable!()
                };
                let Some((GpuType::Buffer, [elem])) = self.module.program.gpu.descriptor(ok) else {
                    unreachable!()
                };
                let len_size = layout::of(self.module.program, elem).size;
                let device = self.extract(&v[0], 0, PTR);
                let stride = self.int("i64", len_size);
                let (ptr, len, mode) = match op {
                    GpuOp::Upload => {
                        let (ptr, len) = self.view_parts(&v[1]);
                        (ptr, len, 1)
                    }
                    GpuOp::Zeroed => (self.zero(PTR), v[1].clone(), 0),
                    GpuOp::Filled => (self.spill(&v[2]), v[1].clone(), 2),
                    _ => unreachable!(),
                };
                let mode = self.int("i32", mode);
                let status = self.slot("i32");
                let ptr = self.call(
                    "__vero_gpu_buffer",
                    &[device, len.clone(), stride, ptr, mode, status.clone()],
                    PTR,
                );
                self.gpu_resource(ty, status, ptr, Some(len))
            }
            GpuOp::Download => {
                let device = self.extract(&v[0], 0, PTR);
                let (src, src_len) = self.view_parts(&v[1]);
                let (dst, dst_len) = self.view_parts(&v[2]);
                let status = self.slot("i32");
                let ptr = self.call(
                    "__vero_gpu_download",
                    &[
                        device,
                        src,
                        src_len,
                        dst,
                        dst_len,
                        self.frame.gpu_scopes.last().unwrap().1.clone(),
                        status.clone(),
                    ],
                    PTR,
                );
                self.gpu_resource(ty, status, ptr, None)
            }
            GpuOp::Submit(id) => self.gpu_submit(id, &v, ty),
            _ => unreachable!("device-only operations must not enter the host backend"),
        }
    }

    fn gpu_resource(
        &mut self,
        ty: &Type,
        status: Value,
        ptr: Value,
        len: Option<Value>,
    ) -> Option<Value> {
        let Type::Result { ok, .. } = ty else {
            unreachable!()
        };
        let resource = self.zero(&self.ty(ok));
        let mut resource = self.insert(&resource, 0, &ptr);
        if let Some(len) = len {
            resource = self.insert(&resource, 1, &len);
        }
        let status = self.load(&status, "i32");
        self.gpu_result(ty, status, Some(resource))
    }

    fn gpu_result(&mut self, ty: &Type, status: Value, value: Option<Value>) -> Option<Value> {
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        let ok = self.int("i32", -1);
        let success = self.icmp("eq", &status, &ok);
        let ir = self.ty(ty);
        self.choose(
            &success,
            &ir,
            |this| {
                let payload: Vec<_> = value.into_iter().map(|v| (0, v)).collect();
                Some(this.sum(ty, VariantId::Ok, &payload))
            },
            |this| {
                let error = this.zero(&this.ty(err));
                let error = this.insert(&error, 0, &status);
                Some(this.sum(ty, VariantId::Err, &[(0, error)]))
            },
        )
    }

    fn gpu_submit(&mut self, id: FnId, v: &[Value], ty: &Type) -> Option<Value> {
        let p = self.module.program;
        let kernel = &p.gpu.kernels[&id];
        let dialect = self.module.gpu_dialect.expect("native GPU target triple");
        let source = super::super::shader::source(p, id, dialect);
        let spirv = super::super::spirv::kernel(p, id);
        let artifacts = match (source, spirv) {
            (Err(error), Err(_)) => {
                self.module.lowering_error.get_or_insert(error);
                return Some(self.zero(&self.ty(ty)));
            }
            (source, spirv) => self.gpu_artifacts(source.ok(), spirv.ok()),
        };
        let mut code = Vec::new();
        encode(
            kernel.requires.as_ref().unwrap_or(&Admission::Bool(true)),
            &mut code,
        );
        let (admission, admission_len) = self.bytes(&code);
        let device = self.extract(&v[0], 0, PTR);
        let groups = self.extract(&v[1], 0, "!llvm.struct<(i64, i64)>");
        let gx = self.extract(&groups, 0, "i64");
        let gy = self.extract(&groups, 1, "i64");
        let [rows, cols] = kernel
            .shape
            .each_ref()
            .map(|d| d.as_const_integer().expect("specialized GPU shape"));
        let rows = self.int("i64", rows);
        let cols = self.int("i64", cols);
        let count = self.int("i64", v.len() - 2);
        let slots = self.slot(&format!(
            "!llvm.array<{} x struct<(ptr, ptr, i64)>>",
            (v.len() - 2).max(1)
        ));
        for (i, (v, param)) in v[2..]
            .iter()
            .zip(&p.functions[id.0].params[1..])
            .enumerate()
        {
            let null = self.zero(PTR);
            let (owner, address, length) = if matches!(
                p.gpu.kind(&param.ty),
                Some(GpuType::Span | GpuType::MutSpan)
            ) {
                let (ptr, len) = self.view_parts(v);
                (ptr, null, len)
            } else {
                (
                    null,
                    self.spill(v),
                    self.int("i64", layout::of(p, &param.ty).size),
                )
            };
            let val = self.zero(ARG);
            let val = self.insert(&val, 0, &owner);
            let val = self.insert(&val, 1, &address);
            let val = self.insert(&val, 2, &length);
            let slot = self.gep(&slots, ARG, &i.to_string(), "");
            self.store(&slot, &val);
        }
        let flags = kernel
            .partitioned
            .iter()
            .filter(|i| **i <= 64)
            .fold(0u64, |flags, i| flags | (1u64 << (i - 1)));
        let flags = self.int("i64", flags);
        let strict = self.int(
            "i32",
            if kernel.strict_f32 {
                super::super::gpu_abi::STRICT_F32
            } else {
                0
            },
        );
        let status = self.slot("i32");
        let ptr = self.call(
            "__vero_gpu_submit",
            &[
                device,
                gx,
                gy,
                rows,
                cols,
                slots,
                count,
                artifacts,
                admission,
                admission_len,
                flags,
                strict,
                self.frame.gpu_scopes.last().unwrap().1.clone(),
                status.clone(),
            ],
            PTR,
        );
        self.gpu_resource(ty, status, ptr, None)
    }

    pub(super) fn gpu_artifacts(
        &mut self,
        source: Option<String>,
        spirv: Option<Vec<u32>>,
    ) -> Value {
        let source = source.map(|s| self.bytes(s.as_bytes()));
        let spirv = spirv.map(|w| self.bytes(&super::super::spirv::bytes(w)));
        let mut descriptor = self.zero(ARTIFACTS);
        for (i, artifact) in [source, spirv].into_iter().enumerate() {
            if let Some((ptr, len)) = artifact {
                descriptor = self.insert(&descriptor, i * 2, &ptr);
                descriptor = self.insert(&descriptor, i * 2 + 1, &len);
            }
        }
        self.spill(&descriptor)
    }

    pub(super) fn drop_gpu(&mut self, addr: &Value, kind: GpuType, ty: &Type) {
        self.module.gpu_runtime = true;
        let value = self.load(addr, &self.ty(ty));
        let handle = self.extract(&value, 0, PTR);
        let tag = self.int(
            "i32",
            match kind {
                GpuType::Device => 0,
                GpuType::Buffer => 1,
                GpuType::Completion => 2,
                _ => unreachable!(),
            },
        );
        self.call("__vero_gpu_drop", &[handle, tag], UNIT);
    }
}

fn encode(code: &Admission, out: &mut Vec<u8>) {
    match code {
        Admission::Integer(n) => {
            out.push(0);
            out.extend(n.to_le_bytes());
        }
        Admission::ConstParam(_) => unreachable!("specialized admission constant"),
        Admission::Bool(b) => encode(&Admission::Integer(i64::from(*b)), out),
        Admission::Groups(i) => out.push(1 + *i as u8),
        Admission::Length(i) => {
            out.push(3);
            out.push((*i - 1) as u8);
        }
        Admission::Not(e) => {
            out.push(4);
            encode(e, out);
        }
        Admission::Binary { op, left, right } => {
            out.push(match op {
                BinaryOp::Add => 5,
                BinaryOp::Sub => 6,
                BinaryOp::Mul => 7,
                BinaryOp::Div => 8,
                BinaryOp::Rem => 9,
                BinaryOp::Eq => 10,
                BinaryOp::Ne => 11,
                BinaryOp::Lt => 12,
                BinaryOp::Le => 13,
                BinaryOp::Gt => 14,
                BinaryOp::Ge => 15,
                BinaryOp::And => 16,
                BinaryOp::Or => 17,
                _ => unreachable!(),
            });
            encode(left, out);
            encode(right, out);
        }
    }
}
