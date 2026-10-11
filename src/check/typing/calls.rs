use super::{BuiltinHeader, Call, CallHeader, Elaborator, Symbol};
use crate::{
    ast,
    ir::{Builtin, Ty},
    source::{Diagnostic, Result, Span},
};

impl Elaborator<'_> {
    pub(super) fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        if let Some(path) = callee.path()
            && self.flow.local(callee).is_none()
        {
            if path.names.len() == 1
                && let Some(builtin) = match path.names[0].as_str() {
                    "replace" => Some(Builtin::Replace),
                    "swap" => Some(Builtin::Swap),
                    _ => None,
                }
            {
                let explicit = path.arguments(1, span)?;
                if args.len() != 2 {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "exchange requires two arguments",
                    ));
                }
                let annotation = match explicit {
                    None => None,
                    Some([ast::TypeArg::Type(ty)]) => Some(self.local_type(ty)?),
                    Some(_) => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "exchange requires one type argument",
                        ));
                    }
                };
                if let Some([ast::TypeArg::Type(syntax)]) = explicit {
                    self.facts
                        .uses
                        .insert(span, self.facts.type_use(syntax.span).clone());
                }
                let left = self.expr(&args[0], annotation.as_ref(), true, admitted)?;
                let continuing = self.values.program.inhabited(&left);
                let context = annotation.as_ref().or_else(|| continuing.then_some(&left));
                let right = self.expr(&args[1], context, true, admitted && continuing)?;
                let output = if !continuing || !self.values.program.inhabited(&right) {
                    Ty::Never
                } else if matches!(builtin, Builtin::Replace) {
                    left
                } else {
                    Ty::Unit
                };
                self.facts.calls.insert(
                    span,
                    Call::Exchange {
                        builtin,
                        annotation,
                    },
                );
                return Ok(output);
            }
            if let Some((builtin, application)) =
                self.values.associated_builtin(&path, callee.span)?
            {
                let output = self.builtin(builtin, None, args, span, expected, admitted)?;
                if let Some(mut application) = application {
                    if matches!(builtin, Builtin::ValidateText) {
                        let Call::Builtin { header, .. } = self.facts.call(span) else {
                            unreachable!("associated builtin contract")
                        };
                        let Ty::Result(text, _) = &header.output else {
                            unreachable!("validation result")
                        };
                        application.context = Some(crate::check::value_types::Context {
                            expected: *text.clone(),
                            message: "text alias origin does not match the validation input",
                        });
                    }
                    self.facts.uses.insert(span, application);
                }
                return Ok(output);
            }
            if let Some(associated) = self.values.associated(&path, callee, span)? {
                let prefix = associated.prefix.application.ty.clone();
                self.facts.uses.insert(span, associated.prefix);
                let explicit = path
                    .application
                    .as_ref()
                    .filter(|application| application.prefix == path.names.len())
                    .map(|application| application.arguments);
                return self.function_call(
                    associated.member.function,
                    explicit,
                    Some(prefix),
                    None,
                    args,
                    span,
                    admitted,
                );
            }
            if let Some(constructor) = self.values.constructor(&path, span, expected)? {
                let mut ty = constructor.owner.application.ty.clone();
                let payload = match (&constructor.payload, args) {
                    (Some(expected), [syntax]) => {
                        Some(self.expr(syntax, Some(expected), true, admitted)?)
                    }
                    (None, []) => None,
                    _ => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "wrong number of variant arguments",
                        ));
                    }
                };
                if let Some(payload) = payload {
                    if !self.values.program.inhabited(&payload) {
                        ty = Ty::Never;
                    } else {
                        ty = match (constructor.tag, ty) {
                            (crate::ir::Tag::Ok, Ty::Result(_, error)) => {
                                Ty::Result(Box::new(payload), error)
                            }
                            (crate::ir::Tag::Err, Ty::Result(ok, _)) => {
                                Ty::Result(ok, Box::new(payload))
                            }
                            (_, ty) => ty,
                        };
                    }
                }
                self.facts.constructors.insert(span, constructor);
                self.facts.calls.insert(span, Call::Constructor);
                return Ok(ty);
            }
            if path.names.len() == 1
                && path.application.is_none()
                && let Some(builtin) = match path.names[0].as_str() {
                    "bytes" => Some(Builtin::Bytes),
                    "list" => Some(Builtin::List),
                    "argument" => Some(Builtin::Argument),
                    "read_file" => Some(Builtin::ReadFile),
                    "print_view" => Some(Builtin::PrintView),
                    "print_i64" => Some(Builtin::PrintI64),
                    "print_u64" => Some(Builtin::PrintU64),
                    name => self.values.names.inputs[self.values.module]
                        .standard
                        .and_then(|module| module.intrinsic(name)),
                }
            {
                return self.builtin(builtin, None, args, span, expected, admitted);
            }
            if let Ok(Symbol::Function(function)) =
                self.values
                    .names
                    .symbol(self.values.module, &path.names, span)
            {
                return self.function_call(
                    function,
                    path.arguments(path.names.len(), span)?,
                    None,
                    None,
                    args,
                    span,
                    admitted,
                );
            }
            if path.names.len() <= 2
                && (path.names.len() == 1
                    || self.values.names.inputs[self.values.module]
                        .imports
                        .contains_key(&path.names[0]))
            {
                self.values
                    .names
                    .symbol(self.values.module, &path.names, span)?;
                return Err(Diagnostic::new(span, "T001", "declaration is not callable"));
            }
        }
        let (method_callee, explicit) = match &callee.kind {
            ast::ExprKind::Specialize { base, arguments } => {
                (base.as_ref(), Some(arguments.as_slice()))
            }
            _ => (callee, None),
        };
        if let ast::ExprKind::Field(receiver, method) = &method_callee.kind {
            let receiver_ty = self.expr(receiver, None, true, admitted)?;
            if let Some(member) = self.values.member(&receiver_ty, method, span)? {
                return self.function_call(
                    member.function,
                    explicit,
                    None,
                    Some((receiver_ty, method_callee.span)),
                    args,
                    span,
                    admitted,
                );
            }
            if explicit.is_none() {
                let mut receiver_ty = receiver_ty;
                while let Ty::Reference { referent, .. } = receiver_ty {
                    receiver_ty = *referent;
                }
                let builtin = BuiltinHeader::method(&receiver_ty, method, span)?;
                return self.builtin(builtin, Some(receiver_ty), args, span, expected, admitted);
            }
        }
        if callee.path().is_some_and(|path| path.application.is_some())
            || matches!(callee.kind, ast::ExprKind::Specialize { .. })
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "explicit origin arguments require a resolved function or type",
            ));
        }
        Err(Diagnostic::new(
            span,
            "T010",
            "only resolved functions and methods are callable",
        ))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "source call contract has independent prefix and receiver sites"
    )]
    fn function_call(
        &mut self,
        function: usize,
        explicit: Option<&[ast::TypeArg]>,
        prefix: Option<Ty>,
        receiver: Option<(Ty, Span)>,
        args: &[ast::Expr],
        span: Span,
        admitted: bool,
    ) -> Result<Ty> {
        let header = CallHeader::source(
            self.values.program,
            self.values.function,
            function,
            explicit,
            args.len(),
            receiver.is_some(),
            span,
        )?;
        if let Some(prefix) = &prefix {
            let target = header.ty(&self
                .values
                .program
                .implementation_target(function)
                .expect("associated implementation"));
            self.constrain(prefix, &target, span)?;
        }
        let mut continuing = true;
        let mut syntax_args = args.iter();
        for (id, parameter) in header.signature.params.iter().enumerate() {
            let expected = header.ty(&parameter.ty);
            let actual = if id == 0
                && let Some((ty, _)) = &receiver
            {
                ty.clone()
            } else {
                let syntax = syntax_args.next().expect("checked call arity");
                let context = if let Ty::Reference { referent, .. } = &expected {
                    referent.as_ref()
                } else {
                    &expected
                };
                self.expr(syntax, Some(context), false, admitted && continuing)?
            };
            // Adjustment resolves only descriptor shells here; operational
            // checking must still prove the required storage and authority.
            let actual = self.argument_type(&actual, &expected, span)?;
            self.constrain(&actual, &expected, span)?;
            continuing &= self.values.program.inhabited(&actual);
        }
        let output = if continuing {
            header.ty(&header.signature.result)
        } else {
            Ty::Never
        };
        self.facts.calls.insert(
            span,
            Call::Function {
                function,
                origins: header.origins,
                prefix,
                receiver: receiver.map(|(_, span)| span),
            },
        );
        Ok(output)
    }

    fn argument_type(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<Ty> {
        if !self.values.program.inhabited(actual) {
            return Ok(actual.clone());
        }
        let mut actual = actual;
        while actual.reference_depth() > expected.reference_depth() {
            let Ty::Reference { referent, .. } = actual else {
                unreachable!("reference depth");
            };
            actual = referent;
        }
        if let Ty::Reference { referent, .. } = expected {
            if actual.reference_depth() == expected.reference_depth() {
                let Ty::Reference {
                    referent: inner, ..
                } = actual
                else {
                    unreachable!("reference argument shell");
                };
                actual = inner;
            }
            self.constrain(actual, referent, span)?;
        } else {
            self.constrain(actual, expected, span)?;
        }
        Ok(expected.clone())
    }

    fn builtin(
        &mut self,
        builtin: Builtin,
        receiver: Option<Ty>,
        args: &[ast::Expr],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let header = BuiltinHeader::new(
            self.values.program,
            &mut self.numbers,
            self.values.function,
            builtin,
            receiver.as_ref(),
            expected,
            span,
        )?;
        if header.parameters.len() != args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of builtin arguments",
            ));
        }
        let mut continuing = receiver
            .as_ref()
            .is_none_or(|ty| self.values.program.inhabited(ty));
        for (syntax, (_, expected)) in args.iter().zip(&header.parameters) {
            let context = if let Ty::Reference { referent, .. } = expected {
                referent.as_ref()
            } else {
                expected
            };
            let ty = self.expr(syntax, Some(context), false, admitted && continuing)?;
            let ty = self.argument_type(&ty, expected, syntax.span)?;
            continuing &= self.values.program.inhabited(&ty);
        }
        let output = if continuing {
            header.output.clone()
        } else {
            Ty::Never
        };
        self.facts.calls.insert(
            span,
            Call::Builtin {
                builtin,
                header,
                receiver: receiver.is_some(),
            },
        );
        Ok(output)
    }
}
