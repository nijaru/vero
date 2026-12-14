use super::{Function, Type, Value, VariantId};
use crate::checked::{CheckedArgument, TimeOp};

pub(super) const RUNTIME: &str = "  llvm.func @__vero_system_now_ns() -> i64\n  llvm.func @__vero_instant_now_ns() -> i64\n  llvm.func @__vero_sleep_ns(i64) -> i1\n  llvm.func @__vero_sleep_until_ns(i64) -> i1\n";

impl<'p> Function<'_, 'p> {
    pub(super) fn time_operation(
        &mut self,
        op: TimeOp,
        args: &'p [CheckedArgument],
        ty: &Type,
    ) -> Option<Value> {
        use TimeOp::*;
        let ns = |this: &mut Self, i: usize| {
            let arg = this.expr(&args[i].value)?;
            Some(this.extract(&arg, 0, "i64"))
        };
        let nanos = match op {
            Duration(factor) => {
                let count = self.expr(&args[0].value)?;
                if factor == 1 {
                    count
                } else {
                    let max = self.int("i64", u64::MAX);
                    let limit = self.int("i64", u64::MAX / factor);
                    let factor = self.int("i64", factor);
                    let overflow = self.icmp("ugt", &count, &limit);
                    let product = self.op("mul", &count, &factor);
                    self.select(&overflow, &max, &product)
                }
            }
            AsNs => return ns(self, 0),
            AsMs => {
                let nanos = ns(self, 0)?;
                let unit = self.int("i64", 1_000_000);
                return Some(self.op("udiv", &nanos, &unit));
            }
            Now if args.is_empty() => self.instant_now(),
            Now => {
                self.module.time_runtime = true;
                self.call("__vero_system_now_ns", &[], "i64")
            }
            After => {
                let now = ns(self, 0)?;
                let duration = ns(self, 1)?;
                let later = self.op("add", &now, &duration);
                let overflow = self.icmp("ult", &later, &now);
                let max = self.int("i64", u64::MAX);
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
                let zero = self.int("i64", 0);
                self.select(&underflow, &zero, &delta)
            }
            Sleep | SleepUntil => {
                let nanos = ns(self, 0)?;
                self.module.time_runtime = true;
                let symbol = if op == Sleep {
                    "__vero_sleep_ns"
                } else {
                    "__vero_sleep_until_ns"
                };
                let completed = self.call(symbol, &[nanos], "i1");
                return self.choose(
                    &completed,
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
                );
            }
        };
        let value = self.zero(&self.ty(ty));
        Some(self.insert(&value, 0, &nanos))
    }

    fn instant_now(&mut self) -> Value {
        self.module.time_runtime = true;
        self.call("__vero_instant_now_ns", &[], "i64")
    }
}
