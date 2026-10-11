//! Lexical value types, resolved before any operational access checking.
//!
//! Facts are keyed by original source sites and Flow's binding identities, not
//! by the order in which storage happens to be visited. Only numeric equations
//! are solved here. Raw origin terms and scoped TypeUse obligations are retained
//! for admission on the actual operational path.
mod calls;
mod operators;
mod patterns;
mod values;

use super::{
    Names, Symbol,
    builtin_header::BuiltinHeader,
    call_header::CallHeader,
    flow::Flow,
    inference::Numbers,
    value_types::{Constructor, TypeUse, ValueTypes},
};
use crate::{
    ast,
    ir::{Builtin, CheckedProgram, Tag, Ty, loans::Access, origins::Origin},
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeMap;

#[derive(Clone)]
pub(super) enum Call {
    Function {
        function: usize,
        origins: Vec<Origin>,
        prefix: Option<Ty>,
        receiver: Option<Span>,
    },
    Builtin {
        builtin: Builtin,
        header: BuiltinHeader,
        receiver: bool,
    },
    Constructor,
    Exchange {
        builtin: Builtin,
        annotation: Option<Ty>,
    },
}

#[derive(Clone)]
pub(super) enum Field {
    Terminal,
    Record(usize),
    Float(u64),
    Constructor,
}

#[derive(Clone)]
pub(super) struct Destructure {
    pub expected: Option<Ty>,
    pub pattern: ResolvedPattern,
}

#[derive(Clone, Default)]
pub(super) struct ResolvedPattern {
    pub records: Vec<(Span, Ty)>,
    pub bindings: Vec<crate::ir::PatternBinding>,
}

#[derive(Default)]
pub(super) struct Typing {
    types: BTreeMap<Span, Ty>,
    locals: BTreeMap<usize, Ty>,
    uses: BTreeMap<Span, TypeUse>,
    calls: BTreeMap<Span, Call>,
    fields: BTreeMap<Span, Field>,
    records: BTreeMap<Span, Vec<usize>>,
    constructors: BTreeMap<Span, Constructor>,
    match_tags: BTreeMap<Span, Vec<Tag>>,
    patterns: BTreeMap<Span, ResolvedPattern>,
    destructures: BTreeMap<Span, Destructure>,
    operands: BTreeMap<Span, (Option<Ty>, Option<Ty>)>,
}

impl Typing {
    pub fn resolve(
        program: &CheckedProgram,
        names: &Names<'_>,
        module: usize,
        function: usize,
        syntax: &ast::Function,
        flow: &mut Flow,
    ) -> Result<(Self, Numbers)> {
        let mut elaborator = Elaborator {
            values: ValueTypes {
                program,
                names,
                module,
                function,
            },
            flow,
            facts: Self::default(),
            numbers: Numbers::default(),
            loops: BTreeMap::new(),
            constraint_scope: 0,
            deferred_results: Vec::new(),
        };
        for (id, parameter) in program.signatures[function].params.iter().enumerate() {
            let ty = if parameter.mutable
                && !parameter.passing.borrowed()
                && parameter.ty.borrow().is_some()
            {
                elaborator.open_descriptor(&parameter.ty, syntax.params[id].span, 0)
            } else {
                parameter.ty.clone()
            };
            elaborator.facts.locals.insert(id, ty);
        }
        elaborator.block(
            &syntax.body,
            Some(&program.signatures[function].result),
            true,
            true,
        )?;
        elaborator.numbers.finalize()?;
        elaborator.facts.canonicalize(&elaborator.numbers);
        Ok((elaborator.facts, elaborator.numbers))
    }

    pub fn uninhabited_sites(&self, program: &CheckedProgram) -> std::collections::BTreeSet<Span> {
        self.types
            .iter()
            .filter_map(|(&span, ty)| (!program.inhabited(ty)).then_some(span))
            .collect()
    }

    pub fn ty(&self, span: Span) -> &Ty {
        &self.types[&span]
    }
    pub fn local(&self, id: usize) -> &Ty {
        &self.locals[&id]
    }
    pub fn type_use(&self, span: Span) -> &TypeUse {
        &self.uses[&span]
    }
    pub fn optional_use(&self, span: Span) -> Option<&TypeUse> {
        self.uses.get(&span)
    }
    pub fn call(&self, span: Span) -> &Call {
        &self.calls[&span]
    }
    pub fn field(&self, span: Span) -> &Field {
        &self.fields[&span]
    }
    pub fn record_fields(&self, span: Span) -> &[usize] {
        &self.records[&span]
    }
    pub fn constructor(&self, span: Span) -> &Constructor {
        &self.constructors[&span]
    }
    pub fn match_tags(&self, span: Span) -> &[Tag] {
        &self.match_tags[&span]
    }
    pub fn pattern(&self, span: Span) -> &ResolvedPattern {
        &self.patterns[&span]
    }
    pub fn destructure(&self, span: Span) -> &Destructure {
        &self.destructures[&span]
    }
    pub fn operands(&self, span: Span) -> &(Option<Ty>, Option<Ty>) {
        &self.operands[&span]
    }

    fn canonicalize(&mut self, numbers: &Numbers) {
        for ty in self.types.values_mut().chain(self.locals.values_mut()) {
            *ty = numbers.ty(ty);
        }
        for facts in self.uses.values_mut() {
            facts.application.ty = numbers.ty(&facts.application.ty);
            if let Some(context) = &mut facts.context {
                context.expected = numbers.ty(&context.expected);
            }
        }
        for constructor in self.constructors.values_mut() {
            constructor.owner.application.ty = numbers.ty(&constructor.owner.application.ty);
            if let Some(context) = &mut constructor.owner.context {
                context.expected = numbers.ty(&context.expected);
            }
            if let Some(ty) = &mut constructor.payload {
                *ty = numbers.ty(ty);
            }
        }
        for call in self.calls.values_mut() {
            match call {
                Call::Builtin { header, .. } => {
                    header.output = numbers.ty(&header.output);
                    for (_, ty) in &mut header.parameters {
                        *ty = numbers.ty(ty);
                    }
                }
                Call::Function { prefix, .. } => {
                    if let Some(ty) = prefix {
                        *ty = numbers.ty(ty);
                    }
                }
                Call::Exchange { annotation, .. } => {
                    if let Some(ty) = annotation {
                        *ty = numbers.ty(ty);
                    }
                }
                Call::Constructor => {}
            }
        }
        for facts in self.destructures.values_mut() {
            if let Some(ty) = &mut facts.expected {
                *ty = numbers.ty(ty);
            }
        }
        for pattern in self.patterns.values_mut().chain(
            self.destructures
                .values_mut()
                .map(|facts| &mut facts.pattern),
        ) {
            for (_, ty) in &mut pattern.records {
                *ty = numbers.ty(ty);
            }
        }
        for (left, right) in self.operands.values_mut() {
            for ty in left.iter_mut().chain(right.iter_mut()) {
                *ty = numbers.ty(ty);
            }
        }
    }
}

struct Loop {
    constraint_scope: usize,
    while_loop: bool,
    expected: Option<Ty>,
    required: bool,
    ty: Option<Ty>,
}

struct BreakConstraint {
    target: Span,
    value: Ty,
    span: Span,
}

struct DeferredResults {
    enclosing_scope: usize,
    source_scope: usize,
    constraints: Vec<BreakConstraint>,
}

struct Elaborator<'a> {
    values: ValueTypes<'a>,
    flow: &'a mut Flow,
    facts: Typing,
    numbers: Numbers,
    loops: BTreeMap<Span, Loop>,
    constraint_scope: usize,
    deferred_results: Vec<DeferredResults>,
}

