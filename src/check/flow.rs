//! Resolve lexical bindings once, then compute liveness at evaluation points.
//! Call loans are separate: an evaluated argument remains borrowed until its call.
use crate::ast::{self, ExprKind, StmtKind};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

type Live = BTreeSet<usize>;

#[derive(Default)]
pub(super) struct Flow {
    pub bindings: BTreeMap<Span, usize>,
    pub uses: BTreeMap<Span, usize>,
    pub after: BTreeMap<Span, Live>,
}

impl Flow {
    pub fn resolve(function: &ast::Function) -> Result<Self> {
        let mut resolver = Resolver {
            flow: Self::default(),
            scopes: vec![BTreeMap::new()],
            next: function.params.len(),
        };
        for (id, parameter) in function.params.iter().enumerate() {
            resolver.scopes[0].insert(parameter.name.clone(), id);
        }
        resolver.block(&function.body)?;
        let mut flow = resolver.flow;
        flow.block(&function.body, Live::new());
        Ok(flow)
    }

    pub fn local(&self, expression: &ast::Expr) -> Option<usize> {
        match &expression.kind {
            ExprKind::Name(_) => self.uses.get(&expression.span).copied(),
            ExprKind::Field(base, _) => self.local(base),
            _ => None,
        }
    }

    fn block(&mut self, block: &ast::Block, mut live: Live) -> Live {
        self.after.insert(block.span, live.clone());
        if let Some(tail) = &block.tail {
            live = self.expression(tail, live);
        }
        for statement in block.statements.iter().rev() {
            live = match &statement.kind {
                StmtKind::Let { value, .. } => {
                    live.remove(&self.bindings[&statement.span]);
                    self.expression(value, live)
                }
                StmtKind::Destructure { fields, value, .. } => {
                    for field in fields {
                        live.remove(&self.bindings[&field.span]);
                    }
                    self.expression(value, live)
                }
                StmtKind::Assign { target, value } => {
                    // A whole-local write replaces the descriptor/value, not a
                    // use of its old contents. Field writes still require a base.
                    if matches!(target.kind, ExprKind::Name(_))
                        && let Some(id) = self.local(target)
                    {
                        live.remove(&id);
                    }
                    let live = self.expression(value, live);
                    self.after.insert(target.span, live.clone());
                    if matches!(target.kind, ExprKind::Name(_)) {
                        live
                    } else {
                        self.expression(target, live)
                    }
                }
                StmtKind::Return(value) => self.expression(value, Live::new()),
                StmtKind::Expr(value) => self.expression(value, live),
                StmtKind::While { condition, body } => {
                    let exit = live;
                    let mut header = Live::new();
                    loop {
                        let mut continuation = self.block(body, header.clone());
                        continuation.extend(&exit);
                        let next = self.expression(condition, continuation);
                        if next == header {
                            break header;
                        }
                        header = next;
                    }
                }
            };
        }
        live
    }

    fn expression(&mut self, expression: &ast::Expr, mut live: Live) -> Live {
        self.after.insert(expression.span, live.clone());
        match &expression.kind {
            ExprKind::Name(_) => {
                if let Some(id) = self.local(expression) {
                    live.insert(id);
                }
                live
            }
            ExprKind::Borrow { place: inner, .. }
            | ExprKind::Deref(inner)
            | ExprKind::Move(inner)
            | ExprKind::Unary(_, inner)
            | ExprKind::Field(inner, _)
            | ExprKind::Try(inner) => self.expression(inner, live),
            ExprKind::Binary(_, left, right) => {
                let before_right = self.expression(right, live.clone());
                // Short-circuiting also has an edge that skips the right side.
                if matches!(
                    expression.kind,
                    ExprKind::Binary(ast::Binary::And | ast::Binary::Or, _, _)
                ) {
                    live.extend(before_right);
                } else {
                    live = before_right;
                }
                self.expression(left, live)
            }
            ExprKind::Call { callee, args } => {
                for argument in args.iter().rev() {
                    live = self.expression(argument, live);
                }
                self.expression(callee, live)
            }
            ExprKind::Record { fields, .. } => {
                for (_, value) in fields.iter().rev() {
                    live = self.expression(value, live);
                }
                live
            }
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let mut continuation = self.block(then_block, live.clone());
                continuation.extend(match else_block {
                    Some(body) => self.block(body, live),
                    None => live,
                });
                self.expression(condition, continuation)
            }
            ExprKind::Match { value, arms, .. } => {
                let mut continuation = Live::new();
                for arm in arms {
                    let mut before = self.block(&arm.body, live.clone());
                    if let Some(id) = self.bindings.get(&arm.pattern.span) {
                        before.remove(id);
                    }
                    continuation.extend(before);
                }
                self.expression(value, continuation)
            }
            ExprKind::Block(body) => self.block(body, live),
            ExprKind::Int(_) | ExprKind::Bool(_) | ExprKind::Bytes(_) | ExprKind::Unit => live,
        }
    }
}

