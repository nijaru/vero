//! Lexical value types, resolved before any operational access checking.
//!
//! Facts are keyed by original source sites and Flow's binding identities, not
//! by the order in which storage happens to be visited. Local type components
//! and numeric equations are solved here. Raw origin terms and scoped TypeUse obligations are retained
//! for admission on the actual operational path.
mod brackets;
mod calls;
mod components;
mod constraints;
mod function_values;
mod inputs;
pub(super) use inputs::View;
mod matching;
mod operators;
mod patterns;
mod places;
mod values;

pub(super) use matching::domains::Domain as SelectionDomain;
pub(super) use patterns::Budget as PatternBudget;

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
    ir::{
        self, Builtin, CheckedProgram, MatchTest, Ty, TypeVariable, loans::Access, origins::Origin,
    },
    source::{Diagnostic, Result, Span},
};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) enum Receiver {
    Member(Span),
    Value(Span),
}

#[derive(Clone)]
pub(super) enum Call {
    Bound {
        method: ir::traits::BoundMethod,
        receiver: Span,
    },
    DirectBound {
        method: ir::traits::BoundMethod,
        receiver: Span,
        contract: Box<ir::PointerContract>,
        origins: Vec<Origin>,
        slots: Vec<usize>,
    },
    Pointer {
        origins: Vec<Origin>,
    },
    SharedCallable {
        subject: usize,
        contract: Box<ir::PointerContract>,
        origins: Vec<Origin>,
    },
    Function {
        function: usize,
        types: Vec<Ty>,
        origins: Vec<Origin>,
        prefix: Option<Ty>,
        receiver: Option<Receiver>,
        // Written argument slots, then declaration slots supplied by constants.
        // Empty means positional, full arity. The receiver is implicit here.
        slots: Vec<usize>,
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
pub(super) struct FunctionValue {
    pub function: usize,
    pub types: Vec<Ty>,
    pub origins: Vec<Origin>,
    pub prefix: Option<Ty>,
}

#[derive(Clone)]
pub(super) enum Field {
    Terminal,
    Record(usize),
    Numeric(u64),
    Constructor,
}

#[derive(Clone)]
pub(super) struct Destructure {
    pub head: Ty,
    // Portable irrefutability can differ from this target's failure reachability.
    pub irrefutable: bool,
    pub candidates: Vec<DeclarationCandidate>,
    pub failure: Option<DeclarationExit>,
}

#[derive(Clone)]
pub(super) struct DeclarationExit {
    pub span: Span,
    pub reachable: bool,
}

#[derive(Clone)]
pub(super) struct DeclarationCandidate {
    pub pattern: ResolvedPattern,
    pub reachable: bool,
}

#[derive(Clone)]
pub(super) struct MatchCandidate {
    pub test: MatchTest,
    pub span: Span,
    pub pattern: ResolvedPattern,
}

#[derive(Clone, Default)]
pub(super) struct ResolvedPattern {
    pub pending: bool,
    pub tests: Vec<crate::ir::PatternTest>,
    pub nodes: Vec<PatternNode>,
    pub bindings: Vec<crate::ir::PatternBinding>,
}

#[derive(Clone)]
pub(super) struct PatternNode {
    pub span: Span,
    pub ty: Ty,
    pub projection: Vec<crate::ir::PatternProjection>,
    pub borrow: Option<Access>,
}

#[derive(Default)]
pub(super) struct Typing {
    pub(super) indices: std::collections::BTreeSet<Span>,
    pub(super) index_metadata_places: BTreeMap<Span, super::flow::LocalPlace>,
    pub(super) local_places: BTreeMap<Span, super::flow::LocalPlace>,
    closed_pointers: Vec<(Ty, Ty)>,
    views: BTreeMap<Span, inputs::View>,
    call_reborrows: std::collections::BTreeSet<Span>,
    types: BTreeMap<Span, Ty>,
    locals: BTreeMap<usize, Ty>,
    uses: BTreeMap<Span, TypeUse>,
    calls: BTreeMap<Span, Call>,
    function_values: BTreeMap<Span, FunctionValue>,
    fields: BTreeMap<Span, Field>,
    records: BTreeMap<Span, Vec<usize>>,
    constructors: BTreeMap<Span, Constructor>,
    variant_values: BTreeMap<Span, Constructor>,
    propagations: BTreeMap<Span, ir::Propagation>,
    match_arms: BTreeMap<Span, Vec<MatchCandidate>>,
    match_work: BTreeMap<Span, usize>,
    destructures: BTreeMap<Span, Destructure>,
    operands: BTreeMap<Span, (Option<Ty>, Option<Ty>)>,
}

impl Typing {
    pub fn function_value(&self, span: Span) -> Option<&FunctionValue> {
        self.function_values.get(&span)
    }

    pub fn propagation(&self, span: Span) -> ir::Propagation {
        self.propagations[&span]
    }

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
            components: components::Components::default(),
            pending: false,
            constraints: Vec::new(),
            inputs: inputs::Inputs::default(),
            pipe_inputs: BTreeMap::new(),
            pattern_shapes: BTreeMap::new(),
            contextual_cases: std::collections::BTreeSet::new(),
            integer_bindings: BTreeMap::new(),
            numeric_matches: BTreeMap::new(),
            numeric_contexts: Vec::new(),
            input_patterns_pending: false,
            numeric_loop_contexts: BTreeMap::new(),
            loops: BTreeMap::new(),
            constraint_scope: 0,
            deferred_results: Vec::new(),
        };
        for (id, parameter) in program.signatures[function].params.iter().enumerate() {
            let ty = if parameter.mutable && parameter.ty.borrow().is_some() {
                let written = id - usize::from(elaborator.flow.capture_receiver);
                elaborator.open_descriptor(&parameter.ty, syntax.params[written].span, 0)
            } else {
                parameter.ty.clone()
            };
            elaborator.facts.locals.insert(id, ty);
        }
        loop {
            let revision = elaborator.components.revision;
            let numeric_revision = elaborator.numbers.revision;
            elaborator.pending = false;
            elaborator.begin_inputs();
            elaborator.input_patterns_pending = false;
            elaborator.contextual_cases.clear();
            elaborator.constraints.clear();
            elaborator.numeric_matches.clear();
            elaborator.integer_bindings.clear();
            elaborator.numeric_loop_contexts.clear();
            elaborator.block(
                &syntax.body,
                Some(&program.signatures[function].result),
                true,
                true,
            )?;
            if elaborator.components.revision == revision {
                if !elaborator.pending {
                    break;
                }
                if elaborator.numbers.revision == numeric_revision {
                    if elaborator.solve_inputs()? {
                        continue;
                    }
                    if elaborator.default_match_numbers() {
                        continue;
                    }
                    // Structural/default hints fill missing arguments only after
                    // ordinary producers and width-dependent arms settle.
                    if elaborator.solve_hints()? {
                        continue;
                    }
                    if let Some(&span) = elaborator.contextual_cases.first() {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "cannot infer enum for contextual case; qualify the enum or add a type annotation",
                        ));
                    }
                    elaborator.components.finalize()?;
                    unreachable!("pending typing has an unresolved component");
                }
            }
        }
        elaborator.components.finalize()?;
        elaborator.numbers.finalize()?;
        elaborator.validate_declaration_patterns()?;
        elaborator.facts.canonicalize(
            program,
            function,
            &elaborator.numbers,
            &elaborator.components,
        )?;
        Ok((elaborator.facts, elaborator.numbers))
    }

    pub fn uninhabited_sites(&self, program: &CheckedProgram) -> std::collections::BTreeSet<Span> {
        self.types
            .iter()
            .filter_map(|(&span, ty)| (!program.inhabited(ty)).then_some(span))
            .collect()
    }

    pub fn view(&self, span: Span) -> Option<inputs::View> {
        self.views.get(&span).copied()
    }

    pub fn reborrows_at_call(&self, span: Span) -> bool {
        self.call_reborrows.contains(&span)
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
    pub fn optional_call(&self, span: Span) -> Option<&Call> {
        self.calls.get(&span)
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
    pub fn is_constructor(&self, span: Span) -> bool {
        self.constructors.contains_key(&span)
    }

    pub fn variant_value(&self, span: Span) -> Option<&Constructor> {
        self.variant_values.get(&span)
    }

    pub fn constructor(&self, span: Span) -> &Constructor {
        &self.constructors[&span]
    }
    pub fn match_work(&self, span: Span) -> usize {
        self.match_work[&span]
    }
    pub fn match_candidates(&self, span: Span) -> &[MatchCandidate] {
        &self.match_arms[&span]
    }
    pub fn continuation_work(&self, start: Span, end: Span) -> usize {
        self.types
            .range(
                Span {
                    source: start.source,
                    start: start.start,
                    end: 0,
                }..=Span {
                    source: end.source,
                    start: end.end,
                    end: usize::MAX,
                },
            )
            .count()
            + 1
    }

    pub fn destructure(&self, span: Span) -> &Destructure {
        &self.destructures[&span]
    }
    pub fn operands(&self, span: Span) -> &(Option<Ty>, Option<Ty>) {
        &self.operands[&span]
    }

    fn canonicalize(
        &mut self,
        program: &CheckedProgram,
        function: usize,
        numbers: &Numbers,
        components: &components::Components,
    ) -> Result<()> {
        let resolve = |ty: &Ty| numbers.ty(&components.ty(ty));
        let mut pointers = std::mem::take(&mut self.closed_pointers);
        for facts in self.uses.values_mut() {
            pointers.extend(
                facts
                    .application
                    .close(program, function, &resolve, facts.span)?,
            );
        }
        for constructor in self
            .constructors
            .values_mut()
            .chain(self.variant_values.values_mut())
        {
            pointers.extend(constructor.owner.application.close(
                program,
                function,
                &resolve,
                constructor.owner.span,
            )?);
        }
        // Every retained occurrence must receive the same completed interface,
        // not just the annotation's TypeApplication. This happens after numeric
        // and component solving, before any operational admission or call.
        let resolve = |ty: &Ty| super::invocation::replace(&resolve(ty), &pointers);
        for ty in self.types.values_mut().chain(self.locals.values_mut()) {
            *ty = resolve(ty);
        }
        for (span, ty) in &self.types {
            super::function_pointers::validate(program, ty, *span, true)?;
        }
        for facts in self.uses.values_mut() {
            facts.application.replace_pointers(&pointers);
            if let Some(context) = &mut facts.context {
                context.expected = resolve(&context.expected);
            }
        }
        for constructor in self
            .constructors
            .values_mut()
            .chain(self.variant_values.values_mut())
        {
            constructor.owner.application.replace_pointers(&pointers);
            if let Some(context) = &mut constructor.owner.context {
                context.expected = resolve(&context.expected);
            }
            if let Some(ty) = &mut constructor.payload {
                *ty = resolve(ty);
            }
        }
        for value in self.function_values.values_mut() {
            for ty in &mut value.types {
                *ty = resolve(ty);
            }
            if let Some(prefix) = &mut value.prefix {
                *prefix = resolve(prefix);
            }
        }
        for call in self.calls.values_mut() {
            match call {
                Call::Builtin { header, .. } => {
                    header.output = resolve(&header.output);
                    if let Some(receiver) = &mut header.receiver {
                        *receiver = resolve(receiver);
                    }
                    for ty in &mut header.parameters {
                        *ty = resolve(ty);
                    }
                }
                Call::Function { types, prefix, .. } => {
                    for ty in types {
                        *ty = resolve(ty);
                    }
                    if let Some(ty) = prefix {
                        *ty = resolve(ty);
                    }
                }
                Call::Exchange { annotation, .. } => {
                    if let Some(ty) = annotation {
                        *ty = resolve(ty);
                    }
                }
                Call::Constructor
                | Call::Pointer { .. }
                | Call::SharedCallable { .. }
                | Call::Bound { .. }
                | Call::DirectBound { .. } => {}
            }
        }
        for facts in self.destructures.values_mut() {
            facts.head = resolve(&facts.head);
        }
        for pattern in self
            .match_arms
            .values_mut()
            .flatten()
            .map(|candidate| &mut candidate.pattern)
            .chain(
                self.destructures
                    .values_mut()
                    .flat_map(|facts| &mut facts.candidates)
                    .map(|candidate| &mut candidate.pattern),
            )
        {
            for test in &mut pattern.tests {
                test.ty = resolve(&test.ty);
            }
            for record in &mut pattern.nodes {
                record.ty = resolve(&record.ty);
            }
        }
        for (left, right) in self.operands.values_mut() {
            for ty in left.iter_mut().chain(right.iter_mut()) {
                *ty = resolve(ty);
            }
        }
        Ok(())
    }
}

// A receiving context may guide inference without authorizing a borrow.
// Keep that distinction through block, branch, and loop results.
#[derive(Clone, Copy)]
struct InputMode {
    required: bool,
    adapt: bool,
}

impl InputMode {
    const VALUE: Self = Self {
        required: true,
        adapt: false,
    };
    const ADAPT: Self = Self {
        required: true,
        adapt: true,
    };

    fn with_required(self, required: bool) -> Self {
        Self { required, ..self }
    }

    fn when(self, admitted: bool) -> Self {
        self.with_required(self.required && admitted)
    }
}

struct Loop {
    constraint_scope: usize,
    expected: Option<Ty>,
    input: InputMode,
    ty: Option<Ty>,
    pending: bool,
    producers: Vec<Ty>,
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
    components: components::Components,
    pending: bool,
    constraints: Vec<constraints::Constraint>,
    inputs: inputs::Inputs,
    pipe_inputs: BTreeMap<Span, PipeInput>,
    pattern_shapes: BTreeMap<Span, Ty>,
    contextual_cases: std::collections::BTreeSet<Span>,
    integer_bindings: BTreeMap<Span, patterns::IntegerBinding>,
    numeric_matches: BTreeMap<Span, Vec<Ty>>,
    numeric_contexts: Vec<Span>,
    input_patterns_pending: bool,
    numeric_loop_contexts: BTreeMap<Span, std::collections::BTreeSet<Span>>,
    loops: BTreeMap<Span, Loop>,
    constraint_scope: usize,
    deferred_results: Vec<DeferredResults>,
}

#[derive(Clone)]
struct PipeInput {
    source: std::rc::Rc<ast::Expr>,
    scope: usize,
}

impl Elaborator<'_> {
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

    fn prepare_use(&mut self, facts: &TypeUse) -> Result<()> {
        let application = &facts.application;
        if let Some(previous) = self.facts.constructors.get(&facts.span) {
            // A later walk may obtain an applied constructor directly from
            // context. It still instantiates the same source occurrence: retain
            // equations for holes introduced before that context was available.
            let previous = previous.owner.application.ty.clone();
            self.constrain_shape(&previous, &application.ty, facts.span)?;
        }
        let terms = std::iter::once(&application.ty)
            .chain(&application.arguments)
            .chain(
                application
                    .type_requirements
                    .iter()
                    .flat_map(crate::ir::parameters::TypeRequirement::terms),
            )
            .chain(
                application
                    .obligations
                    .pointer_wf
                    .iter()
                    .flat_map(super::invocation::PointerWf::terms),
            )
            .cloned()
            .collect();
        self.components.application(facts.span, terms)?;
        if matches!(application.ty, Ty::TypeVariable(_))
            && let Some(context) = &facts.context
            && !matches!(context.expected, Ty::TypeVariable(_))
        {
            self.constrain_shape(&application.ty, &context.expected, facts.span)?;
        }
        Ok(())
    }

    fn local_type(&mut self, syntax: &ast::TypeExpr) -> Result<Ty> {
        let facts = self.values.local(syntax)?;
        self.prepare_use(&facts)?;
        self.facts.uses.insert(syntax.span, facts);
        self.close_ready_pointers()?;
        Ok(self.resolved(&self.facts.uses[&syntax.span].application.ty))
    }

    // Local interfaces can close as soon as component/numeric selection is
    // complete: all enclosing named input facts and nominal properties already
    // exist. Invocation opening must never consume an elaboration template.
    fn close_ready_pointers(&mut self) -> Result<()> {
        loop {
            let ready = self.facts.uses.iter().find_map(|(&span, facts)| {
                let application = &facts.application;
                (!application.obligations.pointer_wf.is_empty()
                    && std::iter::once(&application.ty)
                        .chain(&application.arguments)
                        .chain(
                            application
                                .type_requirements
                                .iter()
                                .flat_map(crate::ir::parameters::TypeRequirement::terms),
                        )
                        .chain(
                            application
                                .obligations
                                .pointer_wf
                                .iter()
                                .flat_map(super::invocation::PointerWf::terms),
                        )
                        .all(|ty| !self.resolved(ty).has_variables()))
                .then_some(span)
            });
            let Some(span) = ready else {
                return Ok(());
            };
            let mut facts = self
                .facts
                .uses
                .remove(&span)
                .expect("selected type application");
            let replacements = facts.application.close(
                self.values.program,
                self.values.function,
                &|ty| self.resolved(ty),
                span,
            )?;
            self.facts.closed_pointers.extend(replacements);
            self.facts.uses.insert(span, facts);
        }
    }

    fn block(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
        required: bool,
        admitted: bool,
    ) -> Result<Ty> {
        self.block_input(syntax, expected, InputMode::ADAPT.when(required), admitted)
    }

    fn block_input(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
        input: InputMode,
        admitted: bool,
    ) -> Result<Ty> {
        let scope = self.constraint_scope;
        self.constraint_scope += usize::from(!admitted);
        let result = self.block_type(syntax, expected, input);
        self.constraint_scope = scope;
        result
    }

    fn block_type(
        &mut self,
        syntax: &ast::Block,
        expected: Option<&Ty>,
        input: InputMode,
    ) -> Result<Ty> {
        let admitted = true;
        let mut terminated = false;
        for statement in &syntax.statements {
            if terminated && !self.pending {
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
                    let mut ty =
                        self.expr_input(value, annotation.as_ref(), InputMode::VALUE, admitted)?;
                    if self.inhabited(&ty) != Some(false)
                        && let Some(annotation) = &annotation
                    {
                        ty = annotation.clone();
                    }
                    if annotation.is_none() && ty.borrow().is_some() {
                        ty = self.open_descriptor(&ty, statement.span, 0);
                    }
                    self.facts
                        .locals
                        .insert(self.flow.bindings[&statement.span], ty.clone());
                    ty
                }
                ast::StmtKind::Destructure {
                    pattern,
                    annotation,
                    value,
                    otherwise,
                    ..
                } => self.destructure(
                    pattern,
                    annotation.as_ref(),
                    value,
                    otherwise.as_ref(),
                    statement.span,
                    admitted,
                )?,
                ast::StmtKind::Assign {
                    operator: Some(operator),
                    target,
                    value,
                } => {
                    self.compound_assignment(*operator, target, value, statement.span, admitted)?
                }
                ast::StmtKind::Assign {
                    operator: None,
                    target,
                    value,
                } => {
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
                    let context = (self.inhabited(&target) != Some(false)).then_some(&target);
                    let value = self.expr(value, context, true, admitted)?;
                    if self.inhabited(&value) != Some(false) {
                        for constraint in deferred.constraints {
                            self.break_result(constraint)?;
                        }
                    }
                    if self.inhabited(&target) != Some(false) {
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
                    InputMode::ADAPT,
                    admitted,
                )?,
                ast::StmtKind::Break { value, .. } => {
                    let target = self.flow.targets[&statement.span];
                    let control = &self.loops[&target];
                    let expected = control.ty.as_ref().or(control.expected.as_ref()).cloned();
                    let admitted = control.constraint_scope == self.constraint_scope;
                    let input = control
                        .input
                        .with_required(control.input.required || control.ty.is_some());
                    let ty = match value {
                        Some(value) => self.expr_input(
                            value,
                            expected.as_ref(),
                            input.when(admitted),
                            admitted,
                        )?,
                        None => Ty::Unit,
                    };
                    if self.inhabited(&ty) != Some(false) {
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
            terminated = !(self.inhabited(&ty) != Some(false));
        }
        let ty = match &syntax.tail {
            Some(tail) if terminated && !self.pending => {
                return Err(Diagnostic::new(tail.span, "T002", "unreachable expression"));
            }
            Some(tail) => self.expr_input(tail, expected, input, admitted)?,
            None if terminated => Ty::Never,
            None => Ty::Unit,
        };
        let ty = if self.inhabited(&ty) != Some(false) {
            ty
        } else {
            Ty::Never
        };
        if input.required
            && let Some(expected) = expected
        {
            self.constrain(&ty, expected, syntax.span)?;
        }
        self.facts.types.insert(syntax.span, ty.clone());
        Ok(ty)
    }

    fn break_result(&mut self, constraint: BreakConstraint) -> Result<()> {
        let target_scope = self.loops[&constraint.target].constraint_scope;
        if target_scope != self.constraint_scope {
            // A deferred numeric catchall may withhold an escaping loop-result
            // equation even though the arm's own result is Never.
            for &controller in &self.numeric_contexts {
                let contexts = self.numeric_matches.entry(controller).or_default();
                contexts.push(constraint.value.clone());
                self.numeric_loop_contexts
                    .entry(constraint.target)
                    .or_default()
                    .insert(controller);
                self.loops
                    .get_mut(&constraint.target)
                    .expect("target loop")
                    .pending = true;
            }
            let mut scope = self.constraint_scope;
            let mut recipient = None;
            while scope != target_scope {
                let Some(index) = self
                    .deferred_results
                    .iter()
                    .rposition(|deferred| deferred.source_scope == scope)
                else {
                    if self.pending {
                        self.loops
                            .get_mut(&constraint.target)
                            .expect("lexical loop")
                            .pending = true;
                    }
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
        if self.inhabited(&value).is_none() {
            self.pending = true;
            let control = self.loops.get_mut(&target).expect("lexical loop");
            control.pending = true;
            control.producers.push(value);
            return Ok(());
        }
        let control = &self.loops[&target];
        let expected = control.ty.as_ref().or(control.expected.as_ref()).cloned();
        if (control.input.required || control.ty.is_some())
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
        input: InputMode,
        admitted: bool,
    ) -> Result<Ty> {
        self.loops.insert(
            span,
            Loop {
                constraint_scope: self.constraint_scope,
                expected: expected.cloned(),
                input,
                ty: None,
                pending: false,
                producers: Vec::new(),
            },
        );
        let condition_ty = condition
            .map(|syntax| self.expr(syntax, Some(&Ty::Bool), true, admitted))
            .transpose()?;
        let continuing = condition_ty
            .as_ref()
            .is_none_or(|ty| self.inhabited(ty) != Some(false));
        let unknown = condition_ty
            .as_ref()
            .is_some_and(|ty| matches!(ty, Ty::TypeVariable(_)));
        self.block(
            body,
            Some(&Ty::Unit),
            true,
            admitted && continuing && !unknown,
        )?;
        let mut control = self.loops.remove(&span).expect("lexical loop");
        let result = if unknown || control.pending {
            let result = self.deferred(span);
            // Pending exits cannot erase the contextual type supplied by an
            // already-admitted break; later uses must still constrain it.
            if let Some(ty) = &control.ty {
                self.constrain(ty, &result, span)?;
            }
            result
        } else if condition.is_some() && continuing {
            Ty::Unit
        } else {
            control.ty.take().unwrap_or(Ty::Never)
        };
        for producer in control.producers {
            self.result_producer(&result, producer, span);
        }
        // Later breaks and uses may supply the loop type. Retain its result
        // variable too, rather than snapshotting an early break or Never.
        if let Some(controllers) = self.numeric_loop_contexts.remove(&span) {
            for controller in controllers {
                self.numeric_matches.entry(controller).or_default().extend(
                    control
                        .ty
                        .iter()
                        .chain(&control.expected)
                        .chain(std::iter::once(&result))
                        .cloned(),
                );
            }
        }
        Ok(result)
    }

    fn expr(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        required: bool,
        admitted: bool,
    ) -> Result<Ty> {
        self.expr_input(syntax, expected, InputMode::ADAPT.when(required), admitted)
    }

    fn expr_input(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        input: InputMode,
        admitted: bool,
    ) -> Result<Ty> {
        // Resolve the producer under the selected argument's public type
        // context without moving its source identity or its evaluation edge.
        let producer = self.pipe_inputs.get(&syntax.span).cloned();
        // Impossible operands do not constrain enclosing loop results, but a
        // loop written inside them still has its own ordinary result contract.
        // Numeric equations deliberately cross this lexical constraint scope.
        let scope = self.constraint_scope;
        let syntax = if let Some(producer) = &producer {
            self.constraint_scope = producer.scope;
            producer.source.as_ref()
        } else {
            self.constraint_scope += usize::from(!admitted);
            syntax
        };
        let result = self.expression_type(syntax, expected, input);
        self.constraint_scope = scope;
        result
    }

    fn expression_type(
        &mut self,
        syntax: &ast::Expr,
        expected: Option<&Ty>,
        input: InputMode,
    ) -> Result<Ty> {
        let admitted = true;
        let span = syntax.span;
        let expected = expected.map(|ty| self.resolved(ty));
        let expected = expected.as_ref();
        if input.required
            && let Some(expected) = expected
        {
            if input.adapt {
                self.prepare_context_input(span, expected);
            } else {
                self.prepare_value_input(span, expected);
            }
        }
        let input_required = input.required;
        let result_input =
            input.when(!self.shared_input(span) && !matches!(expected, Some(Ty::TypeVariable(_))));
        let ty = match &syntax.kind {
            ast::ExprKind::Pipe { input, stage, slot } => {
                self.pipe_inputs.insert(
                    *slot,
                    PipeInput {
                        source: input.clone(),
                        scope: self.constraint_scope,
                    },
                );
                let result = self.expr_input(stage, expected, result_input, admitted)?;
                self.pipe_inputs.remove(slot);
                let producer = &self.facts.types[&input.span];
                match self.inhabited(producer) {
                    Some(false) => Ty::Never,
                    Some(true) => result,
                    None if self.inhabited(&result) != Some(false) => {
                        self.deferred_result(result, span)
                    }
                    None => result,
                }
            }
            ast::ExprKind::Number(literal) => self.numbers.literal_source(span, literal, false)?,
            ast::ExprKind::Bool(_) => Ty::Bool,
            ast::ExprKind::Unit => Ty::Unit,
            ast::ExprKind::Closure(closure) if !closure.captures.is_empty() => {
                let record = self.flow.environments[&span].record;
                let mut continuing = true;
                let mut unresolved = false;
                let mut arguments = vec![];
                for capture in &closure.captures {
                    let ty = self.expr(&capture.initializer, None, true, admitted && continuing)?;
                    let ty = self.resolved(&ty);
                    continuing &= self.inhabited(&ty) != Some(false);
                    if ty.has_variables() {
                        unresolved = true;
                        continue;
                    }
                    let origin = if capture.by_ref && ty != Ty::Never {
                        match &ty {
                            Ty::Reference {
                                origin, referent, ..
                            } if super::closures::closed_capture_target(
                                self.values.program,
                                referent,
                            ) =>
                            {
                                Some(*origin)
                            }
                            _ => None,
                        }
                    } else {
                        super::closures::snapshot_origin(self.values.program, &ty)
                    };
                    let origin = origin.ok_or_else(|| Diagnostic::new(
                        capture.initializer.span,
                        "T010",
                        if capture.by_ref { "a shared capture currently needs a target without embedded loans or free origin parameters" }
                        else { "capture needs a closed Copy value or one shared descriptor" },
                    ))?;
                    arguments.push(crate::ir::parameters::Argument::Origin(origin));
                }
                if !continuing {
                    Ty::Never
                } else if unresolved {
                    self.deferred(span)
                } else {
                    arguments.reverse();
                    let mut lexical = self.flow.environments[&span].lexical.clone();
                    lexical.extend(arguments);
                    Ty::Record(record, lexical)
                }
            }
            ast::ExprKind::Closure(closure) => {
                self.closure_value(&closure.function, span, expected)?
            }
            ast::ExprKind::Bytes(_) => match expected {
                Some(Ty::ByteView(origin)) => Ty::ByteView(*origin),
                _ => Ty::ByteView(Origin::Static),
            },
            ast::ExprKind::Text(_) => match expected {
                Some(Ty::TextView(origin)) => Ty::TextView(*origin),
                _ => Ty::TextView(Origin::Static),
            },
            ast::ExprKind::Name(name) => {
                if let Some(capture) = self.flow.capture_fields.get(&span) {
                    let Ty::Reference { referent, .. } = &self.facts.locals[&0] else {
                        unreachable!("checked closure receiver");
                    };
                    let ty = self.values.program.field_type(referent, capture.field);
                    if capture.by_ref {
                        match ty {
                            Ty::Reference { referent, .. } => *referent,
                            Ty::Never => Ty::Never,
                            _ => unreachable!("checked shared capture"),
                        }
                    } else {
                        ty
                    }
                } else if let Some(id) = self.flow.local(syntax) {
                    self.facts.locals[&id].clone()
                } else if let Some(constructor) = self.values.constructor(
                    &syntax.path().expect("name path"),
                    span,
                    values::variant_context(expected),
                )? {
                    self.bare_variant(constructor, span, admitted)?
                } else {
                    self.function_value(syntax, expected)?.ok_or_else(|| {
                        Diagnostic::new(span, "N002", format!("unknown value {name}"))
                    })?
                }
            }
            ast::ExprKind::ContextualCase(name) => {
                self.contextual_case(name, None, span, expected, admitted)?
            }
            ast::ExprKind::Move(inner) => self.expr(inner, expected, false, admitted)?,
            ast::ExprKind::Borrow { exclusive, place } => {
                let referent = self.expr(place, None, true, admitted)?;
                if !(self.inhabited(&referent) != Some(false)) {
                    referent
                } else {
                    let unknown = self.inhabited(&referent).is_none();
                    let ty = Ty::Reference {
                        origin: Origin::inferred(self.values.function, span, 0),
                        access: if *exclusive {
                            Access::Exclusive
                        } else {
                            Access::Shared
                        },
                        referent: Box::new(referent),
                    };
                    if unknown {
                        self.deferred_result(ty, span)
                    } else {
                        ty
                    }
                }
            }
            ast::ExprKind::Deref(inner) => {
                let ty = self.expr(inner, None, true, admitted)?;
                if !(self.inhabited(&ty) != Some(false)) {
                    ty
                } else if matches!(ty, Ty::TypeVariable(_)) {
                    self.deferred(span)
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
                self.unary(*operator, inner, expected, span, admitted)?
            }
            ast::ExprKind::Binary(operator, left, right) => {
                self.binary(*operator, left, right, span, admitted)?
            }
            ast::ExprKind::Field(base, name) => {
                self.field(syntax, base, name, expected, admitted)?
            }
            ast::ExprKind::Bracket { base, arguments } => {
                if !self.classify_brackets(syntax)? {
                    self.deferred(span)
                } else if self.facts.indices.contains(&span) {
                    self.index_type(base, arguments, span)?
                } else if self.flow.local(syntax).is_none()
                    && let Some(path) = syntax.path()
                    && let Some(constructor) =
                        self.values
                            .constructor(&path, span, values::variant_context(expected))?
                {
                    self.bare_variant(constructor, span, admitted)?
                } else {
                    self.function_value(syntax, expected)?.ok_or_else(|| {
                        Diagnostic::new(
                            span,
                            "T010",
                            "application needs a resolved function or constructor",
                        )
                    })?
                }
            }
            ast::ExprKind::TypeForm(_) => {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "a type form is not a runtime value",
                ));
            }
            ast::ExprKind::Call {
                callee,
                args,
                labels,
            } => self.call(callee, args, labels, span, expected, admitted)?,
            ast::ExprKind::RepeatArray { value, length } => {
                let count = super::types::array_count(length)?;
                let element = match expected.map(|ty| self.resolved(ty)) {
                    Some(Ty::Array(item, length)) if count == length => Some(*item),
                    Some(Ty::Array(..)) => {
                        return Err(Diagnostic::new(
                            length.span,
                            "T001",
                            "repeated array length does not match its type",
                        ));
                    }
                    _ => None,
                };
                if let Some(ty) = &element {
                    self.prepare_input(value.span, ty);
                }
                let item = self.expr(value, element.as_ref(), true, admitted)?;
                if self.inhabited(&item) == Some(false) {
                    Ty::Never
                } else if matches!(item, Ty::TypeVariable(_)) {
                    self.deferred(span)
                } else if !item.array_scalar() {
                    return Err(Diagnostic::new(
                        value.span,
                        "T010",
                        "fixed arrays currently require a scalar element type",
                    ));
                } else {
                    Ty::Array(Box::new(item), count)
                }
            }
            ast::ExprKind::Array(items) => {
                let mut element = match expected.map(|ty| self.resolved(ty)) {
                    Some(Ty::Array(item, length)) if length == items.len() => Some(*item),
                    Some(Ty::Array(..)) => {
                        return Err(Diagnostic::new(
                            span,
                            "T001",
                            "array literal length does not match its type",
                        ));
                    }
                    _ => None,
                };
                let mut continuing = true;
                let mut pending = false;
                for item in items {
                    if let Some(ty) = &element {
                        self.prepare_input(item.span, ty);
                    }
                    let ty = self.expr(item, element.as_ref(), true, admitted && continuing)?;
                    continuing &= self.inhabited(&ty) != Some(false);
                    if matches!(ty, Ty::TypeVariable(_)) {
                        pending = true;
                    } else if !ty.array_scalar() {
                        return Err(Diagnostic::new(
                            item.span,
                            "T010",
                            "fixed arrays currently require a scalar element type",
                        ));
                    } else if element.is_none() && ty != Ty::Never {
                        element = Some(ty);
                    }
                }
                if !continuing {
                    Ty::Never
                } else if pending {
                    self.deferred(span)
                } else {
                    let element = element.ok_or_else(|| {
                        Diagnostic::new(
                            span,
                            "T001",
                            "empty array literal needs an array type annotation",
                        )
                    })?;
                    Ty::Array(Box::new(element), items.len())
                }
            }
            ast::ExprKind::Tuple(items) => {
                if let Some(Ty::Tuple(types)) = expected
                    && types.len() == items.len()
                {
                    for (item, expected) in items.iter().zip(types) {
                        self.prepare_input(item.span, expected);
                    }
                }
                let mut types = Vec::new();
                let mut continuing = true;
                for (index, item) in items.iter().enumerate() {
                    let context = match expected {
                        Some(Ty::Tuple(types)) if types.len() == items.len() => types.get(index),
                        _ => None,
                    };
                    let ty = self.expr(item, context, true, admitted && continuing)?;
                    continuing &= self.inhabited(&ty) != Some(false);
                    types.push(ty);
                }
                if continuing {
                    Ty::Tuple(types)
                } else {
                    Ty::Never
                }
            }
            ast::ExprKind::Record { path, fields } => {
                self.record(path, fields, span, expected, admitted)?
            }
            ast::ExprKind::Try(inner) => {
                let enclosing = self.values.program.signatures[self.values.function]
                    .result
                    .clone();
                let inner = self.expr(inner, None, false, admitted)?;
                let standard_option = |ty: &Ty| match ty {
                    Ty::Enum(id, _) => {
                        self.values.names.prelude_symbol("Option") == Some(Symbol::Enum(*id))
                    }
                    _ => false,
                };
                let option_destination = standard_option(&enclosing);
                // Outside Option only Result can supply a continuing operand.
                // Keep its shape context for pending producers (e.g. .Err(1)?),
                // without equating errors or inventing an empty error. Inside
                // Option the producer could also be an infallible Result.
                let inner = if let Ty::TypeVariable(variable) = inner
                    && !option_destination
                    && !self.components.awaits_projection(&inner)
                    && !(self.components.provisional_result(variable)
                        && self
                            .components
                            .producer_shapes(variable)
                            .iter()
                            .any(|ty| standard_option(&self.resolved(ty))))
                {
                    let shape = Ty::Result(
                        Box::new(self.components.variable(TypeVariable::Result(span, false))),
                        Box::new(self.components.variable(TypeVariable::Result(span, true))),
                    );
                    self.constrain_shape(&inner, &shape, span)?;
                    self.resolved(&inner)
                } else {
                    inner
                };
                let plan = match &inner {
                    Ty::Result(..) => Some(ir::Propagation {
                        success: ir::Tag::Ok,
                        residual: ir::Tag::Err,
                    }),
                    Ty::Enum(id, _) if standard_option(&inner) => {
                        let named = |name| ir::Tag::Variant {
                            id: *id,
                            variant: self.values.program.enums[*id]
                                .variants
                                .iter()
                                .position(|(variant, _)| variant == name)
                                .expect("standard Option variant"),
                        };
                        Some(ir::Propagation {
                            success: named("Some"),
                            residual: named("None"),
                        })
                    }
                    _ => None,
                };
                if let Some(plan) = plan {
                    self.facts.propagations.insert(span, plan);
                    let success = self
                        .values
                        .program
                        .payload_type(&inner, plan.success)
                        .expect("success payload");
                    if let Some(expected) = expected {
                        self.defer_hint(success.clone(), expected.clone(), span);
                    }
                    if self.inhabited(&inner) == Some(false) {
                        inner
                    } else {
                        if let Ty::Result(_, error) = &inner {
                            let error_inhabited = self.inhabited(error);
                            if let Ty::Result(_, target) = enclosing {
                                match error_inhabited {
                                    Some(true) => self.constrain(error, &target, span)?,
                                    Some(false) => {}
                                    // Ordinary equations may still prove this error
                                    // empty. Only use the destination as a later hint.
                                    None => self.defer_hint(*error.clone(), *target, span),
                                }
                            } else if error_inhabited == Some(true) {
                                return Err(Diagnostic::new(
                                    span,
                                    "T001",
                                    "? requires an enclosing Result with the same error type",
                                ));
                            }
                        } else if !option_destination {
                            return Err(Diagnostic::new(
                                span,
                                "T001",
                                "? on Option requires an enclosing Option",
                            ));
                        }
                        success
                    }
                } else if self.inhabited(&inner) == Some(false) {
                    inner
                } else if matches!(inner, Ty::TypeVariable(_)) {
                    self.deferred(span)
                } else {
                    return Err(Diagnostic::new(
                        span,
                        "T001",
                        "? requires a Result or standard Option value",
                    ));
                }
            }
            ast::ExprKind::If {
                condition,
                then_block,
                else_block,
            } => {
                let condition = self.expr(condition, Some(&Ty::Bool), true, admitted)?;
                let continuing = self.inhabited(&condition) != Some(false);
                let unknown = matches!(condition, Ty::TypeVariable(_));
                let branch_expected = if unknown { None } else { expected };
                let then_ty = self.block_input(
                    then_block,
                    branch_expected,
                    result_input.when(continuing && !unknown),
                    admitted && continuing && !unknown,
                )?;
                let second = if unknown {
                    None
                } else {
                    expected
                        .or_else(|| (self.inhabited(&then_ty) == Some(true)).then_some(&then_ty))
                };
                let else_ty = match else_block {
                    Some(body) => self.block_input(
                        body,
                        second,
                        result_input.when(continuing && !unknown),
                        admitted && continuing && !unknown,
                    )?,
                    None => Ty::Unit,
                };
                if unknown {
                    self.deferred(span)
                } else if continuing {
                    self.joined(&then_ty, &else_ty, span)?
                } else {
                    Ty::Never
                }
            }
            ast::ExprKind::Match { .. } => {
                self.matching(syntax, expected, result_input, admitted)?
            }
            ast::ExprKind::Loop { body, .. } => {
                self.loop_type(span, None, body, expected, result_input, admitted)?
            }
            ast::ExprKind::For(body) | ast::ExprKind::Block(body) => {
                self.block_input(body, expected, result_input, admitted)?
            }
        };
        let ty = self.resolved(&ty);
        let output = TypeVariable::Expression(span);
        if self.components.has(output) {
            let deferred = self.components.ty(&Ty::TypeVariable(output));
            if !(self.inhabited(&ty) != Some(false)) && matches!(deferred, Ty::TypeVariable(_)) {
                self.constrain_shape(&ty, &deferred, span)?;
            } else {
                self.constrain(&ty, &deferred, span)?;
            }
        }
        let raw = ty.clone();
        let adjusted = TypeVariable::Input(span);
        if input_required
            && let Some(expected) = expected
            && self.components.has(adjusted)
            && self.inhabited(&ty).is_some()
        {
            let output = if self.inhabited(&ty) == Some(false) {
                &ty
            } else {
                expected
            };
            let deferred = self.components.ty(&Ty::TypeVariable(adjusted));
            if self.inhabited(&ty) == Some(false) && matches!(deferred, Ty::TypeVariable(_)) {
                self.constrain_shape(output, &deferred, span)?;
            } else {
                self.constrain(output, &deferred, span)?;
            }
        }
        let ty = if input_required
            && self.inhabited(&ty) != Some(false)
            && let Some(expected) = expected
        {
            self.input_equation(&ty, expected, span)?;
            if self.inhabited(&ty).is_none() {
                self.pending = true;
                let result = self.components.variable(adjusted);
                self.result_producer(&result, expected.clone(), span);
                result
            } else {
                expected.clone()
            }
        } else {
            ty
        };
        self.facts.types.insert(
            span,
            if input_required && expected.is_some() {
                raw
            } else {
                ty.clone()
            },
        );
        self.facts.local_places.remove(&span);
        // Liveness observes the raw producer's storage, before any input view.
        if let Some(place) = self.direct_local_place(syntax) {
            self.facts.local_places.insert(span, place);
        }
        Ok(ty)
    }
}
