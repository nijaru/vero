use super::*;

impl Body<'_, '_> {
    /// Check an integer operand with the ordinary contextual int hint, while
    /// recording the lossless widening of any bounded index as a checked op.
    pub(super) fn integer_operand(&mut self, source: &ast::Expr) -> Result<CheckedExpr> {
        let mut operand = source;
        while let E::Group(inner) = &operand.kind {
            operand = inner;
        }
        let previous = self.widen_index_at.replace(operand.span);
        let result = self.expr(source, Some(&Type::Int));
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
        let (ty, op, values) = match (declaration, name, args) {
            (Declaration::Index, "from", [source]) => {
                let Some(output @ Type::Index(_)) = hint else {
                    return Err(invalid(span, "Index.from needs an Index bound"));
                };
                return Ok(intrinsic(
                    output.clone(),
                    BuiltinOp::IndexFrom,
                    vec![self.argument(source, 0, read, Some(&Type::Int))?],
                ));
            }
            (Declaration::Index, "try_from", [source]) => {
                let output = written_type
                    .or(match contextual {
                        Some(Type::Result { ok, .. }) if matches!(*ok, Type::Index(_)) => Some(*ok),
                        _ => None,
                    })
                    .ok_or_else(|| invalid(span, "Index.try_from needs an Index bound"))?;
                return Ok(intrinsic(
                    Type::result(output, Type::NumericError),
                    BuiltinOp::IndexTryFrom,
                    vec![self.argument(source, 0, read, Some(&Type::Int))?],
                ));
            }
            (Declaration::Mask, "from", [source]) => {
                let array = match hint {
                    Some(Type::Mask(n)) => Some(Type::Array {
                        elem: Box::new(Type::Bool),
                        len: n.clone(),
                    }),
                    _ => None,
                };
                let input = self.argument(source, 0, read, array.as_ref())?;
                let Type::Array { elem, len } = self.normalize(&input.value.ty) else {
                    return Err(invalid(input.value.span, "Mask.from requires a bool array"));
                };
                if *elem != Type::Bool {
                    return Err(invalid(input.value.span, "Mask.from requires a bool array"));
                }
                (Type::Mask(len), SimdOp::MaskFrom, vec![input])
            }
            (Declaration::Simd, "splat", [source]) => {
                let Some(ty @ Type::Simd(elem, _)) = hint else {
                    return Err(invalid(
                        span,
                        "Simd.splat needs a SIMD result type or explicit lane type and width",
                    ));
                };
                (
                    ty.clone(),
                    SimdOp::Splat,
                    vec![self.argument(source, 0, read, Some(elem))?],
                )
            }
            (Declaration::Simd, "select", [mask, yes, no]) => {
                let simd_hint = hint.filter(|ty| matches!(ty, Type::Simd(..)));
                let yes = self.argument(yes, 1, read, simd_hint)?;
                let ty = self.normalize(&yes.value.ty);
                let Type::Simd(_, n) = &ty else {
                    return Err(invalid(yes.value.span, "Simd.select requires SIMD values"));
                };
                let mask = self.argument(mask, 0, read, Some(&Type::Mask(n.clone())))?;
                let no = self.argument(no, 2, read, Some(&ty))?;
                (ty, SimdOp::Select, vec![mask, yes, no])
            }
            (Declaration::Simd, "masked_load", [src, base, mask, fallback]) => {
                let simd_hint = hint.filter(|ty| matches!(ty, Type::Simd(..)));
                let fallback = self.argument(fallback, 3, read, simd_hint)?;
                let ty = self.normalize(&fallback.value.ty);
                let Type::Simd(elem, n) = &ty else {
                    return Err(invalid(
                        fallback.value.span,
                        "masked_load fallback must be a SIMD value",
                    ));
                };
                let src = self.argument(src, 0, read, Some(&Type::Span(elem.clone())))?;
                let base = self.argument(base, 1, read, Some(&Type::Int))?;
                let mask = self.argument(mask, 2, read, Some(&Type::Mask(n.clone())))?;
                (ty, SimdOp::MaskedLoad, vec![src, base, mask, fallback])
            }
            _ => {
                return Err(invalid(
                    span,
                    "unknown associated SIMD/Index operation or incorrect argument count",
                ));
            }
        };
        self.checker.require_simd_type(&ty, &mut self.env, span)?;
        Ok(intrinsic(ty, BuiltinOp::Simd(op), values))
    }

