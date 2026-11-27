mod edges;
mod lifetimes;
mod uses;

use super::FunctionChecker;
use crate::{
    ir::{Expr, Ty, borrowing::Borrowing},
    source::Span,
};

pub(super) use crate::ir::cleanup::Owner;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum TemporaryKind {
    Expression,
    MatchHead,
    GuardSlot,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Temporary {
    pub kind: TemporaryKind,
    pub ty: Ty,
    pub depth: usize,
    pub borrowing: Borrowing,
}

impl FunctionChecker<'_> {
    // Ordinary expression owners end at their full expression. Pattern heads
    // and provisional slots instead have explicit selection/attempt boundaries;
    // retention inside those scopes is valid, and expiration checks escape.
    pub(super) fn ephemeral_borrow(
        &self,
        places: impl IntoIterator<Item = crate::ir::Place>,
    ) -> bool {
        places.into_iter().any(|place| {
            if let crate::ir::PlaceRoot::Temporary(span) = place.root {
                self.temporary_contents
                    .get(&span)
                    .is_none_or(|value| value.kind == TemporaryKind::Expression)
            } else {
                false
            }
        })
    }

    pub(super) fn consume_temporary(&mut self, value: &Expr) {
        // Only transfer the completed value's actual owner. Source places and
        // synthetic values sharing its diagnostic span are not that owner.
        if let Some(source) = value.temporary {
            self.temporary_contents.remove(&source);
        }
    }

    pub(super) fn complete_value(&mut self, value: &mut Expr) {
        use crate::ir::{ExprKind, OperandStorage};
        if value.temporary.is_some() {
            self.retain_temporary(value);
            return;
        }
        match &mut value.kind {
            ExprKind::Record { fields } => {
                for (_, field) in fields {
                    if field.storage == OperandStorage::Owned {
                        self.consume_temporary(&field.value);
                    }
                }
            }
            ExprKind::Construct {
                payload: Some(payload),
                ..
            } => self.consume_temporary(payload),
            ExprKind::Call { args, .. } => {
                for operand in args {
                    if operand.storage == OperandStorage::Owned {
                        self.consume_temporary(&operand.value);
                    }
                }
            }
            ExprKind::Try { operand, .. } => self.consume_temporary(operand),
            ExprKind::Coerce(inner) => {
                self.complete_value(inner);
                value.temporary = inner.temporary;
            }
            ExprKind::If {
                then_block,
                else_block,
                ..
            } => {
                self.consume_block_result(then_block);
                if let Some(block) = else_block {
                    self.consume_block_result(block);
                }
            }
            _ => {}
        }
        self.retain_temporary(value);
    }

    pub(super) fn retain_temporary(&mut self, value: &mut Expr) {
        if value.temporary.is_some()
            || (value.is_value()
                && (self.program.needs_drop(&value.ty)
                    || value.borrowing.discriminants().next().is_some()))
        {
            self.materialize_temporary(value);
        }
    }

    // Materialization is idempotent across move/coercion wrappers. Only a new
    // owner uses the expression span as its slot key; an existing owner keeps
    // its current contents, presence, region and kind.
    pub(super) fn materialize_temporary(&mut self, value: &mut Expr) -> crate::ir::Place {
        let source = match value.temporary {
            Some(source) => source,
            None => {
                self.register_temporary(value.span, &value.ty, &value.borrowing);
                value.temporary = Some(value.span);
                value.span
            }
        };
        let stored = self
            .temporary_contents
            .get_mut(&source)
            .expect("completed value owns its registered temporary");
        stored.ty = value.ty.clone();
        value.borrowing = stored.borrowing.clone();
        crate::ir::Place {
            root: crate::ir::PlaceRoot::Temporary(source),
            fields: vec![],
        }
    }

    // Branches/breaks reserve a result slot before crossed cleanup. Completing
    // that new control result installs the joined, frozen output into its slot
    // once; later expression wrappers must only reuse the recorded owner.
    pub(super) fn complete_control_temporary(&mut self, value: &mut Expr, slot: Span) {
        if self.program.needs_drop(&value.ty) {
            assert!(value.temporary.is_none(), "new control result");
            self.register_temporary(slot, &value.ty, &value.borrowing);
            value.temporary = Some(slot);
            value.borrowing = self.temporary_contents[&slot].borrowing.clone();
        }
    }

    pub(super) fn register_temporary(&mut self, span: Span, ty: &Ty, borrowing: &Borrowing) {
        self.register_temporary_in(
            span,
            ty,
            borrowing,
            self.cleanup_regions.len() - 1,
            self.depth,
        );
    }

    fn register_temporary_in(
        &mut self,
        span: Span,
        ty: &Ty,
        borrowing: &Borrowing,
        region: usize,
        depth: usize,
    ) {
        use std::collections::btree_map::Entry;
        // Initialized temporary storage owns its current descriptor roles,
        // just like a local. Completed values and projections must refer to
        // these roles, not to the expressions which initialized their fields.
        let borrowing = self.locate_storage(
            &crate::ir::PlaceRoot::Temporary(span),
            &[],
            borrowing,
            false,
            None,
        );
        self.initialize_owned(crate::ir::PlaceRoot::Temporary(span));
        let contents = Temporary {
            kind: TemporaryKind::Expression,
            ty: ty.clone(),
            depth,
            borrowing,
        };
        match self.temporary_contents.entry(span) {
            Entry::Occupied(mut entry) => {
                // This is the current value at one exact storage position, not
                // a weak store or a control-flow join of different alternatives.
                entry.insert(contents);
            }
            Entry::Vacant(entry) => {
                entry.insert(contents);
                self.cleanup_regions
                    .register_in(region, Owner::Temporary(span));
            }
        }
    }

    pub(super) fn transfer_temporary(
        &mut self,
        value: &Expr,
        destination: Span,
        region: usize,
        depth: usize,
    ) {
        self.consume_temporary(value);
        if self.program.needs_drop(&value.ty) {
            self.register_temporary_in(destination, &value.ty, &value.borrowing, region, depth);
        }
    }

    pub(super) fn transfer_block_result(
        &mut self,
        block: &crate::ir::Block,
        destination: Span,
        region: usize,
        depth: usize,
    ) {
        if let Some(contents) = self.consume_block_result(block) {
            self.register_temporary_in(destination, &block.ty, &contents.borrowing, region, depth);
        }
    }

    pub(super) fn consume_block_result(&mut self, block: &crate::ir::Block) -> Option<Temporary> {
        self.program.needs_drop(&block.ty).then(|| {
            self.temporary_contents
                .remove(&block.span)
                .expect("continuing owned block result")
        })
    }

    pub(super) fn cleanup_borrowing(&self, ty: &Ty, contents: &Borrowing) -> Borrowing {
        let mut retained = Borrowing::default();
        let uses = self
            .program
            .cleanup_components(ty)
            .into_iter()
            .map(|(path, _)| path)
            .collect::<std::collections::BTreeSet<_>>();
        // Inactive payloads and empty lists have no stored descriptor at some
        // schema paths. Retain actual evidence, not fabricated schema values.
        // Hooks still undergo implicit call checking independently of this map.
        for (path, family) in contents.families() {
            if uses.contains(path) {
                retained.insert_family(path.to_vec(), family.clone());
            }
        }
        for (path, loans) in contents.components() {
            if uses.contains(path) && !loans.is_empty() {
                retained.insert(path.to_vec(), loans.iter().copied());
                retained.locate(path, contents.positions_at(path).cloned());
            }
        }
        retained
    }
}
