//! One environment-free code pointer, with a result-independent native ABI.
//! Scalars retain separate integer/pointer and floating register lanes; aggregates
//! use an ordinary output pointer. Logical result size and uninhabitation cannot
//! change the native result convention or shift the invocation's arguments.
use super::{Emitter, Instance, Module, PTR, Tag, Ty, Value};
use std::fmt::Write;

const RESULT: &str = "!llvm.struct<(i64, f64)>";

enum Scalar {
    Integer(u32),
    Float32,
    Float64,
    Pointer,
}

impl Scalar {
    fn of(ty: &Ty) -> Option<Self> {
        match ty {
            Ty::Bool => Some(Self::Integer(1)),
            Ty::Integer(kind) => Some(Self::Integer(kind.width())),
            Ty::Float(crate::ir::FloatType::F32) => Some(Self::Float32),
            Ty::Float(crate::ir::FloatType::F64) => Some(Self::Float64),
            Ty::Bytes | Ty::TextBacking | Ty::List(_) | Ty::FunctionPointer(_) => {
                Some(Self::Pointer)
            }
            Ty::Reference { .. } if !ty.is_slice_reference() => Some(Self::Pointer),
            _ => None,
        }
    }
}

enum Storage {
    Uninhabited,
    Scalar(Scalar),
    Aggregate(Value),
}

pub(super) struct Output(Storage);

impl<'m, 'p> Emitter<'m, 'p> {
    pub(super) fn pointer_entry(
        module: &'m mut Module<'p>,
        id: usize,
        function: &Instance,
    ) -> String {
        let mut this = Self::new(module, Ty::Unit);
        let mut header = format!("  llvm.func internal @k_fp_{id}(%ctx: {PTR}, %out: {PTR}");
        let mut arguments = vec![("%ctx".into(), PTR.into())];
        for (index, parameter) in function.signature.params.iter().enumerate() {
            let llvm = this.module.llvm(&parameter.ty);
            let name = format!("%arg{index}");
            write!(header, ", {name}: {llvm}").unwrap();
            arguments.push((name, llvm));
        }
        writeln!(header, ") -> {RESULT} {{").unwrap();
        let result = &function.signature.result;
        if this.module.program.inhabited(result) {
            let llvm = this.module.llvm(result);
            let value = this
                .call(&format!("k_fn_{id}"), &arguments, Some(&llvm))
                .unwrap();
            // The source call transfers ownership; the bridge forwards raw bits
            // without acquiring a second owner or installing cleanup flags.
            let bits = if let Some(scalar) = Scalar::of(result) {
                this.pointer_encode(&value, scalar)
            } else {
                this.store_raw("%out", &value, &llvm);
                this.op(format!("llvm.mlir.undef : {RESULT}"))
            };
            this.line(format!("llvm.return {bits} : {RESULT}"));
        } else {
            this.call(&format!("k_fn_{id}"), &arguments, None);
            this.line("llvm.unreachable");
        }
        format!("{header}{}  }}\n", this.code)
    }

    pub(super) fn variant_entry(
        module: &'m mut Module<'p>,
        id: usize,
        tag: Tag,
        ty: &Ty,
    ) -> String {
        let Ty::FunctionPointer(contract) = ty else {
            unreachable!("checked constructor pointer")
        };
        let [payload] = contract.params.as_slice() else {
            unreachable!("unary constructor")
        };
        let result = &contract.result;
        let mut this = Self::new(module, Ty::Unit);
        let llvm = this.module.llvm(payload);
        if this.module.program.inhabited(payload) {
            // The caller has transferred %arg0 and reserved its aggregate
            // result. Store the owner directly; no second cleanup is needed.
            let output = Value {
                ptr: "%out".into(),
                ty: result.clone(),
                storage: super::Storage::Borrowed,
            };
            this.write_variant_header(&output, tag);
            let destination = this.payload(&output, payload);
            this.store_raw(&destination.ptr, "%arg0", &llvm);
            let bits = this.op(format!("llvm.mlir.undef : {RESULT}"));
            this.line(format!("llvm.return {bits} : {RESULT}"));
        } else {
            this.line("llvm.unreachable");
        }
        format!(
            "  llvm.func internal @k_variant_{id}(%ctx: {PTR}, %out: {PTR}, %arg0: {llvm}) -> {RESULT} {{\n{}  }}\n",
            this.code
        )
    }