    pub(super) fn simd_method(
        &mut self,
        receiver: &CheckedExpr,
        ty: &Type,
        name: &str,
        explicit_fn_args: Option<&[Type]>,
        args: &[&ast::Expr],
        span: Span,
    ) -> Result<(Type, C)> {
        if explicit_fn_args.is_some() {
            return Err(invalid(
                span,
                "a SIMD method takes no explicit type arguments",
            ));
        }
        let mut values = vec![read_receiver(receiver)];
        if let Type::Mask(n) = ty {
            let (result, op) = match (name, args) {
                ("extract", [index]) => {
                    values.push(self.argument(
                        index,
                        1,
                        ParamIntent::Read,
                        Some(&Type::Index(n.clone())),
                    )?);
                    (Type::Bool, BuiltinOp::Simd(SimdOp::Extract))
                }
                ("any", []) => (Type::Bool, BuiltinOp::Simd(SimdOp::ReduceMax)),
                ("all", []) => (Type::Bool, BuiltinOp::Simd(SimdOp::ReduceMin)),
                ("to_bits", []) => (Type::U64, BuiltinOp::ToBits),
                _ => return Err(invalid(span, "incorrect Mask method arguments")),
            };
            return Ok(intrinsic(result, op, values));
        }
        let Type::Simd(elem, n) = ty else {
            unreachable!("SIMD method receiver")
        };
        let cmp = match name {
            "eq" => Some(BinaryOp::Eq),
            "ne" => Some(BinaryOp::Ne),
            "lt" => Some(BinaryOp::Lt),
            "le" => Some(BinaryOp::Le),
            "gt" => Some(BinaryOp::Gt),
            "ge" => Some(BinaryOp::Ge),
            _ => None,
        };
        let (result, op) = match (name, args) {
            (_, [other]) if let Some(cmp) = cmp => {
                values.push(self.argument(other, 1, ParamIntent::Read, Some(ty))?);
                (Type::Mask(n.clone()), SimdOp::Compare(cmp))
            }
            ("extract", [index]) => {
                values.push(self.argument(
                    index,
                    1,
                    ParamIntent::Read,
                    Some(&Type::Index(n.clone())),
                )?);
                (*elem.clone(), SimdOp::Extract)
            }
            ("replace", [index, value]) => {
                values.push(self.argument(
                    index,
                    1,
                    ParamIntent::Read,
                    Some(&Type::Index(n.clone())),
                )?);
                values.push(self.argument(value, 2, ParamIntent::Read, Some(elem))?);
                (ty.clone(), SimdOp::Replace)
            }
            ("reduce_sum", []) => (*elem.clone(), SimdOp::ReduceSum),
            ("reduce_min", []) => (*elem.clone(), SimdOp::ReduceMin),
            ("reduce_max", []) => (*elem.clone(), SimdOp::ReduceMax),
            ("masked_store", [dst, base, mask]) => {
                values.push(self.argument(
                    dst,
                    1,
                    ParamIntent::Mut,
                    Some(&Type::MutSpan(elem.clone())),
                )?);
                values.push(self.argument(base, 2, ParamIntent::Read, Some(&Type::Int))?);
                values.push(self.argument(
                    mask,
                    3,
                    ParamIntent::Read,
                    Some(&Type::Mask(n.clone())),
                )?);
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
}

pub(super) fn has_simd_method(ty: &Type, name: &str) -> bool {
    if matches!(ty, Type::Mask(_)) {
        return matches!(name, "any" | "all" | "to_bits" | "extract");
    }
    matches!(ty, Type::Simd(..))
        && matches!(
            name,
            "eq" | "ne"
                | "lt"
                | "le"
                | "gt"
                | "ge"
                | "extract"
                | "replace"
                | "reduce_sum"
                | "reduce_min"
                | "reduce_max"
                | "masked_store"
        )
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
