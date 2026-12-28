//! Enumerate bindings along the checked block/arm path to the cursor. Local
//! tables alone include later declarations and bindings from sibling scopes.
use crate::checked::{
    CheckedArm, CheckedBlock, CheckedCondition, CheckedExpr, CheckedExprKind as E, CheckedLocal,
    CheckedLoopHead, CheckedPattern, CheckedPatternKind as P, CheckedStmt, LocalId, Type,
};
use crate::diag::Span;
use std::collections::BTreeMap;

pub(super) fn visible<'a>(
    locals: &'a [CheckedLocal],
    params: impl Iterator<Item = LocalId>,
    body: &CheckedBlock,
    offset: u32,
) -> BTreeMap<&'a str, &'a Type> {
    let mut path = Path {
        offset,
        bindings: params.collect(),
    };
    path.block(body);
    path.bindings
        .into_iter()
        .filter_map(|id| locals.get(id.0))
        .filter(|local| local.name != "_" && local.span.start < offset)
        .map(|local| (local.name.as_str(), &local.ty))
        .collect()
}

struct Path {
    offset: u32,
    bindings: Vec<LocalId>,
}

impl Path {
    fn contains(&self, span: Span) -> bool {
        (span.start..span.end).contains(&self.offset)
    }

    fn pattern(&mut self, pattern: &CheckedPattern) {
        match &pattern.kind {
            P::Bind(id) => self.bindings.push(*id),
            P::Tuple(items) => {
                for item in items {
                    self.pattern(item);
                }
            }
            P::Record(_, fields) | P::Variant(_, fields) => {
                for (_, item) in fields {
                    self.pattern(item);
                }
            }
            _ => {}
        }
    }

    fn block(&mut self, block: &CheckedBlock) {
        if !self.contains(block.span) {
            return;
        }
        for stmt in &block.statements {
            match stmt {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise,
                } => {
                    self.expr(value);
                    if let Some(block) = otherwise {
                        self.block(block);
                    }
                    if self.offset >= otherwise.as_ref().map_or(value.span.end, |b| b.span.end) {
                        self.pattern(pattern);
                    }
                }
                CheckedStmt::Assign { value, .. }
                | CheckedStmt::Defer(_, value)
                | CheckedStmt::Expression(value)
                | CheckedStmt::Yield(value)
                | CheckedStmt::YieldIfPresent(value) => self.expr(value),
            }
        }
        if let Some(tail) = &block.tail {
            self.expr(tail);
        }
    }

    fn arm(&mut self, arm: &CheckedArm) {
        if self.contains(arm.body.span) || arm.guard.as_ref().is_some_and(|g| self.contains(g.span))
        {
            self.pattern(&arm.pattern);
            if let Some(guard) = &arm.guard {
                self.expr(guard);
            }
            self.expr(&arm.body);
        }
    }

    fn condition(&mut self, condition: &CheckedCondition, block: &CheckedBlock) {
        if let CheckedCondition::Let(pattern, _) = condition
            && self.contains(block.span)
        {
            self.pattern(pattern);
        }
        self.block(block);
    }

    fn expr(&mut self, expr: &CheckedExpr) {
        if !self.contains(expr.span) {
            return;
        }
        match &expr.kind {
            E::Block(body) => self.block(body),
            E::Scope {
                registrar, body, ..
            } => {
                self.bindings.extend(registrar);
                self.block(body);
            }
            E::If(cond, body, other, _) => {
                self.condition(cond, body);
                if let Some(other) = other {
                    self.expr(other);
                }
            }
            E::Loop(_, head, body, _) => match head.as_ref() {
                CheckedLoopHead::While(cond) | CheckedLoopHead::Cursor(cond) => {
                    self.condition(cond, body)
                }
                CheckedLoopHead::For(pattern, _) | CheckedLoopHead::ComptimeFor(pattern, _)
                    if self.contains(body.span) =>
                {
                    self.pattern(pattern);
                    self.block(body);
                }
                _ => self.block(body),
            },
            E::WithProjection {
                binding,
                body,
                otherwise,
                ..
            } => {
                if self.contains(body.span) {
                    self.bindings.push(*binding);
                    self.block(body);
                }
                if let Some(other) = otherwise {
                    self.expr(other);
                }
            }
            E::Match(value, arms) => {
                self.expr(value);
                for arm in arms {
                    self.arm(arm);
                }
            }
            E::Catch(value, arm) => {
                self.expr(value);
                self.arm(arm);
            }
            E::Call(_, args) => {
                for arg in args {
                    self.expr(&arg.value);
                }
            }
            E::Transfer {
                value: Some(value), ..
            }
            | E::Propagate { value, .. }
            | E::Unary(_, value)
            | E::Project(value, _)
            | E::Repeat(value, _) => self.expr(value),
            E::Binary(_, lhs, rhs) | E::Coalesce(lhs, rhs) => {
                self.expr(lhs);
                self.expr(rhs);
            }
            E::Tuple(values) | E::Array(values) => {
                for value in values {
                    self.expr(value);
                }
            }
            E::Record(_, fields) | E::Variant(_, fields) => {
                for (_, value) in fields {
                    self.expr(value);
                }
            }
            _ => {}
        }
    }
}
