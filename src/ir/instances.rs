//! Concrete native instances of already checked function templates.
//! No checking, operation selection, or source syntax participates here.
mod recursion;
mod substitute;

pub(crate) use recursion::validate_recursion;

use super::{Block, CheckedProgram, Expr, ExprKind, Local, Signature, Stmt, Ty};
use std::collections::{BTreeMap, BTreeSet};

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
    hooks: BTreeMap<(usize, Vec<Ty>), usize>,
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
        let mut hooks = BTreeMap::new();
        loop {
            while functions.len() < builder.pending.len() {
                let (declaration, arguments) = builder.pending[functions.len()].clone();
                functions.push(substitute::instance(
                    program,
                    declaration,
                    arguments,
                    &mut builder,
                ));
            }
            // A generic Drop hook is not reached through an ordinary call
            // expression; collect the closed nominal types used by the checked
            // instances and instantiate their cleanup hooks explicitly.
            let mut types = BTreeSet::new();
            for instance in &functions {
                collect_instance_types(program, instance, &mut types);
            }
            let pending_before = builder.pending.len();
            for ty in types {
                let Some(declaration) = program.destructor(&ty) else {
                    continue;
                };
                let Some(arguments) = type_arguments(&ty) else {
                    continue;
                };
                if arguments.is_empty() {
                    continue;
                }
                let id = builder.intern(declaration, arguments.clone());
                hooks.insert(
                    (declaration, arguments.iter().map(Ty::physical).collect()),
                    id,
                );
            }
            if builder.pending.len() == pending_before {
                break;
            }
        }
        Self {
            functions,
            roots,
            hooks,
        }
    }

    pub fn root(&self, declaration: usize) -> usize {
        let id = self.roots[declaration].expect("nongeneric entry or destructor");
        assert!(
            self.functions[id].arguments.is_empty(),
            "nongeneric root instance"
        );
        id
    }

    pub fn destructor(&self, declaration: usize, ty: &Ty) -> usize {
        let Some(arguments) = type_arguments(ty) else {
            return self.root(declaration);
        };
        if arguments.is_empty() {
            return self.root(declaration);
        }
        let key = (declaration, arguments.iter().map(Ty::physical).collect());
        *self
            .hooks
            .get(&key)
            .expect("instantiated generic Drop hook")
    }
}

fn type_arguments(ty: &Ty) -> Option<Vec<Ty>> {
    match ty {
        Ty::Record(_, arguments) | Ty::Enum(_, arguments) => Some(
            arguments
                .iter()
                .filter_map(|argument| match argument {
                    super::parameters::Argument::Type(ty) => Some(ty.clone()),
                    super::parameters::Argument::Origin(_) => None,
                })
                .collect(),
        ),
        _ => None,
    }
}

fn collect_instance_types(program: &CheckedProgram, instance: &Instance, types: &mut BTreeSet<Ty>) {
    for parameter in &instance.signature.params {
        collect_ty(program, &parameter.ty, types);
    }
    collect_ty(program, &instance.signature.result, types);
    for local in &instance.locals {
        collect_ty(program, &local.ty, types);
    }
    collect_block_types(program, &instance.body, types);
}

fn collect_block_types(program: &CheckedProgram, block: &Block, types: &mut BTreeSet<Ty>) {
    collect_ty(program, &block.ty, types);
    for statement in &block.statements {
        match statement {
            Stmt::Let { value, .. }
            | Stmt::Discard { value, .. }
            | Stmt::Destructure { value, .. }
            | Stmt::Return(value)
            | Stmt::Expr(value) => collect_expr_types(program, value, types),
            Stmt::Assign { target, value } => {
                collect_expr_types(program, target, types);
                collect_expr_types(program, value, types);
            }
            Stmt::Break { value, .. } => {
                if let Some(value) = value {
                    collect_expr_types(program, value, types);
                }
            }
            Stmt::While {
                condition, body, ..
            } => {
                collect_expr_types(program, condition, types);
                collect_block_types(program, body, types);
            }
            Stmt::Continue { .. } => {}
        }
    }
    if let Some(tail) = &block.tail {
        collect_expr_types(program, tail, types);
    }
}

fn collect_expr_types(program: &CheckedProgram, expr: &Expr, types: &mut BTreeSet<Ty>) {
    collect_ty(program, &expr.ty, types);
    match &expr.kind {
        ExprKind::Sequence { prefix, terminal } => {
            for operand in prefix {
                collect_expr_types(program, &operand.value, types);
            }
            collect_expr_types(program, terminal, types);
        }
        ExprKind::Copy(value)
        | ExprKind::Move(value)
        | ExprKind::Coerce(value)
        | ExprKind::Borrow(value)
        | ExprKind::Deref(value)
        | ExprKind::Try(value)
        | ExprKind::Field(value, _) => collect_expr_types(program, value, types),
        ExprKind::Unary(_, value) => collect_expr_types(program, value, types),
        ExprKind::Binary(_, left, right) => {
            collect_expr_types(program, left, types);
            collect_expr_types(program, right, types);
        }
        ExprKind::Call {
            target,
            types: call_types,
            args,
            ..
        } => {
            if let super::Call::Function(_) = target {
                for ty in call_types {
                    collect_ty(program, ty, types);
                }
            }
            for operand in args {
                collect_expr_types(program, &operand.value, types);
            }
        }
        ExprKind::Record { fields } => {
            for (_, value) in fields {
                collect_expr_types(program, value, types);
            }
        }
        ExprKind::Construct { payload, .. } => {
            if let Some(payload) = payload {
                collect_expr_types(program, payload, types);
            }
        }
        ExprKind::If {
            condition,
            then_block,
            else_block,
        } => {
            collect_expr_types(program, condition, types);
            collect_block_types(program, then_block, types);
            for block in else_block.iter() {
                collect_block_types(program, block, types);
            }
        }
        ExprKind::Match { value, arms, .. } => {
            collect_expr_types(program, value, types);
            for arm in arms {
                collect_block_types(program, &arm.body, types);
            }
        }
        ExprKind::Loop { body } | ExprKind::Block(body) => {
            collect_block_types(program, body, types);
        }
        ExprKind::NumericLiteral
        | ExprKind::Float(_)
        | ExprKind::Int(_)
        | ExprKind::Bool(_)
        | ExprKind::Bytes(_)
        | ExprKind::Unit
        | ExprKind::Local(_) => {}
    }
}

fn collect_ty(program: &CheckedProgram, ty: &Ty, types: &mut BTreeSet<Ty>) {
    if ty.is_open() || !types.insert(ty.clone()) {
        return;
    }
    match ty {
        Ty::Record(id, _) => {
            for field in 0..program.records[*id].fields.len() {
                collect_ty(program, &program.field_type(ty, field), types);
            }
        }
        Ty::Enum(id, _) => {
            for variant in 0..program.enums[*id].variants.len() {
                if let Some(payload) = program.variant_type(ty, variant) {
                    collect_ty(program, &payload, types);
                }
            }
        }
        Ty::List(item) => collect_ty(program, item, types),
        Ty::Reference { referent, .. } => collect_ty(program, referent, types),
        Ty::Result(ok, error) => {
            collect_ty(program, ok, types);
            collect_ty(program, error, types);
        }
        _ => {}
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
