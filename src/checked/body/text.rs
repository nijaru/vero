use super::*;

impl Body<'_, '_> {
    pub(super) fn coerce_expr(
        &mut self,
        mut value: CheckedExpr,
        expected: Option<&Type>,
    ) -> Result<CheckedExpr> {
        // In a void block a final call without a semicolon is a tail. Give
        // the same actionable diagnostic as the discarded statement form.
        if expected == Some(&Type::Void) && !matches!(value.ty, Type::Void | Type::Never) {
            self.check_must_use(&value)?;
        }
        if let Some(expected) = expected
            && expected.boxed_callable().is_some()
        {
            return self.erase_owner(value, expected);
        }
        if expected.is_some_and(|ty| self.normalize(ty) == Type::Str) {
            value = self.borrow_str(value);
        }
        self.expect(value.span, &value.ty, expected)?;
        Ok(value)
    }

    pub(super) fn borrow_str(&mut self, value: CheckedExpr) -> CheckedExpr {
        let b = self.program().builtins;
        let function = match self.normalize(&value.ty) {
            Type::Text => b.text_view,
            Type::TextBuilder => b.builder_view,
            _ => return value,
        };
        self.node(
            value.span,
            Type::Str,
            C::Call(
                CallTarget::Function(function, vec![]),
                vec![CheckedArgument {
                    parameter: 0,
                    acquisition: Acquisition::Read,
                    value,
                }],
            ),
        )
    }

    pub(super) fn forward_text_method(&mut self, value: CheckedExpr, name: &str) -> CheckedExpr {
        if self.normalize(&value.ty) == Type::Text
            && matches!(
                name,
                "lines"
                    | "split"
                    | "split_once"
                    | "rsplit_once"
                    | "find"
                    | "rfind"
                    | "is_char_boundary"
                    | "to_ascii_lowercase"
                    | "to_ascii_uppercase"
                    | "replace"
                    | "trim_start"
                    | "trim_end"
                    | "trim"
                    | "trim_ascii"
                    | "starts_with"
                    | "ends_with"
                    | "contains"
                    | "strip_prefix"
                    | "strip_suffix"
                    | "slice"
                    | "try_slice"
                    | "bytes"
            )
        {
            self.borrow_str(value)
        } else {
            value
        }
    }

