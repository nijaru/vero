use super::FunctionChecker;
use crate::{
    ir::{Expr, Ty, borrowing::Borrowing},
    source::Span,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Owner {
    Local(usize),
    Temporary(Span),
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Temporary {
    pub ty: Ty,
    pub depth: usize,
    pub borrowing: Borrowing,
}

impl FunctionChecker<'_> {
    pub(super) fn consume_temporary(&mut self, value: &Expr) {
        if value.is_value() {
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
        use std::collections::btree_map::Entry;
        match self.temporary_contents.entry(span) {
            Entry::Occupied(mut entry) => {
                entry.get_mut().borrowing.merge(borrowing);
            }
            Entry::Vacant(entry) => {
                entry.insert(Temporary {
                    ty: ty.clone(),
                    depth: self.depth,
                    borrowing: borrowing.clone(),
                });
                self.cleanup_regions.register(Owner::Temporary(span));
            }
        }
    }

    pub(super) fn cleanup_borrowing(&self, ty: &Ty, contents: &Borrowing) -> Borrowing {
        let mut retained = Borrowing::default();
        for (path, _) in self.program.cleanup_components(ty) {
            retained.insert(path.clone(), contents.at(&path).iter().copied());
            retained.locate(&path, contents.positions_at(&path).cloned());
        }
        retained
    }

    pub(super) fn end_expression_region(&mut self) {
        for owner in self.cleanup_regions.pop().into_iter().rev() {
            let Owner::Temporary(span) = owner else {
                unreachable!("lexical owners cannot belong to full-expression regions");
            };
            self.temporary_contents.remove(&span);
        }
    }
}
