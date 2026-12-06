use super::*;
use crate::syntax::lexer::Literal;

pub(in crate::checked) fn scalar(name: &str) -> Option<Type> {
    Some(match name {
        "bool" => Type::Bool,
        "int" => Type::Int,
        "uint" => Type::UInt,
        "i8" => Type::I8,
        "i16" => Type::I16,
        "i32" => Type::I32,
        "i64" => Type::I64,
        "u8" => Type::U8,
        "u16" => Type::U16,
        "u32" => Type::U32,
        "u64" => Type::U64,
        "f32" => Type::F32,
        "f64" => Type::F64,
        "Str" => Type::Str,
        "NumericError" => Type::NumericError,
        "SliceError" => Type::SliceError,
        _ => return None,
    })
}

pub(in crate::checked) fn is_number(ty: &Type) -> bool {
    ty.integer_bounds().is_some() || matches!(ty, Type::F32 | Type::F64)
}

pub(super) fn check_integer(ty: &Type, n: i128, span: Span) -> Result<()> {
    if ty
        .integer_bounds()
        .is_some_and(|(min, max)| (min..=max).contains(&n))
    {
        Ok(())
    } else {
        Err(invalid(span, "integer value is out of range for its type"))
    }
}

pub(in crate::checked) fn literal(
    lit: &Literal,
    expected: Option<&Type>,
    negative: bool,
    span: Span,
) -> Result<(Type, Constant)> {
    let sign = if negative { -1 } else { 1 };
    let suffix_type =
        |name: &str| scalar(name).ok_or_else(|| invalid(span, "unknown numeric suffix"));
    Ok(match lit {
        Literal::Integer {
            digits,
            radix,
            suffix,
        } => {
            let ty = suffix
                .as_deref()
                .map(suffix_type)
                .transpose()?
                .or_else(|| expected.filter(|ty| ty.integer_bounds().is_some()).cloned())
                .unwrap_or(Type::Int);
            let n = i128::from_str_radix(digits, *radix)
                .map_err(|_| invalid(span, "integer literal is out of range"))?
                * sign;
            check_integer(&ty, n, span)?;
            (ty, Constant::Integer(n))
        }
        Literal::Float { digits, suffix } => {
            let ty = suffix
                .as_deref()
                .map(suffix_type)
                .transpose()?
                .or_else(|| {
                    expected
                        .filter(|ty| matches!(ty, Type::F32 | Type::F64))
                        .cloned()
                })
                .unwrap_or(Type::F64);
            let n = digits
                .parse::<f64>()
                .map_err(|_| invalid(span, "invalid float literal"))?
                * sign as f64;
            let n = if ty == Type::F32 {
                f64::from(n as f32)
            } else {
                n
            };
            if !n.is_finite() || !matches!(ty, Type::F32 | Type::F64) {
                return Err(invalid(span, "float literal is out of range for its type"));
            }
            (ty, Constant::Float(n))
        }
        _ if negative => return Err(invalid(span, "expected a numeric operand")),
        Literal::Byte(byte) => (Type::U8, Constant::Integer(i128::from(*byte))),
        Literal::Bool(value) => (Type::Bool, Constant::Bool(*value)),
        Literal::Text(value) => (Type::Str, Constant::Str(value.clone())),
        Literal::Bytes(bytes) => (
            Type::Span(Box::new(Type::U8)),
            Constant::Bytes(bytes.clone()),
        ),
    })
}

pub(in crate::checked) fn binary_op(op: &str, span: Span) -> Result<BinaryOp> {
    use BinaryOp::*;
    Ok(match op {
        "+" => Add,
        "-" => Sub,
        "*" => Mul,
        "/" => Div,
        "%" => Rem,
        "<<" => Shl,
        ">>" => Shr,
        "&" => BitAnd,
        "|" => BitOr,
        "^" => BitXor,
        "==" => Eq,
        "!=" => Ne,
        "<" => Lt,
        "<=" => Le,
        ">" => Gt,
        ">=" => Ge,
        "and" => And,
        "or" => Or,
        _ => return Err(unsupported(span, "operator")),
    })
}

pub(in crate::checked) fn comparison(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    )
}
