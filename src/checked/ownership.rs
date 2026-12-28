//! Build ownership events from checked operations, then solve liveness and readiness
//! on the same control-flow graph. The graph never consults syntax or source text.

use super::*;
use crate::diag::{Diagnostic, Result};
use std::collections::{BTreeMap, BTreeSet};

mod analysis;
mod annotate;
mod expr;
mod flow;
mod gpu;
mod lending;
mod loans;
mod provider;
pub(crate) use provider::Invariant;
mod regions;
mod scope;

use analysis::liveness;
use annotate::annotate_block;
use loans::{
    alias_backing, carrier_paths, definite_prefix, dereferenced, may_own_backing, overlaps,
    paths_overlap, payload_path, projected, refine_variant, span_key, starts_with,
};
pub(super) use loans::{loan_carriers, only_shared_backing};

type Node = usize;
type Path = Vec<Part>;
/// Resolved storage footprints paired with the loan authority that
/// reaches them through descriptor dereferences.
type ResolvedTargets = Vec<(Footprint, BTreeSet<LoanId>)>;
type FinalTargets = Vec<(Footprint, BTreeSet<LoanId>, bool)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Local(LocalId),
    Expr(ExprId),
    IndexBase(ExprId),
    Update(ExprId),
}

use LoanProjection as Part;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Footprint {
    root: LocalId,
    path: Path,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Loan {
    projection: Option<(Footprint, lending::Key)>,
    // Whole-value retention is not an operation result. Track which
    // publications partition this particular call's retained origins.
    retained_for: BTreeSet<lending::Key>,
    applications: Vec<lending::Application>,
    forwarded: Option<Span>,
    // Published operations can select an inherited loan behind a reborrow.
    inherited_span: Option<(FileId, u32, u32)>,
    id: LoanId,
    backing: Footprint,
    exclusive: bool,
    // A shared reference stored in an environment cannot be upgraded
    // by moving or exclusively borrowing the environment itself.
    shared_capture: bool,
    // Arena owners share a reclamation loan, not access to each other's payload.
    lifetime_only: bool,
    span: (FileId, u32, u32),
    parents: BTreeSet<LoanId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum LoanId {
    Argument(ExprId),
    IndexBase(ExprId),
    Update(ExprId),
    Parameter(usize),
    Projection(LocalId),
    Split(ExprId, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum BackingOrigin {
    Known(Origin),
    Projection(LocalId),
    GpuScope(usize, FileId, u32, u32),
    AdapterFrame(FileId, u32, u32),
    /// The acquisition that borrowed this temporary, and the storage site.
    Temporary(ExprId, Span),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Dependency {
    // A dynamic projection strips the selected prefix from component, but
    // alternatives must remain distinct until the operation is applied.
    carrier: Option<Box<[Part]>>,
    lent: Option<lending::BoundFact>,
    origin: BackingOrigin,
    loan: Option<Loan>,
    component: Path,
    role: DependencyRole,
    /// For `Param`-origin facts: the normalized selector path through
    /// which this value was loaded from that parameter's incoming value
    /// (`Index` parts are wildcards). `None` until loaded through a place.
    via: Option<Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum DependencyRole {
    Provenance,
    CallAccess,
    /// Storage reached through a descriptor, distinct from dependencies
    /// already carried by the element. Only a broad borrow retains it.
    IndirectStorage,
    PatternSource,
    Alias,
    Admission(scope::Admission),
    GpuTicket(ExprId),
}

impl DependencyRole {
    fn is_token(self) -> bool {
        matches!(self, Self::Admission(_) | Self::GpuTicket(_))
    }
}

type Dependencies = BTreeSet<Dependency>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TransferMode {
    Project(lending::Key, Box<TransferMode>),
    Apply(lending::Application, Box<TransferMode>),
    Publish(lending::Key, Box<TransferMode>),
    Step(lending::Key),
    EraseBorrow,
    Empty,
    ArrayStorage,
    Region(RegionId),
    VisitBacking,
    VisitFields(Vec<usize>),
    Whole,
    WholeValue,
    ReplacedValue(LocalId),
    Selector(Path),
}

/// One result component and the visitor capture that backs it.
#[derive(Clone, Debug)]
pub(crate) struct VisitSource {
    param: usize,
    component: Path,
    mode: TransferMode,
}

/// A captured-to-captured writeback observed in a scoped closure body.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CaptureWriteback {
    assignment: bool,
    param: usize,
    mode: TransferMode,
}

fn borrowed_region(dep: &Dependency, param: &CheckedParam) -> Option<RegionId> {
    let loan = dep.loan.as_ref()?;
    match loan.backing.path.as_slice() {
        [Part::Region(region)]
            if loan.backing.root == param.local && !loan.exclusive && dep.via.is_none() =>
        {
            Some(*region)
        }
        _ => None,
    }
}

/// One checked source-term transfer at a call/writeback site.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Transfer {
    slot: Slot,
    component: Path,
    mode: TransferMode,
    /// Argument place footprint, when the argument is a place.
    place: Option<Footprint>,
    /// Slice window over the transferred descriptor: `(start, len)`
    /// relative to the descriptor, each `None` when dynamic/unknown.
    window: Option<(Option<i128>, Option<i128>)>,
    /// The call-site coercion synthesized this view's backing loan from
    /// the argument place (e.g. `Array`/`List` to `Span`/`MutSpan`), so a
    /// whole-value storage filter must retain that loan.
    coerced: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    values: BTreeMap<Slot, Dependencies>,
    // Definite whole-value moves preserve a receiver binding. Projecting
    // a field or assembling a new aggregate never creates such an alias.
    receivers: BTreeMap<Slot, LocalId>,
    moved: BTreeMap<Footprint, Span>,
    protected: BTreeMap<Footprint, Span>,
    tasks: BTreeSet<scope::DrainLoan>,
    gpu: BTreeSet<gpu::JobLoan>,
}

#[derive(Clone, Debug)]
enum Event {
    Require {
        allowed: Vec<Transfer>,
        argument: Slot,
        span: Span,
        bound: LendingBound,
        projection: bool,
    },
    Nop,
    /// Logical move at the visitor exit; dispatch performs the physical move.
    ProtectExit {
        place: Footprint,
        span: Span,
    },
    /// This node is reached after iteration cleanup, on fallthrough and continue.
    ComptimeBackEdge {
        entry: Node,
    },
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
        base_len: usize,
        accesses: Vec<Access>,
    },
    Assign {
        place: Footprint,
        deref_projections: Vec<usize>,
        value: Slot,
        value_span: Span,
        span: Span,
        requires_live: bool,
        identity_store: bool,
        alias: bool,
        /// `replace` returns the previous value instead of dropping it.
        replaced: Option<Slot>,
    },
    BindProjection {
        local: LocalId,
        receiver: Slot,
        map: Option<(Footprint, Vec<usize>)>,
    },
    EndProjection(LocalId),
    EndLocal(LocalId),
    Environment {
        out: Slot,
        captures: Vec<(Slot, Acquisition, Span)>,
        frame: Option<Span>,
        /// Scoped tasks and traversal adapters retain even moved-in loans.
        dependent: bool,
    },
    Spawn(scope::Spawn),
    GpuAdmit {
        out: Slot,
        scope: usize,
        inputs: Vec<Slot>,
        span: Span,
    },
    GpuWait {
        out: Slot,
        handle: Slot,
    },
    JoinTask {
        out: Slot,
        handle: Slot,
    },
    DrainScope(LocalId),
    DrainGpu(usize, Span),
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
    /// The exact checked components published to one fresh pending slot.
    VisitResult {
        out: Slot,
        operation: ExprId,
        sources: Vec<Transfer>,
    },
    CallResult {
        out: Slot,
        sources: Vec<Transfer>,
        carriers: Vec<(Path, bool)>,
    },
    ReadIndex {
        source: Slot,
        single_descriptor: bool,
        span: Span,
        part: Part,
    },
    Split {
        out: Slot,
        source: Slot,
        id: ExprId,
        at: Option<i128>,
    },
    RebindElements {
        argument: ExprId,
        sources: Vec<RegionId>,
        path: Path,
        elem: Box<Type>,
        span: Span,
        recurse: bool,
    },
    MutateArg {
        captured_assignment: Option<bool>,
        /// Caller place for place arguments; `None` for temporary
        /// descriptors, whose referent is resolved from `argument`.
        place: Option<Footprint>,
        /// Acquired argument slot snapshot (survives a `take` move).
        argument: Slot,
        deref_projections: Vec<usize>,
        carriers: Vec<Path>,
        /// Receiver-relative projections that may supply writeback backing.
        /// Empty means the whole argument.
        sources: Vec<Path>,
        /// Acquired argument values named by the destination's public contract.
        incoming: Vec<Transfer>,
        /// Opaque mutable access can rebind even from the same input.
        rebind: Option<ExprId>,
        /// The argument value is a span-like descriptor; writes may also
        /// reach its referent cells.
        descriptor: bool,
        span: Span,
    },
    Exit {
        exit: Exit,
        payload: Option<Slot>,
        span: Span,
    },
    Use(Vec<Slot>),
}

#[derive(Clone, Debug)]
struct Access {
    place: Footprint,
    deref_projections: Vec<usize>,
    acquisition: Acquisition,
    span: Span,
    carry: bool,
    descriptor: bool,
    /// Exclusive access to a read-only descriptor does not make its backing exclusive.
    shared_backing: bool,
    lifetime_only: bool,
    loan: bool,
}

#[derive(Clone, Debug)]
struct Instruction {
    event: Event,
    next: Vec<Node>,
}

#[derive(Clone)]
enum Cleanup {
    Local(LocalId),
    Defer(DeferId, Box<CheckedExpr>),
    Argument(ExprId),
    Projection(LocalId, Vec<Slot>, Option<Box<Event>>),
    GuardInput(ExprId),
    DrainScope(LocalId),
    DrainGpu(usize, Span),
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
    refinements: Vec<GenericParams>,
    graph: Vec<Instruction>,
    yields: BTreeSet<Node>,
    current: Option<Node>,
    cleanup: Vec<Vec<Cleanup>>,
    full_expressions: Vec<usize>,
    gpu_scopes: Vec<usize>,
    gpu_registrars: BTreeSet<usize>,
    next_gpu_scope: usize,
    loops: BTreeMap<LoopId, LoopTargets>,
    exprs: BTreeMap<ExprId, InspectedExpr>,
    defers: BTreeMap<DeferId, CheckedExpr>,
    places: BTreeMap<ExprId, Footprint>,
    locals: &'a [CheckedLocal],
    capture_bindings: &'a CaptureBindings,
    writeback_outputs: Vec<Slot>,
    task_inputs: Option<scope::TaskInputs>,
}

pub(super) use scope::TaskInputs;

#[derive(Default)]
pub(super) struct Effects {
    pub capture_requirements: BTreeMap<LocalId, Vec<LendingBound>>,
    pub returned: BTreeSet<usize>,
    pub borrowed_storage: BTreeSet<usize>,
    // Actual sources written to each synthetic traversal exit parameter.
    pub exits: BTreeMap<LocalId, Vec<VisitSource>>,
    // Actual captured-to-captured writebacks observed in a scoped closure body.
    pub writebacks: BTreeMap<LocalId, Vec<CaptureWriteback>>,
}

// Parameter and projection carriers both refer to opaque external storage.
// Only the public type determines the paths, never the provider's body.
fn incoming_views(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
    root: LocalId,
    span: Span,
    origin: BackingOrigin,
    id: LoanId,
) -> Dependencies {
    loans::carrier_shared_only(program, generics, ty)
        .into_iter()
        .map(|(component, shared_only)| {
            let mut path = component.clone();
            path.push(Part::Referent);
            Dependency {
                origin,
                loan: Some(Loan {
                    projection: None,
                    retained_for: BTreeSet::new(),
                    applications: vec![],
                    forwarded: None,
                    inherited_span: None,
                    id,
                    backing: Footprint { root, path },
                    exclusive: false,
                    shared_capture: shared_only,
                    lifetime_only: matches!(ty, Type::ArenaVal(_)),
                    span: span_key(span),
                    parents: BTreeSet::new(),
                }),
                component,
                role: DependencyRole::Provenance,
                carrier: None,
                lent: None,
                via: None,
            }
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn check(
    checker: &mut check::Checker<'_>,
    generics: &GenericParams,
    params: &[CheckedParam],
    locals: &[CheckedLocal],
    from: &[DependencySource],
    block: &mut CheckedBlock,
    exit: Exit,
    require_yield: bool,
    is_drop: bool,
    capture_bindings: &CaptureBindings,
    once_captures: &[LocalId],
    task_inputs: Option<TaskInputs>,
) -> Result<Effects> {
    let program = &mut checker.checked;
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
    if require_yield {
        builder.require_yield(entry)?;
    }
    regions::check_grants(program, params, &builder.graph)?;
    let liveness = liveness(&builder.graph);
    let mut initial = State::default();
    for (index, param) in params.iter().enumerate() {
        let dependencies = incoming_views(
            program,
            generics,
            &param.ty,
            param.local,
            param.span,
            BackingOrigin::Known(Origin::Param(index)),
            LoanId::Parameter(index),
        );
        initial
            .values
            .insert(Slot::Local(param.local), dependencies);
    }
    for (index, param) in params.iter().enumerate() {
        lending::seed(
            capture_bindings.lending.bounds(Some(index)),
            params,
            param,
            &mut initial,
        );
    }
    let mut effects = Effects::default();
    let analyzer = Analyzer {
        program,
        generics,
        graph: &builder.graph,
        live: &liveness,
        params,
        locals,
        from,
        task_inputs: builder.task_inputs.as_ref(),
        captures: capture_bindings,
        is_drop,
    };
    if capture_bindings.is_closure
        && builder
            .graph
            .iter()
            .any(|n| matches!(n.event, Event::Require { .. }))
    {
        // Discover definite move chains before validating requirements. The
        // normal solve below still checks every path with the acquired facts.
        let states = analyzer.propagate(entry, initial.clone())?;
        effects.capture_requirements = builder.capture_requirements(params, &states);
        for param in params {
            if let Some(bounds) = effects.capture_requirements.get(&param.local) {
                lending::seed(bounds, params, param, &mut initial);
            }
        }
    }
    let seed = checker.provider_checks.enabled.then(|| initial.clone());
    let states = analyzer.solve(entry, initial)?;
    let mut partial_initializations = BTreeSet::new();
    let mut capture_writes: BTreeMap<LocalId, BTreeSet<CaptureWriteback>> = BTreeMap::new();
    let mut_captures: Vec<(usize, LocalId)> = capture_bindings
        .params
        .clone()
        .map(|index| (index, &params[index]))
        .filter(|(_, param)| {
            (param.intent.access() == ParamIntent::Mut
                || ((param.intent == ParamIntent::Take || once_captures.contains(&param.local))
                    && loans::mutable_elements(program, generics, &param.ty)
                        .next()
                        .is_some()))
                && !capture_bindings.exit_slots.contains(&param.local)
        })
        .map(|(index, param)| (index, param.local))
        .collect();
    for (node, state) in states.iter().enumerate() {
        let Some(state) = state else { continue };
        let event = &builder.graph[node].event;
        if !mut_captures.is_empty() {
            let mut after = state.clone();
            if analyzer.apply(node, &mut after, None).is_ok() {
                for &(target, local) in &mut_captures {
                    for dep in after.values.get(&Slot::Local(local)).into_iter().flatten() {
                        if dep.role != DependencyRole::Provenance {
                            continue;
                        }
                        let BackingOrigin::Known(Origin::Param(source)) = dep.origin else {
                            continue;
                        };
                        if source == target || !capture_bindings.params.contains(&source) {
                            continue;
                        }
                        let mode = if let Some(loan) = &dep.loan {
                            if let Some(pos) =
                                loan.backing.path.iter().position(|p| *p == Part::Referent)
                            {
                                if pos == 0 {
                                    TransferMode::WholeValue
                                } else {
                                    TransferMode::Selector(loan.backing.path[..pos].to_vec())
                                }
                            } else if let Some(region) = borrowed_region(dep, &params[source]) {
                                TransferMode::Region(region)
                            } else {
                                TransferMode::Whole
                            }
                        } else if let Some(via) = &dep.via {
                            if via.is_empty() {
                                TransferMode::WholeValue
                            } else {
                                TransferMode::Selector(via.clone())
                            }
                        } else {
                            TransferMode::Whole
                        };
                        capture_writes
                            .entry(local)
                            .or_default()
                            .insert(CaptureWriteback {
                                assignment: matches!(event, Event::Assign { .. }),
                                param: source,
                                mode,
                            });
                    }
                }
            }
        }
        let param_sources = |slot| {
            state
                .values
                .get(&slot)
                .into_iter()
                .flatten()
                .filter_map(|dep| match dep.origin {
                    BackingOrigin::Known(Origin::Param(index))
                        if dep.role == DependencyRole::Provenance =>
                    {
                        Some((index, dep))
                    }
                    _ => None,
                })
        };
        match event {
            Event::Exit {
                payload: Some(payload),
                ..
            } => {
                for (index, dep) in param_sources(*payload) {
                    effects.returned.insert(index);
                    if dep.via.is_none() {
                        effects.borrowed_storage.insert(index);
                    }
                }
            }
            Event::Assign { place, value, .. }
                if capture_bindings.exit_slots.contains(&place.root) =>
            {
                let sources = effects.exits.entry(place.root).or_default();
                for (source, dep) in param_sources(*value) {
                    let mode = analyzer
                        .visit_source_mode(&states, source, dep)
                        .expect("validated traversal exit source");
                    sources.push(VisitSource {
                        param: source,
                        component: dep.component.clone(),
                        mode,
                    });
                }
            }
            _ => {}
        }
        if let Event::Assign {
            place,
            value: Slot::Expr(id),
            ..
        } = event
            && !place.path.is_empty()
            && state
                .moved
                .keys()
                .any(|moved| overlaps(program, moved, place))
        {
            partial_initializations.insert(*id);
        }
        if let Some(Slot::Expr(id)) = event.definition()
            && let Some(expr) = builder.exprs.get_mut(&id)
        {
            let mut after = state.clone();
            analyzer.apply(node, &mut after, None)?;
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
    let records = provider::records(&builder);
    let invariants = provider::establish(&builder.graph, capture_bindings, &records, &states)?;
    let exprs = builder.exprs;
    annotate_block(block, &exprs, &builder.defers);
    if let Some(initial) = seed {
        checker.provider_checks.invariants.extend(invariants);
        let body = ProviderBody {
            entry,
            initial,
            graph: builder.graph,
            records,
            generics: generics.clone(),
            params: params.to_vec(),
            locals: locals.to_vec(),
            from: from.to_vec(),
            captures: capture_bindings.clone(),
            task_inputs: builder.task_inputs,
            is_drop,
        };
        provider::summarize_default(&body, &states, &mut checker.provider_checks.defaults);
        checker.provider_checks.bodies.push(body);
    }
    program
        .partial_initializations
        .extend(partial_initializations);
    program.inspected_exprs.extend(exprs.into_values());
    for sources in effects.exits.values_mut() {
        let extra: Vec<VisitSource> = sources
            .iter()
            .flat_map(|src| {
                capture_writes
                    .get(&params[src.param].local)
                    .into_iter()
                    .flatten()
                    .map(|wb| VisitSource {
                        param: wb.param,
                        component: src.component.clone(),
                        mode: wb.mode.clone(),
                    })
            })
            .collect();
        sources.extend(extra);
    }
    for (local, writes) in capture_writes {
        effects
            .writebacks
            .insert(local, writes.into_iter().collect());
    }
    Ok(effects)
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct CapturePlace {
    pub root: LocalId,
    pub fields: Vec<usize>,
}

#[derive(Clone, Default)]
pub(super) struct CaptureBindings {
    pub lending: LendingContract,
    pub function: Option<FnId>,
    /// A closure cannot declare its own result sources, even with no captures.
    pub is_closure: bool,
    /// Ordinary capture parameters, after any bound task input and before
    /// invocation arguments. Only these can publish capture writebacks.
    pub params: std::ops::Range<usize>,
    pub locals: BTreeMap<CapturePlace, LocalId>,
    /// Outer declaration span for each captured parameter local.
    pub decl_spans: BTreeMap<LocalId, Span>,
    /// Regional capture footprints for non-owning scoped closures.
    pub capture_accesses: BTreeMap<usize, Vec<CaptureAccess>>,
    /// Remapped visitor parameters, not the outer frame's local IDs.
    pub exit_slots: BTreeSet<LocalId>,
    /// Actual capture footprints, excluding the item and exit slots.
    pub exit_inputs: BTreeMap<usize, Vec<CaptureAccess>>,
    /// Original pending slot -> stable outer place selected by this exit.
    pub exit_moves: BTreeMap<LocalId, CheckedPlace>,
}

// Profile resolved operations, including implicit argument accesses and defer bodies.
// The closure's ordinary ownership check then treats these as distinct input places.
pub(super) fn captures<'a>(
    program: &CheckedProgram,
    generics: &GenericParams,
    locals: &[CheckedLocal],
    block: &CheckedBlock,
    is_outer: impl Fn(LocalId) -> bool,
    protected: impl Iterator<Item = &'a CheckedExpr>,
    named: impl Iterator<Item = (LocalId, Span)>,
) -> Result<BTreeMap<CapturePlace, regions::CaptureProfile>> {
    let no_bindings = CaptureBindings::default();
    let mut builder = Builder::new(program, generics, locals, &[], &no_bindings, &[]);
    builder.block(&mut block.clone(), None, Some(Exit::Return));
    regions::capture_profile(builder.graph, is_outer, protected, named)
}

impl<'a> Builder<'a> {
    fn new(
        program: &'a CheckedProgram,
        generics: &'a GenericParams,
        locals: &'a [CheckedLocal],
        params: &[CheckedParam],
        capture_bindings: &'a CaptureBindings,
        once_captures: &[LocalId],
    ) -> Self {
        Self {
            program,
            generics,
            refinements: Vec::new(),
            locals,
            capture_bindings,
            graph: Vec::new(),
            yields: BTreeSet::new(),
            current: None,
            cleanup: vec![
                params
                    .iter()
                    .filter(|p| p.intent == ParamIntent::Take || once_captures.contains(&p.local))
                    .map(|p| Cleanup::Local(p.local))
                    .collect(),
            ],
            full_expressions: Vec::new(),
            gpu_scopes: Vec::new(),
            gpu_registrars: BTreeSet::new(),
            next_gpu_scope: 0,
            loops: BTreeMap::new(),
            exprs: BTreeMap::new(),
            defers: BTreeMap::new(),
            places: BTreeMap::new(),
            writeback_outputs: params
                .iter()
                .filter(|p| {
                    p.writeback_sources().next().is_some()
                        || capture_bindings.exit_slots.contains(&p.local)
                })
                .map(|p| Slot::Local(p.local))
                .collect(),
            task_inputs: None,
        }
    }

    fn env(&self) -> &GenericParams {
        self.refinements.last().unwrap_or(self.generics)
    }

    fn node(&mut self, event: Event) -> Node {
        let id = self.graph.len();
        self.graph.push(Instruction {
            event,
            next: Vec::new(),
        });
        id
    }

    // YieldShape checks at most once and cleanup-only resumption. For the
    // other half, no normal exit may be reachable before the first yield.
    fn require_yield(&self, entry: Node) -> Result<()> {
        let mut seen = vec![false; self.graph.len()];
        let mut pending = vec![entry];
        while let Some(node) = pending.pop() {
            if seen[node] || self.yields.contains(&node) {
                continue;
            }
            seen[node] = true;
            let instruction = &self.graph[node];
            if let Event::Exit { span, exit, .. } = instruction.event
                && exit != Exit::Fail
            {
                return Err(
                    Diagnostic::invalid("V1010", "always accessor exits without yielding").at(span),
                );
            }
            pending.extend(&instruction.next);
        }
        Ok(())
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

    fn protect_exit(&mut self, payload: Option<Slot>) {
        // The caller still owns published loans, even if a destination isn't
        // read again in this body. Keep them live through deferred cleanup.
        self.emit(Event::Use(
            self.writeback_outputs
                .iter()
                .copied()
                .chain(payload)
                .collect(),
        ));
    }

    fn current_scope(&mut self) -> &mut Vec<Cleanup> {
        self.cleanup.last_mut().unwrap()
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
        && program.impls_for_trait(trait_id).iter().any(|&impl_id| {
            let imp = &program.impls[impl_id.0];
            types::types_overlap(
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
    if program
        .gpu
        .kind(&ty)
        .is_some_and(super::gpu::GpuType::owns_resource)
        || may_have_custom_drop(program, env, &ty)
    {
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
        Type::Arena | Type::Box(_) | Type::List(_) | Type::Deque(_) | Type::Map { .. } => true,
        Type::Tuple(types) => types.iter().any(component),
        Type::Array { elem, len } => len.as_const_integer() != Some(0) && component(&elem),
        Type::Option(elem) => component(&elem),
        Type::Result { ok, err } => component(&ok) || component(&err),
        Type::Closure(shape) => shape
            .fields
            .iter()
            .any(|(acquisition, ty)| *acquisition == Acquisition::Move && component(ty)),
        _ => false,
    }
}
// Publishers contribute facts without seeing a declaration-order-dependent
// prefix of the invariant set. Once all bodies are available, run the
// transition analysis on the original ownership CFGs (including closures),
// never on syntax or on a specialization.
#[derive(Clone, Default)]
pub(super) struct ProviderChecks {
    pub enabled: bool,
    invariants: Vec<Invariant>,
    bodies: Vec<ProviderBody>,
    defaults: provider::Summaries,
}

#[derive(Clone)]
struct ProviderBody {
    entry: Node,
    initial: State,
    records: provider::Records,
    graph: Vec<Instruction>,
    generics: GenericParams,
    params: Vec<CheckedParam>,
    locals: Vec<CheckedLocal>,
    from: Vec<DependencySource>,
    captures: CaptureBindings,
    task_inputs: Option<TaskInputs>,
    is_drop: bool,
}

impl ProviderChecks {
    pub(super) fn validate(self, program: &mut CheckedProgram) -> Result<()> {
        if self.invariants.is_empty() {
            return Ok(());
        }
        let mut invariants = self.invariants;
        for inv in &mut invariants {
            inv.resolve_defaults(program, &self.defaults)?;
        }
        program.provider_invariants = invariants;
        loop {
            let mut derived = Vec::new();
            for body in &self.bodies {
                let live = liveness(&body.graph);
                let states = Analyzer {
                    program,
                    live: &live,
                    graph: &body.graph,
                    generics: &body.generics,
                    params: &body.params,
                    locals: &body.locals,
                    from: &body.from,
                    captures: &body.captures,
                    task_inputs: body.task_inputs.as_ref(),
                    is_drop: body.is_drop,
                }
                .solve(body.entry, body.initial.clone())?;
                derived.extend(provider::establish(
                    &body.graph,
                    &body.captures,
                    &body.records,
                    &states,
                )?);
            }
            // Exit sites and checked record identities never change during replay.
            assert_eq!(derived.len(), program.provider_invariants.len());
            let mut changed = false;
            for (current, next) in program.provider_invariants.iter_mut().zip(derived) {
                if *current != next {
                    let previous = current.clone();
                    current.widen(next);
                    changed |= *current != previous;
                }
            }
            if !changed {
                return Ok(());
            }
        }
    }
}

struct Analyzer<'a> {
    captures: &'a CaptureBindings,
    program: &'a CheckedProgram,
    generics: &'a GenericParams,
    graph: &'a [Instruction],
    live: &'a [analysis::Live<'a>],
    params: &'a [CheckedParam],
    locals: &'a [CheckedLocal],
    from: &'a [DependencySource],
    task_inputs: Option<&'a TaskInputs>,
    is_drop: bool,
}
