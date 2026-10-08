use super::{Emitter, Value};
use crate::ir::{BuiltinVariant, ConversionPolicy, FloatType, IntegerType, Ty};

impl Emitter<'_, '_> {
    fn float_cmp(&mut self, kind: FloatType, predicate: &str, a: &str, b: &str) -> String {
        self.op(format!(
            "arith.cmpf {predicate}, {a}, {b} : f{}",
            kind.width()
        ))
    }

    fn float_bound(&mut self, kind: FloatType, value: i128) -> String {
        // Callers use powers of two, or an integer maximum that fits the
        // selected significand. These bounds are exact in both formats.
        let bits = match kind {
            FloatType::F32 => u64::from((value as f32).to_bits()),
            FloatType::F64 => (value as f64).to_bits(),
        };
        self.op(format!("arith.constant 0x{bits:X} : f{}", kind.width()))
    }

    fn float_integer_range(
        &mut self,
        value: &str,
        source: FloatType,
        destination: IntegerType,
        exact: bool,
    ) -> String {
        let min = self.float_bound(source, destination.min());
        let lower = self.float_cmp(source, "oge", value, &min);
        let magnitude = destination.width() - u32::from(destination.signed());
        // Exact conversion checks the original mathematical range, not the
        // truncated range: U8.try_from(255.5) is OutOfRange, not Inexact.
        // Above the significand precision there are no representable floats
        // between MAX and MAX+1; the exact power-of-two upper bound suffices.
        let inclusive = exact && magnitude <= source.precision();
        let max = self.float_bound(
            source,
            if inclusive {
                destination.max()
            } else {
                destination.max() + 1
            },
        );
        let upper = self.float_cmp(source, if inclusive { "ole" } else { "olt" }, value, &max);
        self.op(format!("arith.andi {lower}, {upper} : i1"))
    }

    fn safe_float_integer(
        &mut self,
        value: &str,
        valid: &str,
        source: FloatType,
        destination: IntegerType,
    ) -> String {
        // Sanitize BEFORE the cast, including failed Result paths. Selecting
        // away an invalid fptosi/fptoui result afterward would retain poison.
        let zero = self.float_bound(source, 0);
        let safe = self.op(format!(
            "arith.select {valid}, {value}, {zero} : f{}",
            source.width()
        ));
        let operation = if destination.signed() {
            "fptosi"
        } else {
            "fptoui"
        };
        self.op(format!(
            "arith.{operation} {safe} : f{} to i{}",
            source.width(),
            destination.width()
        ))
    }

    pub(super) fn float_to_integer(
        &mut self,
        destination: IntegerType,
        policy: ConversionPolicy,
        input: &Value,
    ) -> Value {
        let Ty::Float(source) = input.ty else {
            unreachable!("checked float conversion input")
        };
        let value = self.load(input);
        let truncated = self.op(format!(
            "llvm.intr.trunc({value}) : (f{0}) -> f{0}",
            source.width()
        ));
        let exact = policy == ConversionPolicy::Try;
        let valid = self.float_integer_range(
            if exact { &value } else { &truncated },
            source,
            destination,
            exact,
        );
        let outside = self.op(format!("arith.xori {valid}, %true : i1"));
        if policy == ConversionPolicy::Truncate {
            self.trap_if(&outside, 9);
        }
        let output = self.safe_float_integer(&truncated, &valid, source, destination);
        let ty = Ty::Integer(destination);
        if policy == ConversionPolicy::Truncate {
            return self.materialize(&ty, &output);
        }
        let out_of_range = self.constant(BuiltinVariant::OutOfRange.number() as i64);
        if !exact {
            return self.numeric_result(&ty, &output, &outside, &out_of_range);
        }
        let integral = self.float_cmp(source, "oeq", &value, &truncated);
        let fractional = self.op(format!("arith.xori {integral}, %true : i1"));
        let failed = self.op(format!("arith.ori {outside}, {fractional} : i1"));
        let inexact = self.constant(BuiltinVariant::Inexact.number() as i64);
        let error = self.op(format!(
            "arith.select {outside}, {out_of_range}, {inexact} : i64"
        ));
        self.numeric_result(&ty, &output, &failed, &error)
    }

