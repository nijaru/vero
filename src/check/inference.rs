use crate::ir::{
    self, Ty,
    loans::LoanId,
    origins::{Bounds, Origin},
};
use std::collections::{BTreeMap, BTreeSet};

// Equality of application arguments is distinct from outlives and from the
// address/authority graph. Only flexible variables acquire substitution links.
#[derive(Default)]
pub(super) struct Inference {
    links: BTreeMap<Origin, Origin>,
    suppliers: BTreeMap<Origin, BTreeSet<LoanId>>,
    revision: usize,
}

impl Inference {
    pub fn resolve(&self, mut origin: Origin) -> Origin {
        while let Some(&next) = self.links.get(&origin) {
            origin = next;
        }
        origin
    }

    pub fn ty(&self, ty: &Ty) -> Ty {
        ty.substitute(&|origin| self.resolve(origin))
    }

    pub fn revision(&self) -> usize {
        self.revision
    }

    pub fn compatible(&self, left: Origin, right: Origin, bounds: &Bounds) -> bool {
        let left = self.resolve(left);
        let right = self.resolve(right);
        left == right
            || matches!(left, Origin::Inferred { .. })
            || matches!(right, Origin::Inferred { .. })
            || (bounds.outlives(left, right) && bounds.outlives(right, left))
    }

    pub fn equate(&mut self, left: Origin, right: Origin, bounds: &Bounds) -> bool {
        let left = self.resolve(left);
        let right = self.resolve(right);
        if left == right {
            return true;
        }
        let (from, to) = match (left, right) {
            (Origin::Inferred { .. }, Origin::Inferred { .. }) => {
                (left.max(right), left.min(right))
            }
            (Origin::Inferred { .. }, _) => (left, right),
            (_, Origin::Inferred { .. }) => (right, left),
            _ => return self.compatible(left, right, bounds),
        };
        // Canonical flexible representatives only link towards a smaller
        // representative or a rigid anchor, so links cannot form cycles.
        self.links.insert(from, to);
        self.revision += 1;
        true
    }

    pub fn applications(
        &mut self,
        actual: &Ty,
        expected: &Ty,
        invariant: bool,
        bounds: &Bounds,
    ) -> bool {
        match (actual, expected) {
            (Ty::View(a), Ty::View(b)) => !invariant || self.equate(*a, *b, bounds),
            (
                Ty::Reference {
                    origin: a,
                    access: x,
                    referent: t,
                },
                Ty::Reference {
                    origin: b,
                    access: y,
                    referent: u,
                },
            ) => {
                x == y
                    && (!invariant || self.equate(*a, *b, bounds))
                    && self.applications(t, u, true, bounds)
            }
            (Ty::List(a), Ty::List(b)) => self.applications(a, b, true, bounds),
            (Ty::Result(a, b), Ty::Result(c, d)) => {
                self.applications(a, c, true, bounds) && self.applications(b, d, true, bounds)
            }
            (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
                a == b
                    && x.len() == y.len()
                    && x.iter().zip(y).all(|(&x, &y)| self.equate(x, y, bounds))
            }
            _ => actual == expected || *actual == Ty::Never,
        }
    }

    pub fn supply(&mut self, origin: Origin, roots: impl IntoIterator<Item = LoanId>) {
        if !matches!(origin, Origin::Inferred { .. }) {
            return;
        }
        let suppliers = self.suppliers.entry(origin).or_default();
        let before = suppliers.len();
        suppliers.extend(roots);
        self.revision += usize::from(suppliers.len() != before);
    }

    pub fn demands(&self) -> impl Iterator<Item = (Origin, &BTreeSet<LoanId>)> {
        self.suppliers.iter().filter_map(|(&origin, roots)| {
            let required = self.resolve(origin);
            (!matches!(required, Origin::Inferred { .. }) && !roots.is_empty())
                .then_some((required, roots))
        })
    }

    // Publish canonical types once, after all body constraints and their
    // provenance evidence have been checked. Lowering needs no inference graph.
    pub fn finish(&self, locals: &mut [ir::Local], body: &mut ir::Block) {
        for local in locals {
            local.ty = self.ty(&local.ty);
        }
        self.block(body);
    }

