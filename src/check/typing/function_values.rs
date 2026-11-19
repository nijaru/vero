use super::{CallHeader, Elaborator, Symbol};
use crate::{
    ast,
    check::{call_header::ApplicationKind, value_types::TypeUse},
    ir::{
        PointerContract, Ty,
        origins::{Bounds, Origin, Owner},
        parameters::{Argument, TypeRequirement},
    },
    source::Result,
};

impl Elaborator<'_> {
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
            ApplicationKind::Value,
            span,
        )?;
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
                (Ty::Bytes, Ty::Bytes) => {}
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
                    TypeRequirement::Copy(_) | TypeRequirement::Sized(_) => true,
                    TypeRequirement::Outlives { origin, .. } => {
                        !matches!(origin, Origin::Parameter { owner: from, .. } if *from == owner)
                    }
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
        // A fixed expected invocation contract supplies the complete type of
        // a whole generic slot, including its enclosing origins. Do not turn
        // those origins into unrelated local inference variables. Quantified
        // destinations are excluded: their invocation regions cannot escape
        // into a once-selected generic instantiation.
        if let (Ty::FunctionPointer(source), Some(Ty::FunctionPointer(destination))) =
            (&ty, expected.map(|expected| self.resolved(expected)))
            && destination.origin_count == 0
            && source.params.len() == destination.params.len()
        {
            for (formal, actual) in source.params.iter().zip(&destination.params) {
                if let Ty::TypeVariable(variable) = self.resolved(formal)
                    && !actual.has_variables()
                    && !crate::check::callable::free_invocation_origins(actual)
                {
                    self.components.bind_fixed(variable, actual)?;
                }
            }
        }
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
        Ok(Some(ty))
    }
}
