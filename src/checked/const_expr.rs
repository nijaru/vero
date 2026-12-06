use super::*;
use crate::diag::{DiagClass, Diagnostic, Result};

/// A checked scalar expression in a type argument. Binder indices refer to the
/// same substitution vector as ordinary type parameters.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct ConstExpr {
    pub ty: Type,
    pub kind: ConstExprKind,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum ConstExprKind {
    Integer(i128),
    Bool(bool),
    Float(u64),
    Str(String),
    Bytes(Vec<u8>),
    Param(usize),
    Unary(UnaryOp, Box<ConstExpr>),
    Binary(BinaryOp, Box<ConstExpr>, Box<ConstExpr>),
    Convert(Box<ConstExpr>),
    If(Box<ConstExpr>, Box<ConstExpr>, Box<ConstExpr>),
    Call(FnId, Vec<Type>, Vec<(usize, ConstExpr)>),
}

impl ConstExpr {
    pub(crate) fn typed_argument(ty: Type, kind: ConstExprKind) -> Type {
        Type::Const(Box::new(Self { ty, kind }))
    }

    pub(crate) fn value(ty: Type, value: Constant) -> Option<Type> {
        let kind = match value {
            Constant::Integer(n) => ConstExprKind::Integer(n),
            Constant::Bool(b) => ConstExprKind::Bool(b),
            Constant::Float(f) => ConstExprKind::Float(f.to_bits()),
            Constant::Str(s) => ConstExprKind::Str(s),
            Constant::Bytes(b) => ConstExprKind::Bytes(b),
        };
        Some(Self::typed_argument(ty, kind))
    }

    pub fn literal(&self) -> Option<Constant> {
        Some(match self.kind {
            ConstExprKind::Integer(n) => Constant::Integer(n),
            ConstExprKind::Bool(b) => Constant::Bool(b),
            ConstExprKind::Float(bits) => Constant::Float(f64::from_bits(bits)),
            ConstExprKind::Str(ref s) => Constant::Str(s.clone()),
            ConstExprKind::Bytes(ref b) => Constant::Bytes(b.clone()),
            _ => return None,
        })
    }

    pub(crate) fn map_types(&self, mut map: impl FnMut(&Type) -> Type) -> Type {
        use ConstExprKind::*;
        fn child(map: &mut impl FnMut(&Type) -> Type, e: &ConstExpr) -> Box<ConstExpr> {
            let Type::Const(e) = map(&Type::Const(Box::new(e.clone()))) else {
                unreachable!("const expression mapped to a non-const type")
            };
            e
        }
        let ty = map(&self.ty);
        let kind = match &self.kind {
            Unary(op, e) => Unary(*op, child(&mut map, e)),
            Binary(op, a, b) => Binary(*op, child(&mut map, a), child(&mut map, b)),
            Convert(e) => Convert(child(&mut map, e)),
            If(c, a, b) => If(child(&mut map, c), child(&mut map, a), child(&mut map, b)),
            Call(id, types, operands) => {
                let types = types.iter().map(&mut map).collect();
                Call(
                    *id,
                    types,
                    operands
                        .iter()
                        .map(|(i, e)| (*i, *child(&mut map, e)))
                        .collect(),
                )
            }
            other => other.clone(),
        };
        Self::typed_argument(ty, kind)
    }

