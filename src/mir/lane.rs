//! Fuse only checked replacements whose receiver and destination cannot diverge.
use crate::checked::{
    BuiltinOp, CallTarget, CheckedExpr, CheckedExprKind as Expr, CheckedPlace, Constant,
    Projection, SimdOp, Type,
};
pub(super) fn lane_update<'a>(
    dest: &CheckedPlace,
    rhs: &'a CheckedExpr,
) -> Option<(&'a CheckedPlace, &'a CheckedExpr, &'a CheckedExpr)> {
    if !matches!(dest.ty, Type::Simd(..)) {
        return None;
    }
    let Expr::Call(CallTarget::Builtin(BuiltinOp::Simd(SimdOp::Replace)), args) = &rhs.kind else {
        return None;
    };
    let [receiver, lane, value] = args.as_slice() else {
        return None;
    };
    let Expr::Place(src) = &receiver.value.kind else {
        return None;
    };
    if lane.parameter != 1
        || !same_slot(src, dest)
        || !read_only(&lane.value)
        || !read_only(&value.value)
    {
        return None;
    }
    Some((src, &lane.value, &value.value))
}

fn same_slot(a: &CheckedPlace, b: &CheckedPlace) -> bool {
    a.root == b.root
        && a.projections.len() == b.projections.len()
        && a.projections
            .iter()
            .zip(&b.projections)
            .all(|(x, y)| match (x, y) {
                (Projection::Field(i), Projection::Field(j)) => i == j,
                (Projection::Index(i), Projection::Index(j)) => same_index(i, j),
                _ => false,
            })
}

fn same_index(a: &CheckedExpr, b: &CheckedExpr) -> bool {
    if a.ty != b.ty {
        return false;
    }
    match (&a.kind, &b.kind) {
        (Expr::Place(x), Expr::Place(y)) => same_slot(x, y),
        (Expr::Literal(Constant::Integer(x)), Expr::Literal(Constant::Integer(y))) => x == y,
        (Expr::Binary(op, x, y), Expr::Binary(other, u, v)) => {
            op == other && same_index(x, u) && same_index(y, v)
        }
        _ => false,
    }
}

fn read_only(expr: &CheckedExpr) -> bool {
    match &expr.kind {
        Expr::Literal(_) | Expr::Const(_) => true,
        Expr::Place(place) => place.projections.iter().all(|p| match p {
            Projection::Index(index) => read_only(index),
            Projection::Field(_) => true,
            _ => false,
        }),
        Expr::Binary(_, a, b) => read_only(a) && read_only(b),
        _ => false,
    }
}
