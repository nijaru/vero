//! Synthesize monomorphic helpers for derived `Equal`, `Order`, and `Clone`.

use super::*;
use crate::diag::FileId;

mod clone;
mod equal;
mod order;

impl Specializer<'_> {
    pub(super) fn builtin_operator(&mut self, id: TraitId, ty: &Type) -> FnId {
        use crate::checked::Operator;
        let key = (id, ty.clone());
        if let Some(&f) = self.builtin_operators.get(&key) {
            return f;
        }
        let span = Self::synth_span();
        let mono = self.mono_type(ty);
        let mut params = self.src.traits[id.0].methods[0].params.clone();
        let locals = params
            .iter_mut()
            .map(|p| {
                p.ty = mono.clone();
                CheckedLocal {
                    name: p.name.clone(),
                    ty: mono.clone(),
                    mutable: false,
                    borrowed: false,
                    span,
                }
            })
            .collect();
        let body = if id == self.src.builtins.partial_order_trait {
            self.partial_order_body(ty, &mono)
        } else {
            let lhs = Box::new(self.synth_local_place(LocalId(0), mono.clone()));
            let kind = match self.src.builtins.operator(id).expect("fixed operator") {
                Operator::Unary(op) => CheckedExprKind::Unary(op, lhs),
                Operator::Binary(op) => CheckedExprKind::Binary(
                    op,
                    lhs,
                    Box::new(self.synth_local_place(LocalId(1), mono.clone())),
                ),
            };
            self.synth_node(mono, kind)
        };
        let result = body.ty.clone();
        let tail = Some(Box::new(body));
        let f = self.reserve_fn();
        self.functions[f.0] = Some(CheckedFunction {
            lending: Default::default(),
            name: format!("__operator_{}", f.0),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub: false,
            is_builtin: true,
            generics: GenericParams::default(),
            params,
            return_ty: result.clone(),
            result_header_err: None,
            from_sources: vec![],
            locals,
            body: CheckedBlock {
                span,
                statements: vec![],
                tail,
                ty: result,
                cleanup: vec![],
                exit: Some(Exit::Return),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: vec![],
            span,
        });
        self.builtin_operators.insert(key, f);
        f
    }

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
