use super::*;

impl<'p> Function<'_, 'p> {
    pub(super) fn literal(&mut self, value: &Constant, ty: &Type) -> Value {
        let ir = self.ty(ty);
        match value {
            Constant::Integer(value) => self.int(&ir, value),
            Constant::Bool(value) => self.boolean(*value),
            Constant::Float(value) => {
                let bits = if *ty == Type::F32 {
                    self.int("i32", (*value as f32).to_bits())
                } else {
                    self.int("i64", value.to_bits())
                };
                self.cast("bitcast", &bits, &ir)
            }
            Constant::Str(value) => {
                let (ptr, len) = self.bytes(value.as_bytes());
                self.view(&ptr, &len)
            }
            Constant::Bytes(value) => {
                let (ptr, len) = self.bytes(value);
                self.view(&ptr, &len)
            }
        }
    }

    pub(super) fn repeat_into(
        &mut self,
        dest: &Value,
        item: &'p CheckedExpr,
        len: u64,
    ) -> Option<()> {
        let value = self.expr(item)?;
        if len == 0 {
            self.prepare_owner(&value, &item.ty);
            return Some(());
        }
        let count = self.int("i64", len);
        self.counted(&count, |this, index| {
            let ptr = this.element_ptr(dest, &value.ir, &index);
            this.store(&ptr, &value);
        });
        Some(())
    }

    pub(super) fn expr(&mut self, expr: &'p CheckedExpr) -> Option<Value> {
        let ty = &expr.ty;
        let ir = self.ty(ty);
        let span = expr.span;
        let value = match &expr.kind {
            Expr::Literal(value) => self.literal(value, ty),
            Expr::Const(id) => self.literal(&self.module.program.consts[id.0].value, ty),
            Expr::ConstParam(_) | Expr::ConstValue(_) => unreachable!("unlowered const expression"),
            Expr::Place(place) => {
                let ptr = self.place(place)?;
                if expr.acquisition == Some(Acquisition::Move) {
                    self.move_place(place);
                }
                self.load(&ptr, &ir)
            }
            Expr::Block(block) | Expr::Traversal(block) => return self.block(block),
            Expr::Scope {
                registrar,
                deadline,
                body,
            } => return self.scope_body(expr.id, *registrar, deadline.as_deref(), body),
            Expr::Spawn {
                registrar,
                task,
                direct,
            } => return self.spawn(registrar, task, *direct, ty),
            Expr::Tuple(items) | Expr::Array(items) => {
                let mut aggregate = self.zero(&ir);
                let mut owners = Vec::new();
                for (index, item) in items.iter().enumerate() {
                    let value = self.expr(item)?;
                    owners.push(self.prepare_owner(&value, &item.ty));
                    aggregate = self.insert(&aggregate, index, &value);
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                aggregate
            }
            Expr::Repeat(item, len) => {
                let result = self.slot(&ir);
                self.repeat_into(&result, item, len.array_length())?;
                self.load(&result, &ir)
            }
            Expr::Record(_, items) => {
                let mut aggregate = self.zero(&ir);
                let mut owners = Vec::new();
                for (index, item) in items {
                    let value = self.expr(item)?;
                    owners.push(self.prepare_owner(&value, &item.ty));
                    aggregate = self.insert(&aggregate, *index, &value);
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                aggregate
            }
            Expr::Variant(variant, fields) => {
                let mut payload = Vec::with_capacity(fields.len());
                let mut owners = Vec::new();
                for (index, field) in fields {
                    let value = self.expr(field)?;
                    owners.push(self.prepare_owner(&value, &field.ty));
                    payload.push((*index, value));
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                self.sum(ty, *variant, &payload)
            }
            Expr::Project(..) if expr.acquisition == Some(Acquisition::Move) => {
                return self.move_projected_temporary(expr);
            }
            Expr::Project(..) => {
                let ptr = self.address(expr)?;
                self.load(&ptr, &ir)
            }
            Expr::Call(CallTarget::Function(id, _), args) => {
                return self.function_call(*id, args, ty);
            }
            Expr::Call(target @ CallTarget::Callable { .. }, args) => {
                return self.callable_call(target, args);
            }
            Expr::FunctionAddress(id, _) => self.function_address(*id),
            Expr::Closure(captures) => {
                let mut env = self.zero(&ir);
                let mut owners = Vec::new();
                for (i, capture) in captures.iter().enumerate() {
                    let field = if matches!(capture.formation, Acquisition::Read | Acquisition::Mut)
                    {
                        self.address(&capture.value)?
                    } else {
                        let value = self.expr(&capture.value)?;
                        owners.push(self.prepare_owner(&value, &capture.value.ty));
                        value
                    };
                    env = self.insert(&env, i, &field);
                }
                for owner in owners {
                    self.relinquish(owner);
                }
                env
            }
            Expr::Call(
                CallTarget::DynMethod {
                    slot,
                    params,
                    strip_never_error,
                    ..
                },
                args,
            ) => {
                return self.dyn_call(*slot, params, args, ty, *strip_never_error);
            }
            Expr::Call(CallTarget::Erase(target), args) => return self.erase(target, &args[0], ty),
            Expr::Call(CallTarget::TraitMethod { .. }, _) => {
                unreachable!("trait calls must be monomorphized before MLIR")
            }
            Expr::Call(CallTarget::Builtin(op), args) => return self.builtin(op, args, ty, span),
            Expr::Unary(op, operand) => {
                let value = self.expr(operand)?;
                self.unary(*op, &operand.ty, &value, span)
            }
            Expr::Binary(op @ (BinaryOp::And | BinaryOp::Or), left, right) => {
                let left = self.expr(left)?;
                return self.choose(
                    &left,
                    "i1",
                    |this| {
                        if *op == BinaryOp::And {
                            this.expr(right)
                        } else {
                            Some(left.clone())
                        }
                    },
                    |this| {
                        if *op == BinaryOp::Or {
                            this.expr(right)
                        } else {
                            Some(left.clone())
                        }
                    },
                );
            }
            Expr::Binary(op, left, right) => {
                let lhs = self.expr(left)?;
                if drop::owns_value(left) {
                    self.prepare_owner(&lhs, &left.ty);
                }
                let rhs = self.expr(right)?;
                if drop::owns_value(right) {
                    self.prepare_owner(&rhs, &right.ty);
                }
                self.binary(*op, &left.ty, &lhs, &rhs, span)
            }
            Expr::Range {
                inclusive,
                start,
                end,
            } => {
                let start = match start {
                    Some(start) => self.expr(start)?,
                    None => self.int("i64", 0),
                };
                let stop = match end {
                    Some(end) => self.expr(end)?,
                    None => self.int("i64", 0),
                };
                let value = self.zero(RANGE);
                let value = self.insert(&value, 0, &start);
                let value = self.insert(&value, 1, &stop);
                let closed = self.boolean(*inclusive);
                let value = self.insert(&value, 2, &closed);
                let open = self.boolean(end.is_none());
                self.insert(&value, 3, &open)
            }
            Expr::Propagate {
                value,
                failure,
                cleanup,
            } => {
                let sum = self.expr(value)?;
                let (good, bad) = match value.ty {
                    Type::Option(_) => (VariantId::Some, VariantId::None),
                    _ => (VariantId::Ok, VariantId::Err),
                };
                if let Some(exit) = failure {
                    let success = self.label();
                    let fail = self.label();
                    let valid = self.tag_is(&sum, good);
                    self.conditional(&valid, success, fail);
                    self.begin(fail);
                    let payload = if bad == VariantId::None {
                        self.unit()
                    } else {
                        self.payload(&sum, &value.ty, bad)
                    };
                    self.cleanup_transfer(cleanup, *exit, payload);
                    self.begin(success);
                }
                self.payload(&sum, &value.ty, good)
            }
            Expr::Catch(value, handler) => {
                let depth = self.frame.temporaries.len();
                let sum = self.pattern_input(value)?;
                let success = self.tag_is(&sum.value, VariantId::Ok);
                return self.choose(
                    &success,
                    &ir,
                    |this| {
                        this.relinquish(sum.temporary);
                        Some(this.payload(&sum.value, &value.ty, VariantId::Ok))
                    },
                    |this| {
                        this.relinquish(sum.temporary);
                        this.drop_temporaries(depth);
                        let error = this.payload(&sum.value, &value.ty, VariantId::Err);
                        let borrowed = sum
                            .borrowed
                            .as_ref()
                            .map(|ptr| this.payload_field_ptr(ptr, &value.ty, VariantId::Err, 0));
                        let input = this.make_pattern_input(
                            error,
                            borrowed,
                            &handler.pattern.ty,
                            drop::owns_value(value),
                        );
                        this.arms(&input, std::slice::from_ref(handler.as_ref()), None, &ir)
                    },
                );
            }
            Expr::ReportOrReturn(input, exit) => {
                let sum = self.expr(input)?;
                let Type::Result { err, .. } = &input.ty else {
                    unreachable!()
                };
                let success = self.tag_is(&sum, VariantId::Ok);
                return self.choose(
                    &success,
                    &ir,
                    |this| Some(this.payload(&sum, &input.ty, VariantId::Ok)),
                    |this| {
                        let error = this.payload(&sum, &input.ty, VariantId::Err);
                        this.report(&error, err, None);
                        this.drop_value(&error, err);
                        this.expr(exit)
                    },
                );
            }
            Expr::Coalesce(left, right) => {
                let sum = self.expr(left)?;
                let exists = self.tag_is(&sum, VariantId::Some);
                return self.choose(
                    &exists,
                    &ir,
                    |this| Some(this.payload(&sum, &left.ty, VariantId::Some)),
                    |this| this.expr(right),
                );
            }
            Expr::If(condition, body, otherwise, cleanup) => {
                let yes = self.label();
                let no = self.label();
                self.condition(condition, yes, no)?;
                return self.join(
                    yes,
                    no,
                    &ir,
                    |this| {
                        let output = this.block(body)?;
                        this.cleanup(cleanup)?;
                        Some(output)
                    },
                    |this| match otherwise {
                        Some(otherwise) => this.expr(otherwise),
                        None => Some(this.unit()),
                    },
                );
            }
            Expr::WithProjection {
                accessor,
                args,
                binding,
                body,
                otherwise,
                ..
            } => {
                return self.with_projection(*accessor, args, *binding, body, otherwise.as_deref());
            }
            Expr::Match(value, arms) => {
                let depth = self.frame.temporaries.len();
                let input = self.pattern_input(value)?;
                return self.arms(
                    &input,
                    arms,
                    Some((value.id, depth..self.frame.temporaries.len())),
                    &ir,
                );
            }
            Expr::Loop(id, head, body, cleanup) => {
                return self.iteration(*id, head, body, cleanup, &ir);
            }
            Expr::Transfer {
                exit,
                value,
                cleanup,
            } => {
                let (exit, value) = if *exit == Exit::ReturnOk
                    && let Some(call) = self.forwarded_result(value.as_deref(), cleanup)
                {
                    (Exit::Return, Some(call))
                } else {
                    (*exit, value.as_deref())
                };
                let payload = match value {
                    Some(value) => self.expr(value)?,
                    None => self.unit(),
                };
                self.cleanup_transfer(cleanup, exit, payload);
                return None;
            }
        };
        Some(value)
    }
}
