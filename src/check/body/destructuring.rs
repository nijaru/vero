use super::FunctionChecker;
use crate::{
    check::typing::{PatternNode, ResolvedPattern},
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

pub(super) struct PatternSource {
    pub ty: Ty,
    pub borrowing: Borrowing,
    pub place: Option<Place>,
    pub routes: Vec<ir::capabilities::Position>,
}

impl FunctionChecker<'_> {
    pub(super) fn check_pattern(&mut self, pattern: &ResolvedPattern) -> Result<()> {
        for node in &pattern.nodes {
            if matches!(node.ty, Ty::Enum(..) | Ty::Result(..) | Ty::BuiltinEnum(..)) {
                self.constructor(node.span)?;
            }
            if let Some(application) = self.typing.optional_use(node.span).cloned() {
                self.admit_type_use(&application)?;
            }
        }
        for owner in self.pattern_owners(pattern) {
            if let Some(binding) = pattern.bindings.iter().find(|binding| {
                !binding.discard
                    && !binding.passing.borrowed()
                    && binding.projection.len() > owner.projection.len()
                    && binding.projection.starts_with(&owner.projection)
                    && !self.program.copyable(&self.locals[binding.local].ty)
            }) {
                let ty = &self.locals[binding.local].ty;
                let reason = if ty.has_parameters() {
                    format!(
                        "{} is not proven Copy by the generic interface; later instantiations do not change acquisition",
                        self.program.type_name(ty),
                    )
                } else {
                    format!(
                        "{} is not Copy; borrow the owner to inspect its fields without consuming it",
                        self.program.type_name(ty),
                    )
                };
                return Err(Diagnostic::new(
                    binding.span,
                    "B001",
                    "cannot move a field out of a type with custom Drop",
                )
                .related(binding.span, reason)
                .related(
                    owner.span,
                    "this owner must remain intact for Drop at pattern completion",
                ));
            }
        }
        Ok(())
    }

    fn pattern_owners<'a>(&self, pattern: &'a ResolvedPattern) -> Vec<&'a PatternNode> {
        let mut owners: Vec<&PatternNode> = Vec::new();
        // Nodes are in structural preorder. An outer intact owner includes all
        // descendant hooks and fields, using their post-hook contents.
        for node in &pattern.nodes {
            if node.borrow.is_none()
                && self.program.destructor(&node.ty).is_some()
                && !owners
                    .iter()
                    .any(|owner| node.projection.starts_with(&owner.projection))
            {
                owners.push(node);
            }
        }
        owners
    }

    // Acquisition relocates the owning head and its owning fields. Crossing a
    // reference changes the storage root: subsequent projections are borrowed
    // and an exclusive descriptor loaded there must retain its real slot.
    pub(super) fn pattern_source(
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
            routes: Vec::new(),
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
                PatternProjection::Variant(tag) => {
                    if let Some(place) = &source.place {
                        self.complete_storage_projection(place, &source.ty, span);
                        self.select_variant(place, tag.component());
                    }
                    source.borrowing = self
                        .complete_projection(&source.ty, source.borrowing, span)
                        .project(tag.component());
                    source.ty = self
                        .program
                        .payload_type(&source.ty, *tag)
                        .expect("checked payload projection");
                    if let Some(place) = &mut source.place {
                        place.fields.push(tag.component());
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
                        source.routes.extend(source.borrowing.positions().cloned());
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
        let source = self.inspect_pattern_read(test, source_ty, borrowing, storage)?;
        if let Some(place) = &source.place {
            if test.borrow == Some(Access::Exclusive) {
                self.writable(place, test.span)?;
            }
            if let ir::MatchTest::Variant(tag) = test.kind {
                self.select_variant(place, tag.component());
            }
        }
        Ok(())
    }

    pub(super) fn inspect_pattern_read(
        &mut self,
        test: &ir::PatternTest,
        source_ty: &Ty,
        borrowing: &Borrowing,
        storage: &PatternStorage<'_>,
    ) -> Result<PatternSource> {
        let source =
            self.pattern_source(source_ty, borrowing, storage, &test.projection, test.span)?;
        if let Some(place) = &source.place {
            self.available(place, test.span)?;
            self.conflict(place, false, test.span)?;
            self.complete_storage_projection(place, &source.ty, test.span);
        }
        Ok(source)
    }

    pub(super) fn bind_pattern(
        &mut self,
        pattern: ResolvedPattern,
        source_ty: &Ty,
        borrowing: &Borrowing,
        storage: PatternStorage<'_>,
    ) -> Result<Vec<ir::PatternBinding>> {
        // Visit decomposition nodes even if they have no binding leaves.
        for node in &pattern.nodes {
            let source =
                self.pattern_source(source_ty, borrowing, &storage, &node.projection, node.span)?;
            if let Some(place) = &source.place {
                self.available(place, node.span)?;
                match node.borrow.expect("borrowed structural projection") {
                    Access::Shared => self.conflict(place, false, node.span)?,
                    Access::Exclusive => self.writable(place, node.span)?,
                }
                self.complete_storage_projection(place, &source.ty, node.span);
            }
        }
        let owners = self.pattern_owners(&pattern);
        let mut bindings = pattern
            .bindings
            .iter()
            .filter(|binding| {
                !binding.discard
                    || !owners
                        .iter()
                        .any(|owner| binding.projection.starts_with(&owner.projection))
            })
            .cloned()
            .collect::<Vec<_>>();
        // Residual owners are real checked locals, not independently discarded
        // child fields. Copies install first; then each whole subtree relocates
        // to its cleanup slot. Loop replay resets these generated local IDs.
        for owner in owners {
            let local = self.locals.len();
            self.locals.push(ir::Local {
                name: "_".into(),
                ty: owner.ty.clone(),
                mutable: false,
                parameter: false,
                depth: self.depth,
            });
            bindings.push(ir::PatternBinding {
                projection: owner.projection.clone(),
                local,
                passing: ir::Passing::Take,
                discard: true,
                span: owner.span,
            });
        }
        for binding in &bindings {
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
                        PatternProjection::Variant(tag) => Some(tag.component()),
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
            let ty = self.locals[binding.local].ty.clone();
            let actual = if binding.passing.borrowed() {
                let Ty::Reference { origin, access, .. } = &ty else {
                    unreachable!("borrowed pattern binding")
                };
                // The real borrow witnesses the actual referent, not the
                // canonical type selected by a different alternative.
                self.inference
                    .witness_type(self.program, &source.ty, *origin);
                Ty::Reference {
                    origin: *origin,
                    access: *access,
                    referent: Box::new(source.ty),
                }
            } else {
                source.ty
            };
            self.validate_value_contract(&actual, &borrowing, &ty, binding.span)
                .map_err(|error| self.pattern_cleanup_error(binding, error))?;
            self.bind(binding.local, borrowing);
        }
        // No user operation runs during projection/installation. Every surviving
        // child inherits its loans and guards before residual cleanup; traversed
        // plain descriptors have no residual Drop or continuing slot to retain.
        Ok(bindings)
    }

    fn pattern_cleanup_error(
        &self,
        binding: &ir::PatternBinding,
        mut error: Diagnostic,
    ) -> Diagnostic {
        if binding.discard && self.program.needs_drop(&self.locals[binding.local].ty) {
            if error.code == "B002" {
                error.message =
                    "implicit Drop at pattern completion conflicts with a live loan".into();
            }
            error.related(
                binding.span,
                "this owner must be ready for implicit Drop at pattern completion",
            )
        } else {
            error
        }
    }

    pub(super) fn discard_pattern(
        &mut self,
        bindings: &[ir::PatternBinding],
        span: Span,
        continuing: bool,
    ) -> Result<()> {
        for binding in ir::PatternBinding::discarded(bindings) {
            self.cleanup_owners(
                [super::cleanup::Owner::Local(binding.local)],
                span,
                continuing,
            )
            .map_err(|error| self.pattern_cleanup_error(binding, error))?;
        }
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
        let pattern = facts
            .candidates
            .into_iter()
            .next()
            .expect("declaration candidate")
            .pattern;
        self.check_pattern(&pattern)?;
        let value = self.expr(syntax, Some(&facts.head))?;
        let continuing = self.program.inhabited(&value.ty);
        let value = self.own(value)?;
        if !continuing {
            return Ok(ir::Stmt::Expr(value));
        }
        // The acquired head is now carried by the pattern, not by its old
        // temporary slot. Pure projections must not conflict with that slot's
        // pending Drop; installed bindings and residual owners retain its loans.
        self.consume_temporary(&value);
        for test in &pattern.tests {
            self.inspect_pattern_test(
                test,
                &value.ty,
                &value.borrowing,
                &PatternStorage::Acquired,
            )?;
        }
        let bindings = self.bind_pattern(
            pattern,
            &value.ty,
            &value.borrowing,
            PatternStorage::Acquired,
        )?;
        for binding in bindings.iter().filter(|binding| !binding.discard) {
            if self.ephemeral_borrow(
                self.retained_places(self.states[&binding.local].borrowing.positions().cloned()),
            ) {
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
