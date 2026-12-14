use super::*;

impl<'p> Function<'_, 'p> {
    // Passing a read by value changes the ABI, not ownership. Keep an
    // rvalue alive through the full expression, just as address() does.
    pub(super) fn read_operand(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        let value = self.expr(expr)?;
        if drop::owns_value(expr) {
            self.prepare_owner(&value, &expr.ty);
        }
        Some(value)
    }

    pub(super) fn prepare_arguments(
        &mut self,
        params: &[CheckedParam],
        args: &'p [CheckedArgument],
    ) -> Option<(Vec<Value>, Vec<Option<usize>>)> {
        // Checked arguments are in evaluation order and carry their ABI parameter index.
        let mut ordered = Vec::with_capacity(args.len());
        let mut owners = Vec::new();
        for arg in args {
            let value = match (&arg.value.ty, arg.acquisition) {
                (Type::Array { .. } | Type::List(_), Acquisition::Span | Acquisition::MutSpan) => {
                    let view = self.sequence(&arg.value)?;
                    if params[arg.parameter].intent == ParamIntent::Mut {
                        self.spill(&view)
                    } else {
                        view
                    }
                }
                (_, Acquisition::Read | Acquisition::Mut) if indirect(&params[arg.parameter]) => {
                    self.address(&arg.value)?
                }
                (_, Acquisition::Read) => self.read_operand(&arg.value)?,
                _ => self.expr(&arg.value)?,
            };
            if arg.acquisition == Acquisition::Move {
                owners.push(self.prepare_owner(&value, &arg.value.ty));
            }
            ordered.push((arg.parameter, value));
        }
        ordered.sort_unstable_by_key(|(parameter, _)| *parameter);
        Some((
            ordered.into_iter().map(|(_, value)| value).collect(),
            owners,
        ))
    }

    pub(super) fn function_call(
        &mut self,
        id: FnId,
        args: &'p [CheckedArgument],
        expected: &Type,
    ) -> Option<Value> {
        let callee = &self.module.program.functions[id.0];
        if callee.boundary != crate::checked::FunctionBoundary::Safe {
            self.uses_unsafe = true;
        }
        if callee.boundary.abi() == crate::checked::CallableAbi::C {
            return self.c_function_call(id, args);
        }
        let (args, owners) = self.prepare_arguments(&callee.params, args)?;
        for owner in owners {
            self.relinquish(owner);
        }
        let ret = callee.call_type();
        let value = self.call(&format!("vero_fn_{}", id.0), &args, &self.ty(&ret));
        let value = self.call_result(value, &ret)?;
        self.adapt_call_result(value, ret, expected)
    }

    pub(super) fn adapt_call_result(
        &mut self,
        value: Value,
        ret: Type,
        expected: &Type,
    ) -> Option<Value> {
        // A generic caller can still have a Result ABI when its concrete
        // traversal witness is known to be infallible.
        if matches!(expected, Type::Result { ok, err } if **ok == ret && **err == Type::Never) {
            Some(self.sum(expected, VariantId::Ok, &[(0, value)]))
        } else if matches!(&ret, Type::Result { ok, err } if **ok == *expected && **err == Type::Never)
        {
            Some(self.payload(&value, &ret, VariantId::Ok))
        } else {
            Some(value)
        }
    }

    pub(super) fn callable_call(
        &mut self,
        target: &'p CallTarget,
        args: &'p [CheckedArgument],
    ) -> Option<Value> {
        let CallTarget::Callable {
            callee,
            acquisition,
            signature,
            direct,
        } = target
        else {
            unreachable!()
        };
        if signature.abi != crate::checked::CallableAbi::Native {
            self.uses_unsafe = true;
        }
        let ret = &signature.result;
        let value = if let Some(id) = direct {
            let Type::Tuple(fields) = &callee.ty else {
                unreachable!("specialized callable environment")
            };
            let function = &self.module.program.functions[id.0];
            if function.boundary != crate::checked::FunctionBoundary::Safe {
                self.uses_unsafe = true;
            }
            let params = &function.params;
            let consuming = *acquisition == Acquisition::Move;
            let (env, owner) = if consuming {
                let moved = self.expr(callee)?;
                let env = self.spill(&moved);
                let owner = self.own_temporary(&env, &callee.ty);
                (env, owner)
            } else {
                (self.address(callee)?, None)
            };
            let mut operands = self.closure_operands(&env, &callee.ty, *id);
            let (args, owners) = self.prepare_arguments(&params[fields.len()..], args)?;
            operands.extend(args);
            for owner in owners {
                self.relinquish(owner);
            }
            self.relinquish(owner);
            let result = self.call(&format!("vero_fn_{}", id.0), &operands, &self.ty(ret));
            if consuming && *ret != Type::Never {
                // A reusable environment can be passed to a once interface.
                // Its body still borrows the captures; this caller destroys them.
                self.drop_remaining_captures(&env, &callee.ty, *id);
            }
            result
        } else {
            let pointer = self.expr(callee)?;
            if signature.abi == crate::checked::CallableAbi::C {
                return self.c_pointer_call(pointer, signature, args);
            }
            let params: Vec<_> = signature
                .params
                .iter()
                .enumerate()
                .map(|(index, (intent, ty))| CheckedParam {
                    local: crate::checked::LocalId(index),
                    name: String::new(),
                    intent: *intent,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty: ty.clone(),
                    span: callee.span,
                })
                .collect();
            let (operands, owners) = self.prepare_arguments(&params, args)?;
            for owner in owners {
                self.relinquish(owner);
            }
            self.emit_call(&pointer.name, "!llvm.ptr, ", &operands, &self.ty(ret))
        };
        self.call_result(value, ret)
    }

    pub(super) fn call_result(&mut self, value: Value, ret: &Type) -> Option<Value> {
        if *ret == Type::Never {
            self.unreachable();
            None
        } else {
            Some(value)
        }
    }

    pub(super) fn drop_remaining_captures(&mut self, env: &Value, ty: &Type, id: FnId) {
        let Type::Tuple(fields) = ty else {
            unreachable!("specialized callable environment")
        };
        let function = &self.module.program.functions[id.0];
        for i in (0..fields.len()).rev() {
            let param = &function.params[i];
            if param.intent != ParamIntent::Take && !function.once_captures.contains(&param.local) {
                self.drop_field(env, ty, i);
            }
        }
    }

    pub(super) fn closure_operands(&mut self, env: &Value, ty: &Type, id: FnId) -> Vec<Value> {
        let Type::Tuple(fields) = ty else {
            unreachable!("specialized callable environment")
        };
        let params = &self.module.program.functions[id.0].params;
        let mut operands = Vec::new();
        for (i, (field, param)) in fields.iter().zip(params).enumerate() {
            let slot = self.gep(env, &self.ty(ty), &format!("0, {i}"), "");
            let address = if *field == Type::CaptureAddress {
                self.load(&slot, "!llvm.ptr")
            } else {
                slot
            };
            operands.push(if indirect(param) {
                address
            } else {
                self.load(&address, &self.ty(&param.ty))
            });
        }
        operands
    }
}