    pub(super) fn pointer_output(&mut self, ty: &Ty) -> (Output, String) {
        let storage = if !self.module.program.inhabited(ty) {
            Storage::Uninhabited
        } else if let Some(scalar) = Scalar::of(ty) {
            Storage::Scalar(scalar)
        } else {
            Storage::Aggregate(self.slot(ty, true))
        };
        let address = match &storage {
            Storage::Aggregate(value) => value.ptr.clone(),
            _ => self.op(format!("llvm.mlir.zero : {PTR}")),
        };
        (Output(storage), address)
    }

    pub(super) fn pointer_call(
        &mut self,
        target: &str,
        arguments: &[(String, String)],
        ty: &Ty,
        output: Output,
    ) -> Option<Value> {
        let bits = self.call_target(target, arguments, Some(RESULT)).unwrap();
        match output.0 {
            Storage::Uninhabited => {
                self.line("llvm.unreachable");
                None
            }
            Storage::Scalar(scalar) => {
                let value = self.pointer_decode(&bits, scalar);
                Some(self.materialize(ty, &value))
            }
            Storage::Aggregate(value) => {
                // No ownership is published until the call returns normally.
                self.initialized(&value, true);
                Some(value)
            }
        }
    }

    fn pointer_encode(&mut self, value: &str, scalar: Scalar) -> String {
        let (lane, bits) = match scalar {
            Scalar::Integer(64) => (0, value.into()),
            Scalar::Integer(width) => {
                (0, self.op(format!("arith.extui {value} : i{width} to i64")))
            }
            Scalar::Float64 => (1, value.into()),
            Scalar::Float32 => {
                // Preserve the F32 bits, including NaNs, without converting to
                // F64 or crossing through general-purpose registers.
                let vector = self.op("llvm.mlir.undef : vector<2xf32>");
                let zero = self.op("arith.constant 0 : i32");
                let vector = self.op(format!(
                    "llvm.insertelement {value}, {vector}[{zero} : i32] : vector<2xf32>"
                ));
                (
                    1,
                    self.op(format!("llvm.bitcast {vector} : vector<2xf32> to f64")),
                )
            }
            Scalar::Pointer => (0, self.op(format!("llvm.ptrtoint {value} : {PTR} to i64"))),
        };
        let result = self.op(format!("llvm.mlir.undef : {RESULT}"));
        self.op(format!(
            "llvm.insertvalue {bits}, {result}[{lane}] : {RESULT}"
        ))
    }

    fn pointer_decode(&mut self, result: &str, scalar: Scalar) -> String {
        let lane = match scalar {
            Scalar::Float32 | Scalar::Float64 => 1,
            _ => 0,
        };
        let bits = self.op(format!("llvm.extractvalue {result}[{lane}] : {RESULT}"));
        match scalar {
            Scalar::Integer(64) | Scalar::Float64 => bits,
            Scalar::Integer(width) => self.op(format!("arith.trunci {bits} : i64 to i{width}")),
            Scalar::Float32 => {
                let vector = self.op(format!("llvm.bitcast {bits} : f64 to vector<2xf32>"));
                let zero = self.op("arith.constant 0 : i32");
                self.op(format!(
                    "llvm.extractelement {vector}[{zero} : i32] : vector<2xf32>"
                ))
            }
            Scalar::Pointer => self.op(format!("llvm.inttoptr {bits} : i64 to {PTR}")),
        }
    }
}