    fn block(&self, block: &mut ir::Block) {
        block.ty = self.ty(&block.ty);
        for statement in &mut block.statements {
            match statement {
                ir::Stmt::Let { value, .. } | ir::Stmt::Return(value) | ir::Stmt::Expr(value) => {
                    self.expression(value)
                }
                ir::Stmt::Assign { target, value } => {
                    self.expression(target);
                    self.expression(value);
                }
                ir::Stmt::While { condition, body } => {
                    self.expression(condition);
                    self.block(body);
                }
            }
        }
        if let Some(tail) = &mut block.tail {
            self.expression(tail);
        }
    }

    fn expression(&self, expression: &mut ir::Expr) {
        expression.ty = self.ty(&expression.ty);
        match &mut expression.kind {
            ir::ExprKind::Sequence {
                prefix, terminal, ..
            } => {
                for value in prefix {
                    self.expression(value);
                }
                self.expression(terminal);
            }
            ir::ExprKind::Copy(value)
            | ir::ExprKind::Move(value)
            | ir::ExprKind::Coerce(value)
            | ir::ExprKind::Borrow(value)
            | ir::ExprKind::Deref(value)
            | ir::ExprKind::Unary(_, value)
            | ir::ExprKind::Field(value, _)
            | ir::ExprKind::Try(value) => self.expression(value),
            ir::ExprKind::Binary(_, left, right) => {
                self.expression(left);
                self.expression(right);
            }
            ir::ExprKind::Call { origins, args, .. } => {
                for origin in origins {
                    *origin = self.resolve(*origin);
                }
                for value in args {
                    self.expression(value);
                }
            }
            ir::ExprKind::Record { fields } => {
                for (_, value) in fields {
                    self.expression(value);
                }
            }
            ir::ExprKind::Construct { payload, .. } => {
                if let Some(value) = payload {
                    self.expression(value);
                }
            }
            ir::ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                self.expression(condition);
                self.block(then_block);
                if let Some(block) = else_block {
                    self.block(block);
                }
            }
            ir::ExprKind::Match { value, arms } => {
                self.expression(value);
                for arm in arms {
                    self.block(&mut arm.body);
                }
            }
            ir::ExprKind::Block(block) => self.block(block),
            ir::ExprKind::Int(_)
            | ir::ExprKind::Bool(_)
            | ir::ExprKind::Bytes(_)
            | ir::ExprKind::Unit
            | ir::ExprKind::Local(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ir::origins::Owner, source::Span};

    #[test]
    fn application_equality_preserves_phantoms_and_supplier_demands() {
        let site = Span {
            source: 0,
            start: 0,
            end: 1,
        };
        let a = Origin::inferred(0, site, 0);
        let b = Origin::inferred(0, site, 1);
        let rigid = Origin::Parameter {
            owner: Owner::Function(0),
            index: 0,
        };
        let other = Origin::Parameter {
            owner: Owner::Function(0),
            index: 1,
        };
        let mut bounds = Bounds::default();
        bounds.require(rigid, other);
        let mut inference = Inference::default();
        inference.supply(a, [1]);
        inference.supply(b, [2]);
        assert!(inference.applications(
            &Ty::Record(0, vec![a, b]),
            &Ty::Record(0, vec![b, rigid]),
            false,
            &bounds
        ));
        assert_eq!(
            inference.ty(&Ty::Record(0, vec![a, b])),
            Ty::Record(0, vec![rigid, rigid])
        );
        assert_eq!(
            inference
                .demands()
                .map(|(origin, roots)| (origin, roots.iter().copied().collect::<Vec<_>>()))
                .collect::<Vec<_>>(),
            [(rigid, vec![1]), (rigid, vec![2])]
        );
        assert!(!inference.applications(
            &Ty::Enum(0, vec![rigid]),
            &Ty::Enum(0, vec![other]),
            false,
            &bounds
        ));
        assert!(inference.applications(&Ty::View(b), &Ty::View(Origin::Static), false, &bounds));
        assert_eq!(
            inference.resolve(b),
            rigid,
            "root descriptor shortening is not application equality"
        );
        let revision = inference.revision();
        assert!(inference.applications(
            &Ty::Record(0, vec![b]),
            &Ty::Record(0, vec![a]),
            false,
            &bounds
        ));
        assert_eq!(
            inference.revision(),
            revision,
            "rechecking a stable site converges"
        );
    }
}
