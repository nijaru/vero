//! Proof of the borrowed relay's public zero-or-one-step effect. Walk checked
//! operations, not source forms. Each alternative carries both the receiver
//! transition and the exact whole outcome through lexical storage.
use super::FunctionChecker;
use crate::{
    ir::{self, Call, Expr, ExprKind, Stmt, Tag, Ty, traits::BoundRelay},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Plain,
    Absent,
    Outcome(Span),
}

type Continuations = Vec<(Path, Value)>;

#[derive(Clone, Default)]
struct Path {
    // A source site identifies the invocation only because this proof never
    // crosses a backedge or admits a second invocation on one path.
    invocation: Option<Span>,
    locals: BTreeMap<usize, Value>,
}

struct Proof<'a> {
    program: &'a ir::CheckedProgram,
    relay: BoundRelay,
    output: &'a Ty,
    absent: Tag,
    budget: usize,
}

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn verify_step_flow(&self, body: &ir::Block) -> Result<()> {
        let Some(relay) = self.step_relay() else {
            return Ok(());
        };
        let output = &self.program.signatures[self.function].result;
        let mut proof = Proof {
            program: self.program,
            relay,
            output,
            absent: self.bound_empty_tag(output),
            budget: 4096,
        };
        for (path, value) in proof.block(body, Path::default())? {
            proof.publish(&path, value, body.span)?;
        }
        Ok(())
    }
}

fn unsupported(span: Span) -> Diagnostic {
    Diagnostic::new(span, "T010", "unsupported operation in bound step flow")
}

