//! ABI-sensitive signatures which do not name an ordinary checked function.
use crate::checked::{BuiltinOp, RawOp, SimdOp, Type};
use crate::mir::MirBuiltinOp;

pub(super) fn symbolic(t: &Type) -> bool {
    matches!(
        t,
        Type::Param(_) | Type::AssocProj { .. } | Type::Opaque(..) | Type::Const(_)
    )
}

pub(super) fn valid(op: &MirBuiltinOp, args: &[&Type], ret: &Type, generic: bool) -> bool {
    match op {
        MirBuiltinOp::MapEntryFactory { .. } => {
            matches!(
                args,
                [
                    Type::Map { .. },
                    _,
                    Type::Tuple(_)
                        | Type::Closure(_)
                        | Type::Callable(_)
                        | Type::ScopedCallback(_)
                        | Type::FnPointer(_)
                        | Type::Box(_)
                ]
            ) && *ret == Type::CaptureAddress
        }
        MirBuiltinOp::Checked(BuiltinOp::Raw(op)) => raw(op, args, ret),
        MirBuiltinOp::Checked(BuiltinOp::Simd(op)) => simd(*op, args, ret, generic),
        MirBuiltinOp::Checked(BuiltinOp::SimdChunks { width, .. }) => {
            (*width > 0 || generic && ret.has_generic())
                && args.len() == 1
                && matches!(ret,Type::Tuple(parts) if parts.len()==2)
        }
        MirBuiltinOp::Checked(BuiltinOp::SimdChunksVisit { width, .. }) => {
            (*width > 0 || generic && args.iter().any(|t| t.has_generic()))
                && args.len() == 2
                && *ret == Type::Void
        }
        _ => true,
    }
}

fn raw(op: &RawOp, args: &[&Type], ret: &Type) -> bool {
    use RawOp::*;
    // Specialization erases raw pointees to CVoid. Offset retains its stride
    // type; reads and writes retain the value type in the MIR signature.
    let matches_pointee = |p: &Type, t: &Type| {
        (*p == Type::CVoid || p == t) && !matches!(t, Type::Void | Type::Never | Type::CVoid)
    };
    match (op, args) {
        (Null, []) => matches!(ret, Type::RawPtr(..)),
        (IsNull, [Type::RawPtr(..)]) => *ret == Type::Bool,
        (Cast, [Type::RawPtr(..)]) => matches!(ret, Type::RawPtr(..)),
        (Offset(t), [p @ Type::RawPtr(_, elem), Type::Int]) => {
            *p == ret && matches_pointee(elem, t)
        }
        (Read | ReadVolatile, [Type::RawPtr(_, elem)]) => matches_pointee(elem, ret),
        (WriteInit | WriteVolatile | WriteReplace, [Type::RawPtr(true, elem), value]) => {
            matches_pointee(elem, value)
                && if *op == WriteReplace {
                    ret == *value
                } else {
                    *ret == Type::Void
                }
        }
        (SpanAddress, [Type::Span(t)]) => {
            matches!(ret,Type::RawPtr(false,u) if matches_pointee(u,t))
        }
        (SpanAddress, [Type::MutSpan(t)]) => {
            matches!(ret,Type::RawPtr(true,u) if matches_pointee(u,t))
        }
        (FromRawParts, [_, Type::RawPtr(m, t), Type::Int])
        | (FromStaticRawParts, [Type::RawPtr(m, t), Type::Int]) => {
            matches!((m,ret),(false,Type::Span(u))|(true,Type::MutSpan(u)) if matches_pointee(t,u))
        }
        _ => false,
    }
}
fn simd(op: SimdOp, args: &[&Type], ret: &Type, generic: bool) -> bool {
    use SimdOp::*;
    let arity = match op {
        MaskFrom | MaskPrefix | MaskCount | MaskFirst | FromArray | ToArray | Widen | Exact
        | ExactOrTrap | RoundTo | Splat | ReduceSum | ReduceWrappingSum | ReduceMin | ReduceMax => {
            1
        }
        Compare(_) | Extract | Load => 2,
        Replace | Select | Store | LoadOr | LoadPartial => 3,
        MaskedLoad | MaskedStore => 4,
    };
    if args.len() != arity {
        return false;
    }
    if op == ExactOrTrap {
        return args[0].unsigned_lane_bits().is_some()
            && ret.unsigned_lane_bits().is_some()
            && match (args[0], ret) {
                (Type::Simd(_, a), Type::Simd(_, b)) => a == b,
                (Type::Simd(..), _) | (_, Type::Simd(..)) => false,
                _ => true,
            };
    }
    if generic && (symbolic(ret) || args.iter().any(|t| symbolic(t))) {
        return true;
    }
    match (op, args[0]) {
        (Extract | Replace, Type::Simd(elem, n)) => {
            matches!(args[1],Type::Index(bound) if bound==n)
                && if op == Replace {
                    ret == args[0] && args[2] == elem.as_ref()
                } else {
                    ret == elem.as_ref()
                }
        }
        (Compare(_), Type::Simd(_, n)) => {
            args[0] == args[1] && matches!(ret,Type::Mask(width) if width==n)
        }
        (Select, Type::Mask(n)) => {
            args[1] == ret && args[2] == ret && matches!(ret,Type::Simd(_,width) if width==n)
        }
        (Store | MaskedStore, _) => *ret == Type::Void,
        (Exact, _) => matches!(ret, Type::Result { .. }),
        _ => true,
    }
}
