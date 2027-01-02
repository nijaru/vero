//! Structural walk of a resolved body, including deferred operations and nested indices.
use super::*;

pub(crate) trait Visitor {
    fn expression(&mut self, _expr: &mut CheckedExpr) {}
    fn place(&mut self, _place: &mut CheckedPlace) {}
    fn assignment(&mut self, _place: &CheckedPlace, _value: ExprId) {}
    fn defer(&mut self, _id: DeferId, _expr: &mut CheckedExpr) {}
}

pub(super) fn walk_block(block: &mut CheckedBlock, pass: &mut impl Visitor) {
    for stmt in &mut block.statements {
        match stmt {
            CheckedStmt::Bind {
                value, otherwise, ..
            } => {
                walk_expr(value, pass);
                if let Some(otherwise) = otherwise {
                    walk_block(otherwise, pass);
                }
            }
            CheckedStmt::Assign { value, place, .. } => {
                walk_expr(value, pass);
                pass.assignment(place, value.id);
                pass.place(place);
                for part in &mut place.projections {
                    walk_part(part, pass);
                }
            }
            CheckedStmt::Expression(expr)
            | CheckedStmt::Yield(expr)
            | CheckedStmt::YieldIfPresent(expr) => walk_expr(expr, pass),
            CheckedStmt::Defer(id, expr) => {
                pass.defer(*id, expr);
                walk_expr(expr, pass);
            }
        }
    }
    if let Some(tail) = &mut block.tail {
        walk_expr(tail, pass);
    }
}

fn walk_part(part: &mut Projection, pass: &mut impl Visitor) {
    if let Projection::Index(index) = part {
        walk_expr(index, pass);
    }
}

fn walk_condition(condition: &mut CheckedCondition, pass: &mut impl Visitor) {
    match condition {
        CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => walk_expr(e, pass),
        CheckedCondition::Comptime(ComptimePredicate::Scalar(e)) => walk_expr(e, pass),
        CheckedCondition::Comptime(_) => {}
    }
}

fn walk_arm(arm: &mut CheckedArm, pass: &mut impl Visitor) {
    if let Some(guard) = &mut arm.guard {
        walk_expr(guard, pass);
    }
    walk_expr(&mut arm.body, pass);
}

pub(crate) fn walk_expr(expr: &mut CheckedExpr, pass: &mut impl Visitor) {
    use CheckedExprKind::*;
    pass.expression(expr);
    match &mut expr.kind {
        Place(place) => {
            pass.place(place);
            for part in &mut place.projections {
                walk_part(part, pass);
            }
        }
        Block(block) => walk_block(block, pass),
        Scope { deadline, body, .. } => {
            if let Some(deadline) = deadline {
                walk_expr(deadline, pass);
            }
            walk_block(body, pass);
        }
        Spawn {
            registrar, task, ..
        } => {
            walk_expr(registrar, pass);
            walk_expr(task, pass);
        }
        Tuple(items) | Array(items) => {
            for item in items {
                walk_expr(item, pass);
            }
        }
        Variant(_, values) | Record(_, values) => {
            for (_, value) in values {
                walk_expr(value, pass);
            }
        }
        Closure(captures) => {
            for capture in captures {
                walk_expr(&mut capture.value, pass);
            }
        }
        Call(target, args) => {
            if let CallTarget::Callable { callee, .. } = target {
                walk_expr(callee, pass);
            }
            for arg in args {
                walk_expr(&mut arg.value, pass);
            }
        }
        Repeat(value, _) | Unary(_, value) | Propagate { value, .. } => walk_expr(value, pass),
        Project(value, part) => {
            walk_expr(value, pass);
            walk_part(part, pass);
        }
        Binary(_, a, b) | Coalesce(a, b) => {
            walk_expr(a, pass);
            walk_expr(b, pass);
        }
        Range { start, end, .. } => {
            for expr in start.iter_mut().chain(end.iter_mut()) {
                walk_expr(expr, pass);
            }
        }
        Catch(value, arm) => {
            walk_expr(value, pass);
            walk_arm(arm, pass);
        }
        Match(value, arms) => {
            walk_expr(value, pass);
            for arm in arms {
                walk_arm(arm, pass);
            }
        }
        If(condition, body, otherwise) => {
            walk_condition(condition, pass);
            walk_block(body, pass);
            if let Some(otherwise) = otherwise {
                walk_expr(otherwise, pass);
            }
        }
        WithProjection {
            args,
            body,
            otherwise,
            ..
        } => {
            for arg in args {
                walk_expr(&mut arg.value, pass);
            }
            walk_block(body, pass);
            if let Some(otherwise) = otherwise {
                walk_expr(otherwise, pass);
            }
        }
        Loop(_, head, body) => {
            match head.as_mut() {
                CheckedLoopHead::Loop => {}
                CheckedLoopHead::While(condition) | CheckedLoopHead::Cursor(condition) => {
                    walk_condition(condition, pass)
                }
                CheckedLoopHead::For(_, range) => walk_expr(range, pass),
                CheckedLoopHead::ComptimeFor(_, range) => walk_expr(range, pass),
                CheckedLoopHead::Expanded(_) => unreachable!("expansion follows checking"),
            }
            walk_block(body, pass);
        }
        Transfer { value, .. } => {
            if let Some(value) = value {
                walk_expr(value, pass);
            }
        }
        Literal(_) | Const(_) | ConstParam(_) | ConstValue(_) | FunctionAddress(..) => {}
    }
}
