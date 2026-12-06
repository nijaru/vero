//! Synthesize monomorphic helpers for derived `Equal`, `Order`, and `Clone`.

use super::*;
use crate::diag::FileId;

mod clone;
mod equal;
mod order;

impl Specializer<'_> {
    pub(super) fn synth_span() -> Span {
        Span {
            file: FileId(u32::MAX),
            start: 0,
            end: 0,
        }
    }

    pub(super) fn synth_node(&mut self, ty: Type, kind: CheckedExprKind) -> CheckedExpr {
        CheckedExpr {
            id: self.fresh_expr_id(),
            span: Self::synth_span(),
            ty,
            origins: OriginSet::new(),
            loans: Vec::new(),
            acquisition: None,
            kind,
        }
    }

    pub(super) fn synth_local_place(&mut self, root: LocalId, ty: Type) -> CheckedExpr {
        let span = Self::synth_span();
        self.synth_node(
            ty.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root,
                projections: Vec::new(),
                ty,
                span,
            }),
        )
    }

    fn synth_field_place(&mut self, root: LocalId, field: usize, ty: Type) -> CheckedExpr {
        let span = Self::synth_span();
        self.synth_node(
            ty.clone(),
            CheckedExprKind::Place(CheckedPlace {
                root,
                projections: vec![Projection::Field(field)],
                ty,
                span,
            }),
        )
    }
}