    pub(super) fn float_conversion(
        &mut self,
        destination: FloatType,
        policy: ConversionPolicy,
        input: &Value,
    ) -> Value {
        let value = self.load(input);
        let ty = Ty::Float(destination);
        let output = match input.ty {
            Ty::Integer(source) => {
                let operation = if source.signed() { "sitofp" } else { "uitofp" };
                self.op(format!(
                    "arith.{operation} {value} : i{} to f{}",
                    source.width(),
                    destination.width()
                ))
            }
            Ty::Float(source) => self.float_cast(&value, source, destination),
            _ => unreachable!("checked numeric conversion input"),
        };
        if policy == ConversionPolicy::Round {
            return self.materialize(&ty, &output);
        }
        let inexact = self.constant(BuiltinVariant::Inexact.number() as i64);
        let (failed, error) = match input.ty {
            Ty::Integer(source) => {
                // All supported integers round to finite F32/F64. The rounded
                // value can nevertheless exceed its ORIGINAL integer range
                // (U64::MAX -> 2^64). Guard that round-trip cast too.
                let valid = self.float_integer_range(&output, destination, source, false);
                let back = self.safe_float_integer(&output, &valid, destination, source);
                let equal = self.integer_cmp(source, "eq", &value, &back);
                let exact = self.op(format!("arith.andi {valid}, {equal} : i1"));
                (self.op(format!("arith.xori {exact}, %true : i1")), inexact)
            }
            Ty::Float(source) if source.width() <= destination.width() => {
                // Widening and identity preserve every value except that NaN
                // cannot satisfy exactness, even within the same format.
                let equal = self.float_cmp(source, "oeq", &value, &value);
                (self.op(format!("arith.xori {equal}, %true : i1")), inexact)
            }
            Ty::Float(source) => {
                let back = self.float_cast(&output, destination, source);
                // Ordered equality excludes NaN but preserves signed infinity.
                // IEEE casts preserve the sign of zero, even though oeq itself
                // does not distinguish the two zeros.
                let equal = self.float_cmp(source, "oeq", &value, &back);
                let failed = self.op(format!("arith.xori {equal}, %true : i1"));
                let infinity = self.float_infinity(source);
                let negative_infinity =
                    self.op(format!("arith.negf {infinity} : f{}", source.width()));
                let below = self.float_cmp(source, "olt", &value, &infinity);
                let above = self.float_cmp(source, "ogt", &value, &negative_infinity);
                let finite = self.op(format!("arith.andi {below}, {above} : i1"));
                let positive = self.float_cmp(source, "oeq", &back, &infinity);
                let negative = self.float_cmp(source, "oeq", &back, &negative_infinity);
                let infinite = self.op(format!("arith.ori {positive}, {negative} : i1"));
                let overflow = self.op(format!("arith.andi {finite}, {infinite} : i1"));
                let out_of_range = self.constant(BuiltinVariant::OutOfRange.number() as i64);
                let error = self.op(format!(
                    "arith.select {overflow}, {out_of_range}, {inexact} : i64"
                ));
                (failed, error)
            }
            _ => unreachable!("checked numeric conversion input"),
        };
        self.numeric_result(&ty, &output, &failed, &error)
    }

    fn float_cast(&mut self, value: &str, source: FloatType, destination: FloatType) -> String {
        if source == destination {
            return value.into();
        }
        let operation = if source.width() < destination.width() {
            "extf"
        } else {
            "truncf"
        };
        self.op(format!(
            "arith.{operation} {value} : f{} to f{}",
            source.width(),
            destination.width()
        ))
    }

    fn float_infinity(&mut self, kind: FloatType) -> String {
        let bits = match kind {
            FloatType::F32 => u64::from(f32::INFINITY.to_bits()),
            FloatType::F64 => f64::INFINITY.to_bits(),
        };
        self.op(format!("arith.constant 0x{bits:X} : f{}", kind.width()))
    }
}
