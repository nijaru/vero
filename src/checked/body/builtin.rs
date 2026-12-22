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
            ("trap", []) => (Type::Never, BuiltinOp::Trap, vec![]),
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
                if matches!(ty, Type::Simd(..)) {
                    let arg = self.simd_broadcast_operand(other, &ty)?;
                    values.push(CheckedArgument {
                        parameter: 1,
                        acquisition: Acquisition::Read,
                        value: arg,
                    });
                } else {
                    values.push(self.argument(other, 1, ParamIntent::Read, Some(&ty))?);
                }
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
        written: Option<&[ast::TypeArgument]>,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        if !matches!(name, "read_le" | "read_be") && written.is_some() {
            return Ok(None);
        }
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
            "len" if sequence => (BuiltinOp::Len, Type::Int, Acquisition::Read, None),
            "is_empty" if sequence => (BuiltinOp::IsEmpty, Type::Bool, Acquisition::Read, None),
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
            "read_le" | "read_be"
                if elem == Some(&Type::U8)
                    && matches!(base.ty, Type::Span(_) | Type::MutSpan(_)) =>
            {
                let Some([ast::TypeArgument::Type(dest)]) = written else {
                    return Err(invalid(
                        span,
                        format!(
                            "{name} requires one fixed-width numeric type argument, e.g. {name}[u32](offset)"
                        ),
                    ));
                };
                let scalar = self.ty(dest)?;
                let width = match scalar {
                    Type::I16 | Type::U16 => 2,
                    Type::I32 | Type::U32 | Type::F32 => 4,
                    Type::I64 | Type::U64 | Type::F64 => 8,
                    _ => {
                        return Err(invalid(
                            span,
                            format!(
                                "{name} supports fixed-width multi-byte numerics (i16, i32, i64, u16, u32, u64, f32, f64), found {}",
                                scalar.display_in(self.program(), &self.env.generics),
                            ),
                        ));
                    }
                };
                (
                    BuiltinOp::ReadEndian {
                        width,
                        little: name == "read_le",
                    },
                    Type::result(scalar, Type::SliceError),
                    Acquisition::Read,
                    Some(&Type::Int),
                )
            }
            _ => return Ok(None),
        };
        if matches!(access, Acquisition::Mut | Acquisition::MutSpan) {
            self.reborrow_receiver(base)?;
        }
        let mut values = vec![CheckedArgument {
            parameter: 0,
            acquisition: access,
            value: base.clone(),
        }];
        let labels: &[&str] = match op {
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
