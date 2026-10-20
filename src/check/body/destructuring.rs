use super::FunctionChecker;
use crate::{
    check::typing::ResolvedPattern,
    ir::{
        self, PatternProjection, Place, Ty,
        borrowing::{Borrowing, Component},
        loans::{Access, Site},
    },
    source::{Diagnostic, Result, Span},
};

pub(super) enum PatternStorage<'a> {
    Acquired,
    Borrowed(&'a Place),
}

impl PatternStorage<'_> {
    fn place(&self) -> Option<&Place> {
        match self {
            Self::Acquired => None,
            Self::Borrowed(place) => Some(place),
        }
    }
}

struct PatternSource {
    ty: Ty,
    borrowing: Borrowing,
    place: Option<Place>,
}

impl FunctionChecker<'_> {
    pub(super) fn check_pattern(&mut self, pattern: &ResolvedPattern) -> Result<()> {
        for record in &pattern.records {
            if let Some(application) = self.typing.optional_use(record.span).cloned() {
                self.admit_type_use(&application)?;
            }
            if record.borrow.is_none() && self.program.destructor(&record.ty).is_some() {
                return Err(Diagnostic::new(
                    record.span,
                    "B001",
                    "cannot destructure a type with custom Drop",
                ));
            }
        }
        Ok(())
    }

    // Acquisition relocates the owning head and its owning fields. Crossing a
    // reference changes the storage root: subsequent projections are borrowed
    // and an exclusive descriptor loaded there must retain its real slot.
    fn pattern_source(
        &mut self,
        source_ty: &Ty,
        borrowing: &Borrowing,
        storage: &PatternStorage<'_>,
        projection: &[PatternProjection],
        span: Span,
    ) -> Result<PatternSource> {
        let mut source = PatternSource {
            ty: source_ty.clone(),
            borrowing: borrowing.clone(),
            place: storage.place().cloned(),
        };
        for step in projection {
            if source.ty == Ty::Never {
                break;
            }
            match step {
                PatternProjection::Field(field) => {
                    source.ty = self.program.field_type(&source.ty, *field);
                    source.borrowing = source.borrowing.project(Component::Field(*field));
                    if let Some(place) = &mut source.place {
                        place.fields.push(Component::Field(*field));
                    }
                }
                PatternProjection::Deref => {
                    let Ty::Reference {
                        access, referent, ..
                    } = &source.ty
                    else {
                        unreachable!("checked pattern dereference")
                    };
                    let ty = *referent.clone();
                    if self.program.inhabited(&source.ty) {
                        let place = self.dereference_storage(
                            *access,
                            &mut source.borrowing,
                            source.place.as_ref(),
                            span,
                            false,
                        )?;
                        source.borrowing = self.contents(&place, &ty, span);
                        source.place = Some(place);
                    } else {
                        source.borrowing = Borrowing::default();
                        source.place = None;
                    }
                    source.ty = ty;
                }
            }
        }
        Ok(source)
    }

    pub(super) fn inspect_pattern_test(
        &mut self,
        test: &ir::PatternTest,
        source_ty: &Ty,
        borrowing: &Borrowing,
        storage: &PatternStorage<'_>,
    ) -> Result<()> {
        let source =
            self.pattern_source(source_ty, borrowing, storage, &test.projection, test.span)?;
        if let Some(place) = &source.place {
            self.available(place, test.span)?;
            match test.borrow.expect("borrowed scalar projection") {
                Access::Shared => self.conflict(place, false, test.span)?,
                Access::Exclusive => self.writable(place, test.span)?,
            }
            self.complete_storage_projection(place, &source.ty, test.span);
        }
        Ok(())
    }

    pub(super) fn bind_pattern(
        &mut self,
        pattern: ResolvedPattern,
        source_ty: &Ty,
        borrowing: &Borrowing,
        storage: PatternStorage<'_>,
    ) -> Result<Vec<ir::PatternBinding>> {
        // Visit decomposition nodes even if they have no binding leaves.
        for record in &pattern.records {
            let source = self.pattern_source(
                source_ty,
                borrowing,
                &storage,
                &record.projection,
                record.span,
            )?;
            if let Some(place) = &source.place {
                self.available(place, record.span)?;
                match record.borrow.expect("borrowed record projection") {
                    Access::Shared => self.conflict(place, false, record.span)?,
                    Access::Exclusive => self.writable(place, record.span)?,
                }
                self.complete_storage_projection(place, &source.ty, record.span);
            }
        }
        for binding in &pattern.bindings {
            let source = self.pattern_source(
                source_ty,
                borrowing,
                &storage,
                &binding.projection,
                binding.span,
            )?;
            let borrowing = if binding.passing.borrowed() && self.program.inhabited(&source.ty) {
                let place = source.place.as_ref().expect("borrowed pattern storage");
                self.available(place, binding.span)?;
                let access = if binding.passing == ir::Passing::Exclusive {
                    self.writable(place, binding.span)?;
                    Access::Exclusive
                } else {
                    self.conflict(place, false, binding.span)?;
                    Access::Shared
                };
                // Field identities distinguish remainder leaves at one span;
                // dereferences change roots, never aggregate component paths.
                let fields = binding
                    .projection
                    .iter()
                    .filter_map(|step| match step {
                        PatternProjection::Field(field) => Some(Component::Field(*field)),
                        PatternProjection::Deref => None,
                    })
                    .collect();
                self.borrow_site(
                    place,
                    access,
                    Site::Pattern(binding.local),
                    ir::capabilities::Position::Expression(binding.span, fields),
                )
            } else {
                source.borrowing
            };
            let ty = self.typing.local(binding.local).clone();
            if binding.passing.borrowed() {
                let Ty::Reference {
                    origin, referent, ..
                } = &ty
                else {
                    unreachable!("borrowed pattern binding")
                };
                self.inference.witness_type(self.program, referent, *origin);
            } else {
                self.relate_reference_validity(&source.ty, &ty);
            }
            if ty.borrow().is_some() {
                self.retain_origin_evidence(&ty, &borrowing, true);
                self.require_type(&ty, binding.span)?;
                self.validate_inference(binding.span)?;
            }
            self.bind(binding.local, borrowing);
        }
        // No user operation runs during projection/installation. Every surviving
        // child inherits its loans and guards before residual cleanup; traversed
        // plain descriptors have no residual Drop or continuing slot to retain.
        Ok(pattern.bindings)
    }

    pub(super) fn discard_pattern(
        &mut self,
        bindings: &[ir::PatternBinding],
        span: Span,
        continuing: bool,
    ) -> Result<()> {
        self.cleanup_owners(
            ir::PatternBinding::discarded(bindings)
                .into_iter()
                .map(|binding| super::cleanup::Owner::Local(binding.local)),
            span,
            continuing,
        )?;
        if continuing {
            self.validate_cleanup_retention(span)?;
        }
        Ok(())
    }

    pub(super) fn destructure(
        &mut self,
        syntax: &crate::ast::Expr,
        span: Span,
    ) -> Result<ir::Stmt> {
        let facts = self.typing.destructure(span).clone();
        self.check_pattern(&facts.pattern)?;
        let value = self.expr(syntax, Some(&facts.head))?;
        let continuing = self.program.inhabited(&value.ty);
        let value = self.own(value)?;
        if !continuing {
            return Ok(ir::Stmt::Expr(value));
        }
        let bindings = self.bind_pattern(
            facts.pattern,
            &value.ty,
            &value.borrowing,
            PatternStorage::Acquired,
        )?;
        self.consume_temporary(&value);
        for binding in bindings.iter().filter(|binding| !binding.discard) {
            if self
                .loans
                .temporary(self.retained_loans(self.states[&binding.local].borrowing.loans()))
            {
                return Err(Diagnostic::new(
                    binding.span,
                    "B003",
                    "a view cannot retain a temporary owner; bind the owner first",
                ));
            }
        }
        self.live = self.flow.after[&span].clone();
        self.discard_pattern(&bindings, span, true)?;
        Ok(ir::Stmt::Destructure { bindings, value })
    }
}
