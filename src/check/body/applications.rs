use super::FunctionChecker;
use crate::check::{type_application::Obligations, value_types::TypeUse};
use crate::ir::{
    Ty,
    origins::{Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn local_type(&mut self, syntax: &crate::ast::TypeExpr) -> Result<Ty> {
        let application = self.value_types().local(syntax)?;
        self.admit_type_use(&application)?;
        // Keep raw annotation variables for path-local supplier evidence,
        // including when a loop replay already has equality links.
        Ok(application.application.ty)
    }

    pub(super) fn nominal_type(
        &mut self,
        owner: Owner,
        explicit: Option<&[crate::ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        let application = self
            .value_types()
            .nominal(owner, explicit, expected, span)?;
        self.admit_type_use(&application)?;
        Ok(self.inference.ty(&application.application.ty))
    }

    pub(super) fn alias_value_type(
        &mut self,
        id: usize,
        explicit: Option<&[crate::ast::TypeArg]>,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        let application = self.value_types().alias(id, explicit, expected, span)?;
        self.admit_type_use(&application)?;
        Ok(self.inference.ty(&application.application.ty))
    }

    pub(super) fn admit_type_use(&mut self, facts: &TypeUse) -> Result<()> {
        let TypeUse {
            application,
            context,
            span,
        } = facts;
        // Contextual equality is a conditional obligation, not a global
        // assumption established by the pure header resolver.
        if let Some(context) = context
            && application.ty.physical() == context.expected.physical()
            && !self.inference.applications(
                &application.ty,
                &context.expected,
                true,
                &self.program.signatures[self.function].bounds,
            )
        {
            return Err(Diagnostic::new(*span, "B003", context.message));
        }
        self.admit_type_obligations(&application.obligations, *span);
        Ok(())
    }

    pub(super) fn require_type(&mut self, ty: &Ty, span: Span) -> Result<()> {
        let obligations = Obligations::for_type(self.program, ty, span)?;
        self.admit_type_obligations(&obligations, span);
        Ok(())
    }

    fn admit_type_obligations(&mut self, obligations: &Obligations, span: Span) {
        for (longer, shorter) in obligations.requirements.iter() {
            self.inference.require(longer, shorter);
        }
        self.inferred_applications.extend(
            obligations
                .applications
                .iter()
                .map(|&origin| (span, origin)),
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
