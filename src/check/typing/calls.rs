use super::{BuiltinHeader, Call, CallHeader, Elaborator, Symbol};
use crate::{
    ast,
    ir::{Builtin, Ty, TypeVariable},
    source::{Diagnostic, Result, Span},
};

impl Elaborator<'_> {
    pub(super) fn function_value(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
    ) -> Result<Option<Ty>> {
        if self.flow.local(syntax).is_some() {
            return Ok(None);
        }
        let Some(path) = syntax.path() else {
            return Ok(None);
        };
        let span = syntax.span;
        let (function, prefix) =
            if let Some(associated) = self.values.associated(&path, syntax, span)? {
                (associated.member.function, Some(associated.prefix))
            } else {
                match self
                    .values
                    .names
                    .symbol(self.values.module, &path.names, span)
                {
                    Ok(Symbol::Function(function)) => (function, None),
                    Err(error)
                        if path.names.len() == 1
                            || self.values.names.inputs[self.values.module]
                                .imports
                                .contains_key(&path.names[0]) =>
                    {
                        return Err(error);
                    }
                    _ => return Ok(None),
                }
            };
        let (header, mut application) = CallHeader::source(
            self.values.program,
            self.values.names,
            self.values.module,
            self.values.function,
            function,
            if prefix.is_some() {
                path.arguments_for(path.names.len())
            } else {
                path.arguments(path.names.len(), span)?
            },
            self.values.program.signatures[function].params.len(),
            false,
            span,
        )?;
        let prefix = if let Some(prefix) = prefix {
            self.prepare_use(&prefix)?;
            let ty = prefix.application.ty;
            application.arguments.push(ty.clone());
            application.arguments.extend(prefix.application.arguments);
            application
                .type_requirements
                .extend(prefix.application.type_requirements);
            application
                .obligations
                .extend(prefix.application.obligations);
            Some(ty)
        } else {
            None
        };
        let ty = Ty::FunctionPointer(Box::new(crate::ir::PointerContract::closed(
            header
                .signature
                .params
                .iter()
                .map(|p| header.ty(&p.ty))
                .collect(),
            header.ty(&header.signature.result),
        )));
        application.ty = ty.clone();
        let application = crate::check::value_types::TypeUse {
            span,
            application,
            context: None,
        };
        self.prepare_use(&application)?;
        if let Some(prefix) = &prefix {
            let target = header.ty(&self
                .values
                .program
                .implementation_target(function)
                .expect("associated implementation"));
            self.constrain(prefix, &target, span)?;
        }
        if let Some(expected) = expected {
            self.constrain_shape(&ty, expected, span)?;
        }
        self.facts.uses.insert(span, application);
        self.facts.function_values.insert(
            span,
            super::FunctionValue {
                function,
                types: header.types,
                origins: header.origins,
                prefix,
            },
        );
        Ok(Some(ty))
    }

    fn pointer_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let ty = self.expr(callee, None, true, admitted)?;
        let ty = self.resolved(&ty);
        if matches!(ty, Ty::TypeVariable(_)) {
            for arg in args {
                self.expr(arg, None, false, admitted)?;
            }
            return Ok(self.deferred(span));
        }
        let (params, result, mut continuing) = match &ty {
            Ty::FunctionPointer(contract) => {
                (contract.params.clone(), contract.result.clone(), true)
            }
            _ if self.inhabited(&ty) == Some(false) => (vec![], Ty::Never, false),
            _ => {
                return Err(Diagnostic::new(
                    callee.span,
                    "T001",
                    "value is not a function pointer",
                ));
            }
        };
        if continuing && params.len() != args.len() {
            return Err(Diagnostic::new(
                span,
                "T001",
                format!(
                    "function pointer expects {} argument(s), found {}",
                    params.len(),
                    args.len()
                ),
            ));
        }
        let mut unknown = false;
        for (index, arg) in args.iter().enumerate() {
            let contextual = params.get(index);
            let actual = self.expr(arg, contextual, false, admitted && continuing)?;
            if let Some(contextual) = contextual {
                self.constrain(&actual, contextual, arg.span)?;
            }
            unknown |= self.inhabited(&actual).is_none();
            continuing &= self.inhabited(&actual) != Some(false);
        }
        self.facts.calls.insert(span, Call::Pointer);
        if !continuing {
            Ok(Ty::Never)
        } else if unknown {
            if let Some(expected) = expected {
                self.defer_hint(result.clone(), expected.clone(), span);
            }
            Ok(self.deferred_result(result, span))
        } else {
            Ok(result)
        }
    }

    pub(super) fn call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
        expected: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        if let ast::ExprKind::ContextualCase(name) = &callee.kind {
            return self.contextual_case(name, Some(args), span, expected, admitted);
        }
        if let Some(path) = callee.path()
            && self.flow.local(callee).is_none()
        {
            if path.names.len() == 1
                && let Some(builtin @ (Builtin::Replace | Builtin::Swap)) =
                    Builtin::free_function(&path.names[0])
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
                let referent = annotation
                    .clone()
                    .unwrap_or_else(|| self.components.variable(TypeVariable::Call(span, 0)));
                let target = Ty::Reference {
                    origin: crate::ir::origins::Origin::inferred(
                        self.values.function,
                        args[0].span,
                        0,
                    ),
                    access: crate::ir::loans::Access::Exclusive,
                    referent: Box::new(referent.clone()),
                };
                let left = self.expr(&args[0], Some(&target), true, admitted)?;
                let continuing = self.inhabited(&left) != Some(false);
                if continuing {
                    self.constrain_shape(&left, &target, args[0].span)?;
                }
                let right_context = if matches!(builtin, Builtin::Swap) {
                    Ty::Reference {
                        origin: crate::ir::origins::Origin::inferred(
                            self.values.function,
                            args[1].span,
                            0,
                        ),
                        access: crate::ir::loans::Access::Exclusive,
                        referent: Box::new(referent.clone()),
                    }
                } else {
                    referent.clone()
                };
                let right =
                    self.expr(&args[1], Some(&right_context), true, admitted && continuing)?;
                let output = if matches!(builtin, Builtin::Replace) {
                    self.resolved(&referent)
                } else {
                    Ty::Unit
                };
                let output = if !continuing || self.inhabited(&right) == Some(false) {
                    Ty::Never
                } else if self.inhabited(&left).is_none() || self.inhabited(&right).is_none() {
                    self.deferred_result(output, span)
                } else {
                    output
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
                    self.prepare_use(&application)?;
                    self.facts.uses.insert(span, application);
                }
                return Ok(output);
            }
            if let Some(associated) = self.values.associated(&path, callee, span)? {
                self.prepare_use(&associated.prefix)?;
                let prefix = associated.prefix.application.ty.clone();
                self.facts.uses.insert(span, associated.prefix);
                let explicit = path.arguments_for(path.names.len());
                return self.function_call(
                    associated.member.function,
                    explicit,
                    Some(prefix),
                    None,
                    args,
                    span,
                    expected,
                    admitted,
                );
            }
            let inferred_result = if path.names.len() == 1
                && matches!(path.names[0].as_str(), "Ok" | "Err")
                && (expected.is_none_or(|ty| matches!(ty, Ty::TypeVariable(_)))
                    || self.components.has(TypeVariable::Result(span, false)))
            {
                Some(Ty::Result(
                    Box::new(self.components.variable(TypeVariable::Result(span, false))),
                    Box::new(self.components.variable(TypeVariable::Result(span, true))),
                ))
            } else {
                None
            };
            if let (Some(inferred), Some(expected)) = (&inferred_result, expected) {
                self.constrain_shape(inferred, expected, span)?;
            }
            if let Some(constructor) =
                self.values
                    .constructor(&path, span, inferred_result.as_ref().or(expected))?
            {
                return self.construct(constructor, args, span, admitted);
            }
            if path.names.len() == 1
                && path.applications.is_empty()
                && let Some(builtin) = Builtin::free_function(&path.names[0]).or_else(|| {
                    self.values.names.inputs[self.values.module]
                        .standard
                        .and_then(|module| module.intrinsic(&path.names[0]))
                })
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
                    expected,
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
            let receiver_ty = self.resolved(&receiver_ty);
            let mut base_ty = &receiver_ty;
            while let Ty::Reference { referent, .. } = base_ty {
                base_ty = referent;
            }
            if matches!(base_ty, Ty::TypeVariable(_)) {
                for argument in args {
                    self.expr(argument, None, true, admitted)?;
                }
                return Ok(self.deferred(span));
            }
            if explicit.is_none()
                && let Ty::Record(id, _) = base_ty
                && self.values.program.records[*id]
                    .fields
                    .iter()
                    .any(|field| field.name == *method)
            {
                return self.pointer_call(callee, args, span, expected, admitted);
            }
            if let Some(member) = self.values.member(&receiver_ty, method, span)? {
                return self.function_call(
                    member.function,
                    explicit,
                    None,
                    Some((receiver_ty, method_callee.span)),
                    args,
                    span,
                    expected,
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
        if callee
            .path()
            .is_some_and(|path| !path.applications.is_empty())
            || matches!(callee.kind, ast::ExprKind::Specialize { .. })
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "explicit origin arguments require a resolved function or type",
            ));
        }
        self.pointer_call(callee, args, span, expected, admitted)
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
        expected_result: Option<&Ty>,
        admitted: bool,
    ) -> Result<Ty> {
        let (header, mut application) = CallHeader::source(
            self.values.program,
            self.values.names,
            self.values.module,
            self.values.function,
            function,
            explicit,
            args.len(),
            receiver.is_some(),
            span,
        )?;
        if prefix.is_some()
            && let Some(prefix_use) = self.facts.uses.remove(&span)
        {
            application.arguments.push(prefix_use.application.ty);
            application
                .arguments
                .extend(prefix_use.application.arguments);
            application
                .type_requirements
                .extend(prefix_use.application.type_requirements);
            application
                .obligations
                .extend(prefix_use.application.obligations);
        }
        let application = crate::check::value_types::TypeUse {
            span,
            application,
            context: None,
        };
        self.prepare_use(&application)?;
        // Inference may multiply an actual type in INPUT templates too, even
        // when the result erases it. Charge all instantiated validation terms.
        let terms = header
            .signature
            .params
            .iter()
            .map(|p| header.ty(&p.ty))
            .chain(std::iter::once(application.application.ty.clone()))
            .chain(application.application.arguments.iter().cloned())
            .chain(
                application
                    .application
                    .type_requirements
                    .iter()
                    .map(|r| r.ty().clone()),
            )
            .collect();
        self.components.application(span, terms)?;
        self.facts.uses.insert(span, application);
        if let Some(prefix) = &prefix {
            let target = header.ty(&self
                .values
                .program
                .implementation_target(function)
                .expect("associated implementation"));
            self.constrain(prefix, &target, span)?;
        }
        let mut continuing = true;
        let mut unknown = false;
        let mut syntax_args = args.iter();
        for (id, parameter) in header.signature.params.iter().enumerate() {
            let expected = header.ty(&parameter.ty);
            let actual = if id == 0
                && let Some((ty, _)) = &receiver
            {
                ty.clone()
            } else {
                let syntax = syntax_args.next().expect("checked call arity");
                self.expr(syntax, Some(&expected), false, admitted && continuing)?
            };
            let actual = if id == 0 && receiver.is_some() {
                self.receiver_type(&actual, &expected, span)?
            } else {
                actual
            };
            self.constrain(&actual, &expected, span)?;
            unknown |= self.inhabited(&actual).is_none();
            continuing &= self.inhabited(&actual) != Some(false);
        }
        let output = header.ty(&header.signature.result);
        let output = if !continuing {
            Ty::Never
        } else if unknown {
            // A pending argument may diverge. Its call's declared output is a
            // contextual hint, not yet a continuing result.
            if let Some(expected) = expected_result {
                self.defer_hint(output.clone(), expected.clone(), span);
            }
            self.deferred_result(output, span)
        } else {
            if output.has_variables()
                && let Some(expected) = expected_result
            {
                self.constrain(&output, expected, span)?;
            }
            output
        };
        self.facts.calls.insert(
            span,
            Call::Function {
                function,
                types: header.types,
                origins: header.origins,
                prefix,
                receiver: receiver.map(|(_, span)| span),
            },
        );
        Ok(output)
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
        let list_context = if matches!(builtin, Builtin::List) {
            let inferred = if self.components.has(TypeVariable::List(span))
                || !matches!(expected, Some(Ty::List(_)))
            {
                Some(Ty::List(Box::new(
                    self.components.variable(TypeVariable::List(span)),
                )))
            } else {
                None
            };
            if let (Some(inferred), Some(expected @ Ty::List(_))) = (&inferred, expected) {
                self.constrain_shape(inferred, expected, span)?;
            }
            Some(match expected {
                Some(ty @ Ty::List(_)) => ty.clone(),
                _ => inferred.expect("missing List context has a component hole"),
            })
        } else {
            None
        };
        let header = BuiltinHeader::new(
            self.values.program,
            &mut self.numbers,
            self.values.function,
            builtin,
            receiver.as_ref(),
            list_context.as_ref().or(expected),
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
            .is_none_or(|ty| self.inhabited(ty) != Some(false));
        let mut unknown = receiver
            .as_ref()
            .is_some_and(|ty| self.inhabited(ty).is_none());
        for (syntax, expected) in args.iter().zip(&header.parameters) {
            let ty = self.expr(syntax, Some(expected), false, admitted && continuing)?;
            self.constrain(&ty, expected, syntax.span)?;
            unknown |= self.inhabited(&ty).is_none();
            continuing &= self.inhabited(&ty) != Some(false);
        }
        let output = if !continuing {
            Ty::Never
        } else if unknown {
            self.deferred_result(header.output.clone(), span)
        } else {
            header.output.clone()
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
