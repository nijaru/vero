use super::*;

pub(super) fn is_untyped_simd_constructor(expr: &ast::Expr) -> bool {
    let mut e = expr;
    while let E::Group(inner) = &e.kind {
        e = inner;
    }
    let E::Call(callee, _) = &e.kind else {
        return false;
    };
    let E::Field(head, method) = &callee.kind else {
        return false;
    };
    matches!(&head.kind, E::Name(name) if name == "Simd" || name == "Mask")
        && matches!(
            method.as_str(),
            "splat" | "from" | "load" | "load_or" | "masked_load" | "prefix"
        )
}

impl Body<'_, '_> {
    fn simd_shape(&self, ty: &Type) -> Option<(Type, Type)> {
        match ty {
            Type::Simd(elem, n) => Some((*elem.clone(), *n.clone())),
            ty if self.is_simd_lane(ty) => Some((ty.clone(), Type::const_integer(1))),
            _ => None,
        }
    }

    /// Check an integer operand with the ordinary contextual int hint, while
    /// recording the lossless widening of any bounded index as a checked op.
    pub(super) fn integer_operand(&mut self, source: &ast::Expr) -> Result<CheckedExpr> {
        self.index_operand(source, Some(&Type::Int))
    }

    pub(super) fn index_operand(
        &mut self,
        source: &ast::Expr,
        hint: Option<&Type>,
    ) -> Result<CheckedExpr> {
        let mut operand = source;
        while let E::Group(inner) = &operand.kind {
            operand = inner;
        }
        let previous = self.widen_index_at.replace(operand.span);
        let result = self.expr(source, hint);
        self.widen_index_at = previous;
        result
    }

    pub(super) fn widen_index(&mut self, value: CheckedExpr) -> CheckedExpr {
        if !matches!(self.normalize(&value.ty), Type::Index(_)) {
            return value;
        }
        let (_, kind) = intrinsic(
            Type::Int,
            BuiltinOp::IndexWiden,
            vec![read_receiver(&value)],
        );
        self.node(value.span, Type::Int, kind)
    }

    pub(super) fn numeric_operand(
        &mut self,
        source: &ast::Expr,
        hint: Option<&Type>,
    ) -> Result<CheckedExpr> {
        if hint.is_some_and(|ty| self.normalize(ty) == Type::Int) {
            return self.integer_operand(source);
        }
        let value = self.expr(source, hint)?;
        Ok(self.widen_index(value))
    }

    /// Wrap a scalar lane expression in `SimdOp::Splat` to match `target`.
    pub(super) fn splat_expr(&mut self, value: CheckedExpr, target: Type) -> CheckedExpr {
        let target = self.normalize(&target);
        if self.normalize(&value.ty) == target {
            return value;
        }
        let span = value.span;
        let (ty, kind) = intrinsic(
            target,
            BuiltinOp::Simd(SimdOp::Splat),
            vec![read_receiver(&value)],
        );
        self.node(span, ty, kind)
    }

    /// Check an operand where either `target` (`Simd[T, N]`) or a scalar of the
    /// exact lane type `T` is accepted, broadcasting `T` via `SimdOp::Splat`.
    pub(super) fn simd_broadcast_operand(
        &mut self,
        source: &ast::Expr,
        target_simd: &Type,
    ) -> Result<CheckedExpr> {
        let target = self.normalize(target_simd);
        let Type::Simd(elem, _) = &target else {
            return self.numeric_operand(source, Some(&target));
        };
        if super::expr::untyped_number(source) {
            let scalar = self.numeric_operand(source, Some(elem))?;
            return Ok(self.splat_expr(scalar, target));
        }
        if is_untyped_simd_constructor(source) {
            return self.expr(source, Some(&target));
        }
        let value = self.numeric_operand(source, None)?;
        let value_ty = self.normalize(&value.ty);
        if value_ty == target {
            Ok(value)
        } else if value_ty == **elem {
            Ok(self.splat_expr(value, target))
        } else {
            self.expect(value.span, &value_ty, Some(&target))?;
            Ok(value)
        }
    }

