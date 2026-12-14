use super::*;

impl<'p> Function<'_, 'p> {
    pub(super) fn condition(
        &mut self,
        condition: &'p CheckedCondition,
        yes: usize,
        no: usize,
    ) -> Option<()> {
        match condition {
            CheckedCondition::Value(expr) => {
                let value = self.full_expression(|this| this.expr(expr))?;
                self.conditional(&value, yes, no);
            }
            CheckedCondition::Let(pattern, expr) => {
                let depth = self.frame.temporaries.len();
                let input = self.pattern_input(expr);
                if let Some(input) = &input {
                    let hit = self.label();
                    let miss = self.label();
                    self.pattern(pattern, &input.value, input.borrowed.as_ref(), hit, miss);
                    if self.begin(hit) {
                        self.commit_pattern(pattern, input);
                        self.drop_temporaries(depth);
                        self.jump(yes);
                    }
                    if self.begin(miss) {
                        self.drop_temporaries(depth);
                        self.jump(no);
                    }
                }
                self.frame.temporaries.truncate(depth);
                input?;
            }
            CheckedCondition::Comptime(_) => unreachable!("compile-time predicate in native IR"),
        }
        Some(())
    }

    pub(super) fn pattern_input(&mut self, expr: &'p CheckedExpr) -> Option<PatternInput> {
        let (value, borrowed) = if expr.acquisition == Some(Acquisition::MatchRead) {
            let ptr = self.address(expr)?;
            (self.load(&ptr, &self.ty(&expr.ty)), Some(ptr))
        } else {
            (self.expr(expr)?, None)
        };
        Some(self.make_pattern_input(value, borrowed, &expr.ty, drop::owns_value(expr)))
    }

    pub(super) fn pattern(
        &mut self,
        pattern: &'p CheckedPattern,
        value: &Value,
        address: Option<&Value>,
        yes: usize,
        no: usize,
    ) {
        match &pattern.kind {
            Pattern::Wildcard => self.jump(yes),
            Pattern::Bind(local) => {
                let binding = if self.frame.local_types[local.0].borrowed {
                    address.expect("checked borrowed pattern has a backing place")
                } else {
                    value
                };
                self.store(&self.frame.locals[local.0].clone(), binding);
                self.jump(yes);
            }
            Pattern::Literal(literal) => {
                let literal = self.literal(literal, &pattern.ty);
                let equals = self.binary(BinaryOp::Eq, &pattern.ty, value, &literal, pattern.span);
                self.conditional(&equals, yes, no);
            }
            Pattern::IntegerRange(lo, hi) => {
                let lo = self.int(&value.ir, lo);
                let hi = self.int(&value.ir, hi);
                let lower = self.binary(BinaryOp::Ge, &pattern.ty, value, &lo, pattern.span);
                let upper = self.binary(BinaryOp::Le, &pattern.ty, value, &hi, pattern.span);
                let matches = self.op("and", &lower, &upper);
                self.conditional(&matches, yes, no);
            }
            Pattern::Variant(variant, fields) => {
                let matches = self.tag_is(value, *variant);
                if fields.is_empty() {
                    self.conditional(&matches, yes, no);
                    return;
                }
                let active = self.label();
                self.conditional(&matches, active, no);
                self.begin(active);
                let slot = self.spill(value);
                self.pattern_fields(
                    fields.iter().map(|(i, p)| (*i, p)),
                    yes,
                    no,
                    |this, index, _| {
                        let field = this.payload_field(&slot, &pattern.ty, *variant, index);
                        let address = address
                            .map(|ptr| this.payload_field_ptr(ptr, &pattern.ty, *variant, index));
                        (field, address)
                    },
                );
            }
            Pattern::Tuple(fields) => {
                self.pattern_fields(fields.iter().enumerate(), yes, no, |this, index, ty| {
                    let field = this.extract(value, index, &this.ty(ty));
                    let address =
                        address.map(|ptr| this.gep(ptr, &value.ir, &format!("0, {index}"), ""));
                    (field, address)
                });
            }
            Pattern::Record(_, fields) => {
                self.pattern_fields(
                    fields.iter().map(|(i, p)| (*i, p)),
                    yes,
                    no,
                    |this, index, ty| {
                        let field = this.extract(value, index, &this.ty(ty));
                        let address =
                            address.map(|ptr| this.gep(ptr, &value.ir, &format!("0, {index}"), ""));
                        (field, address)
                    },
                );
            }
        }
    }

    fn pattern_fields(
        &mut self,
        fields: impl Iterator<Item = (usize, &'p CheckedPattern)>,
        yes: usize,
        no: usize,
        field: impl Fn(&mut Self, usize, &Type) -> (Value, Option<Value>),
    ) {
        for (index, pattern) in fields {
            let (value, address) = field(self, index, &pattern.ty);
            let next = self.label();
            self.pattern(pattern, &value, address.as_ref(), next, no);
            self.begin(next);
        }
        self.jump(yes);
    }

    pub(super) fn arms(
        &mut self,
        input: &PatternInput,
        arms: &'p [CheckedArm],
        guard_input: Option<(ExprId, std::ops::Range<usize>)>,
        ir: &str,
    ) -> Option<Value> {
        let end = self.label();
        for arm in arms {
            let yes = self.label();
            let no = self.label();
            self.pattern(&arm.pattern, &input.value, input.borrowed.as_ref(), yes, no);
            if self.begin(yes) {
                if let Some(guard) = &arm.guard {
                    let (id, range) = guard_input.clone().expect("guard belongs to a match");
                    self.frame.guard_inputs.insert(id, range);
                    let guard = self.full_expression(|this| this.expr(guard));
                    self.frame.guard_inputs.remove(&id);
                    if let Some(guard) = guard {
                        let body = self.label();
                        self.conditional(&guard, body, no);
                        self.begin(body);
                    }
                }
                if self.live {
                    self.commit_pattern(&arm.pattern, input);
                    if let Some(result) = self.full_expression(|this| this.expr(&arm.body))
                        && self.cleanup(&arm.cleanup).is_some()
                    {
                        self.jump_with(end, &result);
                    }
                }
            }
            if !self.begin(no) {
                break;
            }
        }
        if self.live {
            self.unreachable();
        }
        self.joined(end, ir)
    }

    pub(super) fn make_pattern_input(
        &mut self,
        value: Value,
        borrowed: Option<Value>,
        ty: &Type,
        owns_value: bool,
    ) -> PatternInput {
        let owned = (owns_value && self.module.drop_id(ty).is_some()).then(|| self.spill(&value));
        let temporary = owned.as_ref().and_then(|ptr| self.own_temporary(ptr, ty));
        PatternInput {
            value,
            borrowed,
            owned,
            temporary,
        }
    }

    pub(super) fn commit_pattern(&mut self, pattern: &CheckedPattern, input: &PatternInput) {
        self.relinquish(input.temporary);
        self.finish_pattern(pattern, input.owned.as_ref());
    }
}
