//! Guard names expose shared places, never prospective binding ownership.
use super::{FunctionChecker, destructuring::PatternStorage};
use crate::{
    check::typing::ResolvedPattern,
    ir::{
        Place, PlaceRoot, Ty,
        borrowing::Borrowing,
        capabilities::Position,
        loans::{Access, Site},
    },
    source::{Result, Span},
};

pub(super) struct View {
    pub place: Place,
    pub borrowing: Borrowing,
}

impl FunctionChecker<'_> {
    pub(super) fn is_guard_slot(&self, place: &Place) -> bool {
        let targets = self.loans.resolve(place);
        !targets.is_empty() && targets.iter().all(|target| {
            target.fields.is_empty() && matches!(target.root, PlaceRoot::Temporary(span) if self.guard_slots.contains(&span))
        })
    }

    pub(super) fn expose_guard_bindings(
        &mut self,
        pattern: &ResolvedPattern,
        ty: &Ty,
        borrowing: &Borrowing,
        place: &Place,
    ) -> Result<()> {
        for binding in pattern.bindings.iter().filter(|binding| !binding.discard) {
            let source = self.pattern_source(
                ty,
                borrowing,
                &PatternStorage::Borrowed(place),
                &binding.projection,
                binding.span,
            )?;
            self.active_values.extend(source.routes);
            let expected = self.typing.local(binding.local).clone();
            let source_place = source.place.unwrap_or_else(|| place.clone());
            self.available(&source_place, binding.span)?;
            self.conflict(&source_place, false, binding.span)?;
            let (actual, value, storage) = if binding.passing.borrowed() {
                let Ty::Reference { origin, access, .. } = &expected else {
                    unreachable!("borrowed pattern type")
                };
                let value = self.borrow_site(
                    &source_place,
                    Access::Shared,
                    Site::GuardReferent(binding.local),
                    Position::Guard(binding.span, binding.local),
                );
                self.inference
                    .witness_type(self.program, &source.ty, *origin);
                let actual = Ty::Reference {
                    origin: *origin,
                    access: *access,
                    referent: Box::new(source.ty),
                };
                // This is a distinct attempt slot, not the eventual Local ID.
                // Its descriptor bits are borrowed, not an initialized owner.
                self.register_temporary(binding.span, &expected, &value);
                self.temporary_contents
                    .get_mut(&binding.span)
                    .expect("provisional descriptor slot")
                    .kind = super::cleanup::TemporaryKind::GuardSlot;
                self.guard_slots.insert(binding.span);
                (
                    actual,
                    self.temporary_contents[&binding.span].borrowing.clone(),
                    Place {
                        root: PlaceRoot::Temporary(binding.span),
                        fields: vec![],
                    },
                )
            } else {
                (source.ty, source.borrowing, source_place)
            };
            self.validate_value_contract(&actual, &value, &expected, binding.span)?;
            let mut value = value;
            // Keep actual descriptor roles for current-holder authorization.
            // Shared places clamp concrete access; opaque exposure is readonly.
            value.readonly_families();
            let alias = self.borrow_site(
                &storage,
                Access::Shared,
                Site::GuardPlace(binding.local),
                Position::Adjustment(binding.span, vec![]),
            );
            let view = View {
                place: Place {
                    root: PlaceRoot::Through {
                        loans: alias.roots().to_vec(),
                        storage: self
                            .loans
                            .storage_guards(alias.roots().iter().copied())
                            .into_iter()
                            .collect(),
                        positions: alias.positions_at(&[]).cloned().collect(),
                        access: Access::Shared,
                        holder: None,
                    },
                    fields: vec![],
                },
                borrowing: value,
            };
            assert!(
                self.guard_views.insert(binding.local, view).is_none(),
                "distinct active guard binding"
            );
        }
        Ok(())
    }

    pub(super) fn end_guard_bindings(
        &mut self,
        pattern: &ResolvedPattern,
        span: Span,
        continuing: bool,
    ) -> Result<()> {
        for binding in &pattern.bindings {
            self.guard_views.remove(&binding.local);
        }
        let result = self.end_cleanup_region(span, continuing);
        for binding in &pattern.bindings {
            if binding.passing.borrowed() {
                self.guard_slots.remove(&binding.span);
            }
        }
        result
    }
}
