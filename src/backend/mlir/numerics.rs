use super::{Emitter, Value};
use crate::{
    ast::Binary,
    ir::{ArithmeticPolicy, BuiltinEnum, BuiltinVariant, IntegerOperation, Tag, Ty},
};

impl Emitter<'_, '_> {
    pub(super) fn integer_conversion(
        &mut self,
        policy: crate::ir::IntegerConversionPolicy,
        input: &Value,
        ty: &Ty,
    ) -> Value {
        // The current scalar source and destination are both I64. No cast or
        // range test is needed; wider conversion contracts are not lowered yet.
        if policy == crate::ir::IntegerConversionPolicy::Try {
            self.construct(ty, Tag::Ok, Some(input))
        } else {
            let value = self.load(input);
            self.materialize(ty, &value)
        }
    }

    pub(super) fn numeric(&mut self, op: Binary, left: &str, right: &str) -> String {
        match op {
            Binary::Add | Binary::Sub | Binary::Mul => {
                let (result, overflow) = self.overflowing(op, left, right);
                self.trap_if(&overflow, 1);
                result
            }
            Binary::Div | Binary::Rem => {
                let zero = self.constant(0);
                let minus_one = self.constant(-1);
                let by_zero = self.cmp("eq", right, &zero);
                let negative_one = self.cmp("eq", right, &minus_one);
                if op == Binary::Div {
                    let min = self.constant(i64::MIN);
                    let minimum = self.cmp("eq", left, &min);
                    let overflow = self.op(format!("arith.andi {minimum}, {negative_one} : i1"));
                    let bad = self.op(format!("arith.ori {by_zero}, {overflow} : i1"));
                    self.trap_if(&bad, 1);
                    self.op(format!("arith.divsi {left}, {right} : i64"))
                } else {
                    self.trap_if(&by_zero, 1);
                    // LLVM signed remainder also forbids MIN % -1. Every
                    // remainder by -1 is zero, so use the safe divisor 1.
                    let one = self.constant(1);
                    let divisor =
                        self.op(format!("arith.select {negative_one}, {one}, {right} : i64"));
                    self.op(format!("arith.remsi {left}, {divisor} : i64"))
                }
            }
            Binary::BitAnd | Binary::BitXor | Binary::BitOr => {
                let name = match op {
                    Binary::BitAnd => "andi",
                    Binary::BitXor => "xori",
                    _ => "ori",
                };
                self.op(format!("arith.{name} {left}, {right} : i64"))
            }
            Binary::Shl | Binary::Shr => {
                let width = self.constant(64);
                // Unsigned comparison catches both negative I64 counts and
                // counts >= 64. Guard before shifting: LLVM would produce poison.
                let invalid = self.cmp("uge", right, &width);
                self.trap_if(&invalid, 7);
                let name = if op == Binary::Shl { "shli" } else { "shrsi" };
                self.op(format!("arith.{name} {left}, {right} : i64"))
            }
            _ => unreachable!("integer operation"),
        }
    }

    fn overflowing(&mut self, operation: Binary, left: &str, right: &str) -> (String, String) {
        let name = match operation {
            Binary::Add => "sadd",
            Binary::Sub => "ssub",
            Binary::Mul => "smul",
            _ => unreachable!("checked overflow arithmetic"),
        };
        let pair_ty = "!llvm.struct<(i64, i1)>";
        let pair = self.op(format!(
            "\"llvm.intr.{name}.with.overflow\"({left}, {right}) : (i64, i64) -> {pair_ty}"
        ));
        let result = self.op(format!("llvm.extractvalue {pair}[0] : {pair_ty}"));
        let overflow = self.op(format!("llvm.extractvalue {pair}[1] : {pair_ty}"));
        (result, overflow)
    }

