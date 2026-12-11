//! Body checking for raw addresses, raw views, and unsafe call permissions.

use super::*;

pub(super) fn is_cast(expr: &ast::Expr) -> bool {
    matches!(&expr.kind, E::Field(_, name) if name == "cast")
}

pub(super) fn reject_void_argument(args: Option<&[Type]>, span: Span) -> Result<()> {
    if args.is_some_and(|args| args.contains(&Type::CVoid)) {
        Err(invalid(
            span,
            "CVoid is only permitted as a raw pointer pointee",
        ))
    } else {
        Ok(())
    }
}

fn raw(ty: Type, op: RawOp, args: Vec<CheckedArgument>) -> (Type, C) {
    (ty, C::Call(CallTarget::Builtin(BuiltinOp::Raw(op)), args))
}

fn positional(args: &[ast::Argument]) -> Result<Vec<&ast::Expr>> {
    args.iter()
        .map(|arg| {
            if arg.name.is_some() {
                Err(invalid(arg.value.span, "expected a positional argument"))
            } else {
                Ok(&arg.value)
            }
        })
        .collect()
}

impl Body<'_, '_> {
    pub(super) fn unsafe_block(
        &mut self,
        source: &ast::Block,
        expected: Option<&Type>,
    ) -> Result<(Type, C)> {
        let previous = std::mem::replace(&mut self.in_unsafe, true);
        let block = self.block(source, expected, true);
        self.in_unsafe = previous;
        let block = block?;
        Ok((block.ty.clone(), C::Block(block)))
    }

    fn require_unsafe(&self, span: Span, operation: &str) -> Result<()> {
        if self.in_unsafe {
            Ok(())
        } else {
            Err(Diagnostic::invalid(
                "V1040",
                format!("{operation} requires an unsafe context (use unsafe {{ ... }})"),
            )
            .at(span))
        }
    }