struct Resolver {
    flow: Flow,
    scopes: Vec<BTreeMap<String, usize>>,
    next: usize,
}

impl Resolver {
    fn bind(&mut self, name: &str, span: Span) -> Result<()> {
        let id = self.next;
        self.next += 1;
        self.flow.bindings.insert(span, id);
        if name != "_"
            && self
                .scopes
                .last_mut()
                .expect("lexical scope")
                .insert(name.into(), id)
                .is_some()
        {
            return Err(Diagnostic::new(
                span,
                "N001",
                "duplicate binding in this scope",
            ));
        }
        Ok(())
    }

    fn block(&mut self, block: &ast::Block) -> Result<()> {
        self.scopes.push(BTreeMap::new());
        for statement in &block.statements {
            match &statement.kind {
                StmtKind::Let { name, value, .. } => {
                    self.expression(value)?;
                    self.bind(name, statement.span)?;
                }
                StmtKind::Destructure { fields, value, .. } => {
                    self.expression(value)?;
                    for field in fields {
                        self.bind(&field.binding, field.span)?;
                    }
                }
                StmtKind::Assign { target, value } => {
                    self.expression(target)?;
                    self.expression(value)?;
                }
                StmtKind::Return(value) | StmtKind::Expr(value) => self.expression(value)?,
                StmtKind::While { condition, body } => {
                    self.expression(condition)?;
                    self.block(body)?;
                }
            }
        }
        if let Some(tail) = &block.tail {
            self.expression(tail)?;
        }
        self.scopes.pop();
        Ok(())
    }

    fn expression(&mut self, expression: &ast::Expr) -> Result<()> {
        match &expression.kind {
            ExprKind::Name(name) => {
                if let Some(id) = self.scopes.iter().rev().find_map(|scope| scope.get(name)) {
                    self.flow.uses.insert(expression.span, *id);
                }
            }
            ExprKind::Borrow { place: inner, .. }
            | ExprKind::Deref(inner)
            | ExprKind::Move(inner)
            | ExprKind::Unary(_, inner)
            | ExprKind::Field(inner, _)
            | ExprKind::Try(inner) => self.expression(inner)?,
            ExprKind::Binary(_, left, right) => {
                self.expression(left)?;
                self.expression(right)?;
            }
            ExprKind::Call { callee, args } => {
                self.expression(callee)?;
                for argument in args {
                    self.expression(argument)?;
                }
            }
            ExprKind::Record { fields, .. } => {
                for (_, value) in fields {
                    self.expression(value)?;
                }
            }
            ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                self.expression(condition)?;
                self.block(then_block)?;
                if let Some(body) = else_block {
                    self.block(body)?;
                }
            }
            ExprKind::Match { value, arms, .. } => {
                self.expression(value)?;
                for arm in arms {
                    self.scopes.push(BTreeMap::new());
                    if let Some(name) = &arm.pattern.binding {
                        self.bind(name, arm.pattern.span)?;
                    }
                    self.block(&arm.body)?;
                    self.scopes.pop();
                }
            }
            ExprKind::Block(body) => self.block(body)?,
            ExprKind::Int(_) | ExprKind::Bool(_) | ExprKind::Bytes(_) | ExprKind::Unit => {}
        }
        Ok(())
    }
}