impl Proof<'_> {
    fn charge(&mut self, work: usize, span: Span) -> Result<()> {
        self.budget = self.budget.checked_sub(work).ok_or_else(|| {
            Diagnostic::new(span, "T010", "bound step flow exceeds the analysis limit")
        })?;
        Ok(())
    }

    fn publish(&self, path: &Path, value: Value, span: Span) -> Result<()> {
        let expected = path.invocation.map_or(Value::Absent, Value::Outcome);
        if value != expected {
            return Err(Diagnostic::new(
                span,
                "T010",
                "bound step must return the complete result of its invocation, or None without stepping",
            ));
        }
        Ok(())
    }

    fn block(&mut self, block: &ir::Block, path: Path) -> Result<Continuations> {
        let mut paths = vec![path];
        for stmt in &block.statements {
            let mut next = Vec::new();
            for path in paths {
                self.charge(1, block.span)?;
                self.statement(stmt, path, block.span, &mut next)?;
            }
            paths = next;
        }
        let mut result = Vec::new();
        for path in paths {
            if let Some(tail) = &block.tail {
                result.extend(self.value(tail, path)?);
            } else {
                result.push((path, Value::Plain));
            }
        }
        Ok(result)
    }

    fn statement(
        &mut self,
        stmt: &Stmt,
        path: Path,
        span: Span,
        next: &mut Vec<Path>,
    ) -> Result<()> {
        match stmt {
            Stmt::Let { local, value } => {
                for (mut path, value) in self.value(value, path)? {
                    path.locals.insert(*local, value);
                    next.push(path);
                }
            }
            Stmt::Assign { target, value } => {
                let ExprKind::Local(local) = target.kind else {
                    return Err(unsupported(target.span));
                };
                if !path.locals.contains_key(&local) {
                    return Err(unsupported(target.span));
                }
                for (mut path, value) in self.value(value, path)? {
                    if matches!(path.locals.insert(local, value), Some(Value::Outcome(_))) {
                        return Err(unsupported(target.span));
                    }
                    next.push(path);
                }
            }
            Stmt::Return(value) => {
                let span = value.span;
                for (path, value) in self.value(value, path)? {
                    self.publish(&path, value, span)?;
                }
            }
            Stmt::Discard { value, .. } | Stmt::Expr(value) => {
                let span = value.span;
                for (path, value) in self.value(value, path)? {
                    if matches!(value, Value::Outcome(_)) {
                        return Err(unsupported(span));
                    }
                    next.push(path);
                }
            }
            // In particular, replaying one site cannot prove one invocation.
            _ => return Err(unsupported(span)),
        }
        Ok(())
    }

    fn value(&mut self, expr: &Expr, mut path: Path) -> Result<Continuations> {
        self.charge(1, expr.span)?;
        let value = match &expr.kind {
            ExprKind::Unit | ExprKind::Bool(_) | ExprKind::Int(_) | ExprKind::NumericLiteral => {
                Value::Plain
            }
            ExprKind::Construct { tag, payload: None } if *tag == self.absent => Value::Absent,
            ExprKind::Move(inner) | ExprKind::Copy(inner) => {
                let ExprKind::Local(local) = inner.kind else {
                    return Err(unsupported(expr.span));
                };
                let value = *path
                    .locals
                    .get(&local)
                    .ok_or_else(|| unsupported(expr.span))?;
                if matches!(expr.kind, ExprKind::Move(_)) {
                    path.locals.remove(&local);
                } else if matches!(value, Value::Outcome(_)) {
                    return Err(unsupported(expr.span));
                }
                value
            }
            ExprKind::Coerce(inner) => return self.value(inner, path),
            ExprKind::Call { target, args, .. } => match target {
                Call::Bound(_) | Call::Function(_)
                    if expr.ty == *self.output && self.step_call(target) =>
                {
                    FunctionChecker::admit_relay_operand(expr, self.relay)?;
                    // Preparation already checked the selected requirement
                    // and exact original activated receiver. No other route
                    // in this proof may read or expose that receiver local.
                    if path.invocation.replace(expr.span).is_some() {
                        return Err(unsupported(expr.span));
                    }
                    Value::Outcome(expr.span)
                }
                Call::Function(_) if args.is_empty() && self.independent(&expr.ty) => Value::Plain,
                _ => return Err(unsupported(expr.span)),
            },
            ExprKind::Block(block) => return self.block(block, path),
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let mut result = Vec::new();
                for (path, condition_value) in self.value(condition, path)? {
                    if condition_value != Value::Plain {
                        return Err(unsupported(condition.span));
                    }
                    if !matches!(condition.kind, ExprKind::Bool(false)) {
                        self.charge(path.locals.len(), condition.span)?;
                        result.extend(self.block(then_block, path.clone())?);
                    }
                    if !matches!(condition.kind, ExprKind::Bool(true)) {
                        if let Some(block) = else_block {
                            result.extend(self.block(block, path)?);
                        } else {
                            result.push((path, Value::Plain));
                        }
                    }
                }
                return Ok(result);
            }
            ExprKind::Try { operand, plan }
                if plan.residual == self.absent
                    && Self::scalar(&expr.ty)
                    && self.independent(&operand.ty) =>
            {
                let paths = self.value(operand, path)?;
                for (path, value) in &paths {
                    if *value != Value::Plain {
                        return Err(unsupported(expr.span));
                    }
                    self.publish(path, Value::Absent, expr.span)?;
                }
                return Ok(paths);
            }
            // All implicit exits we do not prove, and all accesses through
            // the original receiver outside the admitted call, stay closed.
            _ => return Err(unsupported(expr.span)),
        };
        Ok(vec![(path, value)])
    }

    fn step_call(&self, target: &Call) -> bool {
        match target {
            Call::Bound(method) => *method == self.relay.method,
            Call::Function(id) => self.program.traits.bound_relays.contains_key(id),
            _ => false,
        }
    }

    fn scalar(ty: &Ty) -> bool {
        matches!(ty, Ty::Unit | Ty::Bool | Ty::Integer(_))
    }

    fn independent(&self, ty: &Ty) -> bool {
        Self::scalar(ty)
            || matches!(ty, Ty::Enum(id, args) if matches!(self.absent, Tag::Variant { id: option, .. } if option == *id)
                && matches!(args.as_slice(), [ir::parameters::Argument::Type(item)] if Self::scalar(item)))
    }
}
