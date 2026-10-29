//! Universal destruction of one actual owned member, with every other member
//! still held. This is not a source-level selected element or a copied owner.
use super::{Destruction, FunctionChecker};
use crate::{
    ir::{
        Place, PlaceRoot, Ty,
        borrowing::{Borrowing, Component},
        capabilities::{CallSite, MemberScope, Position},
    },
    source::{Diagnostic, Result},
};
use std::collections::BTreeMap;

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn member_position(&self, position: Position) -> Position {
        match self.members.last() {
            Some(member) => Position::Scoped(Box::new(member.scope.clone()), Box::new(position)),
            None => position,
        }
    }

    pub(in crate::check::body) fn member_pointer(&self, storage: &Place) -> bool {
        use crate::ir::loans::Access;
        let PlaceRoot::Through {
            positions,
            access: Access::Exclusive,
            ..
        } = &storage.root
        else {
            return false;
        };
        let [position] = positions.as_slice() else {
            return false;
        };
        let Position::Member(scope, path) = self.capabilities.storage_role(position) else {
            return false;
        };
        !path.contains(&Component::Element)
            && self.members.iter().any(|member| {
                member.scope == **scope
                    && matches!(
                        self.program.component_type(&member.ty, path),
                        Ty::Reference {
                            access: Access::Exclusive,
                            ..
                        }
                    )
            })
    }

    pub(super) fn destruction_member_hook(
        &mut self,
        function: usize,
        ty: &Ty,
        place: &Place,
        site: &CallSite,
    ) -> Result<bool> {
        use crate::ir::loans::Access;
        if !matches!(place.root, PlaceRoot::Member(_)) {
            return Ok(false);
        }
        let contents = self.contents(place, ty, site.span());
        for (path, _) in self.program.borrow_leaves(ty) {
            let Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } = self.program.component_type(ty, &path)
            else {
                continue;
            };
            if path
                .iter()
                .any(|part| matches!(part, Component::Element | Component::Variant(_)))
                || !self.program.contains_borrow(&referent)
            {
                continue;
            }
            let positions = contents.positions_at(&path).cloned().collect::<Vec<_>>();
            let [position] = positions.as_slice() else {
                continue;
            };
            if position.is_repeated() {
                continue;
            }
            // This reference is mandatory in the hook's concrete receiver.
            // Its verified absence means no such member/payload exists, not
            // that an owning local with an empty payload was moved.
            if self.capabilities.value(position).supply.is_absent() {
                return Ok(true);
            }
            let pointer = Place {
                root: PlaceRoot::Through {
                    storage: vec![],
                    loans: contents.at(&path).to_vec(),
                    positions: positions.clone(),
                    access: Access::Exclusive,
                    holder: None,
                },
                fields: vec![],
            };
            if let Some(choices) = self.address_choices(&pointer) {
                // The binder owns one actual descriptor, not the residual
                // inventory. Its metadata target and every hook write must
                // share one address world; unselected pools keep their old
                // contents. This does not identify a source-level Element.
                let before = self.snapshot();
                self.selected_address_effects(choices, site.span(), |checker, selected| {
                    let target = selected
                        .selected_target()
                        .expect("selected member metadata");
                    checker.capabilities.narrow_address(position, &target);
                    checker.destruction_hook(function, ty, place, site)?;
                    Ok(crate::ir::borrowing::Borrowing::default())
                })?;
                let selected = self.snapshot();
                self.restore(before.clone());
                if self.capabilities.restrict_absent(position) {
                    // No receiver with this mandatory reference exists here.
                    // Keep the zero-member world unchanged; it may still own
                    // scalar leases which must be destroyed later.
                    let absent = self.snapshot();
                    self.join(&before, &[selected, absent], site.span(), &[], None);
                } else {
                    self.restore(selected);
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(super) fn destruction_members(
        &mut self,
        population: &Place,
        ty: &Ty,
        site: CallSite,
    ) -> Result<()> {
        let span = site.span();
        self.destruction_storage(population, &site)?;
        let targets = self.whole_storage_targets(population).ok_or_else(|| {
            Diagnostic::new(
                span,
                "T010",
                "member cleanup requires exact whole collection storage",
            )
        })?;
        let [population] = targets.as_slice() else {
            return Err(Diagnostic::new(
                span,
                "T010",
                "member cleanup requires one captured collection address world",
            ));
        };
        let collection = Ty::List(Box::new(ty.clone()));
        self.complete_storage_projection(population, &collection, span);
        let contents = self.contents(population, &collection, span);
        if !contents.may_contain(&[Component::Element]) {
            return Ok(());
        }
        let scope = MemberScope::new(site, population.clone());
        let mut member = contents.project(Component::Element);
        // Admission keeps opaque owned payloads outside this concrete binder.
        assert!(
            member.families().next().is_none(),
            "concrete member cleanup schema"
        );
        let sources = member
            .components()
            .map(|(path, _)| {
                let position = Position::Member(Box::new(scope.clone()), path.to_vec());
                let sources = member.positions_at(path).cloned().collect();
                (position, sources)
            })
            .collect::<BTreeMap<_, _>>();
        self.capabilities.partition_member(&sources);
        for (path, _) in member.clone().components() {
            member.locate(
                path,
                [Position::Member(Box::new(scope.clone()), path.to_vec())],
            );
        }
        self.members.push(crate::check::body::memory::Member {
            scope: scope.clone(),
            ty: ty.clone(),
            borrowing: member,
        });
        let result = self.destruction_uses(
            &Place {
                root: PlaceRoot::Member(Box::new(scope.clone())),
                fields: vec![],
            },
            ty,
            Destruction::Member { scope: &scope },
        );
        // Normal call effects on outside storage survive this scope. Retire only
        // semantically private coordinates, not lazy external incoming storage.
        self.capabilities.forget_member(&scope);
        let removed = self.members.pop().expect("active member binder");
        assert_eq!(removed.scope, scope, "nested member cleanup finished");
        result?;

        // Every actual member has now been checked. Retire DATA AND presence at
        // the finite whole collection base, never by granting Element a strong
        // write. Independently transported holders keep their own coordinates.
        self.capabilities
            .invalidate_referents(&[population.clone()].into());
        let original = contents.positions().cloned().collect();
        self.capabilities.forget(&original);
        let mut empty = Borrowing::default();
        empty.presence.empty_collection();
        self.storage_mut(&population.root)
            .replace(&population.fields, &empty);
        Ok(())
    }
}
