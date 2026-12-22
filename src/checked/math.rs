use super::{CheckedConst, ConstId, Constant, Type};
use crate::diag::Span;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MathConstants([ConstId; 3]);

impl MathConstants {
    const VALUES: [(&'static str, f64); 3] = [
        ("PI", std::f64::consts::PI),
        ("E", std::f64::consts::E),
        ("TAU", std::f64::consts::TAU),
    ];

    pub(crate) fn register(consts: &mut Vec<CheckedConst>, span: Span) -> Self {
        Self(Self::VALUES.map(|(name, value)| {
            let id = ConstId(consts.len());
            consts.push(CheckedConst {
                name: name.into(),
                is_pub: true,
                ty: Type::F64,
                value: Constant::Float(value),
                span,
            });
            id
        }))
    }

    pub(crate) fn iter(self) -> impl Iterator<Item = (&'static str, ConstId)> {
        Self::VALUES.into_iter().map(|(name, _)| name).zip(self.0)
    }
}

macro_rules! math_operations {
    ($($op:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub enum MathOp { $($op),+ }

        impl MathOp {
            pub(crate) const ALL: &'static [Self] = &[$(Self::$op),+];

            pub(crate) fn named(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$op),)+
                    _ => None,
                }
            }

            pub(crate) fn name(self) -> &'static str {
                match self { $(Self::$op => $name),+ }
            }
        }
    };
}

math_operations! {
    Abs => "abs",
    Sqrt => "sqrt",
    Floor => "floor",
    Ceil => "ceil",
    Round => "round",
    Trunc => "trunc",
    Min => "min",
    Max => "max",
    Clamp => "clamp",
    Sin => "sin",
    Cos => "cos",
    Tan => "tan",
    Atan2 => "atan2",
    Exp => "exp",
    Ln => "ln",
    Log2 => "log2",
    Log10 => "log10",
    Pow => "pow",
    IsNan => "is_nan",
    IsInfinite => "is_infinite",
    IsFinite => "is_finite",
}

impl MathOp {
    pub(crate) fn parameters(self) -> &'static [&'static str] {
        use MathOp::*;
        match self {
            Clamp => &["x", "lo", "hi"],
            Atan2 => &["y", "x"],
            Min | Max => &["x", "y"],
            Pow => &["base", "exponent"],
            _ => &["x"],
        }
    }

    pub(crate) fn accepts_integer(self) -> bool {
        matches!(self, Self::Abs | Self::Clamp)
    }

    pub(crate) fn supports(self, ty: &Type) -> bool {
        matches!(ty, Type::F32 | Type::F64)
            || (self.accepts_integer() && ty.integer_bounds().is_some())
            || (matches!(self, Self::Floor | Self::Ceil | Self::Round | Self::Trunc)
                && matches!(ty, Type::Simd(elem, _) if matches!(elem.as_ref(), Type::F32 | Type::F64)))
    }

    pub(crate) fn is_predicate(self) -> bool {
        matches!(self, Self::IsNan | Self::IsInfinite | Self::IsFinite)
    }

    pub(crate) fn result(self, operand: Type) -> Type {
        if self.is_predicate() {
            Type::Bool
        } else {
            operand
        }
    }
}