    pub(super) fn integer_method(
        &mut self,
        operation: IntegerOperation,
        policy: ArithmeticPolicy,
        args: &[Value],
    ) -> Value {
        let receiver = self.load(&args[0]);
        if policy == ArithmeticPolicy::Wrapping
            && matches!(
                operation,
                IntegerOperation::Shl
                    | IntegerOperation::Shr
                    | IntegerOperation::RotateLeft
                    | IntegerOperation::RotateRight
            )
        {
            let count = self.load(&args[1]);
            return self.wrapping_bits(operation, &receiver, &count);
        }
        let (operation, left, right) = match operation {
            IntegerOperation::Neg => (Binary::Sub, self.constant(0), receiver),
            _ => {
                let operation = match operation {
                    IntegerOperation::Add => Binary::Add,
                    IntegerOperation::Sub => Binary::Sub,
                    IntegerOperation::Mul => Binary::Mul,
                    IntegerOperation::Div => Binary::Div,
                    IntegerOperation::Rem => Binary::Rem,
                    IntegerOperation::Shl => Binary::Shl,
                    IntegerOperation::Shr => Binary::Shr,
                    IntegerOperation::Neg => unreachable!("normalized negation"),
                    IntegerOperation::RotateLeft | IntegerOperation::RotateRight => {
                        unreachable!("lowered rotation")
                    }
                };
                (operation, receiver, self.load(&args[1]))
            }
        };
        if policy == ArithmeticPolicy::Try {
            return self.try_integer(operation, &left, &right);
        }
        let result = if operation == Binary::Div {
            let zero = self.constant(0);
            let by_zero = self.cmp("eq", &right, &zero);
            self.trap_if(&by_zero, 1);
            let min = self.constant(i64::MIN);
            let minus_one = self.constant(-1);
            let minimum = self.cmp("eq", &left, &min);
            let negative_one = self.cmp("eq", &right, &minus_one);
            let overflow = self.op(format!("arith.andi {minimum}, {negative_one} : i1"));
            // Normalize the divisor before divsi: selecting the result after
            // an overflowing division would not prevent LLVM poison.
            let one = self.constant(1);
            let divisor = self.op(format!("arith.select {overflow}, {one}, {right} : i64"));
            let quotient = self.op(format!("arith.divsi {left}, {divisor} : i64"));
            let bound = match policy {
                ArithmeticPolicy::Wrapping => min,
                ArithmeticPolicy::Saturating => self.constant(i64::MAX),
                ArithmeticPolicy::Try => unreachable!("lowered fallible arithmetic"),
            };
            self.op(format!(
                "arith.select {overflow}, {bound}, {quotient} : i64"
            ))
        } else if policy == ArithmeticPolicy::Wrapping {
            let name = match operation {
                Binary::Add => "addi",
                Binary::Sub => "subi",
                Binary::Mul => "muli",
                _ => unreachable!("checked wrapping arithmetic"),
            };
            self.op(format!("arith.{name} {left}, {right} : i64"))
        } else {
            let (result, overflow) = self.overflowing(operation, &left, &right);
            let zero = self.constant(0);
            let negative = self.cmp("slt", &left, &zero);
            let negative = if operation == Binary::Mul {
                let right_negative = self.cmp("slt", &right, &zero);
                self.op(format!("arith.xori {negative}, {right_negative} : i1"))
            } else {
                negative
            };
            // Add/subtract overflow follows the left sign; multiplication
            // follows the product sign, not the already-wrapped result.
            let min = self.constant(i64::MIN);
            let max = self.constant(i64::MAX);
            let bound = self.op(format!("arith.select {negative}, {min}, {max} : i64"));
            self.op(format!("arith.select {overflow}, {bound}, {result} : i64"))
        };
        self.materialize(&Ty::I64, &result)
    }

    fn wrapping_bits(&mut self, operation: IntegerOperation, value: &str, count: &str) -> Value {
        let zero = self.constant(0);
        let negative = self.cmp("slt", count, &zero);
        self.trap_if(&negative, 8);
        let mask = self.constant(63);
        let count = self.op(format!("arith.andi {count}, {mask} : i64"));
        let result = match operation {
            IntegerOperation::Shl => self.op(format!("arith.shli {value}, {count} : i64")),
            IntegerOperation::Shr => self.op(format!("arith.shrsi {value}, {count} : i64")),
            IntegerOperation::RotateLeft | IntegerOperation::RotateRight => {
                let name = if operation == IntegerOperation::RotateLeft {
                    "fshl"
                } else {
                    "fshr"
                };
                self.op(format!(
                    "\"llvm.intr.{name}\"({value}, {value}, {count}) : (i64, i64, i64) -> i64"
                ))
            }
            _ => unreachable!("checked wrapping bit operation"),
        };
        self.materialize(&Ty::I64, &result)
    }

