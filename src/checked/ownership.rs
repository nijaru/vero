//! Build ownership events from checked operations, then solve liveness and readiness
//! on the same control-flow graph. The graph never consults syntax or source text.

use super::*;
use crate::diag::{Diagnostic, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

mod regions;
mod scope;

type Node = usize;
type Path = Vec<Part>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Local(LocalId),
    Expr(ExprId),
}

use LoanProjection as Part;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Footprint {
    root: LocalId,
    path: Path,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Loan {
    id: LoanId,
    backing: Footprint,
    exclusive: bool,
    // Arena owners share a reclamation loan, not access to each other's payload.
    lifetime_only: bool,
    span: (FileId, u32, u32),
    parents: BTreeSet<LoanId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum LoanId {
    Argument(ExprId),
    Parameter(usize),
    Split(ExprId, bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum BackingOrigin {
    Known(Origin),
    Projection(LocalId),
    Temporary(FileId, u32, u32),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Dependency {
    origin: BackingOrigin,
    loan: Option<Loan>,
    component: Path,
    role: DependencyRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DependencyRole {
    Provenance,
    CallAccess,
    PatternSource,
    Alias,
    Admission(scope::Admission),
}

type Dependencies = BTreeSet<Dependency>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    values: BTreeMap<Slot, Dependencies>,
    moved: BTreeMap<Footprint, Span>,
    tasks: BTreeSet<scope::DrainLoan>,
}

#[derive(Clone, Debug)]
enum Event {
    Nop,
    Value {
        out: Slot,
        /// Destination components paired with a source and its projection.
        inputs: Vec<(Path, Slot, Path)>,
        fixed: Dependencies,
    },
    Access {
        out: Slot,
        access: Access,
        whole_receiver: bool,
    },
    AccessSet {
        out: Slot,
        accesses: Vec<Access>,
    },
    Assign {
        place: Footprint,
        value: Slot,
        span: Span,
        requires_live: bool,
        alias: bool,
    },
    BindProjection {
        local: LocalId,
        receiver: Slot,
    },
    EndProjection(LocalId),
    EndLocal(LocalId),
    Environment {
        out: Slot,
        captures: Vec<(Slot, Acquisition, Span)>,
        task: bool,
    },
    Spawn(scope::Spawn),
    JoinTask {
        out: Slot,
        handle: Slot,
    },
    DrainScope(LocalId),
    Refine {
        source: Slot,
        place: Option<Footprint>,
        tag: VariantId,
        matches: bool,
    },
    BindAlias {
        local: LocalId,
        source: Slot,
        from: Path,
    },
    CallResult {
        out: Slot,
        sources: Vec<(Slot, Path)>,
        carriers: Vec<Path>,
    },
    ReadIndex {
        source: Slot,
        span: Span,
    },
    Split {
        out: Slot,
        source: Slot,
        id: ExprId,
    },
    MutateArg {
        place: Footprint,
        carriers: Vec<Path>,
        /// Receiver/capture projections that may supply writeback backing.
        /// Empty means the whole argument.
        sources: Vec<Path>,
    },
    Exit {
        payload: Option<Slot>,
        span: Span,
    },
    Use(Vec<Slot>),
}

#[derive(Clone, Debug)]
struct Access {
    place: Footprint,
    acquisition: Acquisition,
    span: Span,
    carry: bool,
    descriptor: bool,
    lifetime_only: bool,
    loan: bool,
}

#[derive(Debug)]
struct Instruction {
    event: Event,
    next: Vec<Node>,
}

#[derive(Clone)]
enum Cleanup {
    Local(LocalId),
    Defer(DeferId, Box<CheckedExpr>),
    Argument(ExprId),
    Projection(LocalId, Vec<Slot>),
    GuardInput(ExprId),
    DrainScope(LocalId),
    EndCancelContext(ExprId),
}

struct LoopTargets {
    scope: usize,
    head: Node,
    end: Node,
    output: Slot,
}

struct Builder<'a> {
    program: &'a CheckedProgram,
    generics: &'a GenericParams,
    graph: Vec<Instruction>,
    current: Option<Node>,
    cleanup: Vec<Vec<Cleanup>>,
    full_expressions: Vec<usize>,
    loops: BTreeMap<LoopId, LoopTargets>,
    exprs: BTreeMap<ExprId, InspectedExpr>,
    defers: BTreeMap<DeferId, CheckedExpr>,
    places: BTreeMap<ExprId, Footprint>,
    locals: &'a [CheckedLocal],
    capture_bindings: &'a BTreeMap<CapturePlace, LocalId>,
    task_inputs: Option<scope::TaskInputs>,
}

pub(super) use scope::TaskInputs;

#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    program: &mut CheckedProgram,
    generics: &GenericParams,
    params: &[CheckedParam],
    locals: &[CheckedLocal],
    from: &[usize],
    block: &mut CheckedBlock,
    exit: Exit,
    capture_bindings: &BTreeMap<CapturePlace, LocalId>,
    once_captures: &[LocalId],
    task_inputs: Option<TaskInputs>,
) -> Result<BTreeSet<usize>> {
    let mut builder = Builder::new(
        program,
        generics,
        locals,
        params,
        capture_bindings,
        once_captures,
    );
    builder.task_inputs = task_inputs;
    let entry = builder.label();
    builder.current = Some(entry);
    builder.block(block, None, Some(exit));
    regions::check_grants(program, params, &builder.graph)?;
    let liveness = liveness(&builder.graph);
    let mut initial = State::default();
    for (index, param) in params.iter().enumerate() {
        let dependencies = input_paths(program, generics, &param.ty)
            .into_iter()
            .map(|component| {
                let mut backing = component.clone();
                backing.push(Part::Referent);
                Dependency {
                    origin: BackingOrigin::Known(Origin::Param(index)),
                    loan: Some(Loan {
                        id: LoanId::Parameter(index),
                        backing: Footprint {
                            root: param.local,
                            path: backing,
                        },
                        exclusive: false,
                        lifetime_only: matches!(param.ty, Type::ArenaVal(_)),
                        span: span_key(param.span),
                        parents: BTreeSet::new(),
                    }),
                    component,
                    role: DependencyRole::Provenance,
                }
            })
            .collect();
        initial
            .values
            .insert(Slot::Local(param.local), dependencies);
    }
    let analyzer = Analyzer {
        program,
        generics,
        graph: &builder.graph,
        live: &liveness,
        params,
        locals,
        from,
        task_inputs: builder.task_inputs.as_ref(),
    };
    let states = analyzer.solve(entry, initial)?;
    let mut partial_initializations = BTreeSet::new();
    let mut returned = BTreeSet::new();
    for (node, state) in states.iter().enumerate() {
        let Some(state) = state else { continue };
        let event = &builder.graph[node].event;
        if let Event::Exit {
            payload: Some(payload),
            ..
        } = event
        {
            returned.extend(
                state
                    .values
                    .get(payload)
                    .into_iter()
                    .flatten()
                    .filter_map(|dep| match dep.origin {
                        BackingOrigin::Known(Origin::Param(index))
                            if dep.role == DependencyRole::Provenance =>
                        {
                            Some(index)
                        }
                        _ => None,
                    }),
            );
        }
        if let Event::Assign {
            place,
            value: Slot::Expr(id),
            ..
        } = event
            && !place.path.is_empty()
            && state.moved.keys().any(|moved| moved.root == place.root)
        {
            partial_initializations.insert(*id);
        }
        if let Some(Slot::Expr(id)) = event.definition()
            && let Some(expr) = builder.exprs.get_mut(&id)
        {
            let mut after = state.clone();
            analyzer.apply(node, &mut after, false)?;
            if let Some(deps) = after.values.get(&Slot::Expr(id)) {
                let mut loans: BTreeSet<_> = expr.loans.drain(..).collect();
                loans.extend(deps.iter().filter_map(|dep| {
                    let loan = dep.loan.as_ref()?;
                    Some(CheckedLoan {
                        root: loan.backing.root,
                        path: loan.backing.path.clone(),
                        exclusive: loan.exclusive,
                    })
                }));
                expr.loans.extend(loans);
            }
            if !expr.ty.may_carry_view(program, generics)
                && !matches!(
                    expr.acquisition,
                    Some(Acquisition::Span | Acquisition::MutSpan)
                )
            {
                continue;
            }
            expr.origins.extend(
                after
                    .values
                    .get(&Slot::Expr(id))
                    .into_iter()
                    .flatten()
                    .filter_map(|value| match value.origin {
                        BackingOrigin::Known(origin)
                            if value.role == DependencyRole::Provenance =>
                        {
                            Some(origin)
                        }
                        _ => None,
                    }),
            );
        }
    }
    let exprs = builder.exprs;
    annotate_block(block, &exprs, &builder.defers);
    program
        .partial_initializations
        .extend(partial_initializations);
    program.inspected_exprs.extend(exprs.into_values());
    Ok(returned)
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct CapturePlace {
    pub root: LocalId,
    pub fields: Vec<usize>,
}

// Profile resolved operations, including implicit argument accesses and defer bodies.
// The closure's ordinary ownership check then treats these as distinct input places.
pub(super) fn captures(
    program: &CheckedProgram,
    generics: &GenericParams,
    locals: &[CheckedLocal],
    block: &CheckedBlock,
    is_outer: impl Fn(LocalId) -> bool,
) -> BTreeMap<CapturePlace, regions::CaptureProfile> {
    let no_bindings = BTreeMap::new();
    let mut builder = Builder::new(program, generics, locals, &[], &no_bindings, &[]);
    builder.block(&mut block.clone(), None, Some(Exit::Return));
    regions::capture_profile(builder.graph, is_outer)
}

impl<'a> Builder<'a> {
    fn new(
        program: &'a CheckedProgram,
        generics: &'a GenericParams,
        locals: &'a [CheckedLocal],
        params: &[CheckedParam],
        capture_bindings: &'a BTreeMap<CapturePlace, LocalId>,
        once_captures: &[LocalId],
    ) -> Self {
        Self {
            program,
            generics,
            locals,
            capture_bindings,
            graph: Vec::new(),
            current: None,
            cleanup: vec![
                params
                    .iter()
                    .filter(|p| p.intent == ParamIntent::Take || once_captures.contains(&p.local))
                    .map(|p| Cleanup::Local(p.local))
                    .collect(),
            ],
            full_expressions: Vec::new(),
            loops: BTreeMap::new(),
            exprs: BTreeMap::new(),
            defers: BTreeMap::new(),
            places: BTreeMap::new(),
            task_inputs: None,
        }
    }

    fn node(&mut self, event: Event) -> Node {
        let id = self.graph.len();
        self.graph.push(Instruction {
            event,
            next: Vec::new(),
        });
        id
    }

    fn label(&mut self) -> Node {
        self.node(Event::Nop)
    }

    fn emit(&mut self, event: Event) {
        let id = self.node(event);
        if let Some(prior) = self.current {
            self.graph[prior].next.push(id);
        }
        self.current = Some(id);
    }

    fn jump(&mut self, target: Node) {
        if let Some(prior) = self.current.take() {
            self.graph[prior].next.push(target);
        }
    }

    fn fork(&mut self, a: Node, b: Node) {
        if let Some(prior) = self.current.take() {
            self.graph[prior].next.extend([a, b]);
        }
    }

    fn current_scope(&mut self) -> &mut Vec<Cleanup> {
        self.cleanup.last_mut().unwrap()
    }

    fn inspect(&mut self, expr: &CheckedExpr, acquisition: Option<Acquisition>) {
        let (call, arguments) = match &expr.kind {
            CheckedExprKind::Call(target, args) => (
                Some(target.clone()),
                args.iter().map(|a| a.acquisition).collect(),
            ),
            CheckedExprKind::WithProjection {
                accessor,
                type_args,
                args,
                ..
            } => (
                Some(CallTarget::Function(*accessor, type_args.clone())),
                args.iter().map(|a| a.acquisition).collect(),
            ),
            _ => (None, Vec::new()),
        };
        self.exprs.entry(expr.id).or_insert_with(|| InspectedExpr {
            span: expr.span,
            ty: expr.ty.clone(),
            origins: OriginSet::new(),
            loans: Vec::new(),
            acquisition,
            call,
            arguments,
            captures: match &expr.kind {
                CheckedExprKind::Closure(captures) => captures
                    .iter()
                    .map(|c| InspectedCapture {
                        name: c.name.clone(),
                        root: c.value.place().expect("capture place").root,
                        path: c
                            .value
                            .place()
                            .expect("capture place")
                            .projections
                            .iter()
                            .map(|p| match p {
                                Projection::Field(i) => Part::Field(*i),
                                Projection::BoxPayload
                                | Projection::Column(..)
                                | Projection::Index(_) => {
                                    unreachable!("capture paths are field prefixes")
                                }
                            })
                            .collect(),
                        intent: c.intent,
                        formation: c.formation,
                        accesses: c.accesses.clone(),
                    })
                    .collect(),
                _ => Vec::new(),
            },
        });
    }

    fn set(&mut self, out: Slot, inputs: Vec<(Path, Slot, Path)>) {
        self.emit(Event::Value {
            out,
            inputs,
            fixed: Dependencies::new(),
        });
    }

    fn project(&mut self, out: Slot, source: Slot, from: Path) {
        self.set(out, vec![(vec![], source, from)]);
    }

    fn block(&mut self, block: &mut CheckedBlock, out: Option<Slot>, root: Option<Exit>) {
        self.block_in(block, out, root, Vec::new());
    }

    fn block_in(
        &mut self,
        block: &mut CheckedBlock,
        out: Option<Slot>,
        root: Option<Exit>,
        entries: Vec<Cleanup>,
    ) {
        self.cleanup.push(entries);
        for stmt in &mut block.statements {
            match stmt {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise,
                } => {
                    self.full_expression(|this| this.expr(value));
                    let source = Slot::Expr(value.id);
                    if let Some(otherwise) = otherwise {
                        let success = self.label();
                        let failure = self.label();
                        self.test_pattern(pattern, value, success, failure);
                        self.current = Some(failure);
                        self.block(otherwise, None, None);
                        self.current = Some(success);
                    }
                    self.bind(pattern, source, Vec::new());
                }
                CheckedStmt::Assign { place, op, value } => self.full_expression(|this| {
                    this.expr(value);
                    this.cleanup.push(vec![Cleanup::Argument(value.id)]);
                    let footprint = this.place(place);
                    this.cleanup.pop();
                    if place.ty.may_carry_view(this.program, this.generics)
                        && may_need_drop(this.program, this.generics, &place.ty)
                    {
                        // Overwrite observes the old owner's dependencies during destruction.
                        this.emit(Event::Use(vec![
                            Slot::Local(footprint.root),
                            Slot::Expr(value.id),
                        ]));
                    }
                    this.emit(Event::Assign {
                        place: footprint,
                        value: Slot::Expr(value.id),
                        span: place.span,
                        requires_live: op.is_some() || this.projects_arena_payload(place),
                        alias: this.locals[place.root.0].borrowed,
                    });
                }),
                CheckedStmt::Defer(id, expr) => self
                    .current_scope()
                    .push(Cleanup::Defer(*id, Box::new(expr.clone()))),
                CheckedStmt::Yield(expr)
                | CheckedStmt::YieldIfPresent(expr)
                | CheckedStmt::Expression(expr) => self.full_expression(|this| {
                    this.expr(expr);
                    this.emit(Event::Use(vec![Slot::Expr(expr.id)]));
                }),
            }
        }
        let tail = block.tail.as_mut().map(|expr| {
            self.full_expression(|this| this.expr(expr));
            Slot::Expr(expr.id)
        });
        let result_span = block.tail.as_ref().map_or(block.span, |expr| expr.span);
        if let (Some(out), Some(tail)) = (out, tail) {
            self.project(out, tail, Vec::new());
        } else if let Some(out) = out {
            self.set(out, vec![]);
        }
        if root.is_some() {
            block.exit = root;
            self.emit(Event::Exit {
                payload: tail,
                span: result_span,
            });
        }
        block.cleanup = self.run_cleanup(
            if root.is_some() {
                0
            } else {
                self.cleanup.len() - 1
            },
            tail.is_some(),
        );
        if let Some(protected) = out.or(tail) {
            self.emit(Event::Use(vec![protected]));
        }
        self.cleanup.pop();
    }

    fn run_cleanup(&mut self, depth: usize, protect: bool) -> Vec<CleanupStep> {
        let entries = self.cleanup[depth..]
            .iter()
            .rev()
            .flat_map(|scope| scope.iter().rev())
            .cloned()
            .collect::<Vec<_>>();
        let mut plan = Vec::new();
        if protect {
            plan.push(CleanupStep::ProtectOutgoing);
        }
        for entry in entries {
            match entry {
                Cleanup::Local(id) => {
                    let local = &self.locals[id.0];
                    if !local.borrowed && !local.ty.is_copy_in(self.program, self.generics) {
                        if local.ty.may_carry_view(self.program, self.generics)
                            && may_need_drop(self.program, self.generics, &local.ty)
                        {
                            self.emit(Event::Use(vec![Slot::Local(id)]));
                        }
                        plan.push(CleanupStep::DropInitialized(id));
                    }
                    self.emit(Event::EndLocal(id));
                }
                Cleanup::Defer(id, mut expr) => {
                    self.full_expression(|this| {
                        this.expr(&mut expr);
                        this.emit(Event::Use(vec![Slot::Expr(expr.id)]));
                    });
                    self.defers.insert(id, *expr);
                    plan.push(CleanupStep::RunDefer(id));
                }
                Cleanup::Argument(id) => {
                    self.emit(Event::Use(vec![Slot::Expr(id)]));
                    plan.push(CleanupStep::ReleaseArgument(id));
                }
                Cleanup::GuardInput(id) => {
                    self.emit(Event::Use(vec![Slot::Expr(id)]));
                    plan.push(CleanupStep::ReleaseGuardInput(id));
                }
                Cleanup::DrainScope(local) => {
                    self.emit(Event::DrainScope(local));
                    self.emit(Event::EndLocal(local));
                    plan.push(CleanupStep::DrainScope(local));
                }
                Cleanup::EndCancelContext(id) => plan.push(CleanupStep::EndCancelContext(id)),
                Cleanup::Projection(local, arguments) => {
                    self.emit(Event::EndProjection(local));
                    self.emit(Event::Use(arguments));
                    plan.push(CleanupStep::ResumeAccessor(local));
                }
            }
        }
        plan
    }

    fn bind(&mut self, pattern: &CheckedPattern, source: Slot, mut from: Path) {
        match &pattern.kind {
            CheckedPatternKind::Bind(id) => {
                if self.locals[id.0].borrowed {
                    self.emit(Event::BindAlias {
                        local: *id,
                        source,
                        from,
                    });
                } else if pattern.ty.may_carry_view(self.program, self.generics) {
                    self.project(Slot::Local(*id), source, from);
                } else {
                    self.emit(Event::Use(vec![source]));
                    self.set(Slot::Local(*id), vec![]);
                }
                self.current_scope().push(Cleanup::Local(*id));
            }
            CheckedPatternKind::Tuple(parts) => {
                for (index, part) in parts.iter().enumerate() {
                    let mut projection = from.clone();
                    projection.push(Part::Field(index));
                    self.bind(part, source, projection);
                }
            }
            CheckedPatternKind::Record(_, parts) | CheckedPatternKind::Variant(_, parts) => {
                if let CheckedPatternKind::Variant(tag, _) = pattern.kind {
                    from.push(Part::Variant(tag));
                }
                for (index, part) in parts {
                    let mut projection = from.clone();
                    projection.push(Part::Field(*index));
                    self.bind(part, source, projection);
                }
            }
            _ => {}
        }
    }

    fn place(&mut self, place: &mut CheckedPlace) -> Footprint {
        if let Some((capture, local)) = self.capture_bindings.iter().find(|(capture, _)| {
            capture.root == place.root
                && capture.fields.len() <= place.projections.len()
                && capture.fields.iter().zip(&place.projections).all(|(field, projection)| matches!(projection, Projection::Field(index) if index == field))
        }) {
            place.root = *local;
            place.projections.drain(..capture.fields.len());
        }
        Footprint {
            root: place.root,
            path: place.projections.iter_mut().map(|p| self.part(p)).collect(),
        }
    }

    fn part(&mut self, projection: &mut Projection) -> Part {
        match projection {
            Projection::BoxPayload => Part::BoxPayload,
            Projection::Field(field) => Part::Field(*field),
            Projection::Column(field, _) => Part::Column(*field),
            Projection::Index(index) => {
                self.expr(index);
                let n = match &index.kind {
                    CheckedExprKind::Literal(Constant::Integer(n)) => Some(*n),
                    CheckedExprKind::Const(id) => match self.program.consts[id.0].value {
                        Constant::Integer(n) => Some(n),
                        _ => None,
                    },
                    _ => None,
                };
                Part::Index(n)
            }
        }
    }

    fn refine(&mut self, value: &CheckedExpr, tag: VariantId, matches: bool) {
        let place = self
            .places
            .get(&value.id)
            .filter(|p| {
                value.acquisition != Some(Acquisition::Move) && !p.path.contains(&Part::Index(None))
            })
            .cloned();
        self.emit(Event::Refine {
            source: Slot::Expr(value.id),
            place,
            tag,
            matches,
        });
    }

    fn test_pattern(&mut self, pattern: &CheckedPattern, value: &CheckedExpr, yes: Node, no: Node) {
        let CheckedPatternKind::Variant(tag, fields) = &pattern.kind else {
            self.fork(yes, no);
            return;
        };
        let hit = self.label();
        let miss = self.label();
        self.fork(hit, miss);
        self.current = Some(hit);
        self.refine(value, *tag, true);
        self.jump(yes);
        self.current = Some(miss);
        if fields.iter().all(|(_, field)| always_matches(field)) {
            self.refine(value, *tag, false);
        }
        self.jump(no);
    }

    fn condition(&mut self, condition: &mut CheckedCondition, yes: Node, no: Node) {
        let value = match condition {
            CheckedCondition::Value(expr) | CheckedCondition::Let(_, expr) => expr,
        };
        self.full_expression(|this| {
            this.expr(value);
            this.emit(Event::Use(vec![Slot::Expr(value.id)]));
        });
        match condition {
            CheckedCondition::Value(_) => self.fork(yes, no),
            CheckedCondition::Let(pattern, expr) => self.test_pattern(pattern, expr, yes, no),
        }
        self.current = Some(yes);
        if let CheckedCondition::Let(pattern, expr) = condition {
            self.bind(pattern, Slot::Expr(expr.id), Vec::new());
        }
    }

    fn enter_arm(
        &mut self,
        arm: &mut CheckedArm,
        source: Slot,
        prefix: Path,
        next: Node,
        out: Slot,
    ) -> Vec<CleanupStep> {
        self.cleanup.push(Vec::new());
        self.bind(&arm.pattern, source, prefix);
        if let Some(guard) = &mut arm.guard {
            let Slot::Expr(input) = source else {
                unreachable!("match scrutinee")
            };
            self.current_scope().push(Cleanup::GuardInput(input));
            self.full_expression(|this| this.expr(guard));
            self.current_scope().pop();
            self.emit(Event::Use(vec![Slot::Expr(guard.id)]));
            let yes = self.label();
            let no = self.label();
            self.fork(yes, no);
            self.current = Some(no);
            self.run_cleanup(self.cleanup.len() - 1, false);
            self.jump(next);
            self.current = Some(yes);
        }
        self.full_expression(|this| this.expr(&mut arm.body));
        self.project(out, Slot::Expr(arm.body.id), Vec::new());
        let cleanup = self.run_cleanup(self.cleanup.len() - 1, true);
        self.cleanup.pop();
        cleanup
    }

    fn acquire(&mut self, expr: &mut CheckedExpr, acquisition: Acquisition, carry_backing: bool) {
        self.acquire_with(expr, acquisition, carry_backing, &[], false);
    }

    fn acquire_with(
        &mut self,
        expr: &mut CheckedExpr,
        acquisition: Acquisition,
        carry_backing: bool,
        requested: &[CaptureAccess],
        whole_receiver: bool,
    ) {
        let column = match &expr.kind {
            CheckedExprKind::Place(place) => place.projections.last(),
            CheckedExprKind::Project(_, projection) => Some(projection),
            _ => None,
        };
        // Passing a column descriptor by value transfers the reborrow, not
        // a part of the table owner. Form the reborrow even for value bindings.
        let column = match column {
            Some(Projection::Column(_, ty)) => Some(matches!(ty, Type::MutSpan(_))),
            _ => None,
        };
        let acquisition = if let Some(mutable) = column {
            if mutable && acquisition != Acquisition::Read {
                Acquisition::MutSpan
            } else {
                Acquisition::Span
            }
        } else {
            acquisition
        };
        let carry_backing = carry_backing || column.is_some();
        self.inspect(expr, Some(acquisition));
        if matches!(
            expr.kind,
            CheckedExprKind::Place(_) | CheckedExprKind::Project(..)
        ) {
            expr.acquisition = Some(acquisition);
        }
        if let CheckedExprKind::Place(place) = &mut expr.kind {
            let footprint = self.place(place);
            self.places.insert(expr.id, footprint.clone());
            let access = Access {
                place: footprint,
                acquisition,
                span: expr.span,
                carry: expr.ty.may_carry_view(self.program, self.generics) || carry_backing,
                descriptor: matches!(
                    expr.ty,
                    Type::Table(TableKind::Shared | TableKind::Exclusive, _)
                ) || (column.is_none()
                    && matches!(
                        expr.ty,
                        Type::Span(_)
                            | Type::MutSpan(_)
                            | Type::Str
                            | Type::Pool(PoolKind::PoolView, _)
                    )),
                // Locking lends a guard tied to the owner's lifetime, not
                // a loan of the protected payload through the mutex handle.
                lifetime_only: matches!(
                    expr.ty,
                    Type::Arena | Type::Scope | Type::Sync(SyncKind::Mutex, _)
                ) && acquisition == Acquisition::Read,
                loan: carry_backing
                    || matches!(acquisition, Acquisition::Mut | Acquisition::MutSpan),
            };
            let out = Slot::Expr(expr.id);
            self.emit(if requested.is_empty() {
                Event::Access {
                    out,
                    access,
                    whole_receiver,
                }
            } else {
                regions::access_set(out, access, requested)
            });
        } else if carry_backing && matches!(expr.kind, CheckedExprKind::Project(_, _)) {
            let id = expr.id;
            let span = expr.span;
            let out = Slot::Expr(id);
            self.inspect(expr, expr.acquisition);
            if let CheckedExprKind::Project(source, projection) = &mut expr.kind {
                self.acquire(source, Acquisition::Read, true);
                let part = self.part(projection);
                if matches!(part, Part::Index(_)) {
                    self.emit(Event::ReadIndex {
                        source: Slot::Expr(source.id),
                        span,
                    });
                }
                self.set(out, vec![(vec![], Slot::Expr(source.id), vec![part])]);
            }
        } else {
            self.expr(expr);
            if matches!(
                acquisition,
                Acquisition::Read | Acquisition::Mut | Acquisition::Span | Acquisition::MutSpan
            ) {
                self.extend_temporary(expr);
            }
            if carry_backing
                && !matches!(expr.ty, Type::Closure(_))
                && (!expr.ty.may_carry_view(self.program, self.generics)
                    || may_own_backing(self.program, self.generics, &expr.ty))
            {
                let (file, start, end) = span_key(expr.span);
                let inputs = if expr.ty.may_carry_view(self.program, self.generics) {
                    vec![(vec![], Slot::Expr(expr.id), vec![])]
                } else {
                    vec![]
                };
                self.emit(Event::Value {
                    out: Slot::Expr(expr.id),
                    inputs,
                    fixed: [Dependency {
                        origin: BackingOrigin::Temporary(file, start, end),
                        loan: None,
                        component: vec![],
                        role: DependencyRole::Provenance,
                    }]
                    .into(),
                });
            }
        }
    }

    fn expr(&mut self, expr: &mut CheckedExpr) {
        use CheckedExprKind::*;
        let id = expr.id;
        let span = expr.span;
        let out = Slot::Expr(id);
        if !matches!(expr.kind, Place(_)) {
            self.inspect(expr, expr.acquisition);
        }
        let carries = expr.ty.may_carry_view(self.program, self.generics);
        match &mut expr.kind {
            Place(_) => {
                let acquisition = expr.acquisition.unwrap_or(Acquisition::Read);
                self.acquire(expr, acquisition, acquisition == Acquisition::MatchRead);
            }
            FunctionAddress(..) => self.set(out, vec![]),
            Closure(captures) => self.prepare_environment(out, captures, false),
            Scope {
                registrar,
                deadline,
                body,
            } => self.scope_block(id, *registrar, deadline, body),
            Spawn {
                registrar,
                task,
                direct,
            } => self.spawn(out, registrar, task, *direct),
            Literal(_) | Const(_) => {
                let fixed = if carries {
                    [Dependency {
                        origin: BackingOrigin::Known(Origin::Static),
                        loan: None,
                        component: vec![],
                        role: DependencyRole::Provenance,
                    }]
                    .into()
                } else {
                    Dependencies::new()
                };
                self.emit(Event::Value {
                    out,
                    inputs: vec![],
                    fixed,
                });
            }
            Block(block) | Traversal(block) => self.block(block, Some(out), None),
            Tuple(items) | Array(items) => {
                let array = matches!(expr.ty, Type::Array { .. });
                let mut inputs = Vec::new();
                self.cleanup.push(Vec::new());
                for (i, item) in items.iter_mut().enumerate() {
                    self.expr(item);
                    self.current_scope().push(Cleanup::Argument(item.id));
                    let part = if array {
                        Part::Index(Some(i as i128))
                    } else {
                        Part::Field(i)
                    };
                    inputs.push((vec![part], Slot::Expr(item.id), vec![]));
                }
                self.cleanup.pop();
                self.finish_value(out, carries, inputs);
            }
            Record(_, values) | Variant(_, values) => {
                let mut inputs = Vec::new();
                self.cleanup.push(Vec::new());
                for (field, item) in values {
                    self.expr(item);
                    self.current_scope().push(Cleanup::Argument(item.id));
                    inputs.push((vec![Part::Field(*field)], Slot::Expr(item.id), vec![]));
                }
                self.cleanup.pop();
                if let Variant(tag, _) = expr.kind {
                    for (path, _, _) in &mut inputs {
                        path.insert(0, Part::Variant(tag));
                    }
                }
                self.finish_value(out, carries, inputs);
            }
            Repeat(item, len) => {
                self.expr(item);
                self.finish_value(
                    out,
                    carries && *len != 0,
                    vec![(vec![Part::Index(None)], Slot::Expr(item.id), vec![])],
                );
            }
            Project(_, Projection::Column(..)) => {
                self.acquire(expr, expr.acquisition.unwrap_or(Acquisition::Read), true);
            }
            Project(source, projection) => {
                if matches!(projection, Projection::Index(_)) && source.projects_through_pool_view()
                {
                    // Lowering keeps the field address, not a copy of its array,
                    // while evaluating the index. Preserve the backing over it.
                    self.acquire(source, Acquisition::Read, true);
                } else {
                    self.expr(source);
                    self.extend_temporary(source);
                }
                let part = self.part(projection);
                if matches!(part, Part::Index(_)) {
                    self.emit(Event::ReadIndex {
                        source: Slot::Expr(source.id),
                        span,
                    });
                }
                self.finish_value(
                    out,
                    carries,
                    vec![(vec![], Slot::Expr(source.id), vec![part])],
                );
            }
            Call(CallTarget::Builtin(BuiltinOp::TaskJoin), args) => {
                let handle = &mut args[0].value;
                self.acquire(handle, Acquisition::Move, false);
                self.emit(Event::JoinTask {
                    out,
                    handle: Slot::Expr(handle.id),
                });
            }
            Call(target, args) => {
                self.cleanup.push(Vec::new());
                let carriers = carrier_paths(self.program, self.generics, &expr.ty);
                let mut all = Vec::new();
                let mut deps = Vec::new();
                if let CallTarget::Callable {
                    callee,
                    acquisition,
                    ..
                } = target
                {
                    self.acquire(
                        callee,
                        *acquisition,
                        matches!(acquisition, Acquisition::Read | Acquisition::Mut),
                    );
                    all.push(Slot::Expr(callee.id));
                    self.current_scope().push(Cleanup::Argument(callee.id));
                }
                for arg in &mut *args {
                    // A generic `from` has no result loan when the substituted
                    // result cannot carry a view.
                    let backs = !carriers.is_empty()
                        && match target {
                            CallTarget::Callable { .. } => false,
                            CallTarget::Erase(_) => arg.parameter == 0,
                            CallTarget::Function(id, _) => self.program.functions[id.0]
                                .from_params
                                .contains(&arg.parameter),
                            CallTarget::TraitMethod {
                                trait_id,
                                method_index,
                                ..
                            }
                            | CallTarget::DynMethod {
                                trait_id,
                                method_index,
                                ..
                            } => self.program.traits[trait_id.0].methods[*method_index]
                                .from_params
                                .contains(&arg.parameter),
                            CallTarget::Builtin(op) => {
                                arg.parameter == 0
                                    && matches!(
                                        op,
                                        BuiltinOp::Span
                                            | BuiltinOp::SpanMut
                                            | BuiltinOp::Slice { .. }
                                            | BuiltinOp::SplitAt
                                            | BuiltinOp::AsBytes
                                            | BuiltinOp::Raw(RawOp::FromRawParts)
                                            | BuiltinOp::Get
                                            | BuiltinOp::Table(
                                                TableOp::Span | TableOp::MutSpan | TableOp::SplitAt
                                            )
                                    )
                            }
                        };
                    // `from` on a by-value input forwards its payload, not
                    // a borrow of the caller's place or temporary descriptor.
                    let borrow = match arg.acquisition {
                        Acquisition::Copy | Acquisition::Move => false,
                        Acquisition::Mut => backs,
                        _ => true,
                    };
                    let param = regions::call_parameter(self.program, target, arg.parameter);
                    self.acquire_argument(arg, borrow, param);
                    let slot = Slot::Expr(arg.value.id);
                    all.push(slot);
                    if backs {
                        let from = if matches!(target, CallTarget::Builtin(BuiltinOp::Get)) {
                            vec![Part::Index(None)]
                        } else {
                            vec![]
                        };
                        deps.push((slot, from));
                    }
                    self.current_scope().push(Cleanup::Argument(arg.value.id));
                }
                self.cleanup.pop();
                self.emit(Event::Use(all));
                // Raw intrinsics may borrow a descriptor or an owner, but do
                // not write back through those checked borrows.
                if !matches!(target, CallTarget::Builtin(BuiltinOp::Raw(_))) {
                    self.mutate_arguments(
                        args,
                        match target {
                            CallTarget::Function(id, _) => Some(*id),
                            _ => None,
                        },
                    );
                }
                if matches!(
                    target,
                    CallTarget::Builtin(BuiltinOp::SplitAt | BuiltinOp::Table(TableOp::SplitAt))
                ) && let Some((source, _)) = deps.first().cloned()
                {
                    self.emit(Event::Split { out, source, id });
                } else if matches!(
                    target,
                    CallTarget::Builtin(BuiltinOp::Raw(RawOp::FromStaticRawParts))
                ) {
                    self.emit(Event::Value {
                        out,
                        inputs: vec![],
                        fixed: [Dependency {
                            origin: BackingOrigin::Known(Origin::Static),
                            loan: None,
                            component: vec![],
                            role: DependencyRole::Provenance,
                        }]
                        .into(),
                    });
                } else {
                    self.emit(Event::CallResult {
                        out,
                        sources: deps,
                        carriers,
                    });
                }
            }
            Unary(_, inner) => {
                self.expr(inner);
                self.finish_value(out, carries, vec![(vec![], Slot::Expr(inner.id), vec![])]);
            }
            Binary(op, left, right) => {
                self.expr(left);
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    let rhs = self.label();
                    let short = self.label();
                    let join = self.label();
                    self.emit(Event::Use(vec![Slot::Expr(left.id)]));
                    self.fork(rhs, short);
                    self.current = Some(short);
                    self.set(out, vec![]);
                    self.jump(join);
                    self.current = Some(rhs);
                    self.expr(right);
                    self.emit(Event::Use(vec![Slot::Expr(right.id)]));
                    self.set(out, vec![]);
                    self.jump(join);
                    self.current = Some(join);
                } else {
                    self.extend_temporary(left);
                    self.expr(right);
                    self.finish_value(
                        out,
                        carries,
                        vec![
                            (vec![], Slot::Expr(left.id), vec![]),
                            (vec![], Slot::Expr(right.id), vec![]),
                        ],
                    );
                }
            }
            Range { start, end, .. } => {
                let mut slots = Vec::new();
                for bound in start.iter_mut().chain(end.iter_mut()) {
                    self.expr(bound);
                    slots.push(Slot::Expr(bound.id));
                }
                self.emit(Event::Use(slots));
                self.set(out, vec![]);
            }
            Propagate {
                value,
                failure,
                cleanup,
            } => {
                self.expr(value);
                let source = Slot::Expr(value.id);
                self.emit(Event::Use(vec![source]));
                if let Some(failure) = failure {
                    let ok = self.label();
                    let err = self.label();
                    self.fork(ok, err);
                    self.current = Some(err);
                    let failure_tag = if *failure == Exit::ReturnNone {
                        VariantId::None
                    } else {
                        VariantId::Err
                    };
                    self.refine(value, failure_tag, true);
                    let payload = if matches!(failure, Exit::Fail | Exit::ReturnErr) {
                        self.project(out, source, payload_path(VariantId::Err));
                        Some(out)
                    } else {
                        None
                    };
                    self.emit(Event::Exit { payload, span });
                    *cleanup = self.run_cleanup(0, payload.is_some());
                    if let Some(value) = payload {
                        self.emit(Event::Use(vec![value]));
                    }
                    self.current = Some(ok);
                }
                let tag = if matches!(value.ty, Type::Option(_)) {
                    VariantId::Some
                } else {
                    VariantId::Ok
                };
                self.refine(value, tag, true);
                if carries {
                    self.project(out, source, payload_path(tag));
                } else {
                    self.set(out, vec![]);
                }
            }
            Catch(value, handler) => {
                self.expr(value);
                let source = Slot::Expr(value.id);
                self.emit(Event::Use(vec![source]));
                let ok = self.label();
                let err = self.label();
                let join = self.label();
                self.fork(ok, err);
                self.current = Some(ok);
                self.refine(value, VariantId::Ok, true);
                self.finish_value(
                    out,
                    carries,
                    vec![(vec![], source, payload_path(VariantId::Ok))],
                );
                self.jump(join);
                self.current = Some(err);
                self.refine(value, VariantId::Err, true);
                handler.cleanup =
                    self.enter_arm(handler, source, payload_path(VariantId::Err), join, out);
                self.jump(join);
                self.current = Some(join);
            }
            Coalesce(left, right) => {
                self.expr(left);
                let source = Slot::Expr(left.id);
                self.emit(Event::Use(vec![source]));
                let some = self.label();
                let none = self.label();
                let join = self.label();
                self.fork(some, none);
                self.current = Some(some);
                self.refine(left, VariantId::Some, true);
                self.finish_value(
                    out,
                    carries,
                    vec![(vec![], source, payload_path(VariantId::Some))],
                );
                self.jump(join);
                self.current = Some(none);
                self.refine(left, VariantId::None, true);
                self.expr(right);
                self.project(out, Slot::Expr(right.id), vec![]);
                self.jump(join);
                self.current = Some(join);
            }
            If(condition, body, otherwise, cleanup) => {
                let yes = self.label();
                let no = self.label();
                let join = self.label();
                self.cleanup.push(Vec::new());
                self.condition(condition, yes, no);
                self.block(body, Some(out), None);
                *cleanup = self.run_cleanup(self.cleanup.len() - 1, true);
                self.cleanup.pop();
                self.jump(join);
                self.current = Some(no);
                if let Some(otherwise) = otherwise {
                    self.expr(otherwise);
                    self.project(out, Slot::Expr(otherwise.id), vec![]);
                } else {
                    self.set(out, vec![]);
                }
                self.jump(join);
                self.current = Some(join);
            }
            WithProjection {
                accessor,
                args,
                binding,
                body,
                otherwise,
                ..
            } => {
                self.cleanup.push(Vec::new());
                let mut arguments = Vec::new();
                for arg in &mut *args {
                    let borrow = arg.parameter == 0
                        || !matches!(
                            arg.acquisition,
                            Acquisition::Copy | Acquisition::Move | Acquisition::Mut
                        );
                    let param = &self.program.functions[accessor.0].params[arg.parameter];
                    self.acquire_argument(arg, borrow, Some(param));
                    arguments.push(Slot::Expr(arg.value.id));
                    self.current_scope().push(Cleanup::Argument(arg.value.id));
                }
                self.cleanup.pop();
                self.mutate_arguments(args, Some(*accessor));
                let source = arguments[0];
                let yes = self.label();
                let no = self.label();
                let join = self.label();
                self.fork(yes, no);
                self.current = Some(yes);
                self.emit(Event::BindProjection {
                    local: *binding,
                    receiver: source,
                });
                self.cleanup
                    .push(vec![Cleanup::Projection(*binding, arguments.clone())]);
                self.block(body, None, None);
                self.run_cleanup(self.cleanup.len() - 1, false);
                self.cleanup.pop();
                self.jump(join);
                self.current = Some(no);
                self.emit(Event::Use(arguments));
                if let Some(otherwise) = otherwise {
                    self.expr(otherwise);
                    self.emit(Event::Use(vec![Slot::Expr(otherwise.id)]));
                }
                self.jump(join);
                self.current = Some(join);
                self.set(out, vec![]);
            }
            Match(value, arms) => {
                self.expr(value);
                if arms.iter().any(|arm| arm.guard.is_some()) {
                    // A guard can change a copied scrutinee's source before the
                    // following arm. Only the evaluated value remains frozen.
                    self.places.remove(&value.id);
                }
                let source = Slot::Expr(value.id);
                let join = self.label();
                for arm in arms {
                    let yes = self.label();
                    let no = self.label();
                    self.emit(Event::Use(vec![source]));
                    self.test_pattern(&arm.pattern, value, yes, no);
                    self.current = Some(yes);
                    arm.cleanup = self.enter_arm(arm, source, vec![], no, out);
                    self.jump(join);
                    self.current = Some(no);
                }
                self.current = Some(join);
            }
            Loop(id, head, body, cleanup) => {
                let iterate = self.label();
                let enter = self.label();
                let end = self.label();
                self.loops.insert(
                    *id,
                    LoopTargets {
                        scope: self.cleanup.len(),
                        head: iterate,
                        end,
                        output: out,
                    },
                );
                self.cleanup.push(Vec::new());
                match head.as_mut() {
                    CheckedLoopHead::Loop => {
                        self.jump(iterate);
                        self.current = Some(iterate);
                    }
                    CheckedLoopHead::While(condition) => {
                        self.jump(iterate);
                        self.current = Some(iterate);
                        self.condition(condition, enter, end);
                    }
                    CheckedLoopHead::For(pattern, range) => {
                        self.full_expression(|this| this.expr(range));
                        self.jump(iterate);
                        self.current = Some(iterate);
                        self.emit(Event::Use(vec![Slot::Expr(range.id)]));
                        self.fork(enter, end);
                        self.current = Some(enter);
                        self.bind(pattern, Slot::Expr(range.id), vec![]);
                    }
                }
                self.block(body, None, None);
                *cleanup = self.run_cleanup(self.cleanup.len() - 1, false);
                self.cleanup.pop();
                self.jump(iterate);
                self.loops.remove(id);
                self.current = Some(end);
                if !matches!(head.as_ref(), CheckedLoopHead::Loop) {
                    self.set(out, vec![]);
                }
            }
            Transfer {
                exit,
                value,
                cleanup,
            } => {
                let payload = value.as_mut().map(|value| {
                    self.expr(value);
                    Slot::Expr(value.id)
                });
                let target = match exit {
                    Exit::Break(id) => Some((self.loops[id].scope, self.loops[id].end)),
                    Exit::Continue(id) => Some((self.loops[id].scope, self.loops[id].head)),
                    _ => None,
                };
                if let Exit::Break(id) = exit {
                    let output = self.loops[id].output;
                    if let Some(payload) = payload {
                        self.project(output, payload, vec![]);
                    } else {
                        self.set(output, vec![]);
                    }
                }
                if target.is_none() {
                    self.emit(Event::Exit { payload, span });
                }
                *cleanup =
                    self.run_cleanup(target.map_or(0, |(scope, _)| scope), payload.is_some());
                if let Some(value) = payload {
                    self.emit(Event::Use(vec![value]));
                }
                if let Some((_, target)) = target {
                    self.jump(target);
                }
                self.current = None;
            }
        }
    }

    fn mutate_arguments(&mut self, args: &[CheckedArgument], function: Option<FnId>) {
        for arg in args {
            if arg.acquisition == Acquisition::Mut
                && let Some(place) = self.places.get(&arg.value.id).cloned()
                && !matches!(arg.value.ty, Type::Dyn(_))
                && !matches!(place.path.last(), Some(Part::Column(_)))
            {
                let accesses = function.map_or_else(Vec::new, |id| {
                    regions::receiver_accesses(
                        &self.program.functions[id.0].params[arg.parameter],
                        arg.value.span,
                    )
                });
                self.writeback(place, &arg.value.ty, &accesses);
            }
        }
    }

    fn finish_value(&mut self, out: Slot, carries: bool, inputs: Vec<(Path, Slot, Path)>) {
        if carries {
            self.set(out, inputs);
        } else {
            self.emit(Event::Use(
                inputs.into_iter().map(|(_, source, _)| source).collect(),
            ));
            self.set(out, vec![]);
        }
    }

    fn full_expression(&mut self, visit: impl FnOnce(&mut Self)) {
        let depth = self.cleanup.len();
        self.cleanup.push(Vec::new());
        self.full_expressions.push(depth);
        visit(self);
        self.full_expressions.pop();
        self.run_cleanup(depth, false);
        self.cleanup.pop();
    }

    fn extend_temporary(&mut self, expr: &CheckedExpr) {
        if (!matches!(
            expr.kind,
            CheckedExprKind::Place(_) | CheckedExprKind::Project(..)
        ) || expr.acquisition == Some(Acquisition::Move))
            && expr.ty.may_carry_view(self.program, self.generics)
            && may_need_drop(self.program, self.generics, &expr.ty)
        {
            // Native borrowing materializes this owner. Its destructor can use
            // the backing storage even after the borrowing operation completes.
            let depth = *self
                .full_expressions
                .last()
                .expect("temporary is in a full expression");
            self.cleanup[depth].push(Cleanup::Argument(expr.id));
        }
    }

    fn projects_arena_payload(&self, place: &CheckedPlace) -> bool {
        let mut ty = self.locals[place.root.0]
            .ty
            .normalize(self.program, self.generics);
        for part in &place.projections {
            if matches!(ty, Type::ArenaVal(_)) {
                return true;
            }
            ty = match part {
                Projection::BoxPayload => match ty {
                    Type::Box(elem) => *elem,
                    _ => unreachable!("checked Box projection"),
                },
                Projection::Field(i) => ty.project_field(self.program, self.generics, *i),
                Projection::Index(_) => ty
                    .element()
                    .expect("checked index projection")
                    .normalize(self.program, self.generics),
                Projection::Column(_, col) => col.normalize(self.program, self.generics),
            };
        }
        false
    }
}

pub(super) fn partial_drop_move(span: Span) -> Diagnostic {
    Diagnostic::invalid(
        "V1002",
        "cannot partially move out of a value with custom Drop",
    )
    .at(span)
}

pub(super) fn may_have_custom_drop(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
) -> bool {
    let ty = ty.normalize(program, env);
    let trait_id = program.builtins.drop_trait;
    ty.implements_trait(
        program,
        env,
        &TraitRef {
            trait_id,
            args: vec![],
        },
    ) || (matches!(ty, Type::Struct(..) | Type::Enum(..))
        && ty.has_generic()
        && program.impls.iter().any(|imp| {
            imp.trait_ref.trait_id == trait_id
                && types::types_overlap(
                    std::slice::from_ref(&ty),
                    env.params.len(),
                    std::slice::from_ref(&imp.target_ty),
                    imp.generics.params.len(),
                )
        }))
}

fn may_need_drop(program: &CheckedProgram, env: &GenericParams, ty: &Type) -> bool {
    let ty = ty.normalize(program, env);
    if ty.is_copy_in(program, env) {
        return false;
    }
    if may_have_custom_drop(program, env, &ty) {
        return true;
    }
    let component = |ty: &Type| may_need_drop(program, env, ty);
    let field =
        |ty: &Type, args: &[Type]| component(&ty.substitute_and_normalize(program, env, args));
    match ty {
        Type::Param(_)
        | Type::AssocProj { .. }
        | Type::Callable(_)
        | Type::Opaque(..)
        | Type::Table(TableKind::Owned, _)
        | Type::TaskHandle(_)
        | Type::Pool(PoolKind::Pool, _) => true,
        Type::Struct(id, args) => program.structs[id.0]
            .fields
            .iter()
            .any(|f| field(&f.ty, &args)),
        Type::Enum(id, args) => program.enums[id.0]
            .variants
            .iter()
            .any(|v| match &v.payload {
                VariantPayload::Unit => false,
                VariantPayload::Tuple(fields) => fields.iter().any(|t| field(t, &args)),
                VariantPayload::Record(fields) => fields.iter().any(|f| field(&f.ty, &args)),
            }),
        Type::ArenaVal(elem) => component(&elem),
        Type::Sync(kind, _) => !matches!(kind, SyncKind::Atomic | SyncKind::Channel),
        Type::Arena | Type::Box(_) | Type::List(_) | Type::Map { .. } => true,
        Type::Tuple(types) => types.iter().any(component),
        Type::Array { elem, len } => len != 0 && component(&elem),
        Type::Option(elem) => component(&elem),
        Type::Result { ok, err } => component(&ok) || component(&err),
        Type::Closure(shape) => shape
            .fields
            .iter()
            .any(|(acquisition, ty)| *acquisition == Acquisition::Move && component(ty)),
        _ => false,
    }
}
fn always_matches(pattern: &CheckedPattern) -> bool {
    match &pattern.kind {
        CheckedPatternKind::Wildcard | CheckedPatternKind::Bind(_) => true,
        CheckedPatternKind::Tuple(parts) => parts.iter().all(always_matches),
        CheckedPatternKind::Record(_, parts) => parts.iter().all(|(_, part)| always_matches(part)),
        _ => false,
    }
}

fn refine_variant(values: &mut Dependencies, prefix: &[Part], tag: VariantId, matches: bool) {
    values.retain(|dep| {
        if dep.role == DependencyRole::Provenance
            && dep.component.starts_with(prefix)
            && let Some(Part::Variant(variant)) = dep.component.get(prefix.len())
        {
            (*variant == tag) == matches
        } else {
            true
        }
    });
}

fn payload_path(tag: VariantId) -> Path {
    vec![Part::Variant(tag), Part::Field(0)]
}

impl Event {
    fn definition(&self) -> Option<Slot> {
        match self {
            Self::Value { out, .. }
            | Self::Access { out, .. }
            | Self::AccessSet { out, .. }
            | Self::Split { out, .. }
            | Self::CallResult { out, .. }
            | Self::Environment { out, .. }
            | Self::JoinTask { out, .. }
            | Self::Spawn(scope::Spawn { out, .. }) => Some(*out),
            Self::Assign {
                place,
                alias: false,
                ..
            } if place.path.is_empty() => Some(Slot::Local(place.root)),
            Self::EndLocal(id) | Self::EndProjection(id) => Some(Slot::Local(*id)),
            Self::BindAlias { local, .. } | Self::BindProjection { local, .. } => {
                Some(Slot::Local(*local))
            }
            _ => None,
        }
    }

    fn uses(&self) -> Vec<Slot> {
        match self {
            Self::Value { inputs, .. } => inputs.iter().map(|(_, source, _)| *source).collect(),
            Self::Environment { captures, .. } => {
                captures.iter().map(|(slot, _, _)| *slot).collect()
            }
            Self::Spawn(spawn) => spawn.uses(),
            Self::JoinTask { handle, .. } => vec![*handle],
            Self::Access { access, .. } => vec![Slot::Local(access.place.root)],
            Self::AccessSet { accesses, .. } => vec![Slot::Local(accesses[0].place.root)],
            Self::Assign {
                place,
                value,
                requires_live,
                alias,
                ..
            } => {
                let mut uses = vec![*value];
                if *requires_live || *alias || !place.path.is_empty() {
                    uses.push(Slot::Local(place.root));
                }
                uses
            }
            Self::Exit { payload, .. } => payload.iter().copied().collect(),
            Self::Use(slots) => slots.clone(),
            Self::BindAlias { source, .. } => vec![*source],
            Self::BindProjection { receiver, .. } => vec![*receiver],
            Self::Refine { source, place, .. } => std::iter::once(*source)
                .chain(place.iter().map(|p| Slot::Local(p.root)))
                .collect(),
            Self::CallResult { sources, .. } => sources.iter().map(|(source, _)| *source).collect(),
            Self::Split { source, .. } | Self::ReadIndex { source, .. } => vec![*source],
            Self::MutateArg { place, .. } => vec![Slot::Local(place.root)],
            _ => vec![],
        }
    }
}

fn liveness(graph: &[Instruction]) -> Vec<BTreeSet<Slot>> {
    let mut predecessors = vec![Vec::new(); graph.len()];
    for (index, instruction) in graph.iter().enumerate() {
        for &successor in &instruction.next {
            predecessors[successor].push(index);
        }
    }
    let mut live = vec![BTreeSet::new(); graph.len()];
    let mut pending: VecDeque<_> = (0..graph.len()).rev().collect();
    let mut queued = vec![true; graph.len()];
    while let Some(node) = pending.pop_front() {
        queued[node] = false;
        let instruction = &graph[node];
        let mut incoming: BTreeSet<_> = instruction
            .next
            .iter()
            .flat_map(|next| live[*next].iter().copied())
            .collect();
        if let Some(definition) = instruction.event.definition() {
            incoming.remove(&definition);
        }
        incoming.extend(instruction.event.uses());
        if incoming != live[node] {
            live[node] = incoming;
            for &predecessor in &predecessors[node] {
                if !std::mem::replace(&mut queued[predecessor], true) {
                    pending.push_back(predecessor);
                }
            }
        }
    }
    live
}

struct Analyzer<'a> {
    program: &'a CheckedProgram,
    generics: &'a GenericParams,
    graph: &'a [Instruction],
    live: &'a [BTreeSet<Slot>],
    params: &'a [CheckedParam],
    locals: &'a [CheckedLocal],
    from: &'a [usize],
    task_inputs: Option<&'a TaskInputs>,
}

impl Analyzer<'_> {
    fn parameter(&self, local: LocalId) -> Option<(usize, &CheckedParam)> {
        self.params
            .iter()
            .enumerate()
            .find(|(_, p)| p.local == local)
    }

    fn solve(&self, entry: Node, initial: State) -> Result<Vec<Option<State>>> {
        let mut states = vec![None; self.graph.len()];
        states[entry] = Some(initial);
        let mut pending = VecDeque::from([entry]);
        let mut queued = vec![false; self.graph.len()];
        while let Some(node) = pending.pop_front() {
            queued[node] = false;
            let mut state = states[node].clone().unwrap();
            self.apply(node, &mut state, false)?;
            for &next in &self.graph[node].next {
                let mut incoming = state.clone();
                incoming
                    .values
                    .retain(|slot, _| self.live[next].contains(slot));
                let changed = match &mut states[next] {
                    Some(prior) => prior.merge(incoming),
                    slot @ None => {
                        *slot = Some(incoming);
                        true
                    }
                };
                if changed && !std::mem::replace(&mut queued[next], true) {
                    pending.push_back(next);
                }
            }
        }
        for (node, state) in states.iter().enumerate() {
            if let Some(state) = state {
                self.apply(node, &mut state.clone(), true)?;
            }
        }
        Ok(states)
    }

    fn apply(&self, node: Node, state: &mut State, validate: bool) -> Result<()> {
        self.apply_event(node, state, validate, &self.graph[node].event)
    }

    fn apply_event(
        &self,
        node: Node,
        state: &mut State,
        validate: bool,
        event: &Event,
    ) -> Result<()> {
        match event {
            Event::Nop | Event::Use(_) => {}
            Event::Value { out, inputs, fixed } => {
                let mut values = fixed.clone();
                for (into, source, from) in inputs {
                    for mut value in projected(state.values.get(source), from) {
                        value.component.splice(..0, into.iter().copied());
                        values.insert(value);
                    }
                }
                if validate
                    && let Slot::Local(id) = out
                    && values
                        .iter()
                        .any(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "view of temporary storage cannot be stored in a local",
                    )
                    .at(self.locals[id.0].span));
                }
                state.values.insert(*out, values);
                if let Slot::Local(id) = out {
                    state.moved.retain(|place, _| place.root != *id);
                }
            }
            Event::Environment {
                out,
                captures,
                task,
            } => {
                let mut values = Dependencies::new();
                for (slot, formation, span) in captures {
                    let deps = state.values.get(slot).into_iter().flatten();
                    if *task || matches!(formation, Acquisition::Read | Acquisition::Mut) {
                        values.extend(deps.cloned());
                    } else if validate
                        && deps
                            .clone()
                            .any(|dep| dep.origin != BackingOrigin::Known(Origin::Static))
                    {
                        return Err(Diagnostic::invalid(
                            "V1005",
                            "owning capture requires program-long view backing",
                        )
                        .at(*span));
                    }
                }
                state.values.insert(*out, values);
            }
            Event::Spawn(spawn) => self.admit_task(state, spawn, validate)?,
            Event::JoinTask { out, handle } => scope::join_task(state, *out, *handle),
            Event::DrainScope(registrar) => self.drain_scope(node, state, *registrar, validate)?,
            Event::Refine {
                source,
                place,
                tag,
                matches,
            } => {
                scope::refine_admission(state, *source, place.as_ref(), *tag, *matches);
                if let Some(values) = state.values.get_mut(source) {
                    refine_variant(values, &[], *tag, *matches);
                }
                if let Some(place) = place
                    && let Some(values) = state.values.get_mut(&Slot::Local(place.root))
                {
                    refine_variant(values, &place.path, *tag, *matches);
                }
            }
            Event::BindProjection { local, receiver } => {
                let values = state
                    .values
                    .get(receiver)
                    .into_iter()
                    .flatten()
                    .cloned()
                    .map(|mut dep| {
                        // Use the exported footprint, not the private field path.
                        dep.origin = BackingOrigin::Projection(*local);
                        dep.role = DependencyRole::Alias;
                        dep
                    })
                    .collect();
                state.values.insert(Slot::Local(*local), values);
            }
            Event::EndProjection(local) => {
                if validate {
                    if let Some(task) = state
                        .tasks
                        .iter()
                        .find(|task| task.origin == BackingOrigin::Projection(*local))
                    {
                        let (file, start, end) = task.loan.span;
                        return Err(self.projection_escape(Span { file, start, end }, *local));
                    }
                    for slot in &self.live[node] {
                        if let Some(dep) = state
                            .values
                            .get(slot)
                            .into_iter()
                            .flatten()
                            .find(|d| d.origin == BackingOrigin::Projection(*local))
                        {
                            let (file, start, end) = dep.loan.as_ref().unwrap().span;
                            return Err(self.projection_escape(Span { file, start, end }, *local));
                        }
                    }
                }
                state.values.remove(&Slot::Local(*local));
            }
            Event::BindAlias {
                local,
                source,
                from,
            } => {
                let prior = state.values.get(source);
                let mut values = projected(prior, from);
                values.extend(
                    prior
                        .into_iter()
                        .flatten()
                        .filter(|dep| dep.role == DependencyRole::PatternSource)
                        .cloned()
                        .map(|mut dep| {
                            dep.role = DependencyRole::Alias;
                            if let Some(loan) = &mut dep.loan {
                                loan.backing = alias_backing(dep.origin, loan, from);
                                loan.span = span_key(self.locals[local.0].span);
                            }
                            dep
                        }),
                );
                state.values.insert(Slot::Local(*local), values);
                state.moved.retain(|place, _| place.root != *local);
            }
            Event::AccessSet { out, accesses } => {
                self.apply_access_set(node, state, validate, *out, accesses)?;
            }
            Event::Access {
                out,
                access:
                    Access {
                        place,
                        acquisition,
                        span,
                        carry,
                        descriptor,
                        lifetime_only,
                        loan,
                    },
                ..
            } => {
                let Slot::Expr(id) = out else { unreachable!() };
                let id = LoanId::Argument(*id);
                let exclusive = matches!(acquisition, Acquisition::Mut | Acquisition::MutSpan);
                let moving = *acquisition == Acquisition::Move;
                let slot = Slot::Local(place.root);
                let prior = state.values.get(&slot);
                let mut values = if *carry {
                    regions::projected_access(self.program, prior, &place.path)
                } else {
                    Dependencies::new()
                };
                let aliases: Vec<_> = prior
                    .into_iter()
                    .flatten()
                    .filter(|dep| dep.role == DependencyRole::Alias)
                    .filter_map(|dep| Some((dep.origin, dep.loan.as_ref()?)))
                    .collect();
                let dereference = dereferenced(prior, &place.path);
                let invalidated = exclusive.then(|| {
                    std::iter::once(place.clone())
                        .chain(
                            aliases
                                .iter()
                                .map(|(origin, loan)| alias_backing(*origin, loan, &place.path)),
                        )
                        .chain(dereference.iter().map(|(place, _)| place.clone()))
                        .collect::<Vec<_>>()
                });
                if validate {
                    self.ready(state, place, *span)?;
                    if moving {
                        let mut ty = self.locals[place.root.0].ty.clone();
                        for part in &place.path {
                            if matches!(
                                ty.normalize(self.program, self.generics),
                                Type::ArenaVal(_)
                            ) || may_have_custom_drop(self.program, self.generics, &ty)
                            {
                                return Err(partial_drop_move(*span));
                            }
                            ty = match (part, ty.normalize(self.program, self.generics)) {
                                (Part::Field(i), Type::Struct(id, args)) => self.program.structs
                                    [id.0]
                                    .fields[*i]
                                    .ty
                                    .substitute_and_normalize(self.program, self.generics, &args),
                                (Part::Field(i), Type::Tuple(fields)) => fields[*i].clone(),
                                (Part::Index(_) | Part::Column(_) | Part::BoxPayload, _) => break, // Not movable.
                                _ => unreachable!("checked place projection"),
                            };
                        }
                    }
                    if moving
                        && let Some((_, param)) = self.parameter(place.root)
                        && param.intent != ParamIntent::Take
                    {
                        return Err(Diagnostic::invalid(
                            "V1002",
                            "cannot move out of a borrowed parameter",
                        )
                        .at(*span));
                    }
                    if moving && self.locals[place.root.0].borrowed {
                        return Err(Diagnostic::invalid(
                            "V1002",
                            "cannot move out of a borrowed pattern binding",
                        )
                        .at(*span));
                    }
                    for (origin, loan) in &aliases {
                        if !regions::alias_allows(*origin, loan, exclusive) {
                            continue;
                        }
                        let backing = alias_backing(*origin, loan, &place.path);
                        let mut authority = loan.parents.clone();
                        authority.insert(loan.id);
                        self.conflict(node, state, &backing, *span, exclusive, &authority)?;
                    }
                    if moving && place.path.iter().any(|part| matches!(part, Part::Index(_))) {
                        return Err(Diagnostic::invalid(
                            "V1002",
                            "cannot move out of an indexed element",
                        )
                        .at(*span));
                    }
                    self.conflict(
                        node,
                        state,
                        place,
                        *span,
                        exclusive || moving,
                        &BTreeSet::new(),
                    )?;
                    for (actual, authority) in &dereference {
                        self.conflict(node, state, actual, *span, exclusive || moving, authority)?;
                    }
                    if moving {
                        for dep in &values {
                            if let Some(loan) = &dep.loan
                                && !loan.lifetime_only
                                && !dep.component.contains(&Part::TaskResult)
                            {
                                let mut authority = loan.parents.clone();
                                authority.insert(loan.id);
                                self.conflict(node, state, &loan.backing, *span, true, &authority)?;
                            }
                        }
                    }
                }
                if *loan && !moving {
                    // These loans protect the actual backing through evaluation of
                    // later arguments. Retaining the result retains only its
                    // declared dependencies, never a view's temporary descriptor.
                    values = values
                        .into_iter()
                        .map(|mut dependency| {
                            if let Some(parent) = &mut dependency.loan
                                && !parent.lifetime_only
                                && parent.id != id
                            {
                                parent.parents.insert(parent.id);
                                parent.id = id;
                                parent.span = span_key(*span);
                                parent.exclusive = exclusive;
                            }
                            dependency
                        })
                        .collect();
                    if validate {
                        for dep in &values {
                            if let Some(borrow) = &dep.loan
                                && borrow.id == id
                                && !borrow.parents.is_empty()
                            {
                                self.conflict(
                                    node,
                                    state,
                                    &borrow.backing,
                                    *span,
                                    exclusive,
                                    &borrow.parents,
                                )?;
                            }
                        }
                    }
                    let role = if *acquisition == Acquisition::MatchRead {
                        DependencyRole::PatternSource
                    } else if *descriptor || !dereference.is_empty() {
                        DependencyRole::CallAccess
                    } else {
                        DependencyRole::Provenance
                    };
                    if aliases.is_empty() {
                        values.insert(Dependency {
                            origin: BackingOrigin::Known(self.backing_origin(place.root)),
                            loan: Some(Loan {
                                id,
                                backing: place.clone(),
                                exclusive,
                                lifetime_only: *lifetime_only,
                                span: span_key(*span),
                                parents: BTreeSet::new(),
                            }),
                            component: Vec::new(),
                            role,
                        });
                    } else {
                        for (origin, parent) in aliases {
                            if !regions::alias_allows(origin, parent, exclusive) {
                                continue;
                            }
                            let backing = alias_backing(origin, parent, &place.path);
                            let mut parents = parent.parents.clone();
                            parents.insert(parent.id);
                            values.insert(Dependency {
                                origin,
                                loan: Some(Loan {
                                    id,
                                    backing,
                                    exclusive,
                                    lifetime_only: *lifetime_only,
                                    span: span_key(*span),
                                    parents,
                                }),
                                component: Vec::new(),
                                role,
                            });
                        }
                    }
                    for (actual, parents) in dereference {
                        values.insert(Dependency {
                            origin: BackingOrigin::Known(self.backing_origin(actual.root)),
                            loan: Some(Loan {
                                id,
                                backing: actual,
                                exclusive,
                                lifetime_only: *lifetime_only,
                                span: span_key(*span),
                                parents,
                            }),
                            component: Vec::new(),
                            role: DependencyRole::CallAccess,
                        });
                    }
                }
                if let Some(places) = invalidated {
                    values.retain(|dep| !matches!(dep.role, DependencyRole::Admission(_)));
                    for place in places {
                        if let Some(values) = state.values.get_mut(&Slot::Local(place.root)) {
                            scope::invalidate_admissions(self.program, values, &place.path);
                        }
                    }
                }
                state.values.insert(*out, values);
                if moving {
                    state.moved.insert(place.clone(), *span);
                    if let Some(values) = state.values.get_mut(&slot) {
                        values.retain(|dep| {
                            !place.path.is_empty() && !starts_with(&dep.component, &place.path)
                        });
                    }
                }
            }
            Event::Assign {
                place,
                value,
                span,
                requires_live,
                alias,
            } => {
                let slot = Slot::Local(place.root);
                let dereference = dereferenced(state.values.get(&slot), &place.path);
                if validate {
                    if *requires_live
                        || !dereference.is_empty()
                        || place.path.iter().any(|part| matches!(part, Part::Index(_)))
                    {
                        self.ready(state, place, *span)?;
                    }
                    self.conflict(node, state, place, *span, true, &BTreeSet::new())?;
                    for (actual, authority) in &dereference {
                        self.conflict(node, state, actual, *span, true, authority)?;
                    }
                    if *alias {
                        for dep in state
                            .values
                            .get(&slot)
                            .into_iter()
                            .flatten()
                            .filter(|d| d.role == DependencyRole::Alias)
                        {
                            if let Some(parent) = &dep.loan
                                && regions::alias_allows(dep.origin, parent, true)
                            {
                                let mut authority = parent.parents.clone();
                                authority.insert(parent.id);
                                let backing = alias_backing(dep.origin, parent, &place.path);
                                self.conflict(node, state, &backing, *span, true, &authority)?;
                            }
                        }
                    }
                }
                let incoming = state.values.get(value).cloned().unwrap_or_default();
                if validate
                    && incoming
                        .iter()
                        .any(|dep| matches!(dep.origin, BackingOrigin::Temporary(..)))
                {
                    return Err(Diagnostic::invalid(
                        "V1005",
                        "view of temporary storage cannot be assigned to a place",
                    )
                    .at(*span));
                }
                let allowed_for_param = |dep: &Dependency, param_idx: usize| {
                    matches!(dep.origin, BackingOrigin::Known(Origin::Static))
                        || (dep.origin == BackingOrigin::Known(Origin::Param(param_idx))
                            && dep
                                .loan
                                .as_ref()
                                .is_none_or(|loan| loan.backing.path.contains(&Part::Referent)))
                };
                if dereference.is_empty() {
                    if validate
                        && let Some((index, param)) = self.parameter(place.root)
                        && param.intent == ParamIntent::Mut
                        && incoming.iter().any(|dep| !allowed_for_param(dep, index))
                    {
                        return Err(Diagnostic::invalid(
                            "V1005",
                            "assignment would publish an undeclared or self-referential view dependency through a mut parameter",
                        )
                        .at(*span));
                    }
                    let values = state.values.entry(slot).or_default();
                    values.retain(|dep| match dep.role {
                        DependencyRole::Alias => true,
                        DependencyRole::Admission(_) => {
                            !paths_overlap(self.program, &dep.component, &place.path)
                        }
                        _ => {
                            !place.path.is_empty() && !definite_prefix(&dep.component, &place.path)
                        }
                    });
                    values.extend(incoming.into_iter().filter_map(|mut dep| {
                        if matches!(dep.role, DependencyRole::Admission(_))
                            && (*alias || place.path.contains(&Part::Index(None)))
                        {
                            return None;
                        }
                        dep.component.splice(..0, place.path.iter().copied());
                        Some(dep)
                    }));
                    self.reinitialize(&mut state.moved, place);
                } else {
                    for (actual, _) in &dereference {
                        if let Some((index, _)) = self.parameter(actual.root) {
                            if validate && incoming.iter().any(|dep| !allowed_for_param(dep, index))
                            {
                                return Err(Diagnostic::invalid(
                                    "V1005",
                                    "assignment through a span would publish an undeclared view dependency",
                                )
                                .at(*span));
                            }
                        } else {
                            let target = state.values.entry(Slot::Local(actual.root)).or_default();
                            target.retain(|dep| {
                                !matches!(dep.role, DependencyRole::Admission(_))
                                    || !paths_overlap(self.program, &dep.component, &actual.path)
                            });
                            for dep in &incoming {
                                if matches!(dep.role, DependencyRole::Admission(_)) {
                                    continue;
                                }
                                let mut forwarded = dep.clone();
                                let mut prefix = actual.path.clone();
                                prefix.push(Part::Index(None));
                                forwarded.component.splice(..0, prefix);
                                target.insert(forwarded);
                            }
                        }
                    }
                }
            }
            Event::EndLocal(id) => {
                if validate {
                    self.conflict(
                        node,
                        state,
                        &Footprint {
                            root: *id,
                            path: Vec::new(),
                        },
                        self.locals[id.0].span,
                        true,
                        &BTreeSet::new(),
                    )?;
                }
                state.values.remove(&Slot::Local(*id));
                state.moved.retain(|place, _| place.root != *id);
            }
            Event::Exit { payload, span } if validate => {
                if let Some(payload) = payload {
                    for dep in state.values.get(payload).into_iter().flatten() {
                        if matches!(dep.role, DependencyRole::Admission(_)) {
                            continue;
                        }
                        let cause = match dep.origin {
                            BackingOrigin::Projection(local) => {
                                return Err(self.projection_escape(*span, local));
                            }
                            BackingOrigin::Known(Origin::Static) => continue,
                            BackingOrigin::Known(Origin::Param(index))
                                if self.from.contains(&index) =>
                            {
                                continue;
                            }
                            BackingOrigin::Known(Origin::Param(index)) => Some((
                                self.params[index].span,
                                "parameter is absent from the return dependency",
                            )),
                            BackingOrigin::Known(Origin::Local(id)) => Some((
                                self.locals[id.0].span,
                                "local backing storage is declared here",
                            )),
                            BackingOrigin::Temporary(file, start, end) => Some((
                                Span { file, start, end },
                                "temporary backing storage is acquired here",
                            )),
                        };
                        let mut error = Diagnostic::invalid(
                            "V1005",
                            "returned view would escape its permitted backing storage",
                        )
                        .at(*span);
                        if let Some((span, label)) = cause {
                            error.related.push((span, label.into()));
                        }
                        return Err(error);
                    }
                }
                for p in self.params.iter().filter(|p| p.intent == ParamIntent::Mut) {
                    self.ready(
                        state,
                        &Footprint {
                            root: p.local,
                            path: Vec::new(),
                        },
                        *span,
                    )?;
                }
            }
            Event::ReadIndex { source, span } => {
                if validate {
                    for (place, authority) in
                        dereferenced(state.values.get(source), &[Part::Index(None)])
                    {
                        self.conflict(node, state, &place, *span, false, &authority)?;
                    }
                }
            }
            Event::Exit { .. } => {}
            Event::CallResult {
                out,
                sources,
                carriers,
            } => {
                let mut deps = Dependencies::new();
                for (source, from) in sources {
                    for value in projected(state.values.get(source), from) {
                        if value.role != DependencyRole::Provenance {
                            continue;
                        }
                        for path in carriers {
                            let mut dependency = value.clone();
                            dependency.component.clone_from(path);
                            deps.insert(dependency);
                        }
                    }
                }
                state.values.insert(*out, deps);
            }
            Event::Split { out, source, id } => {
                let mut values = Dependencies::new();
                for side in [false, true] {
                    for mut dep in state.values.get(source).into_iter().flatten().cloned() {
                        if dep.role != DependencyRole::Provenance {
                            continue;
                        }
                        dep.component.insert(0, Part::Field(usize::from(side)));
                        if let Some(loan) = &mut dep.loan
                            && !loan
                                .backing
                                .path
                                .iter()
                                .any(|part| matches!(part, Part::Split { operation, .. } if operation == id))
                        {
                            loan.parents.insert(loan.id);
                            loan.id = LoanId::Split(*id, side);
                            loan.backing.path.push(Part::Split { operation: *id, right: side });
                        }
                        values.insert(dep);
                    }
                }
                state.values.insert(*out, values);
            }
            Event::MutateArg {
                place,
                carriers,
                sources,
            } => {
                let slot = Slot::Local(place.root);
                if let Some(values) = state.values.get_mut(&slot) {
                    scope::invalidate_admissions(self.program, values, &place.path);
                }
                let existing: Vec<Dependency> = state
                    .values
                    .get(&slot)
                    .into_iter()
                    .flatten()
                    .filter(|dep| {
                        dep.role == DependencyRole::Provenance
                            && regions::writeback_source(
                                self.program,
                                place,
                                sources,
                                &dep.component,
                            )
                    })
                    .cloned()
                    .collect();
                if !existing.is_empty() {
                    let target = state.values.entry(slot).or_default();
                    for dep in &existing {
                        for carrier in carriers {
                            let mut aliased = dep.clone();
                            aliased.component = place.path.clone();
                            aliased.component.extend(carrier.iter().copied());
                            target.insert(aliased);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn projection_escape(&self, span: Span, local: LocalId) -> Diagnostic {
        let mut error = Diagnostic::invalid(
            "V1005",
            "view of a yielded place would escape its accessor body",
        )
        .at(span);
        error
            .related
            .push((self.locals[local.0].span, "projection is bound here".into()));
        error
    }

    fn reinitialize(&self, moved: &mut BTreeMap<Footprint, Span>, place: &Footprint) {
        if place.path.contains(&Part::Index(None)) {
            return;
        }
        let mut residual = Vec::new();
        moved.retain(|prior, site| {
            if prior.root != place.root {
                return true;
            }
            if definite_prefix(&prior.path, &place.path) {
                return false;
            }
            if !place.path.starts_with(&prior.path) {
                return true;
            }

            let mut ty = self.locals[place.root.0].ty.clone();
            let mut prefix = Vec::new();
            for (index, part) in place.path.iter().enumerate() {
                let children: Vec<Type> = match (&ty, part) {
                    (Type::Struct(id, args), Part::Field(_)) => self.program.structs[id.0]
                        .fields
                        .iter()
                        .map(|f| {
                            f.ty.substitute_and_normalize(self.program, self.generics, args)
                        })
                        .collect(),
                    (Type::Tuple(types), Part::Field(_)) => types.clone(),
                    // Indexed parts cannot be moved independently in this slice.
                    _ => return true,
                };
                let Part::Field(field) = *part else {
                    unreachable!()
                };
                if index >= prior.path.len() {
                    for sibling in 0..children.len() {
                        if sibling != field {
                            let mut path = prefix.clone();
                            path.push(Part::Field(sibling));
                            residual.push((
                                Footprint {
                                    root: place.root,
                                    path,
                                },
                                *site,
                            ));
                        }
                    }
                }
                prefix.push(*part);
                ty = children[field].clone();
            }
            false
        });
        moved.extend(residual);
    }

    fn backing_origin(&self, id: LocalId) -> Origin {
        if let Some((index, param)) = self.parameter(id)
            && param.intent != ParamIntent::Take
            && self
                .task_inputs
                .is_none_or(|inputs| inputs.borrowed.contains(&id))
        {
            Origin::Param(index)
        } else {
            Origin::Local(id)
        }
    }

    fn ready(&self, state: &State, place: &Footprint, site: Span) -> Result<()> {
        if let Some((_, moved)) = state
            .moved
            .iter()
            .find(|(moved, _)| overlaps(self.program, moved, place))
        {
            let mut error = Diagnostic::invalid(
                "V1001",
                format!(
                    "use of moved or partially moved place {}",
                    self.locals[place.root.0].name
                ),
            )
            .at(site);
            error.related.push((*moved, "value moved here".into()));
            Err(error)
        } else {
            Ok(())
        }
    }

    fn conflict(
        &self,
        node: Node,
        state: &State,
        actual: &Footprint,
        site: Span,
        exclusive: bool,
        authority: &BTreeSet<LoanId>,
    ) -> Result<()> {
        let live = self.live[node]
            .iter()
            .filter_map(|slot| state.values.get(slot))
            .flatten()
            .filter_map(|dep| dep.loan.as_ref());
        for active in live.chain(state.tasks.iter().map(|task| &task.loan)) {
            if (exclusive || active.exclusive)
                && !authority.contains(&active.id)
                && overlaps(self.program, actual, &active.backing)
            {
                let message = regions::conflict_message(self.program, actual, &active.backing);
                let mut error = Diagnostic::invalid("V1004", message).at(site);
                let (file, start, end) = active.span;
                error.related.push((
                    Span { file, start, end },
                    "conflicting loan acquired here".into(),
                ));
                return Err(error);
            }
        }
        Ok(())
    }
}

impl State {
    fn merge(&mut self, other: Self) -> bool {
        let mut changed = scope::merge_values(&mut self.values, other.values);
        let len = self.tasks.len();
        self.tasks.extend(other.tasks);
        changed |= self.tasks.len() != len;
        for (place, site) in other.moved {
            if let std::collections::btree_map::Entry::Vacant(entry) = self.moved.entry(place) {
                entry.insert(site);
                changed = true;
            }
        }
        changed
    }
}

fn alias_backing(origin: BackingOrigin, loan: &Loan, path: &[Part]) -> Footprint {
    let mut backing = loan.backing.clone();
    if !matches!(origin, BackingOrigin::Projection(_)) {
        backing.path.extend(path);
    }
    backing
}

fn may_own_backing(program: &CheckedProgram, generics: &GenericParams, ty: &Type) -> bool {
    let owns = |ty: &Type| may_own_backing(program, generics, ty);
    let field =
        |ty: &Type, args: &[Type]| owns(&ty.substitute_and_normalize(program, generics, args));
    match ty {
        Type::Sync(SyncKind::Shared | SyncKind::Arc | SyncKind::MutexGuard, _) => true,
        Type::Array { .. }
        | Type::List(_)
        | Type::Arena
        | Type::ArenaVal(_)
        | Type::Param(_)
        | Type::AssocProj { .. } => true,
        Type::Tuple(items) => items.iter().any(owns),
        Type::Option(inner) => owns(inner),
        Type::Result { ok, err } => owns(ok) || owns(err),
        Type::Struct(id, args) => program.structs[id.0]
            .fields
            .iter()
            .any(|f| field(&f.ty, args)),
        Type::Enum(id, args) => {
            program.enums[id.0]
                .variants
                .iter()
                .any(|variant| match &variant.payload {
                    VariantPayload::Unit => false,
                    VariantPayload::Tuple(types) => types.iter().any(|ty| field(ty, args)),
                    VariantPayload::Record(fields) => fields.iter().any(|f| field(&f.ty, args)),
                })
        }
        _ => false,
    }
}
fn span_key(span: Span) -> (FileId, u32, u32) {
    (span.file, span.start, span.end)
}

fn part_matches(a: Part, b: Part) -> bool {
    a == b
        || matches!(
            (a, b),
            (Part::Index(None), Part::Index(_)) | (Part::Index(_), Part::Index(None))
        )
}

fn starts_with(path: &[Part], prefix: &[Part]) -> bool {
    path.len() >= prefix.len() && path.iter().zip(prefix).all(|(&a, &b)| part_matches(a, b))
}

fn definite_prefix(path: &[Part], prefix: &[Part]) -> bool {
    path.starts_with(prefix) && !prefix.contains(&Part::Index(None))
}

fn overlaps(program: &CheckedProgram, a: &Footprint, b: &Footprint) -> bool {
    a.root == b.root && paths_overlap(program, &a.path, &b.path)
}

fn paths_overlap(program: &CheckedProgram, a: &[Part], b: &[Part]) -> bool {
    for (index, (&left, &right)) in a.iter().zip(b).enumerate() {
        if left != right {
            return match (left, right) {
                (Part::Field(a), Part::Field(b)) | (Part::Column(a), Part::Column(b)) => a == b,
                (Part::Index(Some(a)), Part::Index(Some(b))) => a == b,
                (Part::Region(a), Part::Region(b)) => a == b,
                (Part::Region(region), Part::Field(field)) => {
                    regions::overlaps_member(program, region, field, &b[index + 1..])
                }
                (Part::Field(field), Part::Region(region)) => {
                    regions::overlaps_member(program, region, field, &a[index + 1..])
                }
                (
                    Part::Split {
                        operation: a,
                        right: left,
                    },
                    Part::Split {
                        operation: b,
                        right,
                    },
                ) => a != b || left == right,
                (Part::Referent, _) | (_, Part::Referent) => false,
                _ => true,
            };
        }
        if matches!(left, Part::Index(None)) {
            return true;
        }
    }
    let common = a.len().min(b.len());
    !a[common..]
        .iter()
        .chain(&b[common..])
        .any(|part| *part == Part::Referent)
}

fn projected(deps: Option<&Dependencies>, path: &[Part]) -> Dependencies {
    deps.into_iter()
        .flatten()
        .filter(|dep| {
            dep.role == DependencyRole::Provenance
                || (matches!(dep.role, DependencyRole::Admission(_))
                    && dep.component.starts_with(path))
        })
        .filter_map(|dep| {
            let mut dep = dep.clone();
            if starts_with(&dep.component, path) {
                dep.component.drain(..path.len());
            } else if starts_with(path, &dep.component) {
                if let Some(loan) = &mut dep.loan {
                    loan.backing
                        .path
                        .extend(column_parts(&path[dep.component.len()..]));
                }
                dep.component.clear();
            } else {
                return None;
            }
            Some(dep)
        })
        .collect()
}

fn column_parts(path: &[Part]) -> impl Iterator<Item = Part> + '_ {
    path.iter()
        .copied()
        .filter(|part| matches!(part, Part::Column(_)))
}

fn dereferenced(deps: Option<&Dependencies>, path: &[Part]) -> Vec<(Footprint, BTreeSet<LoanId>)> {
    let mut results = Vec::new();
    for (index, part) in path.iter().enumerate() {
        if !matches!(part, Part::Index(_) | Part::Column(_)) {
            continue;
        }
        for dep in deps.into_iter().flatten() {
            if dep.role == DependencyRole::Provenance
                && starts_with(&path[..index], &dep.component)
                && let Some(loan) = &dep.loan
                && !loan.lifetime_only
            {
                let mut authority = loan.parents.clone();
                authority.insert(loan.id);
                // A span may start at a dynamic offset. Its indices do not identify
                // offsets in the backing array. Preserve only the proven region.
                let mut backing = loan.backing.clone();
                backing
                    .path
                    .extend(column_parts(&path[dep.component.len()..=index]));
                results.push((backing, authority));
            }
        }
    }
    results
}

fn annotate_block(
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
        Block(block) | Traversal(block) => annotate_block(block, exprs, defers),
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
                CheckedLoopHead::While(condition) => annotate_condition(condition, exprs, defers),
                CheckedLoopHead::For(_, range) => annotate(range, exprs, defers),
            }
            annotate_block(body, exprs, defers);
        }
        Transfer { value, .. } => {
            if let Some(value) = value {
                annotate(value, exprs, defers);
            }
        }
        Literal(_) | Const(_) | FunctionAddress(..) => {}
    }
}

