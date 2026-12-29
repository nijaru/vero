use super::runtime::*;
use super::*;
use crate::checked::gpu::Admission;
pub(super) fn arg_ty() -> LlvmType {
    LlvmType::Struct(vec![LlvmType::Ptr, LlvmType::Ptr, LlvmType::I64])
}
impl FnEmitter<'_, '_> {
    pub(super) fn emit_gpu_op(
        &mut self,
        cur: &mut usize,
        op: GpuOp,
        args: &[crate::mir::CallArg],
        ty: &Type,
        registrar: Option<LocalId>,
    ) -> Result<Option<Value>> {
        let values = self.operands(*cur, args);
        let registrar = match registrar.map(|r| &self.local_slots[r.index()]) {
            Some(LocalStorage::Slot(p)) => Some(p.clone()),
            None => None,
            _ => return Err(Diagnostic::invalid("V0901", "missing GPU registrar")),
        };
        let mut h = Host {
            module: self.module,
            f: &mut self.func,
            bb: *cur,
            error: None,
        };
        let out = h.gpu_operation(op, &values, ty, registrar);
        *cur = h.bb;
        if let Some(e) = h.error {
            return Err(e);
        }
        Ok(out)
    }
}
impl Host<'_, '_> {
    fn gpu_operation(
        &mut self,
        op: GpuOp,
        v: &[Value],
        ty: &Type,
        registrar: Option<Value>,
    ) -> Option<Value> {
        match op {
            GpuOp::Linear | GpuOp::Tiled => {
                let out = self.zero(&self.ty(ty));
                let groups = if op == GpuOp::Linear {
                    let shape = self.zero(&LlvmType::Struct(vec![LlvmType::I64; 2]));
                    let one = self.int(&LlvmType::I64, 1);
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
            GpuOp::Len => Some(self.extract(&v[0], 1, &LlvmType::I64)),
            GpuOp::Wait => {
                let handle = self.extract(&v[0], 0, PTR);
                let status = self.call("__vero_gpu_wait", &[handle], &LlvmType::I32);
                self.gpu_result(ty, status, None)
            }
            GpuOp::Open => {
                let status = self.slot(&LlvmType::I32);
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
                let len_size = layout_of(self.module.program, elem).size;
                let device = self.extract(&v[0], 0, PTR);
                let stride = self.int(&LlvmType::I64, len_size);
                let (ptr, len, mode) = match op {
                    GpuOp::Upload => {
                        let (ptr, len) = self.view_parts(&v[1]);
                        (ptr, len, 1)
                    }
                    GpuOp::Zeroed => (self.zero(PTR), v[1].clone(), 0),
                    GpuOp::Filled => (self.spill(&v[2]), v[1].clone(), 2),
                    _ => unreachable!(),
                };
                let mode = self.int(&LlvmType::I32, mode);
                let status = self.slot(&LlvmType::I32);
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
                let status = self.slot(&LlvmType::I32);
                let ptr = self.call(
                    "__vero_gpu_download",
                    &[
                        device,
                        src,
                        src_len,
                        dst,
                        dst_len,
                        registrar.unwrap(),
                        status.clone(),
                    ],
                    PTR,
                );
                self.gpu_resource(ty, status, ptr, None)
            }
            GpuOp::Submit(id) => self.gpu_submit(id, v, ty, registrar),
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
        let status = self.load(&status, &LlvmType::I32);
        self.gpu_result(ty, status, Some(resource))
    }

    fn gpu_result(&mut self, ty: &Type, status: Value, value: Option<Value>) -> Option<Value> {
        let Type::Result { err, .. } = ty else {
            unreachable!()
        };
        let ok = self.int(&LlvmType::I32, -1);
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

    fn gpu_submit(
        &mut self,
        id: FnId,
        v: &[Value],
        ty: &Type,
        registrar: Option<Value>,
    ) -> Option<Value> {
        let p = self.module.program;
        let kernel = &p.gpu.kernels[&id];
        let dialect = crate::backend::shader::Dialect::for_target(&self.module.llvm.triple)
            .expect("native GPU target triple");
        let source = crate::backend::shader::source(p, self.module.mir, id, dialect);
        let spirv = crate::backend::spirv::kernel(p, self.module.mir, id);
        let artifacts = match (source, spirv) {
            (Err(error), Err(_)) => {
                self.error.get_or_insert(error);
                return Some(self.zero(&self.ty(ty)));
            }
            (source, spirv) => self.gpu_artifacts(source.ok(), spirv.ok()),
        };
        let mut code = Vec::new();
        encode(
            kernel.requires.as_ref().unwrap_or(&Admission::Bool(true)),
            &mut code,
        );
        let (admission, admission_len) = self.module.llvm.intern_bytes(&code);
        let device = self.extract(&v[0], 0, PTR);
        let groups = self.extract(&v[1], 0, &LlvmType::Struct(vec![LlvmType::I64; 2]));
        let gx = self.extract(&groups, 0, &LlvmType::I64);
        let gy = self.extract(&groups, 1, &LlvmType::I64);
        let [rows, cols] = kernel
            .shape
            .each_ref()
            .map(|d| d.as_const_integer().expect("specialized GPU shape"));
        let rows = self.int(&LlvmType::I64, rows);
        let cols = self.int(&LlvmType::I64, cols);
        let count = buffer::int((v.len() - 2) as u64);
        let slots = self.slot(&LlvmType::Array(
            (v.len() - 2).max(1) as u64,
            Box::new(arg_ty()),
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
                    self.int(&LlvmType::I64, layout_of(p, &param.ty).size),
                )
            };
            let val = self.zero(&arg_ty());
            let val = self.insert(&val, 0, &owner);
            let val = self.insert(&val, 1, &address);
            let val = self.insert(&val, 2, &length);
            let slot = self.element_ptr(&slots, &arg_ty(), &buffer::int(i as u64));
            self.store(&slot, &val);
        }
        let flags = kernel
            .partitioned
            .iter()
            .filter(|i| **i <= 64)
            .fold(0u64, |flags, i| flags | (1u64 << (i - 1)));
        let flags = self.int(&LlvmType::I64, flags);
        let strict = self.int(
            &LlvmType::I32,
            if kernel.strict_f32 {
                crate::backend::gpu_abi::STRICT_F32
            } else {
                0
            },
        );
        let status = self.slot(&LlvmType::I32);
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
                registrar.unwrap(),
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
        let source = source.map(|s| self.module.llvm.intern_bytes(s.as_bytes()));
        let spirv = spirv.map(|w| {
            self.module
                .llvm
                .intern_bytes(&crate::backend::spirv::bytes(w))
        });
        let mut descriptor = self.zero(&LlvmType::Struct(vec![
            LlvmType::Ptr,
            LlvmType::I64,
            LlvmType::Ptr,
            LlvmType::I64,
        ]));
        for (i, artifact) in [source, spirv].into_iter().enumerate() {
            if let Some((ptr, len)) = artifact {
                descriptor = self.insert(&descriptor, i * 2, &ptr);
                descriptor = self.insert(&descriptor, i * 2 + 1, &len);
            }
        }
        self.spill(&descriptor)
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
