use super::FunctionChecker;
use crate::ir::{
    Ty,
    origins::{Bounds, Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn local_type(&mut self, syntax: &crate::ast::TypeExpr) -> Result<Ty> {
        let mut origins = super::super::types::Origins::body(
            self.function,
            &self.program.signatures[self.function].origins,
        );
        let ty = self.names.type_in(
            self.program,
            self.module,
            syntax,
            &mut origins,
            super::super::types::Position::Local,
        )?;
        for (longer, shorter) in origins.requirements.iter() {
            self.inference.require(longer, shorter);
        }
        self.inferred_applications.extend(
            origins
                .alias_arguments
                .into_iter()
                .map(|origin| (syntax.span, origin)),
        );
        self.require_type(&ty, syntax.span)?;
        Ok(ty)
    }

    pub(super) fn value_origins(
        &self,
        owner: Owner,
        explicit: Option<&[crate::ast::TypeArg]>,
        span: Span,
    ) -> Result<Vec<Origin>> {
        let count = self.program.origin_labels(owner).len();
        if explicit.is_some_and(|arguments| arguments.len() != count) {
            return Err(Diagnostic::new(
                span,
                "T001",
                "wrong number of value origin arguments",
            ));
        }
        let scope = explicit.map(|_| {
            super::super::types::Origins::body(
                self.function,
                &self.program.signatures[self.function].origins,
            )
        });
        (0..count)
            .map(|index| {
                if let (Some(arguments), Some(scope)) = (explicit, &scope) {
                    let argument = arguments[index].origin()?;
                    if argument.name != "_" {
                        return scope.named(argument);
                    }
                }
                Ok(Origin::inferred(self.function, span, index))
            })
            .collect()
    }

    pub(super) fn nominal_type(
        &mut self,
        owner: Owner,
        explicit: Option<&[crate::ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        if explicit.is_none()
            && let Some(ty) = expected
        {
            match (owner, ty) {
                (Owner::Record(id), Ty::Record(other, _))
                | (Owner::Enum(id), Ty::Enum(other, _))
                    if id == *other =>
                {
                    return Ok(ty.clone());
                }
                _ => {}
            }
        }
        let arguments = self.value_origins(owner, explicit, span)?;
        let ty = match owner {
            Owner::Record(id) => Ty::Record(id, arguments),
            Owner::Enum(id) => Ty::Enum(id, arguments),
            Owner::Alias(_) | Owner::Implementation(_) | Owner::Function(_) => {
                unreachable!("nominal construction")
            }
        };
        if let Some(expected) = expected
            && ty.physical() == expected.physical()
            && !self.inference.applications(
                &ty,
                expected,
                true,
                &self.program.signatures[self.function].bounds,
            )
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "nominal application does not match the surrounding origin arguments",
            ));
        }
        if explicit.is_some() {
            self.require_type(&ty, span)?;
        }
        Ok(self.inference.ty(&ty))
    }

    pub(super) fn alias_value_type(
        &mut self,
        id: usize,
        explicit: Option<&[crate::ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        let template = self.names.alias_template(self.program, id, span)?;
        let arguments = self.value_origins(Owner::Alias(id), explicit, span)?;
        let expansion = template.instantiate(self.program, id, &arguments);
        if let Some(expected) = expected
            && expansion.ty.physical() == expected.physical()
            && !self.inference.applications(
                &expansion.ty,
                expected,
                true,
                &self.program.signatures[self.function].bounds,
            )
        {
            return Err(Diagnostic::new(
                span,
                "B003",
                "alias does not match the surrounding origin arguments",
            ));
        }
        for (longer, shorter) in expansion.requirements.iter() {
            self.inference.require(longer, shorter);
        }
        self.inferred_applications
            .extend(arguments.into_iter().map(|origin| (span, origin)));
        if explicit.is_some() {
            self.require_type(&expansion.ty, span)?;
        }
        Ok(self.inference.ty(&expansion.ty))
    }

    pub(super) fn require_type(&mut self, ty: &Ty, span: Span) -> Result<()> {
        super::super::types::supported(self.program, ty, span)?;
        let mut required = Bounds::default();
        super::super::well_formed::requirements(self.program, ty, &mut required);
        for (longer, shorter) in required.iter() {
            self.inference.require(longer, shorter);
        }
        self.track_application(ty, span);
        Ok(())
    }

    fn track_application(&mut self, ty: &Ty, span: Span) {
        match ty {
            Ty::Record(_, args) | Ty::Enum(_, args) => {
                for &origin in args {
                    if matches!(origin, Origin::Inferred { .. }) {
                        self.inferred_applications.insert((span, origin));
                    }
                }
            }
            Ty::List(item) => self.track_application(item, span),
            Ty::Result(ok, error) => {
                self.track_application(ok, span);
                self.track_application(error, span);
            }
            Ty::Reference { referent, .. } => self.track_application(referent, span),
            _ => {}
        }
    }

    pub(super) fn resolve_applications(
        &self,
        deferred: Option<&std::collections::BTreeSet<(Span, Origin)>>,
    ) -> Result<()> {
        for &(span, origin) in &self.inferred_applications {
            if deferred.is_some_and(|applications| applications.contains(&(span, origin))) {
                continue;
            }
            if matches!(self.inference.resolve(origin), Origin::Inferred { .. })
                && !self.inference.has_suppliers(origin, &self.loans)
            {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "ambiguous application origin argument; add a type annotation",
                ));
            }
        }
        Ok(())
    }
}
