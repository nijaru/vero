//! Universal destruction of one actual owned member, with every other member
//! still held. This is not a source-level selected element or a copied owner.
use super::{Destruction, FunctionChecker};
use crate::{
    check::body::capabilities::Supply,
    ir::{
        Place, PlaceRoot, Ty,
        borrowing::{Borrowing, Component},
        capabilities::{CallSite, MemberScope, Position, Shared},
    },
    source::{Diagnostic, Result},
};
use std::collections::BTreeMap;

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn member_position(&self, position: Position) -> Position {
        match self.members.last() {
            Some(member) => Position::Scoped(member.scope.clone(), position.into()),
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
                member.scope == *scope
                    && matches!(
                        self.program.component_type(&member.ty, path),
                        Ty::Reference {
                            access: Access::Exclusive,
                            ..
                        }
                    )
            })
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
        // A selected outcome can exclude all members in Current even when the
        // joined shape still has an envelope. A descriptor reached only by
        // product fields must occur in every member. Require typed absence of
        // that entire role, not missing DATA or an absent optional payload.
        if contents.components().any(|(path, _)| {
            let [Component::Element, fields @ ..] = path else {
                return false;
            };
            fields
                .iter()
                .all(|part| matches!(part, Component::Field(_)))
                && Supply::alternatives(
                    contents
                        .positions_at(path)
                        .map(|position| &self.capabilities.value(position).supply),
                )
                .is_absent()
        }) {
            return Ok(());
        }
        let scope: Shared<_> = MemberScope::new(site, population.clone()).into();
        let mut member = contents.project(Component::Element);
        let sources = member
            .components()
            .map(|(path, _)| {
                let position = Position::Member(scope.clone(), path.to_vec());
                let sources = member.positions_at(path).cloned().collect();
                (position, sources)
            })
            .collect::<BTreeMap<_, _>>();
        self.capabilities.partition_member(&sources);
        for (path, _) in member.clone().components() {
            member.locate(path, [Position::Member(scope.clone(), path.to_vec())]);
        }
        // An opaque leaf keeps its whole-value lineage. The member scope
        // binds the occurrence without claiming authority for its hidden
        // descriptors or granting rights through a different member.
        for (path, _) in member.clone().families() {
            member.locate_family(path, [Position::Member(scope.clone(), path.to_vec())]);
        }
        self.members.push(crate::check::body::memory::Member {
            scope: scope.clone(),
            ty: ty.clone(),
            borrowing: member,
        });
        let result = self.destruction_uses(
            &Place {
                root: PlaceRoot::Member(scope.clone()),
                fields: vec![],
            },
            ty,
            Destruction::Member {
                scope: &scope,
                base: vec![],
            },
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