    pub(super) fn require_callable_unsafe(&self, abi: CallableAbi, span: Span) -> Result<()> {
        match abi {
            CallableAbi::Native => Ok(()),
            CallableAbi::Unsafe => self.require_unsafe(span, "calling an unsafe fn"),
            CallableAbi::C => self.require_unsafe(span, "calling an extern \"C\" fn"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn ffi_associated(
        &mut self,
        decl: Declaration,
        head: Option<Vec<Type>>,
        name: &str,
        explicit: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        let explicit = explicit.unwrap_or_default();
        let head = head.as_deref().unwrap_or_default();
        match decl {
            Declaration::CInteger(alias)
                if matches!(name, "from" | "try_from")
                    && head.is_empty()
                    && explicit.is_empty() =>
            {
                self.convert(alias.ty(), name == "try_from", &positional(args)?, span)
            }
            Declaration::RawPtr(mutable)
                if name == "null" && args.is_empty() && explicit.is_empty() =>
            {
                let hint = expected.map(|t| self.normalize(t));
                let elem = match (head, hint.as_ref()) {
                    ([elem], _) => elem.clone(),
                    ([], Some(Type::RawPtr(m, elem))) if *m == mutable => *elem.clone(),
                    _ => {
                        return Err(invalid(
                            span,
                            "null() requires one pointee type or an expected raw pointer type",
                        ));
                    }
                };
                Ok(raw(
                    Type::RawPtr(mutable, Box::new(elem)),
                    RawOp::Null,
                    vec![],
                ))
            }
            Declaration::RawSpan(mutable)
                if name == "from_raw_parts" || (name == "from_static_raw_parts" && !mutable) =>
            {
                self.raw_span(mutable, name, head, explicit, args, expected, span)
            }
            _ => Err(invalid(
                span,
                "unknown low-level associated function or incorrect arguments",
            )),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn raw_span(
        &mut self,
        mutable: bool,
        name: &str,
        head: &[Type],
        explicit: &[Type],
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        self.require_unsafe(span, name)?;
        let static_view = name == "from_static_raw_parts";
        let labels: &[_] = if static_view {
            &["ptr", "len"]
        } else {
            &["owner", "ptr", "len"]
        };
        if args.len() != labels.len()
            || head.len() > 1
            || explicit.len() > usize::from(!static_view)
        {
            return Err(invalid(span, "incorrect raw span constructor arguments"));
        }
        let hint = expected.map(|ty| self.normalize(ty));
        let hint = head.first().or(match hint.as_ref() {
            Some(Type::Span(elem)) if !mutable => Some(elem.as_ref()),
            Some(Type::MutSpan(elem)) if mutable => Some(elem.as_ref()),
            _ => None,
        });
        let ptr_ty = hint.map(|ty| Type::RawPtr(mutable, Box::new(ty.clone())));
        let mut elem = None;
        let mut checked = Vec::new();
        let mut seen = BTreeSet::new();
        for (written, arg) in args.iter().enumerate() {
            let parameter = match arg.name.as_deref() {
                Some(label) => labels
                    .iter()
                    .position(|&p| p == label)
                    .ok_or_else(|| invalid(arg.value.span, "unknown raw span parameter"))?,
                None => written,
            };
            if !seen.insert(parameter) {
                return Err(invalid(arg.value.span, "duplicate raw span argument"));
            }
            let label = labels[parameter];
            let (intent, expected) = match label {
                "owner" if mutable => (ParamIntent::Mut, explicit.first()),
                "owner" => (ParamIntent::Read, explicit.first()),
                "ptr" => (ParamIntent::Read, ptr_ty.as_ref()),
                _ => (ParamIntent::Read, Some(&Type::Int)),
            };
            let arg = self.argument(&arg.value, parameter, intent, expected)?;
            if label == "ptr" {
                let Type::RawPtr(m, pointee) = self.normalize(&arg.value.ty) else {
                    return Err(invalid(arg.value.span, "raw span requires a raw pointer"));
                };
                if *pointee == Type::CVoid {
                    return Err(invalid(
                        arg.value.span,
                        "CVoid cannot be an element of a raw span",
                    ));
                }
                if m != mutable {
                    return Err(invalid(
                        arg.value.span,
                        "pointer mutability does not match the raw span",
                    ));
                }
                elem = Some(pointee);
            }
            checked.push(arg);
        }
        let elem = elem.unwrap();
        let ty = if mutable {
            Type::MutSpan(elem)
        } else {
            Type::Span(elem)
        };
        Ok(raw(
            ty,
            if static_view {
                RawOp::FromStaticRawParts
            } else {
                RawOp::FromRawParts
            },
            checked,
        ))
    }

    pub(super) fn raw_call_generics(
        &mut self,
        written: Option<&[TypeArgument]>,
        pointee: bool,
        span: Span,
    ) -> Result<Option<Vec<Type>>> {
        let args = written
            .map(|args| self.resolve_explicit_type_args(args, pointee))
            .transpose()?;
        if !pointee {
            reject_void_argument(args.as_deref(), span)?;
        }
        Ok(args)
    }

    pub(super) fn raw_method_with_generics(
        &mut self,
        base: &CheckedExpr,
        name: &str,
        written: Option<&[TypeArgument]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        match self.normalize(&base.ty) {
            Type::RawPtr(..) => (),
            Type::Span(_) if name == "as_ptr" => (),
            Type::MutSpan(_) if name == "as_mut_ptr" => (),
            _ => return Ok(None),
        }
        let explicit = self.raw_call_generics(written, name == "cast", span)?;
        self.raw_method(base, name, explicit.as_deref(), args, expected, span)
    }

    fn raw_method(
        &mut self,
        base: &CheckedExpr,
        name: &str,
        explicit: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        let explicit = explicit.unwrap_or_default();
        let recv = self.normalize(&base.ty);
        if !matches!(recv, Type::RawPtr(..)) {
            reject_void_argument(Some(explicit), span)?;
        }
        let (result, op, access, parameter) = match &recv {
            Type::Span(elem) if name == "as_ptr" => (
                Type::RawPtr(false, elem.clone()),
                RawOp::SpanAddress,
                Acquisition::Read,
                None,
            ),
            Type::MutSpan(elem) if name == "as_mut_ptr" => {
                self.writable_expr(base)?;
                (
                    Type::RawPtr(true, elem.clone()),
                    RawOp::SpanAddress,
                    Acquisition::Mut,
                    None,
                )
            }
            Type::RawPtr(m, elem) => match name {
                "is_null" => (Type::Bool, RawOp::IsNull, Acquisition::Copy, None),
                "as_ptr" if *m => (
                    Type::RawPtr(false, elem.clone()),
                    RawOp::Cast,
                    Acquisition::Copy,
                    None,
                ),
                "cast" => {
                    let hint = expected.map(|t| self.normalize(t));
                    let target = match (explicit, hint.as_ref()) {
                        ([ty], _) => ty.clone(),
                        ([], Some(Type::RawPtr(target_m, ty))) if target_m == m => *ty.clone(),
                        _ => {
                            return Err(invalid(
                                span,
                                "cast requires one pointee type or an expected raw pointer type",
                            ));
                        }
                    };
                    (
                        Type::RawPtr(*m, Box::new(target)),
                        RawOp::Cast,
                        Acquisition::Copy,
                        None,
                    )
                }
                "read" | "read_copy" | "offset" | "read_move" | "write" | "write_init"
                | "write_replace" | "read_volatile" | "write_volatile" => {
                    self.require_unsafe(span, name)?;
                    if **elem == Type::CVoid {
                        return Err(invalid(
                            span,
                            "CVoid has no dereference or element offset operations",
                        ));
                    }
                    if name != "offset" && elem.may_carry_view(self.program(), &self.env.generics) {
                        return Err(unsupported(
                            span,
                            "raw value access to a potentially view-bearing pointee",
                        ));
                    }
                    let (ty, op, arg) = match name {
                        "offset" => (
                            recv.clone(),
                            RawOp::Offset(*elem.clone()),
                            Some((ParamIntent::Read, Type::Int)),
                        ),
                        "read" | "read_copy" => {
                            if !self.is_copy(elem) {
                                return Err(invalid(span, "raw read_copy requires a Copy pointee"));
                            }
                            (*elem.clone(), RawOp::Read, None)
                        }
                        "read_volatile" => {
                            if !self.is_copy(elem) {
                                return Err(invalid(
                                    span,
                                    "raw read_volatile requires a Copy pointee",
                                ));
                            }
                            (*elem.clone(), RawOp::ReadVolatile, None)
                        }
                        "write_volatile" if *m => {
                            if !self.is_copy(elem) {
                                return Err(invalid(
                                    span,
                                    "raw write_volatile requires a Copy pointee",
                                ));
                            }
                            (
                                Type::Void,
                                RawOp::WriteVolatile,
                                Some((ParamIntent::Read, *elem.clone())),
                            )
                        }
                        "read_move" if *m => (*elem.clone(), RawOp::Read, None),
                        "write" | "write_init" if *m => (
                            Type::Void,
                            RawOp::WriteInit,
                            Some((ParamIntent::Take, *elem.clone())),
                        ),
                        "write_replace" if *m => (
                            *elem.clone(),
                            RawOp::WriteReplace,
                            Some((ParamIntent::Take, *elem.clone())),
                        ),
                        _ => return Err(invalid(span, "raw move or write requires MutPtr")),
                    };
                    (ty, op, Acquisition::Copy, arg)
                }
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        if !explicit.is_empty() && name != "cast" {
            return Err(invalid(span, "raw method does not take type arguments"));
        }
        let mut checked = vec![CheckedArgument {
            parameter: 0,
            acquisition: access,
            value: base.clone(),
        }];
        match (parameter, positional(args)?.as_slice()) {
            (None, []) => (),
            (Some((intent, ty)), [arg]) => {
                checked.push(self.argument(arg, 1, intent, Some(&ty))?)
            }
            _ => return Err(invalid(span, "incorrect raw method arity")),
        }
        Ok(Some(raw(result, op, checked)))
    }
}
