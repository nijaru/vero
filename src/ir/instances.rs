//! Concrete native instances of already checked function templates.
//! No checking, operation selection, or source syntax participates here.
mod growth;
mod projections;
mod recursion;
mod substitute;
mod types;

use types::{Discovery, expand_types};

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
    hooks: BTreeMap<(usize, Ty), usize>,
    pub types: BTreeSet<Ty>,
}

impl Instances {
    pub fn build(program: &CheckedProgram) -> Result<Self, String> {
        let mut builder = Builder {
            ids: BTreeMap::new(),
            pending: Vec::new(),
        };
        let mut growth = growth::Growth::new(program);
        // Native output is executable-only. Uncalled ordinary declarations,
        // like unused hooks and generic templates, are not compilation roots.
        let entry = program.entry.as_ref().expect("checked hosted entry");
        builder.intern(entry.function, Vec::new())?;
        let mut functions = Vec::new();
        let mut hooks = BTreeMap::new();
        let mut types = Discovery::default();
        types.expand(
            program,
            BTreeSet::from([Ty::Unit, Ty::Integer(super::IntegerType::I64)]),
            |_| Ok(()),
        )?;
        while functions.len() < builder.pending.len() {
            let (declaration, arguments) = builder.pending[functions.len()].clone();
            let template = &program.functions[declaration];
            let mut symbolic = BTreeSet::new();
            collect_function_types(
                program,
                &program.signatures[declaration],
                &template.locals,
                &template.body,
                &mut symbolic,
            );
            growth.select(program, declaration, &symbolic)?;
            let edges = edges(&template.body);
            let mut substitution = projections::Types::new(declaration, arguments);
            substitution.require(
                program,
                symbolic
                    .iter()
                    .chain(edges.iter().flat_map(|(_, types, _)| types.iter()))
                    .chain(
                        program.signatures[declaration]
                            .type_requirements
                            .iter()
                            .flat_map(super::parameters::TypeRequirement::terms),
                    ),
            )?;
            // A phantom call argument demands a concrete type, but is not a
            // layout or cleanup root.
            let close = |ty: &Ty| substitution.close(ty);
            let concrete = symbolic.iter().map(close).collect::<Result<_, _>>()?;
            for (target, call_types, _) in edges {
                let (target, actuals) = match target {
                    Edge::Function(target) => (
                        target,
                        call_types.iter().map(close).collect::<Result<_, _>>()?,
                    ),
                    Edge::Bound(method) => {
                        let method_types =
                            call_types.iter().map(close).collect::<Result<_, _>>()?;
                        let (target, actuals) = method
                            .native_target(
                                program,
                                substitution.argument(method.subject),
                                method_types,
                            )
                            .ok_or_else(|| {
                                "missing trait implementation in a native instance".to_owned()
                            })?;
                        (target, actuals)
                    }
                    Edge::Callable(subject) => {
                        let subject = substitution.argument(subject);
                        if matches!(subject, Ty::FunctionPointer(_)) {
                            continue;
                        }
                        let head = super::traits::Head::of(subject).expect("checked callable head");
                        (program.traits.callable_methods[&head], vec![])
                    }
                };
                builder.intern(target, actuals)?;
            }
            // Layout and cleanup share exactly this closure, including indirect
            // pointees and payloads. Unused nominal declarations are not roots.
            types.expand(program, concrete, |ty| {
                if let Some(hook) = program.destructor(ty) {
                    let id = builder.intern(hook, hook_arguments(program, hook, ty))?;
                    hooks.insert((hook, ty.clone()), id);
                }
                Ok(())
            })?;
            functions.push(substitute::instance(
                program,
                declaration,
                substitution,
                &builder,
            ));
        }
        Ok(Self {
            functions,
            hooks,
            types: types.types,
        })
    }

    pub fn root(&self, declaration: usize) -> usize {
        assert_eq!(
            self.functions[0].declaration, declaration,
            "hosted entry root"
        );
        assert!(self.functions[0].arguments.is_empty(), "nongeneric entry");
        0
    }

    pub fn destructor(&self, declaration: usize, ty: &Ty) -> usize {
        let key = (declaration, ty.physical());
        *self
            .hooks
            .get(&key)
            .expect("instantiated selected Drop hook")
    }
}

