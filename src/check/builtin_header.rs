//! Type-only contracts for the current intrinsic operations.
//!
//! Numeric constraints remain lexical; this resolver never prepares storage,
//! issues loans, or publishes invocation effects. Ordinary intrinsic inputs own
//! their values. Borrowing is explicit in parameter types; dot receivers alone
//! may elaborate the corresponding reference.
use super::{inference::Numbers, result};
use crate::{
    ir::{self, Builtin, CheckedProgram, Ty, origins::Origin},
    source::{Diagnostic, Result, Span},
};

#[derive(Clone)]
pub(super) struct BuiltinHeader {
    pub output: Ty,
    pub receiver: Option<Ty>,
    pub parameters: Vec<Ty>,
}

impl BuiltinHeader {
    pub fn method(name: &str, span: Span) -> Result<Builtin> {
        Ok(match name {
            "mul_add" => Builtin::MulAdd,
            "len" => Builtin::Len,
            "as_bytes" => Builtin::AsBytes,
            "count_scalars" => Builtin::CountScalars,
            "at" => Builtin::ByteAt,
            "slice" => Builtin::Slice,
            "try_slice" => Builtin::TrySlice,
            "view" => Builtin::View,
            "view_mut" => Builtin::ViewMut,
            "split_at_mut" => Builtin::SplitAtMut,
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

    pub fn sequence_view(
        function: usize,
        span: Span,
        owner: Ty,
        access: ir::loans::Access,
    ) -> Self {
        let item = match &owner {
            Ty::List(item) | Ty::Array(item, _) => item.clone(),
            _ => unreachable!("view receiver is a sequence owner"),
        };
        let reference = |referent| Ty::Reference {
            origin: Origin::adjustment(function, span),
            access,
            referent: Box::new(referent),
        };
        Self {
            output: reference(Ty::Slice(item)),
            receiver: Some(reference(owner)),
            parameters: vec![],
        }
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
        let (output, parameters): (Ty, Vec<Ty>) = match builtin {
            Builtin::Replace | Builtin::Swap => {
                unreachable!("exchange has initialized-reference contracts")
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
                (output, vec![source])
            }
            Builtin::AsBytes if receiver.is_none() => {
                let origin = Origin::inferred(function, span, 0);
                (
                    Ty::ByteView(origin),
                    vec![Ty::Reference {
                        origin,
                        access: ir::loans::Access::Shared,
                        referent: Box::new(Ty::Slice(Box::new(Ty::Integer(ir::IntegerType::U8)))),
                    }],
                )
            }
            Builtin::ValidateText => {
                let origin = Origin::inferred(function, span, 0);
                (
                    result(Ty::TextView(origin), Ty::BuiltinEnum(ir::BuiltinEnum::Utf8)),
                    vec![Ty::ByteView(origin)],
                )
            }
            Builtin::TrustedTextView
            | Builtin::FrozenTextView
            | Builtin::FrozenTextLen
            | Builtin::ShareTextBacking => {
                let origin = Origin::inferred(function, span, 0);
                let int = Ty::Integer(ir::IntegerType::Int);
                let mut inputs = vec![Ty::Reference {
                    origin,
                    access: ir::loans::Access::Shared,
                    referent: Box::new(if matches!(builtin, Builtin::TrustedTextView) {
                        Ty::Bytes
                    } else {
                        Ty::TextBacking
                    }),
                }];
                let output = match builtin {
                    Builtin::ShareTextBacking => Ty::TextBacking,
                    Builtin::FrozenTextLen => int,
                    Builtin::FrozenTextView => {
                        inputs.extend([int.clone(), int]);
                        Ty::TextView(origin)
                    }
                    _ => Ty::TextView(origin),
                };
                (output, inputs)
            }
            Builtin::EmptyTextBacking => (Ty::TextBacking, vec![]),
            Builtin::FreezeTextBacking => (result(Ty::TextBacking, Ty::Bytes), vec![Ty::Bytes]),
            Builtin::RecoverTextBytes => {
                (result(Ty::Bytes, Ty::TextBacking), vec![Ty::TextBacking])
            }
            Builtin::TryExtendBytes => (
                Ty::Integer(ir::IntegerType::I64),
                vec![
                    Ty::Reference {
                        origin: Origin::inferred(function, span, 1),
                        access: ir::loans::Access::Exclusive,
                        referent: Box::new(Ty::Bytes),
                    },
                    Ty::ByteView(Origin::inferred(function, span, 0)),
                ],
            ),
            Builtin::TryAppendTextWithin => (
                Ty::Integer(ir::IntegerType::I64),
                vec![
                    Ty::Reference {
                        origin: Origin::inferred(function, span, 0),
                        access: ir::loans::Access::Exclusive,
                        referent: Box::new(Ty::Bytes),
                    },
                    Ty::Integer(ir::IntegerType::Int),
                    Ty::Integer(ir::IntegerType::Int),
                ],
            ),
            Builtin::TryReserveBytes => (
                Ty::Integer(ir::IntegerType::I64),
                vec![
                    Ty::Reference {
                        origin: Origin::inferred(function, span, 1),
                        access: ir::loans::Access::Exclusive,
                        referent: Box::new(Ty::Bytes),
                    },
                    Ty::Integer(ir::IntegerType::Int),
                ],
            ),
            Builtin::TryPushBytes => (
                Ty::Integer(ir::IntegerType::I64),
                vec![
                    Ty::Reference {
                        origin: Origin::inferred(function, span, 1),
                        access: ir::loans::Access::Exclusive,
                        referent: Box::new(Ty::Bytes),
                    },
                    Ty::Integer(ir::IntegerType::U8),
                ],
            ),
            Builtin::ListOperation(_) => {
                let signature = &program.signatures[function];
                (
                    signature.result.clone(),
                    signature
                        .params
                        .iter()
                        .map(|param| param.ty.clone())
                        .collect(),
                )
            }
            Builtin::Trap(_) => (Ty::Never, vec![]),
            Builtin::Bytes => (Ty::Bytes, vec![]),
            Builtin::List => match expected {
                Some(ty @ Ty::List(_)) => (ty.clone(), vec![]),
                _ => unreachable!("lexical elaboration supplies the List component"),
            },
            Builtin::ArgumentCount => (Ty::Integer(ir::IntegerType::Int), vec![]),
            Builtin::Argument => (
                result(Ty::Bytes, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![Ty::Integer(ir::IntegerType::Int)],
            ),
            Builtin::ReadStdin => (
                result(Ty::Bytes, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![Ty::Integer(ir::IntegerType::Int)],
            ),
            Builtin::StdinReadInto => (
                result(
                    Ty::Integer(ir::IntegerType::Int),
                    Ty::BuiltinEnum(ir::BuiltinEnum::Io),
                ),
                vec![Ty::Reference {
                    origin: Origin::inferred(function, span, 0),
                    access: ir::loans::Access::Exclusive,
                    referent: Box::new(Ty::Slice(Box::new(Ty::Integer(ir::IntegerType::U8)))),
                }],
            ),
            Builtin::ReadFile => (
                result(Ty::Bytes, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![
                    Ty::ByteView(Origin::inferred(function, span, 0)),
                    Ty::Integer(ir::IntegerType::Int),
                ],
            ),
            Builtin::PrintView | Builtin::StdoutWriteAll | Builtin::StderrWriteAll => (
                result(Ty::Unit, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![Ty::ByteView(Origin::inferred(function, span, 0))],
            ),
            Builtin::PrintI64
            | Builtin::PrintU64
            | Builtin::PrintInt
            | Builtin::PrintUint
            | Builtin::StdoutWriteInt
            | Builtin::StderrWriteInt => (
                result(Ty::Unit, Ty::BuiltinEnum(ir::BuiltinEnum::Io)),
                vec![Ty::Integer(match builtin {
                    Builtin::PrintI64 => ir::IntegerType::I64,
                    Builtin::PrintU64 => ir::IntegerType::U64,
                    Builtin::PrintInt | Builtin::StdoutWriteInt | Builtin::StderrWriteInt => {
                        ir::IntegerType::Int
                    }
                    Builtin::PrintUint => ir::IntegerType::Uint,
                    _ => unreachable!(),
                })],
            ),
            _ => {
                let receiver = receiver.expect("method receiver");
                let collection = matches!(
                    *receiver,
                    Ty::Bytes
                        | Ty::ByteView(_)
                        | Ty::TextView(_)
                        | Ty::List(_)
                        | Ty::Slice(_)
                        | Ty::Array(..)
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
                        (ty.clone(), vec![ty.clone(), ty])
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
                            vec![parameter]
                        };
                        let output = if policy == ir::ArithmeticPolicy::Try {
                            result(ty, Ty::BuiltinEnum(ir::BuiltinEnum::Numeric))
                        } else {
                            ty
                        };
                        (output, parameters)
                    }
                    Builtin::Len if collection => (Ty::Integer(ir::IntegerType::Int), vec![]),
                    Builtin::AsBytes if matches!(receiver, Ty::TextView(_)) => {
                        let Ty::TextView(origin) = receiver else {
                            unreachable!("text receiver")
                        };
                        (Ty::ByteView(*origin), vec![])
                    }
                    Builtin::CountScalars if matches!(receiver, Ty::TextView(_)) => {
                        (Ty::Integer(ir::IntegerType::Int), vec![])
                    }
                    Builtin::ByteAt if matches!(*receiver, Ty::Bytes | Ty::ByteView(_)) => (
                        Ty::Integer(crate::ir::IntegerType::U8),
                        vec![Ty::Integer(ir::IntegerType::Int)],
                    ),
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
                                Ty::Integer(ir::IntegerType::Int),
                                Ty::Integer(ir::IntegerType::Int),
                            ],
                        )
                    }
                    Builtin::Slice | Builtin::TrySliceElements
                        if matches!(receiver, Ty::Slice(_)) =>
                    {
                        let view = Ty::Reference {
                            origin: Origin::adjustment(function, span),
                            access: ir::loans::Access::Shared,
                            referent: Box::new(receiver.clone()),
                        };
                        let output = if matches!(builtin, Builtin::TrySliceElements) {
                            result(view, Ty::BuiltinEnum(ir::BuiltinEnum::Slice))
                        } else {
                            view
                        };
                        (output, vec![Ty::Integer(ir::IntegerType::Int); 2])
                    }
                    Builtin::View if *receiver == Ty::Bytes => {
                        (Ty::ByteView(Origin::inferred(function, span, 0)), vec![])
                    }
                    Builtin::View | Builtin::ViewMut
                        if matches!(receiver, Ty::List(_) | Ty::Array(..)) =>
                    {
                        let access = if matches!(builtin, Builtin::ViewMut) {
                            ir::loans::Access::Exclusive
                        } else {
                            ir::loans::Access::Shared
                        };
                        return Ok(Self::sequence_view(
                            function,
                            span,
                            receiver.clone(),
                            access,
                        ));
                    }
                    Builtin::SplitAtMut if matches!(receiver, Ty::Slice(_)) => {
                        let child = Ty::Reference {
                            origin: Origin::adjustment(function, span),
                            access: ir::loans::Access::Exclusive,
                            referent: Box::new(receiver.clone()),
                        };
                        (
                            Ty::Tuple(vec![child.clone(), child]),
                            vec![Ty::Integer(ir::IntegerType::Int)],
                        )
                    }
                    Builtin::Set if *receiver == Ty::Bytes => (
                        Ty::Unit,
                        vec![
                            Ty::Integer(ir::IntegerType::Int),
                            Ty::Integer(crate::ir::IntegerType::U8),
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
            let access = if matches!(
                builtin,
                Builtin::Set | Builtin::ViewMut | Builtin::SplitAtMut
            ) {
                ir::loans::Access::Exclusive
            } else if !matches!(ty, Ty::Array(..)) && program.copyable(ty) {
                return ty.clone();
            } else {
                ir::loans::Access::Shared
            };
            Ty::Reference {
                origin: Origin::adjustment(function, span),
                access,
                referent: Box::new(ty.clone()),
            }
        });
        Ok(Self {
            output,
            receiver,
            parameters,
        })
    }
}
