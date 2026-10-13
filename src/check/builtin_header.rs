//! Type-only contracts for the current intrinsic operations.
//!
//! Numeric constraints remain lexical; this resolver never prepares storage,
//! issues loans, or publishes invocation effects. Ordinary intrinsic inputs own
//! their values; the two private byte-storage primitives and dot receivers keep
//! explicit storage contracts rather than borrowing source parameter modes.
use super::{inference::Numbers, result};
use crate::{
    ir::{self, Builtin, CheckedProgram, Passing, Ty, origins::Origin},
    source::{Diagnostic, Result, Span},
};

#[derive(Clone)]
pub(super) struct BuiltinHeader {
    pub output: Ty,
    pub receiver: Option<Passing>,
    pub parameters: Vec<(Passing, Ty)>,
}

impl BuiltinHeader {
    pub fn method(receiver: &Ty, name: &str, span: Span) -> Result<Builtin> {
        Ok(match name {
            "mul_add" => Builtin::MulAdd,
            "len" => Builtin::Len,
            "as_bytes" => Builtin::AsBytes,
            "count_scalars" => Builtin::CountScalars,
            "at" if matches!(receiver, Ty::List(_)) => Builtin::ListAt,
            "at" => Builtin::ByteAt,
            "slice" => Builtin::Slice,
            "try_slice" => Builtin::TrySlice,
            "view" => Builtin::View,
            "push" => Builtin::Push,
            "set" => Builtin::Set,
            _ => Self::integer_method(name)
                .ok_or_else(|| Diagnostic::new(span, "N002", format!("unknown method {name}")))?,
        })
    }

    fn integer_method(name: &str) -> Option<Builtin> {
        if let Some(operation) = match name {
            "rotate_left" => Some(ir::IntegerOperation::RotateLeft),
            "rotate_right" => Some(ir::IntegerOperation::RotateRight),
            _ => None,
        } {
            return Some(Builtin::Integer {
                operation,
                policy: ir::ArithmeticPolicy::Wrapping,
            });
        }
        let (policy, operation) = if let Some(operation) = name.strip_prefix("try_") {
            (ir::ArithmeticPolicy::Try, operation)
        } else if let Some(operation) = name.strip_prefix("wrapping_") {
            (ir::ArithmeticPolicy::Wrapping, operation)
        } else {
            (
                ir::ArithmeticPolicy::Saturating,
                name.strip_prefix("saturating_")?,
            )
        };
        let operation = match operation {
            "add" => ir::IntegerOperation::Add,
            "sub" => ir::IntegerOperation::Sub,
            "mul" => ir::IntegerOperation::Mul,
            "div" => ir::IntegerOperation::Div,
            "neg" => ir::IntegerOperation::Neg,
            "rem" if policy == ir::ArithmeticPolicy::Try => ir::IntegerOperation::Rem,
            "shl" if policy != ir::ArithmeticPolicy::Saturating => ir::IntegerOperation::Shl,
            "shr" if policy != ir::ArithmeticPolicy::Saturating => ir::IntegerOperation::Shr,
            _ => return None,
        };
        Some(Builtin::Integer { operation, policy })
    }