// Drop headers have already proved a kind-preserving bijection. Recover the
// function binder order from that checked target, never from nominal slot order.
// Every origin has already physically erased to Static, including the receiver;
// permuting the origin vector therefore needs no machine-instance distinction.
fn hook_arguments(program: &CheckedProgram, hook: usize, ty: &Ty) -> Vec<Ty> {
    use super::{origins::Owner, parameters::Argument};
    let target = program
        .implementation_target(hook)
        .expect("checked Drop target");
    let (Ty::Record(_, parameters) | Ty::Enum(_, parameters)) = target else {
        unreachable!("nominal Drop target")
    };
    let (Ty::Record(_, arguments) | Ty::Enum(_, arguments)) = ty else {
        unreachable!("nominal dying type")
    };
    assert_eq!(
        parameters.len(),
        arguments.len(),
        "checked Drop target arity"
    );
    let mut types = vec![None; program.signatures[hook].parameters.types.len()];
    for (parameter, argument) in parameters.iter().zip(arguments) {
        match (parameter, argument) {
            (Argument::Type(Ty::Parameter(parameter)), Argument::Type(actual)) => {
                assert_eq!(parameter.owner, Owner::Function(hook));
                assert!(types[parameter.index].replace(actual.clone()).is_none());
            }
            (Argument::Origin(_), Argument::Origin(_)) => {}
            _ => unreachable!("checked universal Drop argument kind"),
        }
    }
    types
        .into_iter()
        .map(|ty| ty.expect("complete checked Drop type vector"))
        .collect()
}

fn collect_function_types(
    program: &CheckedProgram,
    signature: &Signature,
    locals: &[Local],
    body: &Block,
    types: &mut BTreeSet<Ty>,
) {
    for parameter in &signature.params {
        collect_ty(program, &parameter.ty, types);
    }
    collect_ty(program, &signature.result, types);
    for local in locals {
        collect_ty(program, &local.ty, types);
    }
    collect_block_types(program, body, types);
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
        ExprKind::Pipe { input, stage, .. } => {
            collect_expr_types(program, &input.value, types);
            collect_expr_types(program, stage, types);
        }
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
        | ExprKind::RepeatArray(value)
        | ExprKind::Try { operand: value, .. }
        | ExprKind::Field(value, _) => collect_expr_types(program, value, types),
        ExprKind::Unary(_, value) => collect_expr_types(program, value, types),
        ExprKind::Binary(_, left, right)
        | ExprKind::Index {
            base: left,
            index: right,
        } => {
            collect_expr_types(program, left, types);
            collect_expr_types(program, right, types);
        }
        ExprKind::Call { target, args, .. } => {
            if let super::Call::Pointer(callee) = target {
                collect_expr_types(program, callee, types);
            }
            // Phantom generic arguments identify callees, but do not themselves
            // require a layout or select cleanup. Callee types supply real roots.
            for operand in args {
                collect_expr_types(program, &operand.value, types);
            }
        }
        ExprKind::Record { fields } => {
            for (_, operand) in fields {
                collect_expr_types(program, &operand.value, types);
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
                for test in &arm.tests {
                    collect_ty(program, &test.ty, types);
                }
                if let Some(guard) = &arm.guard {
                    collect_expr_types(program, guard, types);
                }
                collect_block_types(program, &arm.body, types);
            }
        }
        ExprKind::Declaration {
            value,
            candidates,
            failure,
        } => {
            if let Some(failure) = failure {
                collect_block_types(program, &failure.body, types);
            }
            collect_expr_types(program, value, types);
            for candidate in candidates {
                for test in &candidate.tests {
                    collect_ty(program, &test.ty, types);
                }
                collect_block_types(program, &candidate.continuation, types);
            }
        }
        ExprKind::Loop { body, .. } | ExprKind::Block(body) => {
            collect_block_types(program, body, types);
        }
        ExprKind::VariantFunction(_) => {
            let Ty::FunctionPointer(contract) = &expr.ty else {
                unreachable!("checked constructor pointer");
            };
            for ty in contract.params.iter().chain([&contract.result]) {
                collect_ty(program, ty, types);
            }
        }
        ExprKind::Function { .. }
        | ExprKind::NumericLiteral
        | ExprKind::Float(_)
        | ExprKind::Int(_)
        | ExprKind::Bool(_)
        | ExprKind::Bytes(_)
        | ExprKind::Unit
        | ExprKind::Local(_)
        | ExprKind::PipeInput { .. } => {}
    }
}

fn collect_ty(_program: &CheckedProgram, ty: &Ty, types: &mut BTreeSet<Ty>) {
    // Domains erased from machine layout are still substituted in checked IR.
    types.insert(ty.clone());
}

const TYPE_NODES: usize = 4096;
const TYPE_COUNT: usize = 16384;
const INSTANCE_COUNT: usize = 4096;

fn budget() -> String {
    "native instance/layout discovery exceeds implementation resource budget".into()
}

fn check_term(ty: &Ty) -> Result<usize, String> {
    let mut pending = vec![(ty, 0)];
    let mut nodes = 0;
    while let Some((ty, depth)) = pending.pop() {
        nodes += 1;
        if nodes > TYPE_NODES || depth > 128 {
            return Err(budget());
        }
        for child in ty.terms() {
            // Bound even the borrowed work queue before extending it.
            if nodes + pending.len() >= TYPE_NODES {
                return Err(budget());
            }
            pending.push((child, depth + 1));
        }
    }
    Ok(nodes)
}

