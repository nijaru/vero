use super::{BinaryOp, Builtins, TraitId, Type, UnaryOp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operator {
    Binary(BinaryOp),
    Unary(UnaryOp),
}

use BinaryOp::*;
use Operator::{Binary, Unary};

pub(super) const OPERATORS: [(&str, &str, Operator); 12] = [
    ("Add", "add", Binary(Add)),
    ("Sub", "sub", Binary(Sub)),
    ("Mul", "mul", Binary(Mul)),
    ("Div", "div", Binary(Div)),
    ("Rem", "rem", Binary(Rem)),
    ("Neg", "neg", Unary(UnaryOp::Negate)),
    ("BitAnd", "bit_and", Binary(BitAnd)),
    ("BitOr", "bit_or", Binary(BitOr)),
    ("BitXor", "bit_xor", Binary(BitXor)),
    ("BitNot", "bit_not", Unary(UnaryOp::BitNot)),
    ("Shl", "shl", Binary(Shl)),
    ("Shr", "shr", Binary(Shr)),
];

impl Builtins {
    pub(crate) fn operator(&self, id: TraitId) -> Option<Operator> {
        self.operator_traits
            .iter()
            .position(|&t| t == id)
            .map(|i| OPERATORS[i].2)
    }

    pub(super) fn compound_update(&self, op: BinaryOp) -> Option<super::FnId> {
        let index = OPERATORS
            .iter()
            .position(|entry| entry.2 == Operator::Binary(op))?;
        self.compound_updates[index]
    }

    pub(crate) fn operator_trait(&self, op: Operator) -> Option<TraitId> {
        OPERATORS
            .iter()
            .position(|entry| entry.2 == op)
            .map(|i| self.operator_traits[i])
    }
}

impl Operator {
    pub(super) fn mask(self) -> bool {
        matches!(
            self,
            Binary(BitAnd | BitOr | BitXor) | Unary(UnaryOp::BitNot)
        )
    }

    pub(super) fn all_lanes(self) -> bool {
        matches!(self, Binary(Add | Sub | Mul | Div))
    }

    pub(super) fn real(self) -> bool {
        self.all_lanes() || self == Unary(UnaryOp::Negate)
    }

    pub(super) fn scalar(self, ty: &Type) -> bool {
        if let Some((min, _)) = ty.integer_bounds() {
            return self != Unary(UnaryOp::Negate) || min < 0;
        }
        matches!(ty, Type::F32 | Type::F64) && self.real()
    }
}
