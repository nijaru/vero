use super::runtime::*;
use super::*;
use crate::checked::TimeOp;
impl Host<'_, '_> {
    pub(super) fn time_operation(
        &mut self,
        op: TimeOp,
        args: &[Argument],
        ty: &Type,
    ) -> Option<Value> {
        use TimeOp::*;
        let ns = |this: &mut Self, i: usize| {
            let arg = this.expr(&args[i].value)?;
            Some(this.extract(&arg, 0, &LlvmType::I64))
        };
        let nanos = match op {
            Duration(factor) => {
                let count = self.expr(&args[0].value)?;
                if factor == 1 {
                    count
                } else {
                    let max = self.int(&LlvmType::I64, u64::MAX);
                    let limit = self.int(&LlvmType::I64, u64::MAX / factor);
                    let factor = self.int(&LlvmType::I64, factor);
                    let overflow = self.icmp("ugt", &count, &limit);
                    let product = self.op("mul", &count, &factor);
                    self.select(&overflow, &max, &product)
                }
            }
            AsNs => return ns(self, 0),
            AsMs => {
                let nanos = ns(self, 0)?;
                let unit = self.int(&LlvmType::I64, 1_000_000);
                return Some(self.op("udiv", &nanos, &unit));
            }
            Now if args.is_empty() => self.instant_now(),
            Now => self.call("__vero_system_now_ns", &[], &LlvmType::I64),
            After => {
                let now = ns(self, 0)?;
                let duration = ns(self, 1)?;
                let later = self.op("add", &now, &duration);
                let overflow = self.icmp("ult", &later, &now);
                let max = self.int(&LlvmType::I64, u64::MAX);
                self.select(&overflow, &max, &later)
            }
            Since | Elapsed => {
                let first = ns(self, 0)?;
                let (later, earlier) = if op == Since {
                    (first, ns(self, 1)?)
                } else {
                    (self.instant_now(), first)
                };
                let underflow = self.icmp("ult", &later, &earlier);
                let delta = self.op("sub", &later, &earlier);
                let zero = self.int(&LlvmType::I64, 0);
                self.select(&underflow, &zero, &delta)
            }
            Sleep | SleepUntil => {
                let nanos = ns(self, 0)?;
                let symbol = if op == Sleep {
                    "__vero_sleep_ns"
                } else {
                    "__vero_sleep_until_ns"
                };
                let completed = self.call(symbol, &[nanos], &LlvmType::I1);
                return self.cancellable_result(ty, &completed);
            }
        };
        let value = self.zero(&self.ty(ty));
        Some(self.insert(&value, 0, &nanos))
    }

    pub(super) fn cancellable_result(&mut self, ty: &Type, completed: &Value) -> Option<Value> {
        self.choose(
            completed,
            &self.ty(ty),
            |this| Some(this.sum(ty, VariantId::Ok, &[])),
            |this| {
                let Type::Result { err, .. } = ty else {
                    unreachable!()
                };
                let Type::Enum(id, _) = **err else {
                    unreachable!()
                };
                let cancelled = this.sum(err, VariantId::Enum(id, 0), &[]);
                Some(this.sum(ty, VariantId::Err, &[(0, cancelled)]))
            },
        )
    }

    fn instant_now(&mut self) -> Value {
        self.call("__vero_instant_now_ns", &[], &LlvmType::I64)
    }
}