struct Builder {
    ids: BTreeMap<(usize, Vec<Ty>), usize>,
    pending: Vec<(usize, Vec<Ty>)>,
}

impl Builder {
    fn intern(&mut self, declaration: usize, arguments: Vec<Ty>) -> Result<usize, String> {
        for ty in &arguments {
            check_term(ty)?;
        }
        assert!(
            arguments.iter().all(|ty| !ty.is_open()),
            "closed instance arguments"
        );
        // Origins are physically erased only here, after checking obligations.
        // A different origin vector never creates another machine function.
        let key = (declaration, arguments.iter().map(Ty::physical).collect());
        if let Some(id) = self.ids.get(&key) {
            return Ok(*id);
        }
        if self.pending.len() >= INSTANCE_COUNT {
            return Err(budget());
        }
        let id = self.pending.len();
        self.pending.push(key.clone());
        self.ids.insert(key, id);
        Ok(id)
    }

    fn id(&self, declaration: usize, arguments: &[Ty]) -> usize {
        self.ids[&(declaration, arguments.iter().map(Ty::physical).collect())]
    }
}

// Iterative traversal includes impossible arms and structurally checked dead
// code. An unused declaration cannot hide an invalid recursive type contract.
enum Edge<'a> {
    Function(usize),
    Bound(&'a super::traits::BoundMethod),
    Callable(usize),
}

fn calls(block: &Block) -> Vec<(usize, &[Ty], crate::source::Span)> {
    edges(block)
        .into_iter()
        .filter_map(|(edge, arguments, span)| match edge {
            Edge::Function(target) => Some((target, arguments, span)),
            // The native closure selects this edge after closing its subject.
            Edge::Bound(_) | Edge::Callable(_) => None,
        })
        .collect()
}

fn edges(block: &Block) -> Vec<(Edge<'_>, &[Ty], crate::source::Span)> {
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
                ExprKind::Pipe { input, stage, .. } => {
                    pending.push(Node::Expr(stage));
                    pending.push(Node::Expr(&input.value));
                }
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
                | ExprKind::RepeatArray(value)
                | ExprKind::Try { operand: value, .. }
                | ExprKind::Unary(_, value)
                | ExprKind::Field(value, _) => pending.push(Node::Expr(value)),
                ExprKind::Binary(_, left, right)
                | ExprKind::Index {
                    base: left,
                    index: right,
                } => pending.extend([Node::Expr(left), Node::Expr(right)]),
                ExprKind::Function {
                    function, types, ..
                } => {
                    calls.push((Edge::Function(*function), types.as_slice(), expr.span));
                }
                ExprKind::Call {
                    target,
                    types,
                    args,
                    ..
                } => {
                    match target {
                        Call::Function(id) => {
                            calls.push((Edge::Function(*id), types.as_slice(), expr.span))
                        }
                        Call::Bound(method) => {
                            calls.push((Edge::Bound(method), types.as_slice(), expr.span))
                        }
                        Call::Callable(subject) => {
                            calls.push((Edge::Callable(*subject), types.as_slice(), expr.span))
                        }
                        Call::Pointer(callee) => pending.push(Node::Expr(callee)),
                        Call::PreparedPointer => {
                            unreachable!("prepared pointer before instantiation")
                        }
                        Call::Builtin(_) => {}
                    }
                    pending.extend(args.iter().map(|operand| Node::Expr(&operand.value)));
                }
                ExprKind::Record { fields } => {
                    pending.extend(fields.iter().map(|(_, operand)| Node::Expr(&operand.value)))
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
                    for arm in arms {
                        pending.extend(arm.guard.iter().map(Node::Expr));
                        pending.push(Node::Block(&arm.body));
                    }
                }
                ExprKind::Declaration {
                    value,
                    candidates,
                    failure,
                } => {
                    if let Some(failure) = failure {
                        pending.push(Node::Block(&failure.body));
                    }
                    pending.push(Node::Expr(value));
                    pending.extend(
                        candidates
                            .iter()
                            .map(|candidate| Node::Block(&candidate.continuation)),
                    );
                }
                ExprKind::Block(block) | ExprKind::Loop { body: block, .. } => {
                    pending.push(Node::Block(block))
                }
                ExprKind::VariantFunction(_)
                | ExprKind::NumericLiteral
                | ExprKind::Float(_)
                | ExprKind::Int(_)
                | ExprKind::Bool(_)
                | ExprKind::Bytes(_)
                | ExprKind::Unit
                | ExprKind::Local(_)
                | ExprKind::PipeInput { .. } => {}
            },
        }
    }
    calls
}

#[cfg(test)]
mod tests;
