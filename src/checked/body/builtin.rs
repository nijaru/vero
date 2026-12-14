use super::expr::untyped_number;
use super::*;

impl Body<'_, '_> {
    pub(super) fn builtin(
        &mut self,
        name: &str,
        args: &[&ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let (ty, op, values) = match (name, args) {
            ("assert", [arg]) => (
                Type::Void,
                BuiltinOp::Assert,
                vec![self.argument(arg, 0, ParamIntent::Read, Some(&Type::Bool))?],
            ),
            ("drop", [arg]) => (
                Type::Void,
                BuiltinOp::Drop,
                vec![self.argument(arg, 0, ParamIntent::Take, None)?],
            ),
            ("min" | "max", [left, right]) => {
                let (left, right) =
                    if expected.is_none() && untyped_number(left) && !untyped_number(right) {
                        let right = self.argument(right, 1, ParamIntent::Read, None)?;
                        (
                            self.argument(left, 0, ParamIntent::Read, Some(&right.value.ty))?,
                            right,
                        )
                    } else {
                        let left = self.argument(left, 0, ParamIntent::Read, expected)?;
                        let right =
                            self.argument(right, 1, ParamIntent::Read, Some(&left.value.ty))?;
                        (left, right)
                    };
                if left.value.ty.integer_bounds().is_none() {
                    return Err(invalid(span, "min and max require integer operands"));
                }
                (
                    left.value.ty.clone(),
                    if name == "min" {
                        BuiltinOp::Min
                    } else {
                        BuiltinOp::Max
                    },
                    vec![left, right],
                )
            }
            _ => return Err(invalid(span, "incorrect number of builtin arguments")),
        };
        Ok((ty, C::Call(CallTarget::Builtin(op), values)))
    }

    pub(super) fn convert(
        &mut self,
        target: Type,
        fallible: bool,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        let [arg] = args else {
            return Err(invalid(span, "conversion requires one operand"));
        };
        let argument = self.argument(arg, 0, ParamIntent::Read, None)?;
        if target.integer_bounds().is_none() {
            return Err(invalid(
                span,
                "expected integer types for scalar conversion",
            ));
        }
        if argument.value.ty.integer_bounds().is_none() {
            if matches!(argument.value.ty, Type::F32 | Type::F64) {
                if fallible {
                    let ty = Type::result(target.clone(), Type::NumericError);
                    return Ok((
                        ty,
                        C::Call(
                            CallTarget::Builtin(BuiltinOp::FloatToIntExact { target }),
                            vec![argument],
                        ),
                    ));
                }
                return Err(invalid(
                    span,
                    "float sources convert to integers with from_trunc or try_from_trunc",
                ));
            }
            return Err(invalid(
                span,
                "expected integer types for scalar conversion",
            ));
        }
        let ty = if fallible {
            Type::result(target.clone(), Type::NumericError)
        } else {
            target.clone()
        };
        Ok((
            ty,
            C::Call(
                CallTarget::Builtin(BuiltinOp::Convert { target, fallible }),
                vec![argument],
            ),
        ))
    }

    pub(super) fn read_span_call(base: CheckedExpr, elem: Box<Type>) -> (Type, C) {
        (
            Type::Span(elem),
            C::Call(
                CallTarget::Builtin(BuiltinOp::Span),
                vec![CheckedArgument {
                    parameter: 0,
                    acquisition: Acquisition::Span,
                    value: base,
                }],
            ),
        )
    }

    pub(super) fn integer_method(
        &mut self,
        base: CheckedExpr,
        ty: Type,
        op: IntegerOp,
        explicit: bool,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        if explicit {
            return Err(invalid(span, "integer methods take no type arguments"));
        }
        let acquisition = if let Type::Simd(elem, _) = &ty {
            if elem.integer_layout().is_none() {
                return Err(invalid(span, "integer methods require integer SIMD lanes"));
            }
            Acquisition::Read
        } else {
            Acquisition::Copy
        };
        let mut values = vec![CheckedArgument {
            parameter: 0,
            acquisition,
            value: base,
        }];
        match (op, args) {
            (IntegerOp::CountOnes, []) => {}
            (_, [other]) if op != IntegerOp::CountOnes => {
                values.push(self.argument(other, 1, ParamIntent::Read, Some(&ty))?);
            }
            _ => return Err(invalid(span, "incorrect method arity")),
        }
        Ok((
            ty,
            C::Call(CallTarget::Builtin(BuiltinOp::Integer(op)), values),
        ))
    }

    pub(super) fn try_builtin_method(
        &mut self,
        base: &CheckedExpr,
        name: &str,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        if name == "mul_add" && matches!(base.ty, Type::F32 | Type::F64) {
            let indices = super::call::intrinsic_indices(args, &["a", "b"])?;
            let [left, right] = args else {
                return Err(invalid(span, "mul_add requires two operands"));
            };
            let ty = base.ty.clone();
            let values = vec![
                CheckedArgument {
                    parameter: 0,
                    acquisition: Acquisition::Copy,
                    value: base.clone(),
                },
                self.argument(&left.value, indices[0] + 1, ParamIntent::Read, Some(&ty))?,
                self.argument(&right.value, indices[1] + 1, ParamIntent::Read, Some(&ty))?,
            ];
            return Ok(Some((
                ty,
                C::Call(CallTarget::Builtin(BuiltinOp::MulAdd), values),
            )));
        }
        if let Some(result) = self.reorder_method(base, name, args, span)? {
            return Ok(Some(result));
        }
        let elem = base.ty.element();
        let sequence = elem.is_some() || base.ty == Type::Str;
        let range = Type::Range(Box::new(Type::Int));
        let (op, ty, access, parameter) = match name {
            "to_be_bytes" | "to_le_bytes" if let Some((_, bits)) = base.ty.integer_layout() => {
                let width = (bits / 8) as u8;
                (
                    BuiltinOp::IntegerBytes {
                        width,
                        little: name == "to_le_bytes",
                    },
                    Type::Array {
                        elem: Box::new(Type::U8),
                        len: Box::new(Type::const_integer(i128::from(width))),
                    },
                    Acquisition::Read,
                    None,
                )
            }
            "to_text_radix" if base.ty.integer_bounds().is_some() => (
                BuiltinOp::Text(TextOp::FormatRadix),
                Type::Text,
                Acquisition::Read,
                Some(&Type::Int),
            ),
            "is_ascii_digit"
            | "is_ascii_whitespace"
            | "is_ascii_alphabetic"
            | "is_ascii_alphanumeric"
            | "to_ascii_lowercase"
            | "to_ascii_uppercase"
                if base.ty == Type::U8 =>
            {
                let op = match name {
                    "is_ascii_digit" => AsciiOp::Digit,
                    "is_ascii_whitespace" => AsciiOp::Whitespace,
                    "is_ascii_alphabetic" => AsciiOp::Alphabetic,
                    "is_ascii_alphanumeric" => AsciiOp::Alphanumeric,
                    "to_ascii_lowercase" => AsciiOp::Lowercase,
                    _ => AsciiOp::Uppercase,
                };
                let ty = if matches!(op, AsciiOp::Lowercase | AsciiOp::Uppercase) {
                    Type::U8
                } else {
                    Type::Bool
                };
                (BuiltinOp::Ascii(op), ty, Acquisition::Read, None)
            }
            "len" if sequence => (BuiltinOp::Len, Type::Int, Acquisition::Read, None),
            "is_empty" if sequence => (BuiltinOp::IsEmpty, Type::Bool, Acquisition::Read, None),
            "contains" if let Some(elem) = elem => {
                if !elem.is_equal_in(self.program(), &self.env.generics) {
                    return Err(invalid(span, "contains requires Equal elements"));
                }
                (
                    BuiltinOp::SequenceContains(None),
                    Type::Bool,
                    Acquisition::Read,
                    Some(elem),
                )
            }
            "span" | "as_span"
                if matches!(base.ty, Type::MutSpan(_))
                    || (name == "span"
                        && matches!(
                            base.ty,
                            Type::Array { .. } | Type::Span(_) | Type::List(_)
                        )) =>
            {
                if !args.is_empty() {
                    return Err(invalid(span, "incorrect method arity"));
                }
                return Ok(Some(Self::read_span_call(
                    base.clone(),
                    Box::new(elem.unwrap().clone()),
                )));
            }
            "span_mut"
                if matches!(
                    base.ty,
                    Type::Array { .. } | Type::MutSpan(_) | Type::List(_)
                ) =>
            {
                (
                    BuiltinOp::SpanMut,
                    Type::MutSpan(Box::new(elem.unwrap().clone())),
                    Acquisition::MutSpan,
                    None,
                )
            }
            "to_bits" if matches!(base.ty, Type::F32 | Type::F64) => (
                BuiltinOp::ToBits,
                if base.ty == Type::F32 {
                    Type::U32
                } else {
                    Type::U64
                },
                Acquisition::Copy,
                None,
            ),
            "bytes" if base.ty == Type::Str => (
                BuiltinOp::BytesView,
                Type::Span(Box::new(Type::U8)),
                Acquisition::Read,
                None,
            ),
            "get" if sequence => {
                let elem = elem.cloned().unwrap_or(Type::U8);
                if !self.is_copy(&elem) {
                    return Err(invalid(span, "get requires a Copy element"));
                }
                (
                    BuiltinOp::Get,
                    Type::Option(Box::new(elem)),
                    Acquisition::Read,
                    Some(&Type::Int),
                )
            }
            "slice" | "try_slice" if sequence => {
                let access = if matches!(base.ty, Type::MutSpan(_)) {
                    Acquisition::MutSpan
                } else if matches!(base.ty, Type::Array { .. } | Type::List(_)) {
                    Acquisition::Span
                } else {
                    Acquisition::Read
                };
                let ty = match &base.ty {
                    Type::Array { elem, .. } | Type::List(elem) => Type::Span(elem.clone()),
                    ty => ty.clone(),
                };
                let fallible = name == "try_slice";
                let ty = if fallible {
                    Type::result(ty, Type::SliceError)
                } else {
                    ty
                };
                (BuiltinOp::Slice { fallible }, ty, access, Some(&range))
            }
            "split_at" if elem.is_some() => {
                let (ty, access) = if matches!(base.ty, Type::MutSpan(_) | Type::List(_)) {
                    (
                        Type::MutSpan(Box::new(elem.unwrap().clone())),
                        Acquisition::MutSpan,
                    )
                } else {
                    (
                        Type::Span(Box::new(elem.unwrap().clone())),
                        Acquisition::Span,
                    )
                };
                (
                    BuiltinOp::SplitAt,
                    Type::Tuple(vec![ty.clone(), ty]),
                    access,
                    Some(&Type::Int),
                )
            }
            _ if elem == Some(&Type::U8) && matches!(base.ty, Type::Span(_) | Type::MutSpan(_)) => {
                let (stripped, fallible) = name
                    .strip_prefix("try_")
                    .map_or((name, false), |name| (name, true));
                let (width, scalar) = match stripped {
                    "read_u16_be" | "read_u16_le" => (2, Type::U16),
                    "read_u32_be" | "read_u32_le" => (4, Type::U32),
                    "read_u64_be" | "read_u64_le" => (8, Type::U64),
                    _ => return Ok(None),
                };
                let ty = if fallible {
                    Type::result(scalar, Type::SliceError)
                } else {
                    scalar
                };
                (
                    BuiltinOp::ReadEndian {
                        width,
                        little: stripped.ends_with("_le"),
                        fallible,
                    },
                    ty,
                    Acquisition::Read,
                    Some(&Type::Int),
                )
            }
            _ => return Ok(None),
        };
        if matches!(access, Acquisition::Mut | Acquisition::MutSpan) {
            self.writable_expr(base)?;
        }
        let mut values = vec![CheckedArgument {
            parameter: 0,
            acquisition: access,
            value: base.clone(),
        }];
        let labels: &[&str] = match op {
            BuiltinOp::Text(TextOp::FormatRadix) => &["radix"],
            BuiltinOp::SequenceContains(_) => &["target"],
            BuiltinOp::Get if base.ty == Type::Str => &["i"],
            BuiltinOp::Get => &["index"],
            BuiltinOp::Slice { .. } => &["range"],
            BuiltinOp::SplitAt => &["mid"],
            BuiltinOp::ReadEndian { .. } => &["offset"],
            _ => &[],
        };
        let args = super::call::intrinsic_args(args, labels)?;
        match (parameter, args.as_slice()) {
            (None, []) => {}
            (Some(ty), [arg]) => values.push(self.argument(arg, 1, ParamIntent::Read, Some(ty))?),
            _ => return Err(invalid(span, "incorrect method arity")),
        }
        Ok(Some((ty, C::Call(CallTarget::Builtin(op), values))))
    }
}
