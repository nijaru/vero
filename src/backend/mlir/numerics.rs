use super::{Emitter, Value};
use crate::{
    ast::Binary,
    ir::{ArithmeticPolicy, BuiltinEnum, BuiltinVariant, IntegerOperation, IntegerType, Tag, Ty},
};

impl Emitter<'_, '_> {
    pub(super) fn integer_constant(&mut self, kind: IntegerType, value: i128) -> String {
        self.op(format!("arith.constant {value} : i{}", kind.width()))
    }

    pub(super) fn integer_cmp(
        &mut self,
        kind: IntegerType,
        predicate: &str,
        left: &str,
        right: &str,
    ) -> String {
        self.op(format!(
            "arith.cmpi {predicate}, {left}, {right} : i{}",
            kind.width()
        ))
    }

    pub(super) fn integer_cast(
        &mut self,
        value: &str,
        source: IntegerType,
        destination: IntegerType,
    ) -> String {
        if source.width() == destination.width() {
            return value.into();
        }
        let operation = if source.width() > destination.width() {
            "trunci"
        } else if source.signed() {
            "extsi"
        } else {
            "extui"
        };
        self.op(format!(
            "arith.{operation} {value} : i{} to i{}",
            source.width(),
            destination.width()
        ))
    }

    fn overflowing(
        &mut self,
        kind: IntegerType,
        operation: Binary,
        left: &str,
        right: &str,
    ) -> (String, String) {
        let operation = match operation {
            Binary::Add => "add",
            Binary::Sub => "sub",
            Binary::Mul => "mul",
            _ => unreachable!("overflow arithmetic"),
        };
        let sign = if kind.signed() { "s" } else { "u" };
        let ty = format!("i{}", kind.width());
        let pair_ty = format!("!llvm.struct<({ty}, i1)>");
        let pair = self.op(format!("\"llvm.intr.{sign}{operation}.with.overflow\"({left}, {right}) : ({ty}, {ty}) -> {pair_ty}"));
        let value = self.op(format!("llvm.extractvalue {pair}[0] : {pair_ty}"));
        let overflow = self.op(format!("llvm.extractvalue {pair}[1] : {pair_ty}"));
        (value, overflow)
    }

    fn divisor_flags(
        &mut self,
        kind: IntegerType,
        left: &str,
        right: &str,
    ) -> (String, String, String) {
        let zero = self.integer_constant(kind, 0);
        let by_zero = self.integer_cmp(kind, "eq", right, &zero);
        if !kind.signed() {
            return (by_zero, "%false".into(), "%false".into());
        }
        let min = self.integer_constant(kind, kind.min());
        let minus_one = self.integer_constant(kind, -1);
        let minimum = self.integer_cmp(kind, "eq", left, &min);
        let negative_one = self.integer_cmp(kind, "eq", right, &minus_one);
        let overflow = self.op(format!("arith.andi {minimum}, {negative_one} : i1"));
        (by_zero, overflow, negative_one)
    }

    fn divide(
        &mut self,
        kind: IntegerType,
        operation: Binary,
        left: &str,
        right: &str,
        normalize: &str,
    ) -> String {
        // A safe divisor precedes the operation, not a select over poison.
        let one = self.integer_constant(kind, 1);
        let divisor = self.op(format!(
            "arith.select {normalize}, {one}, {right} : i{}",
            kind.width()
        ));
        let operation = match (operation, kind.signed()) {
            (Binary::Div, true) => "divsi",
            (Binary::Div, false) => "divui",
            (Binary::Rem, true) => "remsi",
            (Binary::Rem, false) => "remui",
            _ => unreachable!("division"),
        };
        self.op(format!(
            "arith.{operation} {left}, {divisor} : i{}",
            kind.width()
        ))
    }

    fn shift_invalid(&mut self, kind: IntegerType, count_kind: IntegerType, count: &str) -> String {
        let width = self.integer_constant(count_kind, i128::from(kind.width()));
        // All supported count widths can represent 64. Unsigned comparison
        // catches negative signed counts as well as counts >= the left width.
        self.integer_cmp(count_kind, "uge", count, &width)
    }

    fn shift(
        &mut self,
        kind: IntegerType,
        count_kind: IntegerType,
        operation: Binary,
        value: &str,
        count: &str,
    ) -> String {
        let count = self.integer_cast(count, count_kind, kind);
        let name = if operation == Binary::Shl {
            "shli"
        } else if kind.signed() {
            "shrsi"
        } else {
            "shrui"
        };
        self.op(format!("arith.{name} {value}, {count} : i{}", kind.width()))
    }