    pub(crate) fn display(&self, program: &CheckedProgram, env: &GenericParams) -> String {
        use ConstExprKind::*;
        let name = |e: &ConstExpr| e.display(program, env);
        match &self.kind {
            Integer(n) => n.to_string(),
            Bool(b) => b.to_string(),
            Float(f) => f64::from_bits(*f).to_string(),
            Str(s) => format!("{s:?}"),
            Bytes(b) => format!("{b:?}"),
            Param(i) => env
                .params
                .get(*i)
                .map_or_else(|| format!("const#{i}"), |p| p.name.clone()),
            Unary(op, value) => format!(
                "({}{})",
                match op {
                    UnaryOp::Negate => "-",
                    UnaryOp::BitNot => "~",
                    UnaryOp::Not => "not ",
                },
                name(value)
            ),
            Binary(op, a, b) => format!("({} {} {})", name(a), spelling(*op), name(b)),
            Convert(e) => format!("{}.from({})", self.ty.display_in(program, env), name(e)),
            If(c, a, b) => format!("if {} {{ {} }} else {{ {} }}", name(c), name(a), name(b)),
            Call(id, args, operands) => {
                let generic = if args.is_empty() {
                    String::new()
                } else {
                    format!(
                        "[{}]",
                        args.iter()
                            .map(|t| t.display_in(program, env))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                format!(
                    "{}{generic}({})",
                    program.functions[id.0].name,
                    operands
                        .iter()
                        .map(|(_, e)| name(e))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
    }
}

impl Type {
    pub fn const_integer(n: i128) -> Self {
        ConstExpr::typed_argument(Type::Int, ConstExprKind::Integer(n))
    }

    pub fn as_const_integer(&self) -> Option<i128> {
        match self {
            Type::Const(e) if let ConstExprKind::Integer(n) = e.kind => Some(n),
            _ => None,
        }
    }

    pub fn array_length(&self) -> u64 {
        self.as_const_integer()
            .and_then(|n| u64::try_from(n).ok())
            .expect("specialized array length")
    }
}

pub(crate) fn failure(span: Span, message: &str) -> Diagnostic {
    Diagnostic::invalid("V1010", message).at(span)
}

pub(crate) fn limit(span: Span, message: &str) -> Diagnostic {
    Diagnostic::new("V1011", DiagClass::ImplementationLimit, message).at(span)
}

pub(crate) fn spelling(op: BinaryOp) -> &'static str {
    use BinaryOp::*;
    match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Rem => "%",
        Shl => "<<",
        Shr => ">>",
        BitAnd => "&",
        BitOr => "|",
        BitXor => "^",
        Eq => "==",
        Ne => "!=",
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        And => "and",
        Or => "or",
    }
}

pub(crate) fn unary(op: UnaryOp, val: Constant, ty: &Type, span: Span) -> Result<Constant> {
    use Constant::*;
    let value = match (op, val) {
        (UnaryOp::Negate, Integer(n)) => n.checked_neg().map(Integer),
        (UnaryOp::Negate, Float(n)) => Some(Float(-n)),
        (UnaryOp::BitNot, Integer(n)) => Some(Integer(match ty.integer_bounds() {
            Some((0, max)) => max ^ n,
            _ => !n,
        })),
        (UnaryOp::Not, Bool(b)) => Some(Bool(!b)),
        _ => None,
    }
    .ok_or_else(|| failure(span, "invalid constant unary operation"))?;
    checked_value(value, ty, span)
}

pub(crate) fn checked_value(value: Constant, ty: &Type, span: Span) -> Result<Constant> {
    match value {
        Constant::Integer(n)
            if ty
                .integer_bounds()
                .is_some_and(|(min, max)| (min..=max).contains(&n)) =>
        {
            Ok(value)
        }
        Constant::Integer(_) => Err(failure(span, "integer constant is out of range")),
        Constant::Float(f) if *ty == Type::F32 => Ok(Constant::Float(f64::from(f as f32))),
        _ => Ok(value),
    }
}

pub(crate) fn binary(
    op: BinaryOp,
    a: Constant,
    b: Constant,
    ty: &Type,
    span: Span,
) -> Result<Constant> {
    use BinaryOp::*;
    use Constant::*;
    let arithmetic = || failure(span, "invalid or overflowing constant operation");
    let value = match (a, b) {
        (Integer(a), Integer(b)) => {
            if matches!(op, Shl | Shr)
                && let Some((min, max)) = ty.integer_bounds()
                && !(0..i128::from((max - min + 1).ilog2())).contains(&b)
            {
                return Err(failure(span, "constant shift count is out of range"));
            }
            match op {
                Add => Integer(a.checked_add(b).ok_or_else(arithmetic)?),
                Sub => Integer(a.checked_sub(b).ok_or_else(arithmetic)?),
                Mul => Integer(a.checked_mul(b).ok_or_else(arithmetic)?),
                Div => Integer(a.checked_div(b).ok_or_else(arithmetic)?),
                Rem => Integer(a.checked_rem(b).ok_or_else(arithmetic)?),
                Shl => Integer(
                    a.checked_shl(b as u32)
                        .filter(|n| n >> b == a)
                        .ok_or_else(arithmetic)?,
                ),
                Shr => Integer(a >> b),
                BitAnd => Integer(a & b),
                BitOr => Integer(a | b),
                BitXor => Integer(a ^ b),
                Eq => Bool(a == b),
                Ne => Bool(a != b),
                Lt => Bool(a < b),
                Le => Bool(a <= b),
                Gt => Bool(a > b),
                Ge => Bool(a >= b),
                _ => return Err(arithmetic()),
            }
        }
        (Float(a), Float(b)) if *ty == Type::F32 && matches!(op, Add | Sub | Mul | Div) => {
            let (a, b) = (a as f32, b as f32);
            Float(f64::from(match op {
                Add => a + b,
                Sub => a - b,
                Mul => a * b,
                Div => a / b,
                _ => unreachable!(),
            }))
        }
        (Float(a), Float(b)) => match op {
            Add => Float(a + b),
            Sub => Float(a - b),
            Mul => Float(a * b),
            Div => Float(a / b),
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return Err(arithmetic()),
        },
        (Bool(a), Bool(b)) => match op {
            And => Bool(a && b),
            Or => Bool(a || b),
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(!a && b),
            Le => Bool(!a || b),
            Gt => Bool(a && !b),
            Ge => Bool(a || !b),
            _ => return Err(arithmetic()),
        },
        (Str(a), Str(b)) => match op {
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return Err(arithmetic()),
        },
        _ => return Err(arithmetic()),
    };
    checked_value(value, ty, span)
}
