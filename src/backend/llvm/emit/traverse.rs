use super::super::layout::indirect_input;
use super::buffer::{Buffer, int};
use super::*;
use crate::checked::ParamIntent;

pub(super) struct Callback {
    target: String,
    environment: Option<(FnId, Type, LlvmVal)>,
    data: Option<LlvmVal>,
    result: LlvmType,
}
impl Callback {
    pub(super) fn call(
        &self,
        module: &ModuleEmitter,
        f: &mut LlvmFunction,
        bb: usize,
        args: &[LlvmVal],
    ) -> LlvmVal {
        let mut operands = if let Some((id, ty, ptr)) = &self.environment {
            module
                .closure_operands(f, bb, ptr, ty, *id)
                .expect("verified closure environment")
        } else {
            self.data.iter().cloned().collect()
        };
        operands.extend_from_slice(args);
        f.call(bb, &self.target, &operands, self.result.clone())
    }
}
impl FnEmitter<'_, '_> {
    pub(super) fn callback(
        &mut self,
        bb: usize,
        direct: Option<FnId>,
        id: Option<ValueId>,
    ) -> Callback {
        if let Some(target) = direct {
            let environment = id.map(|id| {
                let ptr = if let Some((ptr, _)) = self.acquired.get(&id) {
                    ptr.clone()
                } else {
                    self.prepare_arg(bb, id, true)
                };
                (target, self.argument_ty(id).clone(), ptr)
            });
            let result = layout_of(
                self.module.program,
                &self.module.program.functions[target.0].call_type(),
            )
            .ty;
            return Callback {
                target: self.module.symbol(target.0),
                environment,
                data: None,
                result,
            };
        }
        let id = id.unwrap();
        let value = self.operand(bb, id);
        let ty = self.argument_ty(id);
        let result = layout_of(self.module.program, &ty.indirect_signature().result).ty;
        let (data, target) = if ty.is_erased_box() || matches!(ty, Type::ScopedCallback(_)) {
            let (d, p) = erasure::slot(&mut self.func, bb, &value, 1);
            (Some(d), p)
        } else {
            (None, value)
        };
        Callback {
            target: target.repr,
            environment: None,
            data,
            result,
        }
    }
    pub(super) fn chunks(&mut self, bb: usize, id: ValueId, width: u64, ret: &Type) -> LlvmVal {
        let (ptr, len) = self.sequence_parts(bb, id);
        let elem = layout_of(self.module.program, self.argument_ty(id).element().unwrap()).ty;
        let rem = self.func.binop(bb, "urem", &len, &int(width));
        let full = self.func.binop(bb, "sub", &len, &rem);
        let prefix = self.view(bb, &ptr, &full);
        let tail = self.func.gep_elem(bb, &elem, &ptr, &full);
        let tail = self.view(bb, &tail, &rem);
        let Type::Tuple(fields) = ret else {
            unreachable!()
        };
        let wrapper = LlvmVal::zero(layout_of(self.module.program, &fields[0]).ty);
        let wrapper = self.func.insertvalue(bb, &wrapper, &prefix, 0);
        let tuple = LlvmVal::zero(layout_of(self.module.program, ret).ty);
        let tuple = self.func.insertvalue(bb, &tuple, &wrapper, 0);
        self.func.insertvalue(bb, &tuple, &tail, 1)
    }
    pub(super) fn traverse(
        &mut self,
        cur: &mut usize,
        args: &[crate::mir::CallArg],
        intent: ParamIntent,
        visit: Option<FnId>,
        width: Option<u64>,
    ) -> Result<Option<LlvmVal>> {
        let id = args[0].value;
        let ty = self.argument_ty(id).clone();
        let taking = intent == ParamIntent::Take;
        let callback = self.callback(*cur, visit, Some(args[1].value));
        let mut buffer = None;
        let (ptr, len, elem) = match (&ty, width) {
            (_, Some(n)) => {
                let wrapper = self.operand(*cur, id);
                let span = field_type(self.module.program, &ty, 0);
                let view = self.func.extractvalue(
                    *cur,
                    &wrapper,
                    0,
                    layout_of(self.module.program, &span).ty,
                );
                let ptr = self.func.extractvalue(*cur, &view, 0, LlvmType::Ptr);
                let len = self.func.extractvalue(*cur, &view, 1, LlvmType::I64);
                let count = self.func.binop(*cur, "udiv", &len, &int(n));
                let elem = span.element().unwrap().clone();
                (
                    ptr,
                    count,
                    if n == 1 {
                        elem
                    } else {
                        Type::Simd(Box::new(elem), Box::new(Type::const_integer(n.into())))
                    },
                )
            }
            (Type::Deque(elem) | Type::List(elem), _) => {
                let v = self.operand(*cur, id);
                let b = Buffer::new(
                    &mut self.func,
                    *cur,
                    &v,
                    layout_of(self.module.program, elem),
                );
                let parts = (b.base.clone(), b.len.clone(), *elem.clone());
                buffer = Some(b);
                parts
            }
            (Type::Text, _) => {
                let text = self.operand(*cur, id);
                let view = layout_of(self.module.program, &Type::Str).ty;
                let slot = self.func.alloca(&view);
                self.runtime_call(
                    *cur,
                    "__vero_text_view",
                    &[text, slot.clone()],
                    LlvmType::Void,
                );
                let v = self.func.load(*cur, &slot, view);
                (
                    self.func.extractvalue(*cur, &v, 0, LlvmType::Ptr),
                    self.func.extractvalue(*cur, &v, 1, LlvmType::I64),
                    Type::U8,
                )
            }
            (Type::Table(..), _) => {
                let v = self.operand(*cur, id);
                let table =
                    super::table::Table::load(self.module.program, &mut self.func, *cur, &ty, &v);
                table.visit(self.module, &mut self.func, cur, intent, &callback)?;
                return Ok(None);
            }
            (Type::Pool(..), _) => {
                return Err(Diagnostic::invalid(
                    "V0900",
                    "nonlinear traversal requires collection-specific cursor",
                ));
            }
            _ => {
                let (ptr, len) = self.sequence_parts(*cur, id);
                (ptr, len, ty.element().unwrap_or(&Type::U8).clone())
            }
        };
        let glue = if taking {
            self.module.glue(&elem)?
        } else {
            None
        };
        let ir = layout_of(self.module.program, &elem).ty;
        let slot = |f: &mut LlvmFunction, bb: usize, i: &LlvmVal| match &buffer {
            Some(b) => b.slot(f, bb, i),
            None => f.gep_elem(bb, &ir, &ptr, i),
        };
        self.func.counted(cur, &len, |f, bb, i, end| {
            let p = slot(f, *bb, i);
            let item = if indirect_input(intent, &elem) {
                p
            } else {
                f.load(*bb, &p, ir.clone())
            };
            let control = callback.call(self.module, f, *bb, &[item]);
            let tag = f.extractvalue(*bb, &control, 0, LlvmType::I32);
            let stop = f.icmp(*bb, "eq", &tag, &LlvmVal::int(32, 1));
            let next = f.add_fresh_block("advance");
            if let Some(glue) = &glue {
                let mut cleanup = f.add_fresh_block("remaining");
                f.branch_if(*bb, &stop, cleanup, next);
                let last = f.binop(cleanup, "sub", &len, &int(1));
                let remaining = f.binop(cleanup, "sub", &last, i);
                f.counted(&mut cleanup, &remaining, |f, bb, offset, _| {
                    let idx = f.binop(*bb, "sub", &last, offset);
                    let p = slot(f, *bb, &idx);
                    f.call(*bb, &format!("@{glue}"), &[p], LlvmType::Void);
                });
                f.branch(cleanup, end);
            } else {
                f.branch_if(*bb, &stop, end, next);
            }
            *bb = next;
        });
        if taking && let Some(b) = buffer {
            b.free(self.module, &mut self.func, *cur);
        }
        Ok(None)
    }
}