    pub(super) fn numeric(
        &mut self,
        kind: IntegerType,
        count_kind: IntegerType,
        operation: Binary,
        left: &str,
        right: &str,
    ) -> String {
        match operation {
            Binary::Add | Binary::Sub | Binary::Mul => {
                let (value, overflow) = self.overflowing(kind, operation, left, right);
                self.trap_if(&overflow, 1);
                value
            }
            Binary::Div | Binary::Rem => {
                let (zero, overflow, minus_one) = self.divisor_flags(kind, left, right);
                let invalid = if operation == Binary::Div {
                    self.op(format!("arith.ori {zero}, {overflow} : i1"))
                } else {
                    zero
                };
                self.trap_if(&invalid, 1);
                let normalize = if operation == Binary::Rem {
                    minus_one
                } else {
                    "%false".into()
                };
                self.divide(kind, operation, left, right, &normalize)
            }
            Binary::Shl | Binary::Shr => {
                let invalid = self.shift_invalid(kind, count_kind, right);
                self.trap_if(&invalid, 7);
                self.shift(kind, count_kind, operation, left, right)
            }
            Binary::BitAnd | Binary::BitXor | Binary::BitOr => {
                let name = match operation {
                    Binary::BitAnd => "andi",
                    Binary::BitXor => "xori",
                    _ => "ori",
                };
                self.op(format!("arith.{name} {left}, {right} : i{}", kind.width()))
            }
            _ => unreachable!("integer operator"),
        }
    }

    pub(super) fn integer_method(
        &mut self,
        operation: IntegerOperation,
        policy: ArithmeticPolicy,
        args: &[Value],
    ) -> Value {
        let kind = args[0].ty.integer().expect("integer receiver");
        let receiver = self.load(&args[0]);
        if matches!(
            operation,
            IntegerOperation::Shl
                | IntegerOperation::Shr
                | IntegerOperation::RotateLeft
                | IntegerOperation::RotateRight
        ) && policy == ArithmeticPolicy::Wrapping
        {
            let count_kind = args[1].ty.integer().expect("integer count");
            let count = self.load(&args[1]);
            return self.wrapping_bits(kind, count_kind, operation, &receiver, &count);
        }
        let count_kind = if args.len() == 2 {
            args[1].ty.integer().expect("integer operand")
        } else {
            kind
        };
        let (operation, left, right) = if operation == IntegerOperation::Neg {
            (Binary::Sub, self.integer_constant(kind, 0), receiver)
        } else {
            let operation = match operation {
                IntegerOperation::Add => Binary::Add,
                IntegerOperation::Sub => Binary::Sub,
                IntegerOperation::Mul => Binary::Mul,
                IntegerOperation::Div => Binary::Div,
                IntegerOperation::Rem => Binary::Rem,
                IntegerOperation::Shl => Binary::Shl,
                IntegerOperation::Shr => Binary::Shr,
                _ => unreachable!("normalized method"),
            };
            (operation, receiver, self.load(&args[1]))
        };
        if policy == ArithmeticPolicy::Try {
            return self.try_integer(kind, count_kind, operation, &left, &right);
        }
        let ty = format!("i{}", kind.width());
        let value = if operation == Binary::Div {
            let (zero, overflow, _) = self.divisor_flags(kind, &left, &right);
            self.trap_if(&zero, 1);
            let quotient = self.divide(kind, operation, &left, &right, &overflow);
            let bound = self.integer_constant(
                kind,
                if policy == ArithmeticPolicy::Wrapping {
                    kind.min()
                } else {
                    kind.max()
                },
            );
            self.op(format!(
                "arith.select {overflow}, {bound}, {quotient} : {ty}"
            ))
        } else if policy == ArithmeticPolicy::Wrapping {
            let name = match operation {
                Binary::Add => "addi",
                Binary::Sub => "subi",
                Binary::Mul => "muli",
                _ => unreachable!("wrapping arithmetic"),
            };
            self.op(format!("arith.{name} {left}, {right} : {ty}"))
        } else {
            let (value, overflow) = self.overflowing(kind, operation, &left, &right);
            let bound = if kind.signed() {
                let zero = self.integer_constant(kind, 0);
                let negative = self.integer_cmp(kind, "slt", &left, &zero);
                let negative = if operation == Binary::Mul {
                    let right_negative = self.integer_cmp(kind, "slt", &right, &zero);
                    self.op(format!("arith.xori {negative}, {right_negative} : i1"))
                } else {
                    negative
                };
                let min = self.integer_constant(kind, kind.min());
                let max = self.integer_constant(kind, kind.max());
                self.op(format!("arith.select {negative}, {min}, {max} : {ty}"))
            } else {
                self.integer_constant(
                    kind,
                    if operation == Binary::Sub {
                        0
                    } else {
                        kind.max()
                    },
                )
            };
            self.op(format!("arith.select {overflow}, {bound}, {value} : {ty}"))
        };
        self.materialize(&Ty::Integer(kind), &value)
    }