impl Elaborator<'_> {
    fn mismatch(&self, span: Span, actual: &Ty, expected: &Ty) -> Diagnostic {
        Diagnostic::new(
            span,
            "T001",
            format!(
                "expected {}, found {}",
                self.values.program.type_name(&self.numbers.ty(expected)),
                self.values.program.type_name(&self.numbers.ty(actual))
            ),
        )
    }

    // Origins have no unconditional equality here. Only shape and numeric
    // equations constrain the lexical owner; lifetime evidence is path-local.
    fn constrain(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        if !self.values.program.inhabited(actual) {
            return Ok(());
        }
        self.constrain_shape(actual, expected, span)
    }

    fn constrain_shape(&mut self, actual: &Ty, expected: &Ty, span: Span) -> Result<()> {
        let compatible = match (actual, expected) {
            (
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
                Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
            ) => self.numbers.equate(actual, expected),
            (Ty::ByteView(_), Ty::ByteView(_)) | (Ty::TextView(_), Ty::TextView(_)) => true,
            (
                Ty::Reference {
                    access: a,
                    referent: t,
                    ..
                },
                Ty::Reference {
                    access: b,
                    referent: u,
                    ..
                },
            ) if a == b => {
                self.constrain_shape(t, u, span)?;
                true
            }
            (Ty::List(t), Ty::List(u)) => {
                self.constrain_shape(t, u, span)?;
                true
            }
            (Ty::Result(a, b), Ty::Result(c, d)) => {
                self.constrain_shape(a, c, span)?;
                self.constrain_shape(b, d, span)?;
                true
            }
            (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
                a == b && x.len() == y.len()
            }
            _ => actual == expected,
        };
        if compatible {
            Ok(())
        } else {
            Err(self.mismatch(span, actual, expected))
        }
    }

    fn joined(&mut self, left: &Ty, right: &Ty, span: Span) -> Result<Ty> {
        if left == &Ty::Never {
            return Ok(right.clone());
        }
        self.constrain(right, left, span)?;
        Ok(left.clone())
    }

    fn open_descriptor(&self, ty: &Ty, span: Span, index: usize) -> Ty {
        let origin = Origin::inferred(self.values.function, span, index);
        match ty {
            Ty::ByteView(_) => Ty::ByteView(origin),
            Ty::TextView(_) => Ty::TextView(origin),
            Ty::Reference {
                access, referent, ..
            } => Ty::Reference {
                origin,
                access: *access,
                referent: referent.clone(),
            },
            _ => unreachable!("standalone descriptor"),
        }
    }

    fn local_type(&mut self, syntax: &ast::TypeExpr) -> Result<Ty> {
        let facts = self.values.local(syntax)?;
        let ty = facts.application.ty.clone();
        self.facts.uses.insert(syntax.span, facts);
        Ok(ty)
    }

    fn block(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
        required: bool,
        admitted: bool,
    ) -> Result<Ty> {
        let scope = self.constraint_scope;
        self.constraint_scope += usize::from(!admitted);
        let result = self.block_type(syntax, expected, required);
        self.constraint_scope = scope;
        result
    }

    fn block_type(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<Ty> {
        let admitted = true;
        let mut terminated = false;
        for statement in &syntax.statements {
            if terminated {
                return Err(Diagnostic::new(
                    statement.span,
                    "T002",
                    "unreachable statement",
                ));
            }
            let ty = match &statement.kind {
                ast::StmtKind::Let {
                    annotation, value, ..
                } => {
                    let annotation = annotation
                        .as_ref()
                        .map(|syntax| self.local_type(syntax))
                        .transpose()?;
                    let mut ty = self.expr(value, annotation.as_ref(), true, admitted)?;
                    if annotation.is_none() && ty.borrow().is_some() {
                        ty = self.open_descriptor(&ty, statement.span, 0);
                    }
                    self.facts
                        .locals
                        .insert(self.flow.bindings[&statement.span], ty.clone());
                    ty
                }
                ast::StmtKind::Destructure { pattern, value, .. } => {
                    self.destructure(pattern, value, statement.span, admitted)?
                }
                ast::StmtKind::Assign { target, value } => {
                    // Both operands have lexical types regardless of access
                    // order. Target loop-result equations are conditional on a
                    // returning RHS; numeric equations inside it remain lexical.
                    self.deferred_results.push(DeferredResults {
                        enclosing_scope: self.constraint_scope,
                        source_scope: self.constraint_scope + 1,
                        constraints: Vec::new(),
                    });
                    let target = self.expr(target, None, true, false)?;
                    let deferred = self
                        .deferred_results
                        .pop()
                        .expect("target type constraints");
                    let context = self.values.program.inhabited(&target).then_some(&target);
                    let value = self.expr(value, context, true, admitted)?;
                    if self.values.program.inhabited(&value) {
                        for constraint in deferred.constraints {
                            self.break_result(constraint)?;
                        }
                    }
                    if self.values.program.inhabited(&target) {
                        value
                    } else {
                        Ty::Never
                    }
                }
                ast::StmtKind::Return(value) => {
                    let expected = self.values.program.signatures[self.values.function]
                        .result
                        .clone();
                    self.expr(value, Some(&expected), true, admitted)?;
                    Ty::Never
                }
                ast::StmtKind::Expr(value) => self.expr(value, None, true, admitted)?,
                ast::StmtKind::While {
                    condition, body, ..
                } => self.loop_type(
                    statement.span,
                    Some(condition),
                    body,
                    Some(&Ty::Unit),
                    true,
                    admitted,
                )?,
                ast::StmtKind::Break { value, .. } => {
                    let target = self.flow.targets[&statement.span];
                    let control = &self.loops[&target];
                    if control.while_loop && value.is_some() {
                        return Err(Diagnostic::new(
                            statement.span,
                            "T001",
                            "break in a while cannot carry a value",
                        ));
                    }
                    let expected = control.ty.as_ref().or(control.expected.as_ref()).cloned();
                    let admitted = control.constraint_scope == self.constraint_scope;
                    let required = admitted && (control.ty.is_some() || control.required);
                    let ty = match value {
                        Some(value) => self.expr(value, expected.as_ref(), required, admitted)?,
                        None => Ty::Unit,
                    };
                    if self.values.program.inhabited(&ty) {
                        let constraint = BreakConstraint {
                            target,
                            value: ty,
                            span: statement.span,
                        };
                        self.break_result(constraint)?;
                    }
                    Ty::Never
                }
                ast::StmtKind::Continue { .. } => Ty::Never,
            };
            terminated = !self.values.program.inhabited(&ty);
        }
        let ty = match &syntax.tail {
            Some(tail) if terminated => {
                return Err(Diagnostic::new(tail.span, "T002", "unreachable expression"));
            }
            Some(tail) => self.expr(tail, expected, required, admitted)?,
            None if terminated => Ty::Never,
            None => Ty::Unit,
        };
        let ty = if self.values.program.inhabited(&ty) {
            ty
        } else {
            Ty::Never
        };
        if required && let Some(expected) = expected {
            self.constrain(&ty, expected, syntax.span)?;
        }
        self.facts.types.insert(syntax.span, ty.clone());
        Ok(ty)
    }

    fn break_result(&mut self, constraint: BreakConstraint) -> Result<()> {
        let target_scope = self.loops[&constraint.target].constraint_scope;
        if target_scope != self.constraint_scope {
            let mut scope = self.constraint_scope;
            let mut recipient = None;
            while scope != target_scope {
                let Some(index) = self
                    .deferred_results
                    .iter()
                    .rposition(|deferred| deferred.source_scope == scope)
                else {
                    return Ok(());
                };
                recipient.get_or_insert(index);
                scope = self.deferred_results[index].enclosing_scope;
            }
            self.deferred_results[recipient.expect("deferred loop-result constraint")]
                .constraints
                .push(constraint);
            return Ok(());
        }
        let BreakConstraint {
            target,
            mut value,
            span,
        } = constraint;
        let control = &self.loops[&target];
        let expected = control.ty.as_ref().or(control.expected.as_ref()).cloned();
        if (control.required || control.ty.is_some())
            && let Some(expected) = &expected
        {
            self.constrain(&value, expected, span)?;
            value = expected.clone();
        }
        if value.borrow().is_some() && expected.is_none() {
            value = self.open_descriptor(&value, target, 0);
        }
        let previous = self.loops[&target].ty.clone();
        let joined = match previous {
            Some(previous) => self.joined(&previous, &value, span)?,
            None => value,
        };
        self.loops.get_mut(&target).expect("lexical loop").ty = Some(joined);
        Ok(())
    }

    fn loop_type(
        &mut self,
        span: Span,
        condition: Option<&ast::Expr>,
        body: &ast::Block,
        expected: Option<&Ty>,
        required: bool,
        admitted: bool,
    ) -> Result<Ty> {
        self.loops.insert(
            span,
            Loop {
                constraint_scope: self.constraint_scope,
                while_loop: condition.is_some(),
                expected: expected.cloned(),
                required,
                ty: None,
            },
        );
        let condition_ty = condition
            .map(|syntax| self.expr(syntax, Some(&Ty::Bool), true, admitted))
            .transpose()?;
        let continuing = condition_ty
            .as_ref()
            .is_none_or(|ty| self.values.program.inhabited(ty));
        self.block(body, Some(&Ty::Unit), true, admitted && continuing)?;
        let control = self.loops.remove(&span).expect("lexical loop");
        Ok(if condition.is_some() && continuing {
            Ty::Unit
        } else {
            control.ty.unwrap_or(Ty::Never)
        })
    }

    fn expr(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        required: bool,
        admitted: bool,
    ) -> Result<Ty> {
        // Impossible operands do not constrain enclosing loop results, but a
        // loop written inside them still has its own ordinary result contract.
        // Numeric equations deliberately cross this lexical constraint scope.
        let scope = self.constraint_scope;
        self.constraint_scope += usize::from(!admitted);
        let result = self.expression_type(syntax, expected, required);
        self.constraint_scope = scope;
        result
    }

    fn expression_type(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        required: bool,
    ) -> Result<Ty> {
        let admitted = true;
        let span = syntax.span;
        let ty = match &syntax.kind {
            ast::ExprKind::Number(literal) => {
                self.numbers
                    .literal_source(span, literal, literal.negative)?
            }
            ast::ExprKind::Bool(_) => Ty::Bool,
            ast::ExprKind::Unit => Ty::Unit,
            ast::ExprKind::Bytes(_) => Ty::ByteView(Origin::Static),
            ast::ExprKind::Text(_) => Ty::TextView(Origin::Static),
            ast::ExprKind::Name(name) => {
                let id = self.flow.local(syntax).ok_or_else(|| {
                    Diagnostic::new(span, "N002", format!("unknown value {name}"))
                })?;
                self.facts.locals[&id].clone()
            }
            ast::ExprKind::Move(inner) => self.expr(inner, expected, required, admitted)?,
            ast::ExprKind::Borrow { exclusive, place } => {
                let referent = self.expr(place, None, true, admitted)?;
                if !self.values.program.inhabited(&referent) {
                    referent
                } else {
                    Ty::Reference {
                        origin: Origin::inferred(self.values.function, span, 0),
                        access: if *exclusive {
                            Access::Exclusive
                        } else {
                            Access::Shared
                        },
                        referent: Box::new(referent),
                    }
                }
            }
            ast::ExprKind::Deref(inner) => {
                let ty = self.expr(inner, None, true, admitted)?;
                if !self.values.program.inhabited(&ty) {
                    ty
                } else if let Ty::Reference { referent, .. } = ty {
                    *referent
                } else {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "dereference requires a reference",
                    ));
                }
            }
            ast::ExprKind::Unary(operator, inner) => {
                self.unary(*operator, inner, span, admitted)?
            }
            ast::ExprKind::Binary(operator, left, right) => {
                self.binary(*operator, left, right, span, admitted)?
            }
            ast::ExprKind::Field(base, name) => {
                self.field(syntax, base, name, expected, admitted)?
            }
            ast::ExprKind::Specialize { .. } => {
                return Err(Diagnostic::new(
                    span,
                    "T010",
                    "application needs a call or constructor",
                ));
            }
            ast::ExprKind::Call { callee, args } => {
                self.call(callee, args, span, expected, admitted)?
            }
            ast::ExprKind::Record { path, fields } => {
                self.record(path, fields, span, expected, admitted)?
            }
            ast::ExprKind::Try(inner) => {
                let enclosing = self.values.program.signatures[self.values.function]
                    .result
                    .clone();
                let contextual = expected.map(|ok| match &enclosing {
                    Ty::Result(_, error) => self.propagation_context(ok, error, span),
                    _ => Ty::Unit,
                });
                let inner = self.expr(inner, contextual.as_ref(), false, admitted)?;
                if !self.values.program.inhabited(&inner) {
                    inner
                } else {
                    let Ty::Result(ok, error) = inner else {
                        return Err(Diagnostic::new(span, "T001", "? requires a Result value"));
                    };
                    let Ty::Result(_, target) = enclosing else {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "? requires an enclosing Result with the same error type",
                        ));
                    };
                    self.constrain(&error, &target, span)?;
                    *ok
                }
            }
            ast::ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let condition = self.expr(condition, Some(&Ty::Bool), true, admitted)?;
                let continuing = self.values.program.inhabited(&condition);
                let then_ty = self.block(
                    then_block,
                    expected,
                    required && continuing,
                    admitted && continuing,
                )?;
                let second = expected.or_else(|| (then_ty != Ty::Never).then_some(&then_ty));
                let else_ty = match else_block {
                    Some(body) => {
                        self.block(body, second, required && continuing, admitted && continuing)?
                    }
                    None => Ty::Unit,
                };
                if continuing {
                    self.joined(&then_ty, &else_ty, span)?
                } else {
                    Ty::Never
                }
            }
            ast::ExprKind::Match { mode, value, arms } => {
                self.matching(*mode, value, arms, expected, required, span, admitted)?
            }
            ast::ExprKind::Loop { body, .. } => {
                self.loop_type(span, None, body, expected, required, admitted)?
            }
            ast::ExprKind::Block(body) => self.block(body, expected, required, admitted)?,
        };
        let ty = if required
            && self.values.program.inhabited(&ty)
            && let Some(expected) = expected
        {
            self.constrain(&ty, expected, span)?;
            expected.clone()
        } else {
            ty
        };
        self.facts.types.insert(span, ty.clone());
        Ok(ty)
    }

    fn propagation_context(&self, ok: &Ty, error: &Ty, span: Span) -> Ty {
        let mut next = 0;
        let mut infer = |ty: &Ty| {
            let substitutions = super::types::embedded_origins(ty)
                .into_iter()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .map(|origin| {
                    let inferred = Origin::inferred(self.values.function, span, next);
                    next += 1;
                    (origin, inferred)
                })
                .collect::<BTreeMap<_, _>>();
            ty.substitute(&|origin| substitutions[&origin])
        };
        super::result(infer(ok), infer(error))
    }
}
