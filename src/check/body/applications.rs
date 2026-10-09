use super::FunctionChecker;
use crate::check::type_application::{Obligations, TypeApplication};
use crate::ir::{
    Ty,
    origins::{Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn local_type(&mut self, syntax: &crate::ast::TypeExpr) -> Result<Ty> {
        let application =
            TypeApplication::local(self.program, self.names, self.module, self.function, syntax)?;
        self.admit_type_obligations(application.obligations, syntax.span);
        Ok(application.ty)
    }

    pub(super) fn nominal_type(
        &mut self,
        owner: Owner,
        explicit: Option<&[crate::ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        let ty =
            TypeApplication::nominal(self.program, self.function, owner, explicit, expected, span)?;
        if explicit.is_none() && expected == Some(&ty) {
            return Ok(ty);
        }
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
        let application =
            TypeApplication::alias(self.program, self.names, self.function, id, explicit, span)?;
        if let Some(expected) = expected
            && application.ty.physical() == expected.physical()
            && !self.inference.applications(
                &application.ty,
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
        self.admit_type_obligations(application.obligations, span);
        if explicit.is_some() {
            self.require_type(&application.ty, span)?;
        }
        Ok(self.inference.ty(&application.ty))
    }

    pub(super) fn require_type(&mut self, ty: &Ty, span: Span) -> Result<()> {
        let obligations = Obligations::for_type(self.program, ty, span)?;
        self.admit_type_obligations(obligations, span);
        Ok(())
    }

    fn admit_type_obligations(&mut self, obligations: Obligations, span: Span) {
        for (longer, shorter) in obligations.requirements.iter() {
            self.inference.require(longer, shorter);
        }
        self.inferred_applications.extend(
            obligations
                .applications
                .into_iter()
                .map(|origin| (span, origin)),
        );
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