    fn wrapping_bits(
        &mut self,
        kind: IntegerType,
        count_kind: IntegerType,
        operation: IntegerOperation,
        value: &str,
        count: &str,
    ) -> Value {
        if count_kind.signed() {
            let zero = self.integer_constant(count_kind, 0);
            let negative = self.integer_cmp(count_kind, "slt", count, &zero);
            self.trap_if(&negative, 8);
        }
        let mask = self.integer_constant(count_kind, i128::from(kind.width() - 1));
        let count = self.op(format!(
            "arith.andi {count}, {mask} : i{}",
            count_kind.width()
        ));
        let count = self.integer_cast(&count, count_kind, kind);
        let ty = format!("i{}", kind.width());
        let value = match operation {
            IntegerOperation::Shl => self.op(format!("arith.shli {value}, {count} : {ty}")),
            IntegerOperation::Shr => self.op(format!(
                "arith.{} {value}, {count} : {ty}",
                if kind.signed() { "shrsi" } else { "shrui" }
            )),
            IntegerOperation::RotateLeft | IntegerOperation::RotateRight => {
                let name = if operation == IntegerOperation::RotateLeft {
                    "fshl"
                } else {
                    "fshr"
                };
                self.op(format!(
                    "\"llvm.intr.{name}\"({value}, {value}, {count}) : ({ty}, {ty}, {ty}) -> {ty}"
                ))
            }
            _ => unreachable!("wrapping bit operation"),
        };
        self.materialize(&Ty::Integer(kind), &value)
    }

    fn try_integer(
        &mut self,
        kind: IntegerType,
        count_kind: IntegerType,
        operation: Binary,
        left: &str,
        right: &str,
    ) -> Value {
        let (value, failed, error) = match operation {
            Binary::Add | Binary::Sub | Binary::Mul => {
                let (value, failed) = self.overflowing(kind, operation, left, right);
                (
                    value,
                    failed,
                    self.constant(BuiltinVariant::Overflow.number() as i64),
                )
            }
            Binary::Div | Binary::Rem => {
                let (zero, overflow, minus_one) = self.divisor_flags(kind, left, right);
                let (failed, normalize) = if operation == Binary::Div {
                    let failed = self.op(format!("arith.ori {zero}, {overflow} : i1"));
                    (failed.clone(), failed)
                } else {
                    (
                        zero.clone(),
                        self.op(format!("arith.ori {zero}, {minus_one} : i1")),
                    )
                };
                let overflow_error = self.constant(BuiltinVariant::Overflow.number() as i64);
                let zero_error = self.constant(BuiltinVariant::ZeroDivisor.number() as i64);
                let error = self.op(format!(
                    "arith.select {zero}, {zero_error}, {overflow_error} : i64"
                ));
                (
                    self.divide(kind, operation, left, right, &normalize),
                    failed,
                    error,
                )
            }
            Binary::Shl | Binary::Shr => {
                let invalid = self.shift_invalid(kind, count_kind, right);
                let zero = self.integer_constant(count_kind, 0);
                let count = self.op(format!(
                    "arith.select {invalid}, {zero}, {right} : i{}",
                    count_kind.width()
                ));
                (
                    self.shift(kind, count_kind, operation, left, &count),
                    invalid,
                    self.constant(BuiltinVariant::InvalidShift.number() as i64),
                )
            }
            _ => unreachable!("fallible integer operation"),
        };
        self.numeric_result(kind, &value, &failed, &error)
    }

    pub(super) fn numeric_result(
        &mut self,
        kind: IntegerType,
        value: &str,
        failed: &str,
        error: &str,
    ) -> Value {
        let error_ty = Ty::BuiltinEnum(BuiltinEnum::NumericError);
        let value_ty = Ty::Integer(kind);
        let ty = Ty::Result(Box::new(value_ty.clone()), Box::new(error_ty.clone()));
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
        let value = self.materialize(&value_ty, value);
        let result = self.construct(&ty, Tag::Ok, Some(&value));
        self.transfer(&output, &result);
        self.br(&done);
        self.mark(&done);
        output
    }
}
