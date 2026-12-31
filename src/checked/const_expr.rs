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
    Exact(Box<ConstExpr>),
    If(Box<ConstExpr>, Box<ConstExpr>, Box<ConstExpr>),
    Call(FnId, Vec<Type>, Vec<(usize, ConstExpr)>),
}

pub(super) fn const_integer_interval(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
) -> Option<(i128, i128)> {
    let Type::Const(expr) = ty else { return None };
    expr.integer_interval(program, env)
}

impl ConstExpr {
    /// Prove every intermediate representable before using facts about its result.
    pub(super) fn integer_interval(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
    ) -> Option<(i128, i128)> {
        use ConstExprKind::*;
        let child = |e: &ConstExpr| e.integer_interval(program, env);
        let checked = |lo, hi| {
            let (min, max) = self.ty.integer_bounds()?;
            (min <= lo && hi <= max).then_some((lo, hi))
        };
        let width_bound = |tr: &TraitRef| tr.trait_id == program.builtins.simd_width_trait;
        let declared_width = env.predicates.iter().any(|(ty, bounds)| {
            matches!(ty, Type::Const(e) if **e == *self) && bounds.iter().any(width_bound)
        });
        let (mut lo, mut hi) = match &self.kind {
            Integer(n) => (*n, *n),
            Param(i) => {
                let param = env.params.get(*i)?;
                let (lo, hi) = match param.const_ty.as_ref()? {
                    Type::Index(bound) => (0, bound.as_const_integer()?.checked_sub(1)?),
                    ty => ty.integer_bounds()?,
                };
                if declared_width || param.bounds.iter().any(width_bound) {
                    (lo.max(1), hi.min(64))
                } else {
                    (lo, hi)
                }
            }
            // A signature such as Simd[f32, const W + 1] requires callers
            // to prove the entire expression, not a range for W itself.
            _ if declared_width => (1, 64),
            Call(id, _, _) if *id == program.builtins.simd_preferred_width => (1, 64),
            Convert(inner) | Exact(inner) => {
                let (a, b) = child(inner)?;
                checked(a, b)?
            }
            Unary(UnaryOp::Negate, inner) => {
                let (a, b) = child(inner)?;
                checked(b.checked_neg()?, a.checked_neg()?)?
            }
            Binary(op, a, b) => {
                let (l, h) = child(a)?;
                let (r, s) = child(b)?;
                match op {
                    BinaryOp::Add => checked(l.checked_add(r)?, h.checked_add(s)?)?,
                    BinaryOp::Sub => checked(l.checked_sub(s)?, h.checked_sub(r)?)?,
                    BinaryOp::Mul => {
                        let products = [
                            l.checked_mul(r)?,
                            l.checked_mul(s)?,
                            h.checked_mul(r)?,
                            h.checked_mul(s)?,
                        ];
                        checked(*products.iter().min()?, *products.iter().max()?)?
                    }
                    _ => return None,
                }
            }
            If(cond, yes, no) if cond.total_condition(program, env) => {
                let (a, b) = child(yes)?;
                let (c, d) = child(no)?;
                (a.min(c), b.max(d))
            }
            _ => return None,
        };
        for (expr, lower, upper) in &env.const_bounds {
            if expr == self {
                lo = lo.max(*lower);
                hi = hi.min(*upper);
            }
        }
        // Exclusions can become endpoints only after later comparisons.
        let excluded = |n| env.const_ne.iter().any(|(e, x)| e == self && *x == n);
        while lo <= hi && excluded(lo) {
            lo += 1;
        }
        while lo <= hi && excluded(hi) {
            hi -= 1;
        }
        (lo <= hi).then_some((lo, hi))
    }

    fn total_condition(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        use BinaryOp::*;
        use ConstExprKind::*;
        let total = |e: &ConstExpr| e.total_condition(program, env);
        match &self.kind {
            Bool(_) | Param(_) if self.ty == Type::Bool => true,
            Unary(UnaryOp::Not, e) => total(e),
            Binary(And | Or | Eq | Ne | Lt | Le | Gt | Ge, a, b) => total(a) && total(b),
            If(cond, a, b) if self.ty == Type::Bool => total(cond) && total(a) && total(b),
            _ => self.integer_interval(program, env).is_some(),
        }
    }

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
            Exact(e) => Exact(child(&mut map, e)),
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
        self.display_with(program, env, &|id| program.functions[id.0].name.clone())
    }

    fn display_with(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
        function: &dyn Fn(FnId) -> String,
    ) -> String {
        use ConstExprKind::*;
        let name = |e: &ConstExpr| e.display_with(program, env, function);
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
            Exact(e) => format!(
                "{}.exact.[{}]().or_trap()",
                name(e),
                self.ty.display_in(program, env)
            ),
            If(c, a, b) => format!("if {} {{ {} }} else {{ {} }}", name(c), name(a), name(b)),
            Call(id, args, operands) => {
                let generic = if args.is_empty() {
                    String::new()
                } else {
                    format!(
                        ".[{}]",
                        args.iter()
                            .map(|t| t.display_argument(program, env, function))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                };
                format!(
                    "{}{generic}({})",
                    function(*id),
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
    /// Source spelling in a generic argument list, including nested const calls.
    pub(super) fn display_argument(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
        function: &dyn Fn(FnId) -> String,
    ) -> String {
        let Type::Const(expr) = self else {
            return self.display_in(program, env);
        };
        let text = expr.display_with(program, env, function);
        if expr.literal().is_none() && !matches!(expr.kind, ConstExprKind::Param(_)) {
            format!("const {text}")
        } else {
            text
        }
    }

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
