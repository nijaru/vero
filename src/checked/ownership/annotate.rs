use super::*;

pub(super) fn annotate_block(
    block: &mut CheckedBlock,
    exprs: &BTreeMap<ExprId, InspectedExpr>,
    defers: &BTreeMap<DeferId, CheckedExpr>,
) {
    for stmt in &mut block.statements {
        match stmt {
            CheckedStmt::Bind {
                value, otherwise, ..
            } => {
                annotate(value, exprs, defers);
                if let Some(otherwise) = otherwise {
                    annotate_block(otherwise, exprs, defers);
                }
            }
            CheckedStmt::Assign { value, place, .. } => {
                annotate(value, exprs, defers);
                for part in &mut place.projections {
                    annotate_part(part, exprs, defers);
                }
            }
            CheckedStmt::Expression(expr)
            | CheckedStmt::Yield(expr)
            | CheckedStmt::YieldIfPresent(expr) => annotate(expr, exprs, defers),
            CheckedStmt::Defer(id, expr) => {
                if let Some(checked) = defers.get(id) {
                    expr.clone_from(checked);
                }
                annotate(expr, exprs, defers);
            }
        }
    }
    if let Some(tail) = &mut block.tail {
        annotate(tail, exprs, defers);
    }
}

fn annotate_part(
    part: &mut Projection,
    exprs: &BTreeMap<ExprId, InspectedExpr>,
    defers: &BTreeMap<DeferId, CheckedExpr>,
) {
    if let Projection::Index(index) = part {
        annotate(index, exprs, defers);
    }
}

fn annotate_condition(
    condition: &mut CheckedCondition,
    exprs: &BTreeMap<ExprId, InspectedExpr>,
    defers: &BTreeMap<DeferId, CheckedExpr>,
) {
    match condition {
        CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => annotate(e, exprs, defers),
        CheckedCondition::Comptime(_) => {}
    }
}

fn annotate_arm(
    arm: &mut CheckedArm,
    exprs: &BTreeMap<ExprId, InspectedExpr>,
    defers: &BTreeMap<DeferId, CheckedExpr>,
) {
    if let Some(guard) = &mut arm.guard {
        annotate(guard, exprs, defers);
    }
    annotate(&mut arm.body, exprs, defers);
}

fn annotate(
    expr: &mut CheckedExpr,
    exprs: &BTreeMap<ExprId, InspectedExpr>,
    defers: &BTreeMap<DeferId, CheckedExpr>,
) {
    use CheckedExprKind::*;
    if let Some(facts) = exprs.get(&expr.id) {
        expr.origins.clone_from(&facts.origins);
        expr.loans.clone_from(&facts.loans);
    }
    match &mut expr.kind {
        Place(place) => {
            for part in &mut place.projections {
                annotate_part(part, exprs, defers);
            }
        }
        Block(block) => annotate_block(block, exprs, defers),
        Scope { deadline, body, .. } => {
            if let Some(deadline) = deadline {
                annotate(deadline, exprs, defers);
            }
            annotate_block(body, exprs, defers);
        }
        Spawn {
            registrar, task, ..
        } => {
            annotate(registrar, exprs, defers);
            annotate(task, exprs, defers);
        }
        Tuple(items) | Array(items) => {
            for item in items {
                annotate(item, exprs, defers);
            }
        }
        Variant(_, values) | Record(_, values) => {
            for (_, value) in values {
                annotate(value, exprs, defers);
            }
        }
        Closure(captures) => {
            for capture in captures {
                annotate(&mut capture.value, exprs, defers);
            }
        }
        Call(target, args) => {
            if let CallTarget::Callable { callee, .. } = target {
                annotate(callee, exprs, defers);
            }
            for arg in args {
                annotate(&mut arg.value, exprs, defers);
            }
        }
        Repeat(value, _) | Unary(_, value) | Propagate { value, .. } => {
            annotate(value, exprs, defers)
        }
        Project(value, part) => {
            annotate(value, exprs, defers);
            annotate_part(part, exprs, defers);
        }
        Binary(_, a, b) | Coalesce(a, b) => {
            annotate(a, exprs, defers);
            annotate(b, exprs, defers);
        }
        Range { start, end, .. } => {
            for expr in start.iter_mut().chain(end.iter_mut()) {
                annotate(expr, exprs, defers);
            }
        }
        Catch(value, arm) => {
            annotate(value, exprs, defers);
            annotate_arm(arm, exprs, defers);
        }
        Match(value, arms) => {
            annotate(value, exprs, defers);
            for arm in arms {
                annotate_arm(arm, exprs, defers);
            }
        }
        If(condition, body, otherwise, _) => {
            annotate_condition(condition, exprs, defers);
            annotate_block(body, exprs, defers);
            if let Some(otherwise) = otherwise {
                annotate(otherwise, exprs, defers);
            }
        }
        WithProjection {
            args,
            body,
            otherwise,
            ..
        } => {
            for arg in args {
                annotate(&mut arg.value, exprs, defers);
            }
            annotate_block(body, exprs, defers);
            if let Some(otherwise) = otherwise {
                annotate(otherwise, exprs, defers);
            }
        }
        Loop(_, head, body, _) => {
            match head.as_mut() {
                CheckedLoopHead::Loop => {}
                CheckedLoopHead::While(condition) | CheckedLoopHead::Cursor(condition) => {
                    annotate_condition(condition, exprs, defers)
                }
                CheckedLoopHead::For(_, range) => annotate(range, exprs, defers),
                CheckedLoopHead::ComptimeFor(..) => {}
                CheckedLoopHead::Expanded(_) => unreachable!("expansion follows checking"),
            }
            annotate_block(body, exprs, defers);
        }
        Transfer { value, .. } => {
            if let Some(value) = value {
                annotate(value, exprs, defers);
            }
        }
        Literal(_) | Const(_) | ConstParam(_) | ConstValue(_) | FunctionAddress(..) => {}
    }
}