fn carrier_paths(program: &CheckedProgram, generics: &GenericParams, ty: &Type) -> Vec<Path> {
    let nested = |ty: &Type, prefix: Path| {
        carrier_paths(program, generics, ty)
            .into_iter()
            .map(move |path| {
                let mut extended = prefix.clone();
                extended.extend(path);
                extended
            })
    };
    // Nominal views are opaque to callers. Wrapper variants are observable.
    match ty {
        Type::TaskHandle(result) => std::iter::once(vec![])
            .chain(nested(result, vec![Part::TaskResult]))
            .collect(),
        Type::Option(elem) => nested(elem, payload_path(VariantId::Some)).collect(),
        Type::Result { ok, err } => nested(ok, payload_path(VariantId::Ok))
            .chain(nested(err, payload_path(VariantId::Err)))
            .collect(),
        Type::Tuple(items) => items
            .iter()
            .enumerate()
            .flat_map(|(i, ty)| nested(ty, vec![Part::Field(i)]))
            .collect(),
        Type::Array { elem, .. } => nested(elem, vec![Part::Index(None)]).collect(),
        ty if ty.may_carry_view(program, generics) => vec![vec![]],
        _ => vec![],
    }
}

fn input_paths(program: &CheckedProgram, generics: &GenericParams, ty: &Type) -> Vec<Path> {
    let mut pending = vec![(vec![], ty.clone())];
    let mut paths = Vec::new();
    while let Some((path, ty)) = pending.pop() {
        match &ty {
            Type::Struct(id, args) if program.structs[id.0].is_view => {
                for (i, field) in program.structs[id.0].fields.iter().enumerate() {
                    let mut nested = path.clone();
                    nested.push(Part::Field(i));
                    pending.push((
                        nested,
                        field.ty.substitute_and_normalize(program, generics, args),
                    ));
                }
            }
            _ => paths.extend(
                carrier_paths(program, generics, &ty)
                    .into_iter()
                    .map(|component| {
                        let mut path = path.clone();
                        path.extend(component);
                        path
                    }),
            ),
        }
    }
    paths
}
