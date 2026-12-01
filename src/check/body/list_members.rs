//! Order refinement for a known list and ownership extraction from either end.
//! The canonical Element inventory remains the liveness root. Ordinal roles
//! observe the same owners, and are usable only while their base is known.
use super::FunctionChecker;
use crate::{
    ir::{
        Expr, Place, PlaceRoot, Tag, Ty,
        borrowing::{Borrowing, Component},
        capabilities::Position,
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::{BTreeMap, BTreeSet};

// The finite slot image enumerates complete assignments for this inventory.
// Larger owned moves can still use the ordinary all-member summary.
pub(super) const FINITE_MEMBER_INVENTORY: usize = 2;

impl FunctionChecker<'_> {
    fn list_base(&self, place: &Place) -> Option<Place> {
        let bases = self.whole_storage_targets(place)?;
        let [base] = bases.as_slice() else {
            return None;
        };
        Some(base.clone())
    }

    pub(super) fn list_member_order(&self, base: &Place) -> Option<&[Borrowing]> {
        self.storage(&base.root)?
            .resolve_member_order(&base.fields, |outcome| {
                self.capabilities.append_succeeded(outcome)
            })
    }

    fn known_list_members(&self, base: &Place) -> Option<Vec<Borrowing>> {
        let storage = self.storage(&base.root)?;
        if let Some(members) = self.list_member_order(base) {
            return Some(members.to_vec());
        }
        let mut member_path = base.fields.clone();
        member_path.push(Component::Element);
        (!storage.presence.may_contain(&member_path)).then(Vec::new)
    }

    pub(super) fn before_list_append(
        &mut self,
        place: &Place,
        list: &Ty,
    ) -> Option<(Place, Vec<Borrowing>)> {
        if !self.program.contains_borrow(list) && !self.program.has_drop_hook(list) {
            return None;
        }
        let base = self.list_base(place)?;
        if let Some(members) = self.known_list_members(&base) {
            return Some((base, members));
        }
        // We do not maintain an order across independent appends. Forget
        // obsolete ordinal views before the current Element overlay, which
        // can still preserve correlation with a saved result.
        let retired = self
            .storage_mut(&base.root)
            .remove_member_order(&base.fields);
        self.capabilities.forget(&retired);
        None
    }

    pub(super) fn append_list_member(
        &mut self,
        place: &Place,
        list: &Ty,
        value: &Expr,
        before: Option<(Place, Vec<Borrowing>)>,
    ) -> Result<Option<Place>> {
        if !value.borrowing.is_empty() {
            if self.ephemeral_borrow(self.retained_places(value.borrowing.positions().cloned())) {
                return Err(Diagnostic::new(
                    value.span,
                    "B003",
                    "a collection cannot retain a temporary owner; bind the owner first",
                ));
            }
            self.retain_origin_evidence(&value.ty, &value.borrowing, true);
            self.validate_inference(value.span)?;
            self.store_contents(
                place,
                &[Component::Element],
                &value.borrowing,
                true,
                value.span,
            )?;
        }
        // Join against the old population before widening it. An empty
        // collection contributes no invented member graph.
        self.insert_member_presence(place, list, &value.borrowing);
        let Some((base, mut members)) = before else {
            return Ok(None);
        };
        members.push(self.freeze_ordered_member(&base, members.len(), &value.borrowing));
        self.storage_mut(&base.root)
            .set_member_order(base.fields.clone(), members);
        Ok(Some(base))
    }

    pub(super) fn finite_append_order(&self, base: &Place) -> Option<Vec<Borrowing>> {
        if !matches!(base.root, PlaceRoot::Local(_) | PlaceRoot::Temporary(_)) {
            return None;
        }
        let order = self.storage(&base.root)?.ordered_members(&base.fields)?;
        (order.len() <= FINITE_MEMBER_INVENTORY).then(|| order.to_vec())
    }

    pub(super) fn record_conditional_append(
        &mut self,
        base: Place,
        members: Vec<Borrowing>,
        witness: &Position,
    ) {
        // The storage observation has its own coordinate, so evaluating the
        // same expression again cannot retag this list or earlier result copies.
        let outcome = Position::Discriminant(Position::ListAppend(base.clone().into()).into());
        if self
            .capabilities
            .copy_discriminant(outcome.clone(), witness)
        {
            self.storage_mut(&base.root)
                .set_append_order(base.fields, members, outcome);
        }
    }

    pub(super) fn relocate_list_order(
        &mut self,
        base: &Place,
        members: &[Borrowing],
    ) -> Option<Vec<Borrowing>> {
        (members.len() <= FINITE_MEMBER_INVENTORY).then(|| {
            members
                .iter()
                .enumerate()
                .map(|(ordinal, member)| self.freeze_ordered_member(base, ordinal, member))
                .collect()
        })
    }

    fn freeze_ordered_member(
        &mut self,
        base: &Place,
        ordinal: usize,
        value: &Borrowing,
    ) -> Borrowing {
        let identity = crate::ir::capabilities::Shared::from(base.clone());
        self.freeze_current_value(value, |path| {
            Position::OrderedMember(identity.clone(), ordinal, path)
        })
    }

    pub(super) fn clear_list_members(
        &mut self,
        place: &Place,
        list: &Ty,
        span: Span,
    ) -> Result<Borrowing> {
        if let Some(choices) = self.address_choices(place) {
            return self.selected_address_effects(choices, span, |checker, selected| {
                checker.clear_list_members(selected, list, span)
            });
        }
        let base = self.list_base(place);
        if base.is_none() && self.program.contains_borrow(list) {
            return Err(Diagnostic::new(
                span,
                "T010",
                "List.clear needs an exact whole collection address for borrowed members",
            ));
        }
        if let Some(base) = &base {
            self.complete_storage_projection(base, list, span);
        }
        // The old element owners remain available to destruction. Only after
        // their cleanup completes does the continuing list become empty.
        self.clear_list_uses(place, list, span)?;
        if let Some(base) = base {
            self.replace_list_members(place, &base, &[], span)?;
        } else {
            self.unknown_presence(place, list);
        }
        Ok(Borrowing::default())
    }

    pub(super) fn remove_list_member(
        &mut self,
        place: &Place,
        list: &Ty,
        index: &Expr,
        swap: bool,
        span: Span,
    ) -> Result<Borrowing> {
        if let Some(choices) = self.address_choices(place) {
            return self.selected_address_effects(choices, span, |checker, selected| {
                checker.remove_list_member(selected, list, index, swap, span)
            });
        }
        let Some(base) = self.list_base(place) else {
            if !self.program.contains_borrow(list) {
                self.unknown_presence(place, list);
                return Ok(Borrowing::default());
            }
            return Err(Diagnostic::new(
                span,
                "T010",
                "List removal needs an exact whole collection address for borrowed members",
            ));
        };
        self.complete_storage_projection(&base, list, span);
        if let Some(mut members) = self.known_list_members(&base) {
            let ordinal = self
                .inference
                .known_integer_literal(index)
                .and_then(|bits| usize::try_from(bits as i64).ok())
                .or_else(|| (members.len() == 1).then_some(0));
            if let Some(ordinal) = ordinal.filter(|&ordinal| ordinal < members.len()) {
                let selected = if swap {
                    members.swap_remove(ordinal)
                } else {
                    members.remove(ordinal)
                };
                let selected = self.freeze_value(&selected, span);
                self.replace_list_members(place, &base, &members, span)?;
                return Ok(selected);
            }
        }
        let contents = self.contents(&base, list, span);
        let retired = self
            .storage_mut(&base.root)
            .remove_member_order(&base.fields);
        self.capabilities.forget(&retired);
        // Bounds failure has no returning path. On success, bind one actual
        // occurrence without claiming which candidate left the population.
        Ok(self.partition_list_member(contents.project(Component::Element), span))
    }

    pub(super) fn pop_list_member(
        &mut self,
        place: &Place,
        list: &Ty,
        tags: (Tag, Tag),
        front: bool,
        output: &Ty,
        span: Span,
    ) -> Result<Borrowing> {
        if let Some(choices) = self.address_choices(place) {
            return self.selected_address_effects(choices, span, |checker, selected| {
                checker.pop_list_member(selected, list, tags, front, output, span)
            });
        }
        let (some, none) = tags;
        let Ty::List(element) = list else {
            unreachable!("checked List.pop receiver");
        };
        // Loan-free values need no partition proof. Their storage and actual
        // Some/None outcome still use the same primitive in native lowering.
        let Some(base) = self.list_base(place) else {
            if !self.program.contains_borrow(list) {
                self.unknown_presence(place, list);
                return Ok(Borrowing::default());
            }
            return Err(Diagnostic::new(
                span,
                "T010",
                "List.pop needs an exact whole collection address for borrowed members",
            ));
        };
        self.complete_storage_projection(&base, list, span);
        if !self.program.inhabited(element) {
            return Ok(Self::pop_outcome(none, None));
        }
        if let Some(mut members) = self.known_list_members(&base) {
            if members.is_empty() {
                return Ok(Self::pop_outcome(none, None));
            }
            let index = if front { 0 } else { members.len() - 1 };
            let selected = members.remove(index);
            // Relocate the selected owner before installing the residual order.
            // The outgoing owner must not depend on the new value at its ordinal.
            let result = self.freeze_value(&Self::pop_outcome(some, Some(&selected)), span);
            self.replace_list_members(place, &base, &members, span)?;
            return Ok(result);
        }

        let contents = self.contents(&base, list, span);
        self.split_unordered_end(place, &base, &contents, tags, output, span)
    }

    fn pop_outcome(tag: Tag, payload: Option<&Borrowing>) -> Borrowing {
        let mut outcome = Borrowing::default();
        if let Some(payload) = payload {
            outcome.embed(tag.component(), payload);
        }
        outcome.presence.select(&[], tag.number());
        outcome
    }

    fn replace_list_members(
        &mut self,
        place: &Place,
        base: &Place,
        members: &[Borrowing],
        span: Span,
    ) -> Result<()> {
        let retired = self
            .storage(&base.root)
            .expect("canonical list")
            .observations_below(&base.fields)
            .cloned()
            .collect::<BTreeSet<_>>();
        let mut inventory = Borrowing::default();
        inventory.presence.empty_collection();
        if let Some((first, peers)) = members.split_first() {
            let mut envelope = first.clone();
            for peer in peers {
                envelope.merge(peer);
            }
            inventory.embed(Component::Element, &envelope);
            inventory.presence.insert_member(&[], &envelope.presence);
        }
        let invalidation = self.capabilities.capture_referent_write(place);
        self.store_population(base, &[], &inventory, false, span, &invalidation)?;
        let stored = self.storage_mut(&base.root);
        stored.set_member_order(base.fields.clone(), members.to_vec());
        let continuing = stored
            .observations_below(&base.fields)
            .cloned()
            .collect::<BTreeSet<_>>();
        self.capabilities
            .forget(&retired.difference(&continuing).cloned().collect());
        Ok(())
    }

    // When order is lost, no candidate loan can be individually subtracted.
    // Distinct-occurrence Q partitions the selected owner and its peers.
    fn split_unordered_end(
        &mut self,
        place: &Place,
        base: &Place,
        contents: &Borrowing,
        tags: (Tag, Tag),
        output: &Ty,
        span: Span,
    ) -> Result<Borrowing> {
        let (some, none) = tags;
        let before = self.snapshot();
        let witness = Position::Discriminant(
            self.member_position(Position::Expression(span, vec![]))
                .into(),
        );
        let mut selected = self.partition_list_member(
            Self::pop_outcome(some, Some(&contents.project(Component::Element))),
            span,
        );
        self.capabilities
            .set_discriminant(witness.clone(), some.number());
        selected.locate_discriminant(vec![], witness.clone());
        let nonempty = self.snapshot();

        self.restore(before.clone());
        self.replace_list_members(place, base, &[], span)?;
        self.capabilities
            .set_discriminant(witness.clone(), none.number());
        let mut empty = Self::pop_outcome(none, None);
        empty.locate_discriminant(vec![], witness);
        let no_members = self.snapshot();
        Ok(self.join(
            &before,
            &[nonempty, no_members],
            span,
            &[Some(&selected), Some(&empty)],
            Some(output),
        ))
    }

    fn partition_list_member(&mut self, mut selected: Borrowing, span: Span) -> Borrowing {
        let scope = self.members.last().map(|member| member.scope.clone());
        let position = |path| {
            let role = Position::Expression(span, path);
            match &scope {
                Some(scope) => Position::Scoped(scope.clone(), role.into()),
                None => role,
            }
        };
        let selected_roles = selected
            .components()
            .map(|(path, _)| {
                (
                    position(path.to_vec()),
                    selected.positions_at(path).cloned().collect(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        self.capabilities.partition_member(&selected_roles);
        for (path, _) in selected.clone().components() {
            selected.locate(path, [position(path.to_vec())]);
        }
        for (path, _) in selected.clone().families() {
            selected.locate_family(path, [position(path.to_vec())]);
        }
        selected
    }
}
