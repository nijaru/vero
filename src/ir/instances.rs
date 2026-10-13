//! Concrete native instances of already checked function templates.
//! No checking, operation selection, or source syntax participates here.
mod recursion;
mod substitute;

pub(crate) use recursion::validate_recursion;

use super::{Block, CheckedProgram, Local, Signature, Ty};
use std::collections::BTreeMap;

pub(crate) struct Instance {
    // Proof tables and source identities remain owned by this declaration.
    pub declaration: usize,
    pub arguments: Vec<Ty>,
    pub signature: Signature,
    pub locals: Vec<Local>,
    pub body: Block,
}

pub(crate) struct Instances {
    pub functions: Vec<Instance>,
    roots: Vec<Option<usize>>,
}

impl Instances {
    pub fn build(program: &CheckedProgram) -> Self {
        let mut builder = Builder {
            ids: BTreeMap::new(),
            pending: Vec::new(),
        };
        // Preserve existing emission of every nongeneric function, including
        // unused functions and nominal Drop hooks, not just hosted main.
        let roots = program
            .signatures
            .iter()
            .enumerate()
            .map(|(id, signature)| {
                signature
                    .parameters
                    .types
                    .is_empty()
                    .then(|| builder.intern(id, Vec::new()))
            })
            .collect();
        let mut functions = Vec::new();
        while functions.len() < builder.pending.len() {
            let (declaration, arguments) = builder.pending[functions.len()].clone();
            functions.push(substitute::instance(
                program,
                declaration,
                arguments,
                &mut builder,
            ));
        }
        Self { functions, roots }
    }

    pub fn root(&self, declaration: usize) -> usize {
        let id = self.roots[declaration].expect("nongeneric entry or destructor");
        assert!(
            self.functions[id].arguments.is_empty(),
            "nongeneric root instance"
        );
        id
    }
}

struct Builder {
    ids: BTreeMap<(usize, Vec<Ty>), usize>,
    pending: Vec<(usize, Vec<Ty>)>,
}

impl Builder {
    fn intern(&mut self, declaration: usize, arguments: Vec<Ty>) -> usize {
        assert!(
            arguments.iter().all(|ty| !ty.is_open()),
            "closed instance arguments"
        );
        // Origins are physically erased only here, after checking obligations.
        // A different origin vector never creates another machine function.
        let key = (declaration, arguments.iter().map(Ty::physical).collect());
        if let Some(id) = self.ids.get(&key) {
            return *id;
        }
        let id = self.pending.len();
        self.pending.push(key.clone());
        self.ids.insert(key, id);
        id
    }
}

// Iterative traversal includes impossible arms and structurally checked dead
// code. An unused declaration cannot hide an invalid recursive type contract.
fn calls(block: &Block) -> Vec<(usize, &[Ty], crate::source::Span)> {
    use super::{Call, Expr, ExprKind, Stmt};
    enum Node<'a> {
        Block(&'a Block),
        Expr(&'a Expr),
    }
    let mut pending = vec![Node::Block(block)];
    let mut calls = Vec::new();
    while let Some(node) = pending.pop() {
        match node {
            Node::Block(block) => {
                if let Some(tail) = &block.tail {
                    pending.push(Node::Expr(tail));
                }
                for statement in &block.statements {
                    match statement {
                        Stmt::Let { value, .. }
                        | Stmt::Discard { value, .. }
                        | Stmt::Destructure { value, .. }
                        | Stmt::Return(value)
                        | Stmt::Expr(value) => pending.push(Node::Expr(value)),
                        Stmt::Assign { target, value } => {
                            pending.extend([Node::Expr(target), Node::Expr(value)])
                        }
                        Stmt::Break {
                            value: Some(value), ..
                        } => pending.push(Node::Expr(value)),
                        Stmt::While {
                            condition, body, ..
                        } => pending.extend([Node::Expr(condition), Node::Block(body)]),
                        Stmt::Break { value: None, .. } | Stmt::Continue { .. } => {}
                    }
                }
            }
            Node::Expr(expr) => match &expr.kind {
                ExprKind::Sequence {
                    prefix, terminal, ..
                } => {
                    pending.extend(prefix.iter().map(|operand| Node::Expr(&operand.value)));
                    pending.push(Node::Expr(terminal));
                }
                ExprKind::Copy(value)
                | ExprKind::Move(value)
                | ExprKind::Coerce(value)
                | ExprKind::Borrow(value)
                | ExprKind::Deref(value)
                | ExprKind::Try(value)
                | ExprKind::Unary(_, value)
                | ExprKind::Field(value, _) => pending.push(Node::Expr(value)),
                ExprKind::Binary(_, left, right) => {
                    pending.extend([Node::Expr(left), Node::Expr(right)])
                }
                ExprKind::Call {
                    target,
                    types,
                    args,
                    ..
                } => {
                    if let Call::Function(id) = target {
                        calls.push((*id, types.as_slice(), expr.span));
                    }
                    pending.extend(args.iter().map(|operand| Node::Expr(&operand.value)));
                }
                ExprKind::Record { fields } => {
                    pending.extend(fields.iter().map(|(_, expr)| Node::Expr(expr)))
                }
                ExprKind::Construct { payload, .. } => {
                    pending.extend(payload.iter().map(|expr| Node::Expr(expr)))
                }
                ExprKind::If {
                    condition,
                    then_block,
                    else_block,
                } => {
                    pending.extend([Node::Expr(condition), Node::Block(then_block)]);
                    pending.extend(else_block.iter().map(Node::Block));
                }
                ExprKind::Match { value, arms, .. } => {
                    pending.push(Node::Expr(value));
                    pending.extend(arms.iter().map(|arm| Node::Block(&arm.body)));
                }
                ExprKind::Block(block) | ExprKind::Loop { body: block } => {
                    pending.push(Node::Block(block))
                }
                ExprKind::NumericLiteral
                | ExprKind::Float(_)
                | ExprKind::Int(_)
                | ExprKind::Bool(_)
                | ExprKind::Bytes(_)
                | ExprKind::Unit
                | ExprKind::Local(_) => {}
            },
        }
    }
    calls
}

#[cfg(test)]
mod tests;