    fn try_integer(&mut self, operation: Binary, left: &str, right: &str) -> Value {
        let (value, failed, error) = match operation {
            Binary::Add | Binary::Sub | Binary::Mul => {
                let (value, overflow) = self.overflowing(operation, left, right);
                let error = self.constant(BuiltinVariant::Overflow.number() as i64);
                (value, overflow, error)
            }
            Binary::Div | Binary::Rem => {
                let zero = self.constant(0);
                let one = self.constant(1);
                let minus_one = self.constant(-1);
                let by_zero = self.cmp("eq", right, &zero);
                let negative_one = self.cmp("eq", right, &minus_one);
                let (failed, normalize, error) = if operation == Binary::Div {
                    let min = self.constant(i64::MIN);
                    let minimum = self.cmp("eq", left, &min);
                    let overflow = self.op(format!("arith.andi {minimum}, {negative_one} : i1"));
                    let failed = self.op(format!("arith.ori {by_zero}, {overflow} : i1"));
                    let overflow_error = self.constant(BuiltinVariant::Overflow.number() as i64);
                    let zero_error = self.constant(BuiltinVariant::ZeroDivisor.number() as i64);
                    let error = self.op(format!(
                        "arith.select {by_zero}, {zero_error}, {overflow_error} : i64"
                    ));
                    (failed.clone(), failed, error)
                } else {
                    // MIN % -1 succeeds with zero. Zero divisors fail, but
                    // both cases need a safe divisor before LLVM remainder.
                    let normalize = self.op(format!("arith.ori {by_zero}, {negative_one} : i1"));
                    let error = self.constant(BuiltinVariant::ZeroDivisor.number() as i64);
                    (by_zero, normalize, error)
                };
                let divisor = self.op(format!("arith.select {normalize}, {one}, {right} : i64"));
                let name = if operation == Binary::Div {
                    "divsi"
                } else {
                    "remsi"
                };
                let value = self.op(format!("arith.{name} {left}, {divisor} : i64"));
                (value, failed, error)
            }
            Binary::Shl | Binary::Shr => {
                let width = self.constant(64);
                let zero = self.constant(0);
                let invalid = self.cmp("uge", right, &width);
                // Error results cannot repair poison: normalize an invalid
                // count before emitting the fixed-width shift.
                let count = self.op(format!("arith.select {invalid}, {zero}, {right} : i64"));
                let name = if operation == Binary::Shl {
                    "shli"
                } else {
                    "shrsi"
                };
                let value = self.op(format!("arith.{name} {left}, {count} : i64"));
                let error = self.constant(BuiltinVariant::InvalidShift.number() as i64);
                (value, invalid, error)
            }
            _ => unreachable!("checked fallible integer operation"),
        };
        self.numeric_result(&value, &failed, &error)
    }

    fn numeric_result(&mut self, value: &str, failed: &str, error: &str) -> Value {
        let error_ty = Ty::BuiltinEnum(BuiltinEnum::NumericError);
        let ty = Ty::Result(Box::new(Ty::I64), Box::new(error_ty.clone()));
        let output = self.slot(&ty, true);
        let err = self.label();
        let ok = self.label();
        let done = self.label();
        self.cond(failed, &err, &ok);
        self.mark(&err);
        let error = self.materialize(&error_ty, error);
        let result = self.construct(&ty, Tag::Err, Some(&error));
        self.transfer(&output, &result);
        self.br(&done);
        self.mark(&ok);
        let value = self.materialize(&Ty::I64, value);
        let result = self.construct(&ty, Tag::Ok, Some(&value));
        self.transfer(&output, &result);
        self.br(&done);
        self.mark(&done);
        output
    }
}
