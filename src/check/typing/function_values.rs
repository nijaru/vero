use super::{CallHeader, Elaborator, Symbol};
use crate::{
    ast,
    check::{
        call_header::ApplicationKind, type_application::TypeApplication, value_types::TypeUse,
    },
    ir::{
        PointerContract, Ty,
        origins::{Bounds, Origin, Owner},
        parameters::{Argument, TypeParameter, TypeRequirement},
    },
    source::{Diagnostic, Result, Span},
};

impl Elaborator<'_> {
    pub(super) fn closure_value(
        &mut self,
        syntax: &ast::Function,
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Ty> {
        let expected = expected.map(|ty| self.resolved(ty));
        if !matches!(expected, Some(Ty::FunctionPointer(_))) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "fn[] currently requires a known fnptr destination",
            ));
        }
        let function = self.flow.closures[&syntax.span];
        let program = self.values.program;
        let enclosing = self.values.function;
        let parameters = &program.signatures[enclosing].parameters;
        let owner = Owner::Function(enclosing);
        // Lexical arguments are fixed even if only the literal body uses
        // them. Only the literal's newly elided origins are invocation binders.
        let types = (0..parameters.types.len())
            .map(|index| Ty::Parameter(TypeParameter { owner, index }))
            .collect();
        let origins = (0..program.signatures[function].parameters.origins.len())
            .map(|index| {
                if index < parameters.origins.len() {
                    Origin::Parameter { owner, index }
                } else {
                    Origin::inferred(enclosing, span, index)
                }
            })
            .collect();
        let header = CallHeader::new(program, function, types, origins);
        header.check_contract_size(&header.types, span)?;
        let application = TypeApplication {
            ty: header.ty(&header.signature.result),
            arguments: header.types.clone(),
            type_requirements: vec![],
            obligations: Default::default(),
        };
        self.pointer_value(header, application, None, span, expected.as_ref())
    }

    pub(super) fn function_value(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
    ) -> Result<Option<Ty>> {
        if !self.classify_brackets(syntax)? {
            return Ok(Some(self.deferred(syntax.span)));
        }
        if self.facts.indices.contains(&syntax.span) || self.flow.local(syntax).is_some() {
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
        let arguments = if prefix.is_some() {
            path.arguments_for(path.names.len())
        } else {
            path.arguments(path.names.len(), span)?
        };
        self.declared_function_value(function, arguments, prefix, span, expected)
            .map(Some)
    }

    fn declared_function_value(
        &mut self,
        function: usize,
        arguments: Option<&[ast::TypeArg]>,
        prefix: Option<TypeUse>,
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Ty> {
        let (header, application) = CallHeader::source(
            self.values.program,
            self.values.names,
            self.values.module,
            self.values.function,
            function,
            arguments,
            self.values.program.signatures[function].params.len(),
            false,
            ApplicationKind::Value,
            span,
        )?;
        self.pointer_value(header, application, prefix, span, expected)
    }

    fn pointer_value(
        &mut self,
        header: CallHeader<'_>,
        mut application: TypeApplication,
        prefix: Option<TypeUse>,
        span: Span,
        expected: Option<&Ty>,
    ) -> Result<Ty> {
        let function = header.function();
        self.components.application(span, header.types.clone())?;
        let mut types = header.types;
        let mut origins = header.origins;
        let mut fresh = origins
            .iter()
            .map(|origin| matches!(origin, Origin::Inferred { .. }))
            .collect::<Vec<_>>();
        let prefix = if let Some(prefix) = prefix {
            self.prepare_use(&prefix)?;
            let ty = prefix.application.ty;
            // Implementation arguments are captured by the written type prefix,
            // not fresh parameters of each later invocation.
            let target = self
                .values
                .program
                .implementation_target(function)
                .expect("associated implementation");
            match (&target, &ty) {
                (Ty::Record(a, formals), Ty::Record(b, actuals))
                | (Ty::Enum(a, formals), Ty::Enum(b, actuals))
                    if a == b =>
                {
                    for (formal, actual) in formals.iter().zip(actuals) {
                        match (formal, actual) {
                            (
                                Argument::Origin(Origin::Parameter {
                                    owner: Owner::Function(id),
                                    index,
                                }),
                                Argument::Origin(origin),
                            ) if *id == function => {
                                origins[*index] = *origin;
                                fresh[*index] = false;
                            }
                            (Argument::Type(Ty::Parameter(parameter)), Argument::Type(actual))
                                if parameter.owner == Owner::Function(function) =>
                            {
                                self.constrain_shape(&types[parameter.index], actual, span)?;
                                types[parameter.index] = self.resolved(actual);
                            }
                            _ => unreachable!("checked implementation target arguments"),
                        }
                    }
                }
                (Ty::Slice(formal), Ty::Slice(actual)) | (Ty::List(formal), Ty::List(actual)) => {
                    let Ty::Parameter(parameter) = formal.as_ref() else {
                        unreachable!("standard sequence implementation element parameter")
                    };
                    self.constrain_shape(&types[parameter.index], actual, span)?;
                    types[parameter.index] = self.resolved(actual);
                }
                (Ty::Result(ok, error), Ty::Result(actual_ok, actual_error)) => {
                    for (formal, actual) in [(ok, actual_ok), (error, actual_error)] {
                        let Ty::Parameter(parameter) = formal.as_ref() else {
                            unreachable!("standard Result implementation type parameter")
                        };
                        self.constrain_shape(&types[parameter.index], actual, span)?;
                        types[parameter.index] = self.resolved(actual);
                    }
                }
                (Ty::Bytes, Ty::Bytes) | (Ty::TextBacking, Ty::TextBacking) => {}
                _ => unreachable!("checked associated prefix"),
            }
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
        let owner = Owner::Invocation(span);
        let mut count = 0;
        for (origin, fresh) in origins.iter_mut().zip(fresh) {
            if fresh {
                *origin = Origin::Parameter {
                    owner,
                    index: count,
                };
                count += 1;
            }
        }
        let header = CallHeader::new(self.values.program, function, types, origins);
        let mut bounds = Bounds::default();
        for (longer, shorter) in header.requirements() {
            bounds.require(longer, shorter);
            if !matches!(longer, Origin::Parameter { owner: from, .. } if from == owner)
                && !matches!(shorter, Origin::Parameter { owner: from, .. } if from == owner)
            {
                application
                    .obligations
                    .requirements
                    .require(longer, shorter);
            }
        }
        let requirements = header.type_requirements();
        // Fixed generic arguments must form valid declaration instances once.
        // Fresh invocation-origin goals instead remain in the pointer domain.
        application.type_requirements.extend(
            requirements
                .iter()
                .filter(|required| match required {
                    TypeRequirement::Outlives { origin, .. } => {
                        !matches!(origin, Origin::Parameter { owner: from, .. } if *from == owner)
                    }
                    _ => true,
                })
                .cloned(),
        );
        let ty = Ty::FunctionPointer(Box::new(PointerContract::bind(
            owner,
            count,
            bounds,
            requirements,
            header
                .signature
                .params
                .iter()
                .map(|param| header.ty(&param.ty))
                .collect(),
            header.ty(&header.signature.result),
        )));
        application.ty = ty.clone();
        let application = TypeUse {
            span,
            application,
            context: None,
        };
        self.prepare_use(&application)?;
        if let Some(expected) = expected {
            self.constrain(&ty, expected, span)?;
        }
        self.facts.uses.insert(span, application);
        self.facts.function_values.insert(
            span,
            super::FunctionValue {
                function,
                types: header.types,
                origins: header
                    .origins
                    .into_iter()
                    .map(|origin| match origin {
                        Origin::Parameter { owner: from, index } if from == owner => {
                            Origin::Bound { depth: 0, index }
                        }
                        other => other,
                    })
                    .collect(),
                prefix,
            },
        );
        Ok(ty)
    }
}
