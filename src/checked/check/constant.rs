use super::literal::check_integer;
use super::*;

impl Checker<'_> {
    pub(super) fn constant(&mut self, id: DeclId) -> Result<(Type, Constant)> {
        if let Some(value) = self.constants.get(&id) {
            return Ok(value.clone());
        }
        let decl = self.hir.declaration(id);
        let DeclKind::Const { ty, value, .. } = &decl.kind else {
            return Err(invalid(decl.span, "expected a constant declaration"));
        };
        if !self.active_consts.insert(id) {
            return Err(invalid(decl.span, "cyclic constant definition"));
        }
        if self.active_consts.len() > 128 {
            return Err(Diagnostic::new(
                "V1011",
                DiagClass::ImplementationLimit,
                "constant dependency depth exceeds 128",
            )
            .at(decl.span));
        }
        let mut env = TypeEnv::default();
        let ty = ty.as_ref().map(|ty| self.ty_in(ty, &mut env)).transpose()?;
        let evaluated = self.eval(value, ty.as_ref())?;
        self.active_consts.remove(&id);
        self.constants.insert(id, evaluated.clone());
        Ok(evaluated)
    }

    pub(in crate::checked) fn length(&mut self, expr: &ast::Expr) -> Result<u64> {
        let (_, value) = self.eval(expr, None)?;
        as_length(value, expr.span)
    }

    fn eval(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<(Type, Constant)> {
        let span = expr.span;
        let (ty, value) = match &expr.kind {
            ExprKind::Literal(lit) => literal(lit, expected, false, span)?,
            ExprKind::Group(inner) => return self.eval(inner, expected),
            ExprKind::Name(_) | ExprKind::Field(..) => {
                let Some(Binding::Declaration(id)) =
                    self.lookup(span, path(expr).iter().copied())?
                else {
                    return Err(invalid(span, "unknown constant"));
                };
                self.constant(id)?
            }
            ExprKind::Unary("-", inner) if matches!(inner.kind, ExprKind::Literal(_)) => {
                let ExprKind::Literal(lit) = &inner.kind else {
                    unreachable!()
                };
                literal(lit, expected, true, span)?
            }
            ExprKind::Unary(op, inner) => {
                let (ty, value) = self.eval(inner, expected)?;
                let value = match (*op, value) {
                    ("-", Constant::Integer(n)) => n.checked_neg().map(Constant::Integer),
                    ("-", Constant::Float(n)) => Some(Constant::Float(-n)),
                    ("~", Constant::Integer(n)) => Some(Constant::Integer(bit_not(n, &ty))),
                    ("not", Constant::Bool(b)) => Some(Constant::Bool(!b)),
                    _ => None,
                }
                .ok_or_else(|| invalid(span, "invalid constant unary operation"))?;
                (ty, value)
            }
            ExprKind::Binary(op, left, right) => {
                let op = binary_op(op, span)?;
                let (ty, left) = self.eval(left, expected.filter(|_| !comparison(op)))?;
                if matches!(
                    (op, &left),
                    (BinaryOp::And, Constant::Bool(false)) | (BinaryOp::Or, Constant::Bool(true))
                ) {
                    self.eval(right, Some(&ty))?;
                    return Ok((ty, left));
                }
                let (_, right) = self.eval(right, Some(&ty))?;
                if matches!(op, BinaryOp::Shl | BinaryOp::Shr)
                    && let (Some((min, max)), Constant::Integer(shift)) =
                        (ty.integer_bounds(), &right)
                    && !(0..i128::from((max - min + 1).ilog2())).contains(shift)
                {
                    return Err(invalid(span, "constant shift count is out of range"));
                }
                let value = const_binary(op, &left, &right)
                    .ok_or_else(|| invalid(span, "invalid or overflowing constant operation"))?;
                let value = match value {
                    Constant::Float(n) if ty == Type::F32 => Constant::Float(f64::from(n as f32)),
                    value => value,
                };
                (if comparison(op) { Type::Bool } else { ty }, value)
            }
            ExprKind::Call(callee, args) => {
                let ExprKind::Field(base, name) = &callee.kind else {
                    return Err(unsupported(span, "constant call"));
                };
                let [arg] = args.as_slice() else {
                    return Err(invalid(span, "constant conversion requires one argument"));
                };
                let ExprKind::Name(target) = &base.kind else {
                    return Err(unsupported(span, "constant call"));
                };
                let Some(target_ty) = scalar(target) else {
                    return Err(unsupported(span, "constant call"));
                };
                if name != "from"
                    || arg.name.is_some()
                    || self.lookup(span, [target.as_str()].into_iter())?.is_some()
                {
                    return Err(unsupported(span, "constant call"));
                }
                let (_, value) = self.eval(&arg.value, None)?;
                let Constant::Integer(n) = value else {
                    return Err(invalid(span, "constant conversion requires integer types"));
                };
                check_integer(&target_ty, n, span)?;
                (target_ty, value)
            }
            _ => return Err(unsupported(span, "constant expression")),
        };
        expect(&self.checked, span, &ty, expected)?;
        if let Constant::Integer(value) = value {
            check_integer(&ty, value, span)?;
        }
        Ok((ty, value))
    }
}

pub(super) fn as_length(value: Constant, span: Span) -> Result<u64> {
    if let Constant::Integer(n) = value
        && (0..=isize::MAX as i128).contains(&n)
    {
        return Ok(n as u64);
    }
    Err(invalid(
        span,
        "array length must be a nonnegative integer constant within int range",
    ))
}

fn bit_not(n: i128, ty: &Type) -> i128 {
    let Some((0, max)) = ty.integer_bounds() else {
        return !n;
    };
    max ^ n
}

fn const_binary(op: BinaryOp, left: &Constant, right: &Constant) -> Option<Constant> {
    use BinaryOp::*;
    use Constant::*;
    if let (Integer(a), Integer(b)) = (left, right) {
        return Some(match op {
            Add => Integer(a.checked_add(*b)?),
            Sub => Integer(a.checked_sub(*b)?),
            Mul => Integer(a.checked_mul(*b)?),
            Div => Integer(a.checked_div(*b)?),
            Rem => Integer(a.checked_rem(*b)?),
            Shl => {
                let shift = u32::try_from(*b).ok()?;
                Integer(a.checked_shl(shift).filter(|n| n >> shift == *a)?)
            }
            Shr => Integer(a.checked_shr(u32::try_from(*b).ok()?)?),
            BitAnd => Integer(a & b),
            BitOr => Integer(a | b),
            BitXor => Integer(a ^ b),
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return None,
        });
    }
    if let (Float(a), Float(b)) = (left, right) {
        return Some(match op {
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
            _ => return None,
        });
    }
    match (op, left, right) {
        (Eq, a, b) => Some(Bool(a == b)),
        (Ne, a, b) => Some(Bool(a != b)),
        (And, Bool(a), Bool(b)) => Some(Bool(*a && *b)),
        (Or, Bool(a), Bool(b)) => Some(Bool(*a || *b)),
        _ => None,
    }
}
