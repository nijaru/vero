//! Ownership dataflow on Generic MIR. Storage roots use checked local IDs;
//! SSA values and control points are always IDs in the current MIR body.
use crate::mir::{
    self, BlockId, BodyOwner, InstKind, ObligationOp, Terminator, ValueId, semantics as sem,
};
mod dataflow;
use dataflow::{Pass, liveness};
type Body = mir::Body<Type, mir::Generic>;
type Node = (BlockId, usize);
type States = BTreeMap<Node, State>;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Slot {
    Local(LocalId),
    Value(ValueId),
    Pin(ValueId),
    Spill(mir::LocalId),
}

use super::*;
use crate::diag::{Diagnostic, Result};
use std::collections::{BTreeMap, BTreeSet};

mod analysis;
mod contracts;
mod gpu;
mod lending;
mod loans;
pub(crate) use contracts::{CallResult, Contracts, part};
mod provider;

pub(crate) use provider::Invariant;
mod regions;
pub(super) use regions::record_grants;
pub(crate) use regions::{call_parameter, receiver_accesses, shared_access};
mod scope;

pub(crate) use contracts::{Changes, Required, Write};
pub(crate) use gpu::{protect, submission};
pub(super) use loans::loan_carriers;
pub(crate) use loans::may_own_backing;
use loans::{
    alias_backing, carrier_paths, definite_prefix, dereferenced, overlaps, paths_overlap,
    payload_path, projected, refine_variant, span_key, starts_with,
};
pub(crate) use loans::{only_shared_backing, single_exclusive_descriptor};

type Path = Vec<Part>;
/// Resolved storage footprints paired with the loan authority that
/// reaches them through descriptor dereferences.
type ResolvedTargets = Vec<(Footprint, BTreeSet<LoanId>)>;
type FinalTargets = Vec<(Footprint, BTreeSet<LoanId>, bool)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Operand {
    Local(LocalId),
    Expr(ExprId),
}

use LoanProjection as Part;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Footprint {
    pub root: LocalId,
    pub path: Path,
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
    /// The acquisition that borrowed this temporary, and the storage site.
    Temporary(ExprId, Span),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Dependency {
    /// Unresolved until the enclosing traversal dispatches its exit.
    visit_guard: Option<VisitGuard<LocalId>>,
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
    /// The incoming carrier still denotes the same symbolic subpath, even
    /// when its type is opaque. A common bound may mix those subpaths.
    pointwise: bool,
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
pub(crate) enum TransferMode {
    Shape(Box<TransferMode>),
    Project(lending::Key, Box<TransferMode>),
    Apply(lending::Application, Box<TransferMode>),
    Publish(lending::Key, Box<TransferMode>),
    Step(lending::Key),
    EraseBorrow,
    Empty,
    SequenceStorage,
    Region(RegionId),
    Guarded(VisitGuard<LocalId>, Box<TransferMode>),
    VisitBacking,
    VisitFields(Vec<usize>),
    Whole,
    WholeValue,
    ReplacedValue(LocalId),
    Selector(Path),
}

// A direct map loop has an acquired receiver before the visitor
// environment is formed. Forward its backing without capturing the map
// again (which would conflict with a mutable or consuming traversal).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum VisitInput {
    Capture(usize),
    Map(ExprId),
}

#[derive(Clone, Debug)]
pub(crate) struct VisitSource {
    param: VisitInput,
    component: Path,
    mode: TransferMode,
}

/// A write is always checked against the caller's contract, even when
/// overwritten before the visitor returns. Only surviving writes flow on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum VisitGuard<T> {
    Transient,
    Exit(T),
}

/// A captured-to-captured writeback observed in a scoped closure body.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct CaptureWriteback {
    /// Exit indices refer to capture parameters, not caller locals.
    visit_guard: Option<VisitGuard<usize>>,
    assignment: bool,
    param: VisitInput,
    mode: TransferMode,
}

