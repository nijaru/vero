//! Generic-only ownership inputs. Instructions supply ordering and control flow.
use super::*;
use crate::checked::{ExprId, LoanProjection as Part};

#[derive(Clone, Debug, Default)]
pub struct Ownership {
    pub accesses: BTreeMap<ValueId, AccessGroup>,
    /// Resolved receiver obligations with no executable instruction (e.g.
    /// a defer in a trapping scope). The flag denotes a whole receiver call.
    pub omitted_grants: Vec<(crate::checked::LocalId, crate::checked::CaptureAccess, bool)>,
    /// Fallible `with` results whose tag selects Miss (Err) or Normal (Ok).
    pub accessor_results: BTreeMap<ValueId, PendingExitId>,
    /// Logical acquisitions without an additional physical load (pins and visits).
    pub snapshots: BTreeSet<ValueId>,
    /// Borrow the already computed prefix until the next index has been evaluated.
    pub index_pins: BTreeMap<(BlockId, usize), Vec<(AccessGroup, ValueId)>>,
    /// Parameters that can publish to the caller even when not read after a write.
    pub writeback_outputs: Box<[LocalId]>,
    /// One template per checked expression, even for repeated defer expansions.
    pub templates: BTreeMap<ExprId, crate::checked::InspectedExpr>,
    /// A block and its tail can share a value. Keep every inspection site.
    pub inspected: BTreeMap<ValueId, Vec<ExprId>>,
    /// Tail forwarding has no SSA result for `?`; inspect only the Ok payload.
    pub inspected_success: BTreeMap<ValueId, ExprId>,
    pub inspected_instructions: BTreeMap<InstId, ExprId>,
    pub calls: BTreeMap<CallId, Operation>,
    pub environments: BTreeMap<EnvironmentId, Environment>,
    pub projections: BTreeMap<OpenId, Operation>,
    pub spawns: BTreeMap<ValueId, SpawnPlan>,
    /// The destructor observes the old backing before this drop or overwrite.
    pub drop_uses: BTreeMap<InstId, LocalId>,
    /// Spilled temporary backing local -> the temporary value whose `ValueFlow::temporary` it backs.
    pub temp_backing_values: BTreeMap<LocalId, ValueId>,
    /// A failed guard may have changed the source place of this scrutinee.
    pub guarded: BTreeSet<ValueId>,
    pub stores: BTreeMap<InstId, Assignment>,
    pub expressions: BTreeMap<ValueId, ExprId>,
    pub exits: BTreeMap<BlockId, (Exit, Option<ValueId>, Span)>,
    pub refinements: BTreeMap<(BlockId, usize), Vec<Refinement>>,
    pub flows: BTreeMap<ValueId, ValueFlow>,
    pub indices: BTreeMap<ValueId, IndexRead>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexRead {
    pub base: PlaceId,
    pub borrow_storage: bool,
    pub source: Option<ValueId>,
    pub single_descriptor: bool,
    pub part: Part,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refinement {
    pub source: ValueId,
    pub place: Option<(LocalId, Vec<Part>)>,
    pub tag: VariantId,
    pub matches: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValueFlow {
    /// Structural projections still identify aliases when no provenance flows.
    pub structural_only: bool,
    /// Infallible propagation has no branch edge to hold its refinement.
    pub refinement: Option<Refinement>,
    pub inputs: Vec<(Vec<Part>, ValueId, Vec<Part>)>,
    pub static_origin: bool,
    pub temporary: Option<(ExprId, Span)>,
    pub record: Option<(crate::checked::StructId, BTreeMap<usize, Span>)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessGroup {
    pub expr: ExprId,
    pub root: LocalId,
    pub base_len: usize,
    pub whole_receiver: bool,
    pub deref_projections: Box<[usize]>,
    pub accesses: Box<[Access]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    pub path: Vec<Part>,
    pub acquisition: Acquisition,
    pub span: Span,
    pub carry: bool,
    pub descriptor: bool,
    pub shared_backing: bool,
    pub lifetime_only: bool,
    pub loan: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Value(ValueId),
    Local(LocalId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub source: Source,
    pub component: Vec<Part>,
    pub(crate) mode: crate::checked::ownership::TransferMode,
    pub place: Option<(LocalId, Vec<Part>)>,
    pub window: Option<(Option<i128>, Option<i128>)>,
    pub coerced: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Requirement {
    pub argument: ValueId,
    pub allowed: Vec<Transfer>,
    pub span: Span,
    pub bound: crate::checked::LendingBound,
    pub projection: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Writeback {
    pub argument: ValueId,
    pub captured_assignment: Option<bool>,
    pub place: Option<(LocalId, Vec<Part>)>,
    pub deref_projections: Vec<usize>,
    pub carriers: Vec<Vec<Part>>,
    pub sources: Vec<Vec<Part>>,
    pub incoming: Vec<Transfer>,
    pub rebind: Option<ExprId>,
    pub descriptor: bool,
    pub span: Span,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElementWrite {
    pub sources: Vec<RegionId>,
    pub path: Vec<Part>,
    pub elem: Box<Type>,
    pub span: Span,
    pub recurse: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisitMove {
    pub root: LocalId,
    pub path: Vec<Part>,
    pub span: Span,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Operation {
    pub visit_moves: Vec<VisitMove>,
    pub visit_holes: Vec<(LocalId, VisitMove)>,
    pub requirements: Vec<Requirement>,
    pub writebacks: Vec<Writeback>,
    /// Accessor publication observes the final binding on release, not at open.
    pub release_writebacks: Vec<Writeback>,
    pub element_writes: Vec<(ValueId, ElementWrite)>,
    pub result_transfers: Vec<Transfer>,
    pub carriers: Vec<(Vec<Part>, bool)>,
    pub visit_result: Vec<(LocalId, ValueId, Vec<Transfer>)>,
    pub split: Option<(ValueId, Option<i128>)>,
    pub gpu_admit: Option<Vec<ValueId>>,
    pub gpu_wait: Option<ValueId>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub dependent: bool,
    pub captures: Operation,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnPlan {
    pub result_paths: Vec<Vec<Part>>,
    pub returned: Vec<usize>,
    pub external_backing: Option<BTreeSet<crate::checked::LocalId>>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    pub expr: ExprId,
    pub root: LocalId,
    pub path: Vec<Part>,
    pub deref_projections: Box<[usize]>,
    pub requires_live: bool,
    pub identity_store: bool,
    pub alias: bool,
    pub replaced: Option<ValueId>,
    pub span: Span,
    pub value_span: Span,
    pub value: ValueId,
}