    pub(super) fn parse_number(
        &mut self,
        target: Type,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<(Type, C)> {
        let integer = target.integer_bounds().is_some();
        let labels: &[&str] = if integer { &["s", "radix"] } else { &["s"] };
        let indices = super::call::intrinsic_indices(args, labels)?;
        if !indices.contains(&0) || args.len() > labels.len() {
            return Err(invalid(
                span,
                "incorrect number of numeric parsing arguments",
            ));
        }
        let mut arguments = Vec::new();
        for (arg, index) in args.iter().zip(indices) {
            let ty = if index == 0 { Type::Str } else { Type::Int };
            arguments.push(self.argument(&arg.value, index, ParamIntent::Read, Some(&ty))?);
        }
        let b = self.program().builtins;
        let error = if integer {
            if args.len() == 1 {
                arguments.push(CheckedArgument {
                    parameter: 1,
                    acquisition: Acquisition::Read,
                    value: self.node(span, Type::Int, C::Literal(Constant::Integer(10))),
                });
            }
            b.parse_int_error
        } else {
            b.parse_float_error()
        };
        // The scalar parse operation is specialized by its checked success type.
        Ok((
            Type::result(target, Type::Enum(error, vec![])),
            C::Call(CallTarget::Builtin(BuiltinOp::ParseInt), arguments),
        ))
    }

    pub(super) fn interpolate(
        &mut self,
        parts: &[ast::Interpolation],
        span: Span,
        expected: Option<&Type>,
    ) -> Result<(Type, C)> {
        if expected.is_some_and(|ty| matches!(self.normalize(ty), Type::Text | Type::Str)) {
            let args = self.display_fields(parts, span, None)?;
            return Ok((
                Type::Text,
                C::Call(CallTarget::Builtin(BuiltinOp::Interpolate(vec![])), args),
            ));
        }

        let mut fields = Vec::with_capacity(parts.len());
        for part in parts {
            fields.push(match part {
                ast::Interpolation::Text(text) => {
                    self.node(span, Type::Str, C::Literal(Constant::Str(text.clone())))
                }
                ast::Interpolation::Expression(expr) => {
                    let field = self.expr(expr, None)?;
                    let field = self.borrow_str(field);
                    if !self.is_copy(&field.ty) || !self.is_display(&field.ty) {
                        return Err(invalid(
                            expr.span,
                            "a format field must be text or implement Copy and Display",
                        )
                        .hint("Use an explicit Text result to render an owned string now."));
                    }
                    self.own(field)?
                }
            });
        }
        let value = self.format_tree(fields, span);
        Ok((value.ty, value.kind))
    }

    fn format_tree(&mut self, mut fields: Vec<CheckedExpr>, span: Span) -> CheckedExpr {
        if fields.len() > 2 {
            let right = fields.split_off(fields.len() / 2);
            fields = vec![
                self.format_tree(fields, span),
                self.format_tree(right, span),
            ];
        }
        let node = self.program().builtins.format_nodes[fields.len()];
        let types = fields.iter().map(|field| field.ty.clone()).collect();
        self.node(
            span,
            Type::Struct(node, types),
            C::Record(node, fields.into_iter().enumerate().collect()),
        )
    }

    fn display_fields(
        &mut self,
        parts: &[ast::Interpolation],
        span: Span,
        pack: Option<usize>,
    ) -> Result<Vec<CheckedArgument>> {
        let mut args = Vec::new();
        for (index, part) in parts.iter().enumerate() {
            let parameter = pack.unwrap_or(index);
            args.push(match part {
                // The lexer includes empty fragments around adjacent fields.
                // They are not writes, but an empty literal is still one value.
                ast::Interpolation::Text(text)
                    if pack.is_some() && parts.len() > 1 && text.is_empty() =>
                {
                    continue;
                }
                ast::Interpolation::Text(text) => CheckedArgument {
                    parameter,
                    acquisition: Acquisition::Read,
                    value: self.node(span, Type::Str, C::Literal(Constant::Str(text.clone()))),
                },
                ast::Interpolation::Expression(expr) => {
                    let arg = self.argument(expr, parameter, ParamIntent::Read, None)?;
                    if !self.is_display(&arg.value.ty) {
                        return Err(invalid(expr.span, "interpolation requires Display"));
                    }
                    arg
                }
            });
        }
        Ok(args)
    }

    pub(super) fn print_arguments(
        &mut self,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<(Type, C)> {
        let b = self.program().builtins;
        use crate::checked::print_slot::{CONTINUATION, VALUE, WRITER};
        let mut values = Vec::new();
        let mut destination = None;
        let mut options = [false; 2];
        for arg in args {
            let parameter = match arg.name.as_deref() {
                None => VALUE,
                Some("to") => {
                    if destination.is_some() {
                        return Err(invalid(arg.value.span, "duplicate printing option"));
                    }
                    let mut writer = self.argument(&arg.value, WRITER, ParamIntent::Mut, None)?;
                    // Choose against declared bounds, never the specialized type.
                    let tr = [b.text_sink_trait, b.write_trait]
                        .into_iter()
                        .map(|trait_id| TraitRef {
                            trait_id,
                            args: vec![],
                        })
                        .find(|tr| {
                            writer
                                .value
                                .ty
                                .implements_trait(self.program(), &self.env.generics, tr)
                        })
                        .ok_or_else(|| {
                            invalid(
                                arg.value.span,
                                "print destination requires Write or TextSink",
                            )
                        })?;
                    if tr.trait_id == b.text_sink_trait {
                        writer.parameter = crate::checked::print_slot::SINK;
                    }
                    destination = Some(self.normalize(&Type::AssocProj {
                        base: Box::new(writer.value.ty.clone()),
                        trait_ref: tr,
                        assoc: "Error".into(),
                    }));
                    values.push(writer);
                    continue;
                }
                Some("sep") => 0,
                Some("end") => 1,
                Some(_) => return Err(invalid(arg.value.span, "unknown printing option")),
            };
            if parameter < 2 && std::mem::replace(&mut options[parameter], true) {
                return Err(invalid(arg.value.span, "duplicate printing option"));
            }
            if parameter == VALUE
                && let E::Interpolated(parts) = &arg.value.kind
            {
                let mut fields = self.display_fields(parts, arg.value.span, Some(CONTINUATION))?;
                if let Some(first) = fields.first_mut() {
                    first.parameter = VALUE;
                    values.extend(fields);
                    continue;
                }
            }
            let operand = match &arg.value.kind {
                E::Spread(inner) if parameter == VALUE => inner.as_ref(),
                E::Spread(_) => {
                    return Err(invalid(arg.value.span, "spread requires a pack parameter"));
                }
                _ => &arg.value,
            };
            let value = self.argument(
                operand,
                parameter,
                ParamIntent::Read,
                (parameter < 2).then_some(&Type::Str),
            )?;
            if parameter == VALUE && !self.is_display(&value.value.ty) {
                return Err(invalid(arg.value.span, "printing requires Display"));
            }
            if matches!(arg.value.kind, E::Spread(_)) {
                self.record_pack_use(&value.value)?;
            }
            values.push(value);
        }
        for (parameter, default) in [" ", "\n"].into_iter().enumerate() {
            if !options[parameter] {
                values.push(CheckedArgument {
                    parameter,
                    acquisition: Acquisition::Read,
                    value: self.node(span, Type::Str, C::Literal(Constant::Str(default.into()))),
                });
            }
        }
        let error = destination.unwrap_or_else(|| Type::Enum(b.io_error_enum, vec![]));
        Ok((
            Type::result(Type::Void, error),
            C::Call(
                CallTarget::Builtin(BuiltinOp::Print {
                    sink: None,
                    write: None,
                    renders: vec![],
                }),
                values,
            ),
        ))
    }

    fn is_display(&self, ty: &Type) -> bool {
        ty.implements_trait(
            self.program(),
            &self.env.generics,
            &TraitRef {
                trait_id: self.program().builtins.display_trait,
                args: vec![],
            },
        )
    }
}