impl Analyzer<'_> {
    fn capture_writeback(
        &self,
        target: usize,
        dep: &Dependency,
        assignment: bool,
    ) -> Option<CaptureWriteback> {
        if dep.role != DependencyRole::Provenance {
            return None;
        }
        let BackingOrigin::Known(Origin::Param(source)) = dep.origin else {
            return None;
        };
        if let Some((param, mode)) = self.map_input(source, dep) {
            return Some(CaptureWriteback {
                visit_guard: None,
                assignment,
                param,
                mode,
            });
        }
        if source == target || !self.captures.params.contains(&source) {
            return None;
        }
        let mode = if self.selected_array_backing(source, dep) {
            TransferMode::VisitBacking
        } else if let Some(loan) = &dep.loan {
            if let Some(pos) = loan.backing.path.iter().position(|p| *p == Part::Referent) {
                if pos == 0 {
                    TransferMode::WholeValue
                } else {
                    TransferMode::Selector(loan.backing.path[..pos].to_vec())
                }
            } else if let Some(region) = borrowed_region(dep, &self.params[source]) {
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
        Some(CaptureWriteback {
            visit_guard: None,
            assignment,
            param: VisitInput::Capture(source),
            mode,
        })
    }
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
pub(crate) struct Transfer<S = Operand> {
    pub slot: S,
    pub component: Path,
    pub mode: TransferMode,
    /// Argument place footprint, when the argument is a place.
    pub place: Option<Footprint>,
    /// Slice window over the transferred descriptor: `(start, len)`
    /// relative to the descriptor, each `None` when dynamic/unknown.
    pub window: Option<(Option<i128>, Option<i128>)>,
    /// The call-site coercion synthesized this view's backing loan from
    /// the argument place (e.g. `Array`/`List` to `Span`/`MutSpan`), so a
    /// whole-value storage filter must retain that loan.
    pub coerced: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State {
    values: BTreeMap<Slot, Dependencies>,
    // Definite whole-value moves preserve a receiver binding. Projecting
    // a field or assembling a new aggregate never creates such an alias.
    receivers: BTreeMap<Slot, LocalId>,
    moved: BTreeMap<Footprint, Span>,
    tasks: BTreeSet<scope::DrainLoan>,
    gpu: BTreeSet<gpu::JobLoan>,
}
pub(crate) use scope::TaskInputs;

#[derive(Clone, Debug)]
pub(crate) struct VisitHole {
    pub param: usize,
    pub path: Path,
    pub span: Span,
}

#[derive(Default)]
pub(super) struct Effects {
    pub entry_stores_key: bool,
    pub exit_holes: BTreeMap<LocalId, Vec<VisitHole>>,
    pub capture_requirements: BTreeMap<LocalId, Vec<LendingBound>>,
    pub returned: BTreeSet<usize>,
    pub borrowed_storage: BTreeSet<usize>,
    // Actual sources written to each synthetic traversal exit parameter.
    pub exits: BTreeMap<LocalId, Vec<VisitSource>>,
    // Actual captured-to-captured writebacks observed in a scoped closure body.
    pub writebacks: BTreeMap<LocalId, Vec<CaptureWriteback>>,
}

fn parameter_views(
    program: &CheckedProgram,
    generics: &GenericParams,
    index: usize,
    param: &CheckedParam,
) -> Dependencies {
    incoming_views(
        program,
        generics,
        &param.ty,
        param.local,
        param.span,
        BackingOrigin::Known(Origin::Param(index)),
        LoanId::Parameter(index),
    )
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
                visit_guard: None,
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
                pointwise: true,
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
    is_drop: bool,
    capture_bindings: &CaptureBindings,
    once_captures: &[LocalId],
    task_inputs: Option<TaskInputs>,
    mir: &mut crate::mir::StructuredBody<Type, crate::mir::Generic>,
) -> Result<Effects> {
    let program = &mut checker.checked;
    let body = &mir.0;
    let facts = body.facts();
    let mut exprs = facts.templates.clone();
    let liveness = liveness(body, program, capture_bindings);
    dataflow::warn_unread(
        body,
        &liveness,
        locals,
        &checker.must_use_bindings,
        &mut program.warnings,
    );
    let mut initial = State::default();
    for (index, param) in params.iter().enumerate() {
        let dependencies = parameter_views(program, generics, index, param);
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
        body,
        live: &liveness,
        context: 0,
        params,
        locals,
        from,
        application_depth: lending::application_depth(program, from),
        task_inputs: task_inputs.as_ref(),
        captures: capture_bindings,
        is_drop,
    };
    if capture_bindings.is_closure && body.operations().any(|op| !op.requirements.is_empty()) {
        // Discover definite move chains before validating requirements. The
        // normal solve below still checks every path with the acquired facts.
        let states = analyzer.propagate(initial.clone())?;
        effects.capture_requirements = analyzer.capture_requirements(params, &states);
        for param in params {
            if let Some(bounds) = effects.capture_requirements.get(&param.local) {
                lending::seed(bounds, params, param, &mut initial);
            }
        }
    }
    let seed = checker.provider_checks.enabled.then(|| initial.clone());
    let analysis::Solution {
        states,
        prior_writes,
        mut capture_writes,
        exit_holes,
    } = analyzer.solve(initial)?;
    effects.exit_holes = exit_holes;

    let mut_captures: Vec<_> = capture_bindings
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
        .map(|(index, param)| {
            (
                index,
                param.local,
                analyzer.summarize_at_visit_return(param),
            )
        })
        .collect();
    for (&node @ (bb, i), state) in &states {
        let block = &body.blocks[bb];
        let inst = block.instructions.get(i);
        let assignment = inst.and_then(|inst| facts.stores.get(&inst.id));
        let mut after = state.clone();
        analyzer.apply(node, &mut after, Pass::Summarize)?;
        // Restrict a literal entry visitor's permitted writeback to what
        // it actually publishes, including writes on early exits.
        if capture_bindings.map_source.is_some()
            && let [_, value] = &params[capture_bindings.params.end..]
            && value.intent == ParamIntent::Mut
        {
            effects.entry_stores_key |= after
                .values
                .get(&Slot::Local(value.local))
                .into_iter()
                .flatten()
                .any(|dep| {
                    dep.origin == BackingOrigin::Known(Origin::Param(capture_bindings.params.end))
                });
        }
        if !mut_captures.is_empty() {
            for &(target, local, partitioned) in &mut_captures {
                for dep in after.values.get(&Slot::Local(local)).into_iter().flatten() {
                    if let Some(mut write) =
                        analyzer.capture_writeback(target, dep, assignment.is_some())
                    {
                        let writes = capture_writes.entry(local).or_default();
                        if partitioned {
                            // Surviving effects were collected from partitioned
                            // return states. Check any remaining writes too.
                            if writes
                                .iter()
                                .any(|w| w.param == write.param && w.mode == write.mode)
                            {
                                continue;
                            }
                            write.visit_guard = Some(VisitGuard::Transient);
                        }
                        writes.insert(write);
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
        if inst.is_none()
            && let Some((_, Some(v), _)) = facts.exits.get(&bb)
        {
            for (index, dep) in param_sources(Slot::Value(*v)) {
                effects.returned.insert(index);
                if dep.via.is_none() {
                    effects.borrowed_storage.insert(index);
                }
            }
        }
        if let Some(a) = assignment
            && let root = body.local(a.root)
            && capture_bindings.exit_slots.contains(&root)
        {
            let sources = effects.exits.entry(root).or_default();
            for (source, dep) in param_sources(Slot::Value(a.value)) {
                let (param, mode) = analyzer
                    .visit_source(&states, state, source, dep)
                    .expect("validated traversal exit source");
                sources.push(VisitSource {
                    param,
                    component: dep.component.clone(),
                    mode,
                });
            }
        }
        let params = block
            .params
            .iter()
            .copied()
            .filter(|_| i == 0)
            .map(|v| (v, state));
        for (v, after) in params.chain(inst.and_then(|inst| inst.result).map(|v| (v, &after))) {
            let success = facts.inspected_success.get(&v);
            for id in facts.inspected.get(&v).into_iter().flatten().chain(success) {
                let Some(expr) = exprs.get_mut(id) else {
                    continue;
                };
                if let Some(deps) = after.values.get(&Slot::Value(v)) {
                    let mut payload;
                    let deps = if success == Some(id) {
                        payload = deps.clone();
                        refine_variant(&mut payload, &[], VariantId::Ok, true);
                        &payload
                    } else {
                        deps
                    };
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
                    if expr.ty.may_carry_view(program, generics)
                        || matches!(
                            expr.acquisition,
                            Some(Acquisition::Span | Acquisition::MutSpan)
                        )
                    {
                        expr.origins
                            .extend(deps.iter().filter_map(|value| match value.origin {
                                BackingOrigin::Known(origin)
                                    if value.role == DependencyRole::Provenance =>
                                {
                                    Some(origin)
                                }
                                _ => None,
                            }));
                    }
                }
            }
        }
    }
    let records = provider::records(body, capture_bindings);
    let invariants = provider::establish(body, capture_bindings, &records, &states)?;
    if let Some(initial) = seed {
        checker.provider_checks.invariants.extend(invariants);
        let body = ProviderBody {
            owner: body.owner.clone(),
            initial,
            records,
            generics: generics.clone(),
            params: params.to_vec(),
            locals: locals.to_vec(),
            from: from.to_vec(),
            captures: capture_bindings.clone(),
            task_inputs,
            is_drop,
        };
        provider::summarize_default(
            &mir.0,
            &body,
            &states,
            &mut checker.provider_checks.defaults,
        );
        checker.provider_checks.bodies.push(body);
    }
    let facts = mir.0.semantics.ownership.as_ref().unwrap();
    for (&(bb, i), state) in &states {
        if let Some(inst) = mir.0.blocks[bb].instructions.get(i)
            && let InstKind::Store(store) = inst.kind
            && let Some(a) = facts.stores.get(&inst.id)
            && !a.path.is_empty()
        {
            let place = Footprint {
                root: mir.0.locals[a.root].checked_local.unwrap(),
                path: a.path.clone(),
            };
            if state.moved.keys().any(|m| overlaps(program, m, &place)) {
                mir.0.semantics.stores[store].partial_init = true;
            }
        }
    }
    program.inspected_exprs.extend(exprs.into_values());
    for sources in effects.exits.values_mut() {
        let extra: Vec<VisitSource> = sources
            .iter()
            .flat_map(|src| {
                // The store already captured this visit's dependencies.
                // Only writes from an earlier visit can change its inputs.
                match src.param {
                    VisitInput::Capture(i) => prior_writes.get(&params[i].local),
                    VisitInput::Map(_) => None,
                }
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
    pub is_visitor: bool,
    /// Ordinary capture parameters, after any bound task input and before
    /// invocation arguments. Only these can publish capture writebacks.
    pub params: std::ops::Range<usize>,
    pub map_source: Option<ExprId>,
    pub locals: BTreeMap<CapturePlace, LocalId>,
    /// Enclosing provider types survive erasure of outer storage and replay.
    pub root_types: BTreeMap<LocalId, Type>,
    /// Outer declaration span for each captured parameter local.
    pub decl_spans: BTreeMap<LocalId, Span>,
    /// Regional capture footprints for non-owning scoped closures.
    pub capture_accesses: BTreeMap<usize, Vec<CaptureAccess>>,
    /// Remapped visitor parameters, not the outer frame's local IDs.
    pub exit_slots: BTreeSet<LocalId>,
    /// Actual capture footprints, excluding the item and exit slots.
    pub exit_inputs: BTreeMap<usize, Vec<CaptureAccess>>,
    /// Visitor parameters sharing readiness with an enclosing owner.
    pub owner_captures: BTreeSet<LocalId>,
}

#[derive(Clone, Debug)]
pub(crate) struct ClosureContext {
    pub owner: Option<super::DefinitionOwner>,
    pub task: Option<TaskInputs>,
    pub is_visitor: bool,
    pub capture_count: usize,
    pub owner_captures: BTreeSet<LocalId>,
}
impl walk::Visitor for CaptureBindings {
    fn place(&mut self, place: &mut CheckedPlace) {
        if let Some((capture, local)) = self.locals.iter().find(|(capture, _)| {
            capture.root == place.root
                && capture.fields.len() <= place.projections.len()
                && capture.fields.iter().zip(&place.projections).all(|(field, projection)| matches!(projection, Projection::Field(index) if index == field))
        }) {
            place.root = *local;
            place.projections.drain(..capture.fields.len());
        }
    }
}
impl CaptureBindings {
    pub(super) fn resolve(
        &mut self,
        block: &mut CheckedBlock,
        task: Option<TaskInputs>,
        owner: Option<super::DefinitionOwner>,
    ) -> ClosureContext {
        walk::walk_block(block, self);
        ClosureContext {
            owner,
            task,
            is_visitor: self.is_visitor,
            capture_count: self.params.len(),
            owner_captures: self.owner_captures.clone(),
        }
    }
}
// Profile resolved operations, including implicit argument accesses and defer bodies.
// The closure's ordinary ownership check then treats these as distinct input places.
pub(super) fn captures(
    program: &CheckedProgram,
    generics: &GenericParams,
    locals: &[CheckedLocal],
    block: &mut CheckedBlock,
    is_outer: impl Fn(LocalId) -> bool,
    named: impl Iterator<Item = (LocalId, Span)>,
) -> Result<BTreeMap<CapturePlace, regions::CaptureProfile>> {
    let mut body = crate::mir::lower::capture_body(program, generics, locals, block);
    regions::record_omitted(program, block, &mut body.0, &is_outer);
    regions::capture_profile(&body.0, is_outer, named)
}

pub(crate) fn validate_body(
    program: &CheckedProgram,
    id: FnId,
    body: &crate::mir::Body<Type, crate::mir::Generic>,
) -> Result<()> {
    use crate::mir::{OpenTarget, PendingRoute, Terminator};
    let f = &program.functions[id.0];
    if f.accessor.as_ref().is_some_and(|a| a.always) {
        // Only paths preceding the first yield owe a yield. A failure may skip it.
        let mut pending = vec![(body.entry, None)];
        let mut seen = BTreeSet::new();
        let tables = &body.semantics;
        let facts = tables.ownership.as_ref().unwrap();
        while let Some((bb, failed)) = pending.pop() {
            if !seen.insert((bb, failed)) {
                continue;
            }
            let transfer = facts.exits.get(&bb);
            if let Some((exit, _, span)) = transfer {
                match exit {
                    Exit::Fail => continue,
                    Exit::Return | Exit::ReturnOk | Exit::ReturnNone | Exit::Report => {
                        return Err(Diagnostic::invalid(
                            "V1010",
                            "always accessor exits without yielding",
                        )
                        .at(*span));
                    }
                    _ => (),
                }
            }
            match &body.blocks[bb].terminator {
                Terminator::Yield { .. } => (),
                Terminator::OpenAccessor(open) => {
                    let plan = &tables.opens[*open];
                    let OpenTarget::Call { hit, finish, .. } = &plan.target else {
                        unreachable!("generic accessor")
                    };
                    pending.push((hit.target, None));
                    // The finish block is shared with resumed hits. Direct completion
                    // selects only Miss; a fallible always provider returned Err.
                    if !plan.always || plan.fallible {
                        let finish = &body.blocks[finish.target];
                        let Terminator::DispatchPending(d) = finish.terminator else {
                            unreachable!("accessor finish")
                        };
                        let dispatch = &tables.dispatches[d];
                        for arm in &dispatch.arms {
                            if tables.pending_specs[dispatch.spec].routes[arm.route_index as usize]
                                .route
                                == PendingRoute::Miss
                            {
                                pending.push((
                                    arm.edge.target,
                                    if plan.always && plan.fallible {
                                        finish.params.last().copied()
                                    } else {
                                        None
                                    },
                                ));
                            }
                        }
                    }
                }
                Terminator::Goto(edge) if failed.is_some() => {
                    let forwarded = edge
                        .arguments
                        .iter()
                        .position(|v| Some(*v) == failed)
                        .map(|i| body.blocks[edge.target].params[i]);
                    pending.push((edge.target, forwarded));
                }
                Terminator::Branch { no, .. }
                    if failed.is_some()
                        && facts.refinements.get(&(bb, 0)).is_some_and(|rs| {
                            rs.iter()
                                .any(|r| Some(r.source) == failed && r.tag == VariantId::Ok)
                        }) =>
                {
                    pending.push((no.target, None))
                }
                Terminator::DispatchPending(d) => {
                    let dispatch = &tables.dispatches[*d];
                    for arm in &dispatch.arms {
                        // A return or failure has already been checked before cleanup.
                        if matches!(
                            tables.pending_specs[dispatch.spec].routes[arm.route_index as usize]
                                .route,
                            PendingRoute::Normal
                                | PendingRoute::Exit(Exit::Break(_) | Exit::Continue(_))
                        ) {
                            pending.push((arm.edge.target, None));
                        }
                    }
                }
                Terminator::Complete { .. } | Terminator::Return(_) => {
                    return Err(Diagnostic::invalid(
                        "V1010",
                        "always accessor exits without yielding",
                    )
                    .at(f.body.span));
                }
                t => pending.extend(t.successors(tables).into_iter().map(|b| (b, None))),
            }
        }
    }
    regions::check_grants(program, &f.params, body)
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

pub(crate) fn may_need_drop(program: &CheckedProgram, env: &GenericParams, ty: &Type) -> bool {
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
// transition analysis on the original Generic MIR bodies (including closures),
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
    owner: BodyOwner,
    initial: State,
    records: provider::Records,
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
                let mir = match body.owner {
                    BodyOwner::Function { id, .. } => &program.mir.functions[&id].0,
                    BodyOwner::Test { index, .. } => &program.mir.tests[&index].0,
                };
                let live = liveness(mir, program, &body.captures);
                let states = Analyzer {
                    program,
                    live: &live,
                    context: 0,
                    body: mir,
                    generics: &body.generics,
                    params: &body.params,
                    locals: &body.locals,
                    from: &body.from,
                    application_depth: lending::application_depth(program, &body.from),
                    captures: &body.captures,
                    task_inputs: body.task_inputs.as_ref(),
                    is_drop: body.is_drop,
                }
                .solve(body.initial.clone())?
                .states;
                derived.extend(provider::establish(
                    mir,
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

#[derive(Clone, Copy)]
struct Analyzer<'a> {
    captures: &'a CaptureBindings,
    program: &'a CheckedProgram,
    generics: &'a GenericParams,
    body: &'a Body,
    live: &'a dataflow::Liveness<'a>,
    context: usize,
    params: &'a [CheckedParam],
    locals: &'a [CheckedLocal],
    from: &'a [DependencySource],
    application_depth: usize,
    task_inputs: Option<&'a TaskInputs>,
    is_drop: bool,
}
