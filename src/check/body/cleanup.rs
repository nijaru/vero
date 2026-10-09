mod edges;
mod uses;

use super::FunctionChecker;
use crate::{
    ir::{Expr, Ty, borrowing::Borrowing},
    source::Span,
};

pub(super) use crate::ir::cleanup::Owner;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Temporary {
    pub ty: Ty,
    pub depth: usize,
    pub borrowing: Borrowing,
}

impl FunctionChecker<'_> {
    pub(super) fn consume_temporary(&mut self, value: &Expr) {
        // Copy acquisition leaves any lent source slot initialized; affine
        // transfer disables the source owner, independently of Drop needs.
        if value.is_value() && !self.program.copyable(&value.ty) {
            self.temporary_contents.remove(&value.span);
        }
    }

    pub(super) fn complete_value(&mut self, value: &Expr) {
        use crate::ir::{ExprKind, Passing};
        match &value.kind {
            ExprKind::Record { fields } => {
                for (_, field) in fields {
                    self.consume_temporary(field);
                }
            }
            ExprKind::Construct {
                payload: Some(payload),
                ..
            } => self.consume_temporary(payload),
            ExprKind::Call { args, passes, .. } => {
                for (argument, passing) in args.iter().zip(passes) {
                    if *passing == Passing::Take {
                        self.consume_temporary(argument);
                    }
                }
            }
            ExprKind::Try(inner) => self.consume_temporary(inner),
            ExprKind::Coerce(inner) => self.complete_value(inner),
            ExprKind::If {
                then_block,
                else_block,
                ..
            } => {
                self.temporary_contents.remove(&then_block.span);
                if let Some(block) = else_block {
                    self.temporary_contents.remove(&block.span);
                }
            }
            ExprKind::Block(block) if block.span != value.span => {
                self.temporary_contents.remove(&block.span);
            }
            _ => {}
        }
        self.retain_temporary(value);
    }

    pub(super) fn retain_temporary(&mut self, value: &Expr) {
        if value.is_value() && self.program.needs_drop(&value.ty) {
            self.register_temporary(value.span, &value.ty, &value.borrowing);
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
        let contents = Temporary {
            ty: ty.clone(),
            depth,
            borrowing: borrowing.clone(),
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
        for (path, _) in self.program.cleanup_components(ty) {
            retained.insert(path.clone(), contents.at(&path).iter().copied());
            retained.locate(&path, contents.positions_at(&path).cloned());
        }
        retained
    }

    pub(super) fn end_expression_region(
        &mut self,
        exit: Span,
        continuing: bool,
    ) -> crate::source::Result<()> {
        for owner in self.cleanup_regions.pop().into_iter().rev() {
            let Owner::Temporary(span) = owner else {
                unreachable!("lexical owners cannot belong to full-expression regions");
            };
            if continuing {
                self.cleanup_owner(&owner, exit)?;
            }
            self.temporary_contents.remove(&span);
        }
        Ok(())
    }
}
