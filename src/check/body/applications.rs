use super::FunctionChecker;
use crate::ir::{
    Ty,
    origins::{Bounds, Origin, Owner},
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn nominal_type(&self, owner: Owner, expected: Option<&Ty>, span: Span) -> Ty {
        if let Some(ty) = expected {
            match (owner, ty) {
                (Owner::Record(id), Ty::Record(other, _))
                | (Owner::Enum(id), Ty::Enum(other, _))
                    if id == *other =>
                {
                    return ty.clone();
                }
                _ => {}
            }
        }
        let arguments = (0..self.program.origin_labels(owner).len())
            .map(|index| Origin::inferred(self.function, span, index))
            .collect();
        match owner {
            Owner::Record(id) => Ty::Record(id, arguments),
            Owner::Enum(id) => Ty::Enum(id, arguments),
            Owner::Alias(_) | Owner::Function(_) => unreachable!("nominal construction"),
        }
    }

    pub(super) fn alias_value_type(
        &mut self,
        id: usize,
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<Ty> {
        let template = self.names.alias_template(self.program, id, span)?;
        let arguments = (0..self.program.origin_labels(Owner::Alias(id)).len())
            .map(|index| Origin::inferred(self.function, span, index))
            .collect::<Vec<_>>();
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
