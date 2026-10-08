use super::{Emitter, Value};
use crate::{
    ast::Binary,
    ir::{ArithmeticPolicy, IntegerArithmetic, Ty},
};

impl Emitter<'_, '_> {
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
        operation: IntegerArithmetic,
        policy: ArithmeticPolicy,
        args: &[Value],
    ) -> Value {
        let receiver = self.load(&args[0]);
        let (operation, left, right) = match operation {
            IntegerArithmetic::Neg => (Binary::Sub, self.constant(0), receiver),
            _ => {
                let operation = match operation {
                    IntegerArithmetic::Add => Binary::Add,
                    IntegerArithmetic::Sub => Binary::Sub,
                    IntegerArithmetic::Mul => Binary::Mul,
                    IntegerArithmetic::Div => Binary::Div,
                    IntegerArithmetic::Neg => unreachable!("normalized negation"),
                };
                (operation, receiver, self.load(&args[1]))
            }
        };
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
}