    pub(super) fn simd_associated(
        &mut self,
        declaration: Declaration,
        head: Option<Vec<Type>>,
        name: &str,
        args: &[&ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let written_type = head.map(|args| match (declaration, args.as_slice()) {
            (Declaration::Index, [n]) => Type::Index(Box::new(n.clone())),
            (Declaration::Mask, [n]) => Type::Mask(Box::new(n.clone())),
            (Declaration::Simd, [elem, n]) => {
                Type::Simd(Box::new(elem.clone()), Box::new(n.clone()))
            }
            _ => unreachable!("checked SIMD type head"),
        });
        let contextual = expected.map(|ty| self.normalize(ty));
        let hint = written_type.as_ref().or(contextual.as_ref());
        let read = ParamIntent::Read;
        let (raw_ty, op, values) = match (declaration, name, args) {
            (Declaration::Index, "new", [source]) => {
                let output = written_type
                    .or(match contextual {
                        Some(output @ Type::Index(_)) => Some(output),
                        Some(Type::Result { ok, .. }) if matches!(*ok, Type::Index(_)) => Some(*ok),
                        _ => None,
                    })
                    .ok_or_else(|| invalid(span, "Index.new needs an Index bound"))?;
                return Ok(intrinsic(
                    Type::result(output, Type::NumericError),
                    BuiltinOp::IndexNew,
                    vec![self.argument(source, 0, read, Some(&Type::Int))?],
                ));
            }
            (Declaration::Mask, "from", [source]) => {
                let array = hint.and_then(Type::mask_width).map(|n| Type::Array {
                    elem: Box::new(Type::Bool),
                    len: Box::new(n),
                });
                let input = self.argument(source, 0, read, array.as_ref())?;
                let Type::Array { elem, len } = self.normalize(&input.value.ty) else {
                    return Err(invalid(input.value.span, "Mask.from requires a bool array"));
                };
                if *elem != Type::Bool {
                    return Err(invalid(input.value.span, "Mask.from requires a bool array"));
                }
                (Type::Mask(len), SimdOp::MaskFrom, vec![input])
            }
            (Declaration::Mask, "prefix", [count]) => {
                let Some(n) = hint.and_then(Type::mask_width) else {
                    return Err(invalid(
                        span,
                        "Mask.prefix needs a Mask result type or explicit width",
                    ));
                };
                let count = self.argument(count, 0, read, Some(&Type::Int))?;
                (Type::Mask(Box::new(n)), SimdOp::MaskPrefix, vec![count])
            }
            (Declaration::Simd, "splat", [source]) => {
                let Some((elem, n)) = hint.and_then(|t| self.simd_shape(t)) else {
                    return Err(invalid(
                        span,
                        "Simd.splat needs a SIMD result type or explicit lane type and width",
                    ));
                };
                let raw = Type::Simd(Box::new(elem.clone()), Box::new(n));
                (
                    raw,
                    SimdOp::Splat,
                    vec![self.argument(source, 0, read, Some(&elem))?],
                )
            }
            (Declaration::Simd, "from", [source]) => {
                let array = hint
                    .and_then(|t| self.simd_shape(t))
                    .map(|(elem, n)| Type::Array {
                        elem: Box::new(elem),
                        len: Box::new(n),
                    });
                let input = self.argument(source, 0, read, array.as_ref())?;
                let Type::Array { elem, len } = self.normalize(&input.value.ty) else {
                    return Err(invalid(input.value.span, "Simd.from requires an array"));
                };
                (Type::Simd(elem, len), SimdOp::FromArray, vec![input])
            }
            (Declaration::Simd, "load", [src, base]) => {
                let Some((elem, n)) = hint.and_then(|t| self.simd_shape(t)) else {
                    return Err(invalid(
                        span,
                        "Simd.load needs a SIMD result type or explicit lane type and width",
                    ));
                };
                let raw = Type::Simd(Box::new(elem.clone()), Box::new(n));
                let src = self.argument(
                    src,
                    0,
                    ParamIntent::RangeRead,
                    Some(&Type::Span(Box::new(elem))),
                )?;
                let base = self.argument(base, 1, read, Some(&Type::Int))?;
                (raw, SimdOp::Load, vec![src, base])
            }
            (Declaration::Simd, "load_or" | "load_partial", [src, base, fill]) => {
                let (op, hint) = if name == "load_partial" {
                    let vector = match contextual.as_ref() {
                        Some(Type::Tuple(items)) if items.len() == 2 => items.first(),
                        _ => None,
                    };
                    (SimdOp::LoadPartial, written_type.as_ref().or(vector))
                } else {
                    (SimdOp::LoadOr, hint)
                };
                let Some((elem, n)) = hint.and_then(|t| self.simd_shape(t)) else {
                    return Err(invalid(
                        span,
                        format!(
                            "Simd.{name} needs a SIMD result type or explicit lane type and width"
                        ),
                    ));
                };
                let raw = Type::Simd(Box::new(elem.clone()), Box::new(n));
                let src = self.argument(
                    src,
                    0,
                    ParamIntent::RangeRead,
                    Some(&Type::Span(Box::new(elem.clone()))),
                )?;
                let base = self.argument(base, 1, read, Some(&Type::Int))?;
                let fill = self.argument(fill, 2, read, Some(&elem))?;
                (raw, op, vec![src, base, fill])
            }
            (Declaration::Simd, "masked_load", [src, base, mask, fallback]) => {
                let simd_hint = hint.filter(|ty| self.simd_shape(ty).is_some());
                let norm_hint = simd_hint.map(|ty| self.normalize(ty));
                let fallback = self.argument(fallback, 3, read, norm_hint.as_ref())?;
                let fb_ty = self.normalize(&fallback.value.ty);
                let Some((elem, n)) = self.simd_shape(&fb_ty) else {
                    return Err(invalid(
                        fallback.value.span,
                        "masked_load fallback must be a SIMD value",
                    ));
                };
                let raw = Type::Simd(Box::new(elem.clone()), Box::new(n.clone()));
                let src = self.argument(
                    src,
                    0,
                    ParamIntent::RangeRead,
                    Some(&Type::Span(Box::new(elem))),
                )?;
                let base = self.argument(base, 1, read, Some(&Type::Int))?;
                let mask_ty = self.normalize(&Type::Mask(Box::new(n)));
                let mask = self.argument(mask, 2, read, Some(&mask_ty))?;
                (raw, SimdOp::MaskedLoad, vec![src, base, mask, fallback])
            }
            _ => {
                return Err(invalid(
                    span,
                    "unknown associated SIMD/Index operation or incorrect argument count",
                ));
            }
        };
        self.checker
            .require_simd_type(&raw_ty, &mut self.env, span)?;
        let result = if let (SimdOp::LoadPartial, Type::Simd(_, n)) = (op, &raw_ty) {
            let mask = Type::Mask(n.clone());
            Type::Tuple(vec![raw_ty, mask])
        } else {
            raw_ty
        };
        Ok(intrinsic(
            self.normalize(&result),
            BuiltinOp::Simd(op),
            values,
        ))
    }

    pub(super) fn simd_method(
        &mut self,
        receiver: &CheckedExpr,
        name: &str,
        written: Option<&[ast::TypeArgument]>,
        args: &[&ast::Expr],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        if !matches!(name, "widen" | "exact" | "round_to") && written.is_some() {
            return Err(invalid(
                span,
                "a SIMD method takes no explicit type arguments",
            ));
        }
        let ty = &self.normalize(&receiver.ty);
        let mut values = vec![read_receiver(receiver)];
        if matches!(ty, Type::Index(_)) && name == "widen" && args.is_empty() {
            let Some([ast::TypeArgument::Type(dest) | ast::TypeArgument::PathArg(dest)]) = written
            else {
                return Err(invalid(
                    span,
                    "widen requires one destination type, e.g. widen.[int]()",
                ));
            };
            let dest = self.ty(dest)?;
            if !ty.can_widen_to(&dest) {
                return Err(invalid(
                    span,
                    format!(
                        "cannot widen {} to {}: expected int, uint, i64, or u64",
                        ty.display_in(self.program(), &self.env.generics),
                        dest.display_in(self.program(), &self.env.generics),
                    ),
                ));
            }
            return Ok(intrinsic(dest, BuiltinOp::Simd(SimdOp::Widen), values));
        }
        if let Some(n) = ty.mask_width() {
            let (result, op) = match (name, args) {
                ("select", [if_true, if_false]) => {
                    // Infer from the typed operand, but emit arguments in source order.
                    let reverse = super::expr::untyped_number(if_true)
                        && !super::expr::untyped_number(if_false);
                    let (first, second) = if reverse {
                        (if_false, if_true)
                    } else {
                        (if_true, if_false)
                    };
                    let expected = expected.map(|t| self.normalize(t));
                    let hint = if super::expr::untyped_number(first) {
                        expected
                            .as_ref()
                            .and_then(|t| self.simd_shape(t))
                            .map(|(elem, _)| elem)
                    } else if is_untyped_simd_constructor(first) {
                        expected.filter(|t| self.simd_shape(t).is_some())
                    } else {
                        None
                    };
                    let first = self.numeric_operand(first, hint.as_ref())?;
                    let first_ty = self.normalize(&first.ty);
                    let Some((elem, width)) = self.simd_shape(&first_ty) else {
                        return Err(invalid(
                            first.span,
                            "Mask.select requires SIMD or scalar lane values",
                        ));
                    };
                    if matches!(first_ty, Type::Simd(..)) {
                        let want_mask = self.normalize(&Type::Mask(Box::new(width)));
                        self.expect(receiver.span, ty, Some(&want_mask))?;
                    }
                    let target = self.normalize(&Type::Simd(Box::new(elem), Box::new(n)));
                    let first = self.splat_expr(first, target.clone());
                    let second = self.simd_broadcast_operand(second, &target)?;
                    let (yes, no) = if reverse {
                        (second, first)
                    } else {
                        (first, second)
                    };
                    values.push(CheckedArgument {
                        parameter: 1,
                        acquisition: Acquisition::Read,
                        value: yes,
                    });
                    values.push(CheckedArgument {
                        parameter: 2,
                        acquisition: Acquisition::Read,
                        value: no,
                    });
                    return Ok(intrinsic(target, BuiltinOp::Simd(SimdOp::Select), values));
                }
                ("extract", [index]) => {
                    values.push(self.argument(
                        index,
                        1,
                        ParamIntent::Read,
                        Some(&Type::Index(Box::new(n))),
                    )?);
                    (Type::Bool, BuiltinOp::Simd(SimdOp::Extract))
                }
                ("any", []) => (Type::Bool, BuiltinOp::Simd(SimdOp::ReduceMax)),
                ("all", []) => (Type::Bool, BuiltinOp::Simd(SimdOp::ReduceMin)),
                ("count", []) => (Type::Int, BuiltinOp::Simd(SimdOp::MaskCount)),
                ("first", []) => (
                    Type::Option(Box::new(Type::Index(Box::new(n)))),
                    BuiltinOp::Simd(SimdOp::MaskFirst),
                ),
                ("to_bits", []) => (Type::U64, BuiltinOp::ToBits),
                _ => return Err(invalid(span, "incorrect Mask method arguments")),
            };
            return Ok(intrinsic(result, op, values));
        }
        let Some((elem, n)) = self.simd_shape(ty) else {
            unreachable!("SIMD method receiver")
        };
        let (result, op) = match (name, args) {
            ("extract", [index]) => {
                values.push(self.argument(
                    index,
                    1,
                    ParamIntent::Read,
                    Some(&Type::Index(Box::new(n))),
                )?);
                (elem, SimdOp::Extract)
            }
            ("replace", [index, value]) => {
                values.push(self.argument(
                    index,
                    1,
                    ParamIntent::Read,
                    Some(&Type::Index(Box::new(n))),
                )?);
                values.push(self.argument(value, 2, ParamIntent::Read, Some(&elem))?);
                (ty.clone(), SimdOp::Replace)
            }
            ("to_array", []) => (
                Type::Array {
                    elem: Box::new(elem),
                    len: Box::new(n),
                },
                SimdOp::ToArray,
            ),
            ("widen", []) => {
                let Some([ast::TypeArgument::Type(dest) | ast::TypeArgument::PathArg(dest)]) =
                    written
                else {
                    return Err(invalid(
                        span,
                        "widen requires one destination lane type, e.g. widen.[i32]()",
                    ));
                };
                let dest = self.ty(dest)?;
                if !elem.can_widen_to(&dest) {
                    return Err(invalid(
                        span,
                        format!(
                            "cannot widen {} to {}: expected a distinct destination covering the entire source range without rounding",
                            elem.display_in(self.program(), &self.env.generics),
                            dest.display_in(self.program(), &self.env.generics),
                        ),
                    ));
                }
                (
                    self.normalize(&Type::Simd(Box::new(dest), Box::new(n))),
                    SimdOp::Widen,
                )
            }
            ("exact", []) => {
                let Some([ast::TypeArgument::Type(dest) | ast::TypeArgument::PathArg(dest)]) =
                    written
                else {
                    return Err(invalid(
                        span,
                        "exact requires one destination lane type, e.g. exact.[u16]()",
                    ));
                };
                let dest = self.ty(dest)?;
                if !dest.is_simd_lane() {
                    return Err(invalid(
                        span,
                        format!(
                            "cannot convert {} with exact to {}: expected a numeric lane type",
                            elem.display_in(self.program(), &self.env.generics),
                            dest.display_in(self.program(), &self.env.generics),
                        ),
                    ));
                }
                (
                    Type::result(
                        self.normalize(&Type::Simd(Box::new(dest), Box::new(n))),
                        Type::NumericError,
                    ),
                    SimdOp::Exact,
                )
            }
            ("round_to", []) => {
                let Some([ast::TypeArgument::Type(dest) | ast::TypeArgument::PathArg(dest)]) =
                    written
                else {
                    return Err(invalid(
                        span,
                        "round_to requires one floating destination lane type, e.g. round_to.[f64]()",
                    ));
                };
                let dest = self.ty(dest)?;
                if !matches!(dest, Type::F32 | Type::F64) {
                    return Err(invalid(
                        span,
                        format!(
                            "round_to requires a floating-point destination (f32 or f64), found {}",
                            dest.display_in(self.program(), &self.env.generics),
                        ),
                    ));
                }
                (
                    self.normalize(&Type::Simd(Box::new(dest), Box::new(n))),
                    SimdOp::RoundTo,
                )
            }
            ("reduce_sum", []) => (elem, SimdOp::ReduceSum),
            ("reduce_wrapping_sum", []) => {
                if elem.integer_layout().is_none() {
                    return Err(invalid(
                        span,
                        "reduce_wrapping_sum requires integer SIMD lanes",
                    ));
                }
                (elem, SimdOp::ReduceWrappingSum)
            }
            ("reduce_min", []) => (elem, SimdOp::ReduceMin),
            ("reduce_max", []) => (elem, SimdOp::ReduceMax),
            ("store", [dst, base]) => {
                values.push(self.argument(
                    dst,
                    1,
                    ParamIntent::RangeMut,
                    Some(&Type::MutSpan(Box::new(elem))),
                )?);
                values.push(self.argument(base, 2, ParamIntent::Read, Some(&Type::Int))?);
                (Type::Void, SimdOp::Store)
            }
            ("masked_store", [dst, base, mask]) => {
                values.push(self.argument(
                    dst,
                    1,
                    ParamIntent::RangeMut,
                    Some(&Type::MutSpan(Box::new(elem))),
                )?);
                values.push(self.argument(base, 2, ParamIntent::Read, Some(&Type::Int))?);
                let mask_ty = self.normalize(&Type::Mask(Box::new(n)));
                values.push(self.argument(mask, 3, ParamIntent::Read, Some(&mask_ty))?);
                (Type::Void, SimdOp::MaskedStore)
            }
            _ => {
                return Err(invalid(
                    span,
                    format!("invalid SIMD method {name} or incorrect argument count"),
                ));
            }
        };
        Ok(intrinsic(result, BuiltinOp::Simd(op), values))
    }
    pub(super) fn has_simd_method(&self, ty: &Type, name: &str) -> bool {
        if matches!(ty, Type::Index(_)) {
            return name == "widen";
        }
        if matches!(ty, Type::Mask(_) | Type::Bool) {
            return matches!(
                name,
                "select" | "any" | "all" | "count" | "first" | "to_bits" | "extract"
            );
        }
        (matches!(ty, Type::Simd(..)) || self.is_simd_lane(ty))
            && matches!(
                name,
                "extract"
                    | "replace"
                    | "to_array"
                    | "widen"
                    | "exact"
                    | "round_to"
                    | "reduce_sum"
                    | "reduce_wrapping_sum"
                    | "reduce_min"
                    | "reduce_max"
                    | "store"
                    | "masked_store"
            )
    }
}

fn intrinsic(ty: Type, op: BuiltinOp, args: Vec<CheckedArgument>) -> (Type, C) {
    (ty, C::Call(CallTarget::Builtin(op), args))
}

fn read_receiver(receiver: &CheckedExpr) -> CheckedArgument {
    CheckedArgument {
        parameter: 0,
        acquisition: Acquisition::Read,
        value: receiver.clone(),
    }
}