    pub fn new(
        program: &CheckedProgram,
        numbers: &mut Numbers,
        function: usize,
        builtin: Builtin,
        receiver: Option<&Ty>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Self> {
        let (output, parameters): (Ty, Vec<(Passing, Ty)>) = match builtin {
            Builtin::Replace | Builtin::Swap => {
                unreachable!("exchange has initialized-place contracts")
            }
            Builtin::NumericConversion {
                destination,
                policy,
            } => {
                let source = match policy {
                    ir::ConversionPolicy::Checked
                    | ir::ConversionPolicy::Wrapping
                    | ir::ConversionPolicy::Saturating => numbers.integer_variable(span),
                    ir::ConversionPolicy::Truncate | ir::ConversionPolicy::TryTruncate => {
                        let ty = numbers.variable(span);
                        assert!(numbers.floating(&ty));
                        ty
                    }
                    ir::ConversionPolicy::Round | ir::ConversionPolicy::Try => {
                        numbers.variable(span)
                    }
                };
                let output = destination.ty();
                let output = if matches!(
                    policy,
                    ir::ConversionPolicy::Try | ir::ConversionPolicy::TryTruncate
                ) {
                    result(output, Ty::BuiltinEnum(ir::BuiltinEnum::Numeric))
                } else {
                    output
                };
                (output, vec![(Passing::Take, source)])
            }
            Builtin::ValidateText => {
                let origin = Origin::inferred(function, span, 0);
                (
                    result(Ty::TextView(origin), Ty::BuiltinEnum(ir::BuiltinEnum::Utf8)),
                    vec![(Passing::Take, Ty::ByteView(origin))],
                )
            }
            Builtin::TrustedTextView => {
                let origin = Origin::inferred(function, span, 0);
                (
                    Ty::TextView(origin),
                    vec![(
                        Passing::Take,
                        Ty::Reference {
                            origin,
                            access: ir::loans::Access::Shared,
                            referent: Box::new(Ty::Bytes),
                        },
                    )],
                )
            }
            Builtin::CopyTextBytes => (
                Ty::Bytes,
                vec![(
                    Passing::Take,
                    Ty::TextView(Origin::inferred(function, span, 0)),
                )],
            ),
            Builtin::AppendTextBytes => (
                Ty::Unit,
                vec![
                    (Passing::Exclusive, Ty::Bytes),
                    (
                        Passing::Take,
                        Ty::TextView(Origin::inferred(function, span, 0)),
                    ),
                ],
            ),
            Builtin::TryReserveBytes => (
                Ty::Integer(ir::IntegerType::I64),
                vec![
                    (Passing::Exclusive, Ty::Bytes),
                    (Passing::Take, Ty::Integer(ir::IntegerType::U64)),
                ],
            ),
            Builtin::Bytes => (Ty::Bytes, vec![]),
            Builtin::List => match expected {
                Some(ty @ Ty::List(_)) => (ty.clone(), vec![]),
                _ => unreachable!("lexical elaboration supplies the List component"),
            },
            Builtin::Argument => (
                result(Ty::Bytes, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![(Passing::Take, Ty::Integer(crate::ir::IntegerType::U64))],
            ),
            Builtin::ReadFile => (
                result(Ty::Bytes, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![
                    (
                        Passing::Take,
                        Ty::ByteView(Origin::inferred(function, span, 0)),
                    ),
                    (Passing::Take, Ty::Integer(crate::ir::IntegerType::U64)),
                ],
            ),
            Builtin::PrintView => (
                result(Ty::Unit, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![(
                    Passing::Take,
                    Ty::ByteView(Origin::inferred(function, span, 0)),
                )],
            ),
            Builtin::PrintI64 | Builtin::PrintU64 => (
                result(Ty::Unit, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![(
                    Passing::Take,
                    Ty::Integer(if matches!(builtin, Builtin::PrintI64) {
                        ir::IntegerType::I64
                    } else {
                        ir::IntegerType::U64
                    }),
                )],
            ),
            _ => {
                let receiver = receiver.expect("method receiver");
                let collection = matches!(
                    *receiver,
                    Ty::Bytes | Ty::ByteView(_) | Ty::TextView(_) | Ty::List(_)
                );
                match builtin {
                    Builtin::MulAdd
                        if !program.inhabited(receiver) || numbers.floating(receiver) =>
                    {
                        let ty = if program.inhabited(receiver) {
                            receiver.clone()
                        } else {
                            let ty = numbers.variable(span);
                            assert!(numbers.floating(&ty));
                            ty
                        };
                        (
                            ty.clone(),
                            vec![(Passing::Take, ty.clone()), (Passing::Take, ty)],
                        )
                    }
                    Builtin::Integer { operation, policy }
                        if !program.inhabited(receiver) || numbers.integer(receiver) =>
                    {
                        let ty = if program.inhabited(receiver) {
                            receiver.clone()
                        } else {
                            numbers.integer_variable(span)
                        };
                        let parameters = if operation == ir::IntegerOperation::Neg {
                            vec![]
                        } else {
                            let parameter = if matches!(
                                operation,
                                ir::IntegerOperation::Shl
                                    | ir::IntegerOperation::Shr
                                    | ir::IntegerOperation::RotateLeft
                                    | ir::IntegerOperation::RotateRight
                            ) {
                                numbers.integer_variable(span)
                            } else {
                                ty.clone()
                            };
                            vec![(Passing::Take, parameter)]
                        };
                        let output = if policy == ir::ArithmeticPolicy::Try {
                            result(ty, Ty::BuiltinEnum(ir::BuiltinEnum::Numeric))
                        } else {
                            ty
                        };
                        (output, parameters)
                    }
                    Builtin::Len if collection => {
                        (Ty::Integer(crate::ir::IntegerType::U64), vec![])
                    }
                    Builtin::AsBytes if matches!(receiver, Ty::TextView(_)) => {
                        let Ty::TextView(origin) = receiver else {
                            unreachable!("text receiver")
                        };
                        (Ty::ByteView(*origin), vec![])
                    }
                    Builtin::CountScalars if matches!(receiver, Ty::TextView(_)) => {
                        (Ty::Integer(crate::ir::IntegerType::U64), vec![])
                    }
                    Builtin::ByteAt if matches!(*receiver, Ty::Bytes | Ty::ByteView(_)) => (
                        Ty::Integer(crate::ir::IntegerType::U8),
                        vec![(Passing::Take, Ty::Integer(crate::ir::IntegerType::U64))],
                    ),
                    Builtin::ListAt => {
                        let Ty::List(item) = receiver else {
                            unreachable!("resolved list element access requires a List")
                        };
                        (
                            *item.clone(),
                            vec![(Passing::Take, Ty::Integer(crate::ir::IntegerType::U64))],
                        )
                    }
                    Builtin::Slice | Builtin::TrySlice
                        if matches!(*receiver, Ty::Bytes | Ty::ByteView(_) | Ty::TextView(_)) =>
                    {
                        let view = match receiver {
                            Ty::ByteView(origin) => Ty::ByteView(*origin),
                            Ty::TextView(origin) => Ty::TextView(*origin),
                            Ty::Bytes => Ty::ByteView(Origin::inferred(function, span, 0)),
                            _ => unreachable!("slice receiver"),
                        };
                        let output = if matches!(builtin, Builtin::TrySlice) {
                            result(view, Ty::BuiltinEnum(ir::BuiltinEnum::Slice))
                        } else {
                            view
                        };
                        (
                            output,
                            vec![
                                (Passing::Take, Ty::Integer(crate::ir::IntegerType::U64)),
                                (Passing::Take, Ty::Integer(crate::ir::IntegerType::U64)),
                            ],
                        )
                    }
                    Builtin::View if *receiver == Ty::Bytes => {
                        (Ty::ByteView(Origin::inferred(function, span, 0)), vec![])
                    }
                    Builtin::Push if matches!(*receiver, Ty::Bytes | Ty::List(_)) => (
                        Ty::Unit,
                        vec![(
                            Passing::Take,
                            match receiver {
                                Ty::List(item) => *item.clone(),
                                _ => Ty::Integer(crate::ir::IntegerType::U8),
                            },
                        )],
                    ),
                    Builtin::Set if *receiver == Ty::Bytes => (
                        Ty::Unit,
                        vec![
                            (Passing::Take, Ty::Integer(crate::ir::IntegerType::U64)),
                            (Passing::Take, Ty::Integer(crate::ir::IntegerType::U8)),
                        ],
                    ),
                    _ => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "method is not supported on this type",
                        ));
                    }
                }
            }
        };
        let receiver = receiver.map(|ty| {
            if matches!(builtin, Builtin::Push | Builtin::Set) {
                Passing::Exclusive
            } else if program.copyable(ty) {
                Passing::ReadCopy
            } else {
                Passing::Shared
            }
        });
        Ok(Self {
            output,
            receiver,
            parameters,
        })
    }
}
