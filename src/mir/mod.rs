//! Vero Mid-level Intermediate Representation (MIR).
//!
//! Generic MIR is the authoritative executable form of a checked Vero program.
//! The representation is parametric over its type domain (`MirTypeEnv::Ty`) so
//! Stage 1 (concrete specialization) and Stage 4 (pre-specialization Generic
//! MIR) share one builder and one verifier, with native-only tables kept
//! outside `mir::Body`.

pub mod device;
pub mod fmt;
mod lane;
pub mod lower;
pub mod semantics;
pub mod verify;

use crate::checked::{
    Acquisition, BinaryOp, BuiltinOp, Constant, Exit, ExprId, FnId, ParamIntent, RegionId,
    StructId, TraitId, Type, UnaryOp, VariantId,
};
use crate::diag::Span;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::marker::PhantomData;
use std::ops::{Index, IndexMut};

/// Dense arena keyed by a typed 32-bit index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexVec<I, T> {
    raw: Vec<T>,
    _marker: PhantomData<fn() -> I>,
}

impl<I: Idx, T> Default for IndexVec<I, T> {
    fn default() -> Self {
        Self::new()
    }
}

pub trait Idx: Copy + Eq + Ord + Debug {
    fn new(index: usize) -> Self;
    fn index(self) -> usize;
}

impl<I: Idx, T> IndexVec<I, T> {
    pub fn new() -> Self {
        Self {
            raw: Vec::new(),
            _marker: PhantomData,
        }
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            raw: Vec::with_capacity(capacity),
            _marker: PhantomData,
        }
    }

    pub fn push(&mut self, value: T) -> I {
        let id = I::new(self.raw.len());
        self.raw.push(value);
        id
    }

    pub fn len(&self) -> usize {
        self.raw.len()
    }

    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    pub fn get(&self, id: I) -> Option<&T> {
        self.raw.get(id.index())
    }

    pub fn get_mut(&mut self, id: I) -> Option<&mut T> {
        self.raw.get_mut(id.index())
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.raw.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.raw.iter_mut()
    }

    pub fn iter_enumerated(&self) -> impl Iterator<Item = (I, &T)> {
        self.raw.iter().enumerate().map(|(i, v)| (I::new(i), v))
    }

    pub fn as_slice(&self) -> &[T] {
        &self.raw
    }
}

impl<I: Idx, T> Index<I> for IndexVec<I, T> {
    type Output = T;

    fn index(&self, index: I) -> &Self::Output {
        &self.raw[index.index()]
    }
}

impl<I: Idx, T> IndexMut<I> for IndexVec<I, T> {
    fn index_mut(&mut self, index: I) -> &mut Self::Output {
        &mut self.raw[index.index()]
    }
}

macro_rules! define_mir_ids {
    ($($name:ident),* $(,)?) => {
        $(
            #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
            pub struct $name(pub u32);

            impl Idx for $name {
                #[inline]
                fn new(index: usize) -> Self {
                    Self(u32::try_from(index).expect("MIR arena index overflow"))
                }

                #[inline]
                fn index(self) -> usize {
                    self.0 as usize
                }
            }
        )*
    };
}

define_mir_ids!(
    LocalId,
    ValueId,
    PlaceId,
    BlockId,
    InstId,
    ScopeId,
    ObligationId,
    AccessId,
    StoreId,
    CallId,
    EnvironmentId,
    ExitSiteId,
    ConstantId,
    CheckedOpId,
    OpenId,
    YieldId,
    ResumeId,
    DispatchId,
    TrapId,
    PendingExitId,
    OriginId,
    ComptimeBranchId,
    ComptimeLoopId,
);

/// Body phase marker: pre-specialization generic MIR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Generic;

/// Body phase marker: post-specialization concrete MIR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Specialized;

pub trait Phase: Clone + Copy + Debug + Eq {
    const IS_SPECIALIZED: bool;
}
impl Phase for Generic {
    const IS_SPECIALIZED: bool = false;
}
impl Phase for Specialized {
    const IS_SPECIALIZED: bool = true;
}

/// Type-domain adapter separating `mir::Body` from `NativeProgram`.
pub trait MirTypeEnv {
    type Ty: Clone + Eq + Debug;

    fn is_generic(&self) -> bool {
        false
    }
    fn resolve_type(&self, ty: &Type) -> Self::Ty;
    fn void_ty(&self) -> Self::Ty;
    fn bool_ty(&self) -> Self::Ty;
    fn int_ty(&self) -> Self::Ty;
    fn ptr_ty(&self) -> Self::Ty;
    fn is_void(&self, ty: &Self::Ty) -> bool;
    fn format_ty(&self, ty: &Self::Ty) -> String;
    fn checked_type<'a>(&self, ty: &'a Self::Ty) -> &'a Type;
    fn program(&self) -> &crate::checked::CheckedProgram;
}

pub type ConcreteTypeEnv<'p> = CheckedTypeEnv<'p, false>;
pub type GenericTypeEnv<'p> = CheckedTypeEnv<'p, true>;

#[derive(Clone, Copy)]
pub struct CheckedTypeEnv<'p, const GENERIC: bool> {
    pub program: &'p crate::checked::CheckedProgram,
}

impl<'p, const GENERIC: bool> CheckedTypeEnv<'p, GENERIC> {
    pub fn new(program: &'p crate::checked::CheckedProgram) -> Self {
        Self { program }
    }
}

impl<const GENERIC: bool> MirTypeEnv for CheckedTypeEnv<'_, GENERIC> {
    fn is_generic(&self) -> bool {
        GENERIC
    }
    type Ty = Type;
    fn checked_type<'a>(&self, ty: &'a Type) -> &'a Type {
        ty
    }
    fn program(&self) -> &crate::checked::CheckedProgram {
        self.program
    }

    fn resolve_type(&self, ty: &Type) -> Self::Ty {
        ty.clone()
    }

    fn void_ty(&self) -> Self::Ty {
        Type::Void
    }

    fn bool_ty(&self) -> Self::Ty {
        Type::Bool
    }

    fn int_ty(&self) -> Self::Ty {
        Type::Int
    }

    fn ptr_ty(&self) -> Self::Ty {
        Type::RawPtr(true, Box::new(Type::CVoid))
    }

    fn is_void(&self, ty: &Self::Ty) -> bool {
        matches!(ty, Type::Void | Type::Never)
    }

    fn format_ty(&self, ty: &Self::Ty) -> String {
        format_checked_type(self.program, ty)
    }
}

pub fn format_checked_type(program: &crate::checked::CheckedProgram, ty: &Type) -> String {
    match ty {
        Type::Void => "void".into(),
        Type::Never => "never".into(),
        Type::Bool => "bool".into(),
        Type::I8 => "i8".into(),
        Type::U8 => "u8".into(),
        Type::I16 => "i16".into(),
        Type::U16 => "u16".into(),
        Type::I32 => "i32".into(),
        Type::U32 => "u32".into(),
        Type::Int => "int".into(),
        Type::UInt => "uint".into(),
        Type::I64 => "i64".into(),
        Type::U64 => "u64".into(),
        Type::F32 => "f32".into(),
        Type::F64 => "f64".into(),
        Type::Str => "Str".into(),
        Type::Text => "Text".into(),
        Type::TextBuilder => "TextBuilder".into(),
        Type::Scope => "Scope".into(),
        Type::TaskHandle(inner) => format!("TaskHandle[{}]", format_checked_type(program, inner)),
        Type::Option(inner) => format!("Option[{}]", format_checked_type(program, inner)),
        Type::Result { ok, err } => format!(
            "Result[{}, {}]",
            format_checked_type(program, ok),
            format_checked_type(program, err)
        ),
        Type::Tuple(elems) => {
            let parts: Vec<_> = elems
                .iter()
                .map(|t| format_checked_type(program, t))
                .collect();
            format!("({})", parts.join(", "))
        }
        Type::Array { elem, len } => {
            format!(
                "[{}; {}]",
                format_checked_type(program, elem),
                format_checked_type(program, len)
            )
        }
        Type::Span(elem) => format!("view [{}]", format_checked_type(program, elem)),
        Type::MutSpan(elem) => format!("mut [{}]", format_checked_type(program, elem)),
        Type::List(elem) => format!("List[{}]", format_checked_type(program, elem)),
        Type::Struct(id, args) => {
            let name = program
                .structs
                .get(id.0)
                .map(|s| s.name.as_str())
                .unwrap_or("Struct");
            if args.is_empty() {
                name.into()
            } else {
                let parts: Vec<_> = args
                    .iter()
                    .map(|t| format_checked_type(program, t))
                    .collect();
                format!("{name}[{}]", parts.join(", "))
            }
        }
        Type::Enum(id, args) => {
            let name = program
                .enums
                .get(id.0)
                .map(|e| e.name.as_str())
                .unwrap_or("Enum");
            if args.is_empty() {
                name.into()
            } else {
                let parts: Vec<_> = args
                    .iter()
                    .map(|t| format_checked_type(program, t))
                    .collect();
                format!("{name}[{}]", parts.join(", "))
            }
        }
        Type::Range(inner) => format!("Range[{}]", format_checked_type(program, inner)),
        Type::Mut(inner) => format!("mut {}", format_checked_type(program, inner)),
        Type::Box(inner) => format!("Box[{}]", format_checked_type(program, inner)),
        Type::Param(p) => format!("T{p}"),
        Type::Const(c) => format!("{c:?}"),
        other => format!("{other:?}"),
    }
}

/// MIR value type: either an ordinary program type `Ty`, an address of a place,
/// a typed affine pending exit, or a suspension yield-site selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirTy<Ty> {
    Value(Ty),
    PlaceRef(Ty),
    PendingExit(PendingExitId),
    SiteTag(OpenId),
    /// Internal runtime registrar handle (e.g., GPU drain scope slot).
    GpuScopeSlot,
}

impl<Ty> MirTy<Ty> {
    pub fn as_value(&self) -> Option<&Ty> {
        match self {
            Self::Value(ty) => Some(ty),
            _ => None,
        }
    }
}

/// Stable owner identity for a MIR body.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BodyOwner {
    Function { id: FnId, name: String },
    Test { index: usize, name: String },
}

/// Local storage slot inside a MIR body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Local<Ty> {
    pub name: String,
    pub ty: Ty,
    pub kind: LocalKind,
    pub checked_local: Option<crate::checked::LocalId>,
    pub mutable: bool,
    pub borrowed: bool,
    pub origin: OriginId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalKind {
    Param { index: usize, intent: ParamIntent },
    User,
    Temp,
    ProjectionBinding { activation: OpenId },
    SiteTag { activation: OpenId },
    ScopeRegistrar,
    GpuRegistrar { scope_id: usize },
    CancelContext { expr_id: ExprId },
}

/// Definition site of an SSA value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueDef<Ty> {
    pub ty: MirTy<Ty>,
    pub kind: ValueKind,
    pub origin: OriginId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    BlockParam { block: BlockId, index: u32 },
    Inst { block: BlockId, inst: InstId },
}

/// Place rooted at a local with checked projections.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place<Ty> {
    pub root: LocalId,
    pub projections: Box<[PlaceProjection<Ty>]>,
    pub ty: Ty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlaceProjection<Ty> {
    Field(usize),
    VariantPayload {
        variant: VariantId,
        field: usize,
    },
    Index {
        index: ValueId,
        proven_in_bounds: bool,
    },
    DerefBox,
    DerefPlaceRef,
    Region(RegionId),
    Column(usize, Ty),
}

/// Control-flow edge carrying block arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    pub target: BlockId,
    pub arguments: Box<[ValueId]>,
}

impl Edge {
    pub fn goto(target: BlockId) -> Self {
        Self {
            target,
            arguments: Box::new([]),
        }
    }

    pub fn with_args(target: BlockId, arguments: impl Into<Box<[ValueId]>>) -> Self {
        Self {
            target,
            arguments: arguments.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantEdge {
    pub variant: VariantId,
    pub edge: Edge,
}

/// A basic block in SSA block-parameter form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub params: Vec<ValueId>,
    pub instructions: Vec<Inst>,
    pub terminator: Terminator,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inst {
    pub id: InstId,
    pub result: Option<ValueId>,
    pub kind: InstKind,
    pub origin: OriginId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstKind {
    Constant(ConstantId),
    Unary(UnaryOp, ValueId),
    Binary(BinaryOp, ValueId, ValueId),
    Aggregate(AggregateKind, Box<[ValueId]>),
    Project {
        base: ValueId,
        projection: ValueProjection,
    },
    /// Load/copy/move/borrow/span acquisition from a place.
    Acquire(AccessId),
    /// Direct address of a place (`PlaceRef`).
    AddressOf(PlaceId),
    /// Refine the checked nullable address on the hit arm of a builtin accessor.
    PresentAddress {
        address: ValueId,
        activation: Option<OpenId>,
    },
    /// Store to a place (`StorePlan`).
    Store(StoreId),
    /// Checked indexed element load (preserves proven-in-bounds flag).
    LoadIndex {
        base: PlaceId,
        index: ValueId,
        proven_in_bounds: bool,
    },
    /// Indexed store through a receiver address checked before the operands.
    StoreIndex {
        base: ValueId,
        index: ValueId,
        value: ValueId,
        proven_in_bounds: bool,
    },
    /// Sequence/span view over a place (`[T; N]` / `List[T]` -> `Span` / `MutSpan`).
    MakeSpan {
        place: PlaceId,
        mutable: bool,
    },
    /// Construct a closure environment.
    MakeEnvironment(EnvironmentId),
    /// Direct/builtin/callable/trait call.
    Call(CallId),
    /// Spawn a task into a scope registrar.
    Spawn {
        registrar: ValueId,
        task_env: ValueId,
        direct: FnId,
    },
    /// Join a task handle.
    JoinTask(ValueId),
    /// Construct a typed affine pending exit value.
    BeginExit {
        site: ExitSiteId,
        spec: PendingExitId,
        route_index: u32,
        payload: Option<ValueId>,
    },
    /// Dominating transformation recording pre-existing cancellation on a
    /// pending exit before cancelling the crossed scope registrar.
    PrepareCrossing {
        pending: ValueId,
        scope: LocalId,
    },
    /// Convert a pending exit from an inner activation's spec into an outer
    /// activation's spec (preserving payload and cancellation receipt).
    ForwardPending {
        pending: ValueId,
        from_spec: PendingExitId,
        to_spec: PendingExitId,
        route_map: Box<[(u32, u32)]>,
    },
    /// Extract the payload of a known route from a pending exit value after dispatch.
    ExtractPendingPayload {
        pending: ValueId,
        spec: PendingExitId,
        route_index: u32,
    },
    /// Inspect the discriminant of a sum/Option/Result value as a `bool` (`tag == variant`).
    IsVariant {
        value: ValueId,
        variant: VariantId,
    },
    /// Extract a field from a variant payload of a sum/Option/Result value.
    VariantField {
        value: ValueId,
        variant: VariantId,
        field: usize,
    },
    /// Explicit obligation / lifetime / retirement effect.
    Effect(ObligationOp),
    /// Compute-only / device-only operation (retained in structured MIR).
    Device(DeviceInst),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepeatLen {
    Concrete(u64),
    Symbolic(Box<Type>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AggregateKind {
    Tuple,
    Array,
    Repeat(RepeatLen),
    Record(StructId),
    Variant(VariantId),
    Range { inclusive: bool, open: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueProjection {
    Field(usize),
    TupleIndex(usize),
    RangeStart,
    RangeEnd,
    RangeInclusive,
    RangeOpen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObligationOp {
    IterationInvariant {
        entry: BlockId,
    },
    EndStep {
        receiver: ValueId,
        span: Span,
    },
    BindProjection {
        activation: OpenId,
        binding: LocalId,
        receiver: ValueId,
        map: Option<(PlaceId, Box<[usize]>)>,
    },
    BindAlias {
        local: LocalId,
        source: ValueId,
        from: Box<[crate::checked::LoanProjection]>,
    },
    LiveUses(Box<[ValueId]>),
    /// Initialize a lexical scope or cleanup context.
    EnterScope {
        registrar: LocalId,
        deadline: Option<ValueId>,
    },
    EnterCancelContext {
        slot: LocalId,
        deadline: ValueId,
    },
    ExitCancelContext {
        slot: LocalId,
    },
    CancelScope {
        registrar: LocalId,
    },
    DrainScope {
        registrar: LocalId,
    },
    /// Initialize an empty GPU drain list slot for a lexical block.
    InitGpuScope {
        slot: LocalId,
    },
    /// Drain a GPU scope registrar. `pending` is `None` on normal completion
    /// and `Some(v)` where `v` is a dominating `PendingExit` value on early exit.
    DrainGpu {
        slot: LocalId,
        pending: Option<ValueId>,
    },
    /// Semantic drop of an initialized local.
    DropLocal {
        local: LocalId,
    },
    /// Semantic drop of an owned SSA value.
    DropValue {
        value: ValueId,
    },
    /// End of a local's storage lifetime.
    StorageDead {
        local: LocalId,
    },
    /// End of a projection binding's active loan.
    EndProjection {
        activation: OpenId,
        binding: LocalId,
    },
    /// Mark a place protected before cleanup.
    ProtectPlace {
        place: PlaceId,
        site: ExitSiteId,
    },
    /// Entry-point diagnostic reporting for a `Result` error.
    ReportError {
        value: ValueId,
    },
}

impl ObligationOp {
    pub(crate) fn analysis_only(&self) -> bool {
        matches!(
            self,
            Self::StorageDead { .. }
                | Self::ProtectPlace { .. }
                | Self::IterationInvariant { .. }
                | Self::EndStep { .. }
                | Self::BindProjection { .. }
                | Self::BindAlias { .. }
                | Self::LiveUses(_)
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceInst {
    Barrier { workgroup: bool },
    GlobalLaneId,
    TotalLanes,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Terminator {
    Goto(Edge),
    ComptimeBranch(ComptimeBranchId),
    Branch {
        condition: ValueId,
        yes: Edge,
        no: Edge,
    },
    SwitchVariant {
        value: ValueId,
        arms: Box<[VariantEdge]>,
        default: Option<Edge>,
    },
    /// Checked arithmetic/bounds/conversion operation with explicit trap edge.
    Checked {
        operation: CheckedOpId,
        success: Edge,
        trap: Edge,
    },
    /// Open an affine accessor activation.
    OpenAccessor(OpenId),
    /// Standalone provider: the caller supplies the pending exit on resumption.
    Yield {
        address: ValueId,
        resume: Edge,
    },
    Complete {
        pending: ValueId,
        result: Option<ValueId>,
    },
    /// Yield a projected place from an active accessor to its caller body.
    AccessorYield(YieldId),
    /// Resume a suspended accessor activation with a typed pending exit.
    Resume(ResumeId),
    /// Dispatch a typed pending exit after provider or cleanup completion.
    DispatchPending(DispatchId),
    Return(Option<ValueId>),
    Trap(TrapId),
    Unreachable,
}

impl Terminator {
    pub fn successors(&self, tables: &SemanticTables<impl Clone>) -> Vec<BlockId> {
        let mut out = Vec::new();
        match self {
            Self::Goto(e) | Self::Yield { resume: e, .. } => out.push(e.target),
            Self::Complete { .. } => {}
            Self::ComptimeBranch(id) => {
                if let Some(p) = tables.comptime_branches.get(*id) {
                    out.extend([p.yes.target, p.no.target]);
                }
            }
            Self::Branch { yes, no, .. } => {
                out.push(yes.target);
                out.push(no.target);
            }
            Self::SwitchVariant { arms, default, .. } => {
                for arm in arms {
                    out.push(arm.edge.target);
                }
                if let Some(d) = default {
                    out.push(d.target);
                }
            }
            Self::Checked { success, trap, .. } => {
                out.push(success.target);
                out.push(trap.target);
            }
            Self::OpenAccessor(id) => {
                if let Some(open) = tables.opens.get(*id) {
                    out.extend(open.edges().map(|e| e.target));
                }
            }
            Self::AccessorYield(id) => {
                if let Some(y) = tables.yields.get(*id) {
                    out.push(y.caller_body.target);
                }
            }
            Self::Resume(id) => {
                if let Some(r) = tables.resumes.get(*id) {
                    for target in &r.targets {
                        out.push(target.edge.target);
                    }
                }
            }
            Self::DispatchPending(id) => {
                if let Some(d) = tables.dispatches.get(*id) {
                    for arm in &d.arms {
                        out.push(arm.edge.target);
                    }
                }
            }
            Self::Return(_) | Self::Trap(_) | Self::Unreachable => {}
        }
        out
    }

    pub fn edges<'a>(&'a self, tables: &'a SemanticTables<impl Clone>) -> Vec<&'a Edge> {
        let mut out = Vec::new();
        match self {
            Self::Goto(e) | Self::Yield { resume: e, .. } => out.push(e),
            Self::Complete { .. } => {}
            Self::ComptimeBranch(id) => {
                if let Some(p) = tables.comptime_branches.get(*id) {
                    out.extend([&p.yes, &p.no]);
                }
            }
            Self::Branch { yes, no, .. } => {
                out.push(yes);
                out.push(no);
            }
            Self::SwitchVariant { arms, default, .. } => {
                for arm in arms {
                    out.push(&arm.edge);
                }
                if let Some(d) = default {
                    out.push(d);
                }
            }
            Self::Checked { success, trap, .. } => {
                out.push(success);
                out.push(trap);
            }
            Self::OpenAccessor(id) => {
                if let Some(open) = tables.opens.get(*id) {
                    out.extend(open.edges());
                }
            }
            Self::AccessorYield(id) => {
                if let Some(y) = tables.yields.get(*id) {
                    out.push(&y.caller_body);
                }
            }
            Self::Resume(id) => {
                if let Some(r) = tables.resumes.get(*id) {
                    for target in &r.targets {
                        out.push(&target.edge);
                    }
                }
            }
            Self::DispatchPending(id) => {
                if let Some(d) = tables.dispatches.get(*id) {
                    for arm in &d.arms {
                        out.push(&arm.edge);
                    }
                }
            }
            Self::Return(_) | Self::Trap(_) | Self::Unreachable => {}
        }
        out
    }
}

/// Structured region markers preserved for device/portable functions and
/// dropped to `Structure::General` during host legalization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Structure {
    Structured(RegionTree),
    General,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegionTree {
    pub markers: BTreeMap<BlockId, Region>,
    /// Blocks allocated while lowering a comptime body, excluding its entry.
    pub iteration_blocks: BTreeMap<ComptimeLoopId, std::ops::Range<usize>>,
    /// Unrolled regions retain their lexical exit boundaries, but no back edge.
    pub expanded: BTreeMap<BlockId, (BlockId, BlockId)>,
    /// Shared exit continuations are outside the selection arms that enter them.
    pub cleanup_entries: BTreeSet<BlockId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Region {
    Selection {
        merge: BlockId,
    },
    Loop {
        continuing: BlockId,
        merge: BlockId,
        bound: LoopBound,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopBound {
    Unbounded,
    Range,
    Static(u64),
    Partition,
    Comptime(ComptimeLoopId),
}

/// Lexical scope tree inside a MIR body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scope {
    pub parent: Option<ScopeId>,
    pub origin: OriginId,
}

/// Explicit obligation record tracked in the body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Obligation {
    pub scope: ScopeId,
    pub kind: ObligationKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObligationKind {
    DropLocal(LocalId),
    AccessorActivation(OpenId),
    TaskScope(LocalId),
    GpuScope(LocalId),
    CancelContext(LocalId),
}

/// Typed pending-exit specification for an activation or cleanup spine.
///
/// Singleton specs (`routes.len() == 1`) carry zero tag bits even at O0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingExitSpec<Ty> {
    pub routes: Box<[PendingRouteSpec<Ty>]>,
    /// Exactly the GPU registrar slots authorized for crossing.
    pub allowed_gpu_slots: BTreeSet<LocalId>,
}

impl<Ty> PendingExitSpec<Ty> {
    /// Whether this pending exit requires a runtime discriminant tag.
    /// Singleton sums erase their tag completely even at O0.
    pub fn needs_tag(&self) -> bool {
        self.routes.len() > 1
    }

    pub fn singleton_payload(&self) -> Option<&MirTy<Ty>> {
        match &*self.routes {
            [route] => route.payload_ty.as_ref(),
            _ => None,
        }
    }
    pub fn needs_receipt(&self) -> bool {
        !self.allowed_gpu_slots.is_empty()
    }
    pub fn is_empty_singleton(&self) -> bool {
        self.is_singleton() && self.singleton_payload().is_none() && !self.needs_receipt()
    }
    pub fn has_representation(&self) -> bool {
        !self.is_empty_singleton()
    }
    pub fn is_singleton(&self) -> bool {
        self.routes.len() == 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRouteSpec<Ty> {
    pub route: PendingRoute,
    pub payload_ty: Option<MirTy<Ty>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PendingRoute {
    /// Accessor finished without yielding.
    Miss,
    /// Normal fallthrough of caller body / cleanup.
    Normal,
    Exit(Exit),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessPlan {
    pub place: PlaceId,
    pub acquisition: Acquisition,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreTarget {
    Place(PlaceId),
    Address(ValueId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorePlan {
    pub target: StoreTarget,
    pub value: ValueId,
    pub op: Option<BinaryOp>,
    pub partial_init: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallPlan<Ty> {
    pub target: MirCallTarget<Ty>,
    pub args: Box<[CallArg]>,
    pub return_ty: Ty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallArg {
    pub is_pack_spread: bool,
    pub parameter: usize,
    pub value: ValueId,
    pub acquisition: Acquisition,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirCallTarget<Ty> {
    /// A native slot is an opaque handle; its implementation stays outside MIR.
    Erase(ErasureKind),
    DynMethod {
        slot: usize,
        params: Box<[(crate::checked::ParamIntent, Ty)]>,
        strip_never_error: bool,
    },
    Function {
        id: FnId,
        type_args: Box<[Ty]>,
    },
    TraitMethod {
        trait_id: TraitId,
        method_index: usize,
        receiver_ty: Ty,
        trait_args: Box<[Ty]>,
        fn_args: Box<[Ty]>,
    },
    Callable {
        callee: ValueId,
        direct: Option<FnId>,
    },
    Builtin(MirBuiltinOp),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErasureKind {
    Reborrow,
    Concrete(Box<crate::checked::DynTrait>),
    Callable(Box<crate::checked::CallableSignature>),
    Native(usize),
}

/// Subset/mirror of `BuiltinOp` used in MIR (keeps checked facts without source AST).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirBuiltinOp {
    /// The lexical retirement list cannot be inferred from CFG traversal order.
    GpuDownload {
        registrar: LocalId,
    },
    GpuSubmit {
        registrar: LocalId,
        kernel: FnId,
        types: Vec<Type>,
    },
    /// Operand 2 is the prepared factory, invoked only after reserving a vacant slot.
    MapEntryFactory {
        dispatch: Option<(FnId, FnId)>,
        direct: Option<FnId>,
    },
    Checked(BuiltinOp),
}

impl MirBuiltinOp {
    /// Resolved callbacks only. A GPU submission names a launch root, not a
    /// host call to the kernel. Unresolved witnesses need phase-specific work.
    pub(crate) fn visit_callees(&self, mut visit: impl FnMut(FnId)) {
        use crate::checked::{ComputeOp, HashPlan, ReorderOp, gpu::GpuOp};
        use BuiltinOp::*;
        match self {
            Self::MapEntryFactory { dispatch, direct } => {
                direct.iter().copied().for_each(&mut visit);
                if let Some((hash, equal)) = dispatch {
                    visit(*hash);
                    visit(*equal);
                }
            }
            Self::Checked(op) => match op {
                Compute(ComputeOp::MapToHost { map: f })
                | Gpu(GpuOp::Tabulate(f))
                | DisplayScalar(f)
                | WriteSink(f)
                | Traverse { visit: f, .. }
                | HashTraverse { visit: f, .. }
                | SimdChunksVisit { visit: f, .. }
                | SequenceReorder(ReorderOp::Sort(_, f) | ReorderOp::SortBy(_, f)) => {
                    if let Some(id) = f {
                        visit(*id);
                    }
                }
                Compute(ComputeOp::MapReduce { map, reduce }) => {
                    map.iter().chain(reduce).copied().for_each(visit)
                }
                Print { write, renders, .. } => {
                    write.iter().chain(renders).copied().for_each(visit)
                }
                Map(_, Some(d)) | Set(_, Some(d)) => {
                    visit(d.hash);
                    visit(d.equal);
                }
                HashTableEqual(Some((key, value))) => {
                    visit(*key);
                    if let Some(id) = value {
                        visit(*id);
                    }
                }
                Hash(HashPlan::Fields(fs)) => fs.iter().copied().for_each(visit),
                Hash(HashPlan::Sum {
                    tag_writer,
                    variants,
                }) => {
                    visit(*tag_writer);
                    variants.iter().flatten().copied().for_each(visit);
                }
                Hash(HashPlan::Array(f) | HashPlan::Leaf(f) | HashPlan::Box(f)) => visit(*f),
                _ => (),
            },
            Self::GpuDownload { .. } | Self::GpuSubmit { .. } => (),
        }
    }
}

impl PartialEq for BuiltinOp {
    fn eq(&self, other: &Self) -> bool {
        format!("{self:?}") == format!("{other:?}")
    }
}

impl Eq for BuiltinOp {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvironmentPlan<Ty> {
    pub captures: Box<[CaptureOperand]>,
    pub env_ty: Ty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureOperand {
    pub value: ValueId,
    pub intent: ParamIntent,
    pub acquisition: Acquisition,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExitSite {
    pub exit: Exit,
    pub origin: OriginId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedOp {
    pub kind: CheckedOpKind,
    pub operands: Box<[ValueId]>,
    pub trap_message: String,
    pub origin: OriginId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckedOpKind {
    Binary(BinaryOp),
    Negate,
    BoundsCheck,
    Assert,
    RequireYield,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpenTarget {
    /// The hit and optional miss edge receive implicit provider outputs.
    Call {
        receiver: ValueId,
        args: Box<[(usize, ValueId)]>,
        hit: Edge,
        finish: Edge,
    },
    Inlined(Edge),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenPlan {
    pub accessor: FnId,
    /// Instance witnesses for the standalone provider, consumed at specialization.
    pub type_args: Box<[Type]>,
    pub callable_args: Box<[(usize, ValueId)]>,
    pub binding: LocalId,
    pub always: bool,
    pub fallible: bool,
    pub target: OpenTarget,
    pub pending_spec: PendingExitId,
    /// Number of static `AccessorYield` sites in this activation.
    /// When `yield_site_count == 1`, resume requires zero site-selector tag.
    pub yield_site_count: u32,
}

impl OpenPlan {
    pub fn edges(&self) -> impl Iterator<Item = &Edge> {
        let (entry, miss) = match &self.target {
            OpenTarget::Call { hit, finish, .. } => {
                (hit, (!self.always || self.fallible).then_some(finish))
            }
            OpenTarget::Inlined(entry) => (entry, None),
        };
        std::iter::once(entry).chain(miss)
    }
    pub fn needs_site_tag(&self) -> bool {
        self.yield_site_count > 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YieldPlan {
    pub activation: OpenId,
    pub site_index: u32,
    pub address: ValueId,
    pub caller_body: Edge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumeTarget {
    pub site_index: u32,
    pub edge: Edge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResumePlan {
    pub activation: OpenId,
    pub site_tag: Option<ValueId>,
    pub pending: Option<ValueId>,
    pub targets: Box<[ResumeTarget]>,
}

impl ResumePlan {
    /// Direct branch with zero tag dispatch when there is a single yield site.
    pub fn is_direct(&self) -> bool {
        self.targets.len() == 1 && self.site_tag.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchArm {
    pub route_index: u32,
    pub edge: Edge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DispatchPlan {
    pub spec: PendingExitId,
    pub pending: Option<ValueId>,
    pub arms: Box<[DispatchArm]>,
}

impl DispatchPlan {
    /// Direct branch with zero tag dispatch when there is a single surviving route.
    pub fn is_direct(&self) -> bool {
        self.arms.len() == 1
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrapPlan {
    pub message: String,
    pub origin: OriginId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirConstant<Ty> {
    pub value: MirConstantValue,
    pub ty: Ty,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MirConstantValue {
    FunctionAddress { id: FnId, type_args: Box<[Type]> },
    ConstParam(usize),
    ConstExpr(Box<crate::checked::ConstExpr>),
    Unit,
    Bool(bool),
    Int(i128),
    FloatBits { bits: u64, is_f32: bool },
    Str(String),
    Bytes(Vec<u8>),
    NullPtr,
}

impl MirConstantValue {
    pub fn from_checked_typed(c: &Constant, ty: &Type) -> Self {
        if let Constant::Float(f) = c
            && *ty == Type::F32
        {
            return Self::FloatBits {
                bits: (*f as f32).to_bits().into(),
                is_f32: true,
            };
        }
        Self::from_checked(c)
    }
    pub fn from_checked(c: &Constant) -> Self {
        match c {
            Constant::Integer(n) => Self::Int(*n),
            Constant::Float(f) => Self::FloatBits {
                bits: f.to_bits(),
                is_f32: false,
            },
            Constant::Bool(b) => Self::Bool(*b),
            Constant::Str(s) => Self::Str(s.clone()),
            Constant::Bytes(b) => Self::Bytes(b.clone()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct MirComptimeExpr(pub Box<crate::checked::CheckedExpr>);
impl PartialEq for MirComptimeExpr {
    fn eq(&self, other: &Self) -> bool {
        format!("{:?}", self.0) == format!("{:?}", other.0)
    }
}
impl Eq for MirComptimeExpr {}

impl MirComptimeExpr {
    pub(crate) fn evaluate(
        &self,
        program: &crate::checked::CheckedProgram,
        args: &[Type],
        induction: &BTreeMap<crate::checked::LocalId, Constant>,
    ) -> crate::diag::Result<Constant> {
        program.eval_scalar_with_locals(&self.0, args, induction)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirComptimePredicate {
    Target(bool),
    Capability(Type, crate::checked::TraitRef),
    Scalar(MirComptimeExpr),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComptimeBranchPlan {
    pub predicate: MirComptimePredicate,
    pub yes: Edge,
    pub no: Edge,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComptimeLoopPlan {
    Range {
        checked_induction: Option<crate::checked::LocalId>,
        mir_induction: Option<LocalId>,
        start: MirComptimeExpr,
        end: MirComptimeExpr,
        body_entry: BlockId,
        continuing: BlockId,
        merge: BlockId,
        span: Span,
    },
    Pack {
        witness_slot: usize,
        binding: Option<LocalId>,
        inner_locals: Box<[LocalId]>,
        body_entry: BlockId,
        continuing: BlockId,
        merge: BlockId,
        span: Span,
    },
}

/// A standalone accessor's suspension interface. The symbolic pending spec
/// distinguishes a miss from a resumed caller until it is bound at an open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderPlan<Ty> {
    pub yielded_ty: Ty,
    pub pending_spec: PendingExitId,
}

/// Lexical distinctions erased by CFG lowering. Consumed before specialization;
/// like the generic block IDs, these do not cross the instance boundary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    pub unsafe_sites: Vec<Span>,
    pub scopes: Vec<Span>,
    pub assignments: BTreeMap<StoreId, Span>,
    pub transfers: BTreeMap<BlockId, (Exit, Span)>,
    pub loops: BTreeMap<BlockId, LoopOrigin>,
    pub branches: BTreeMap<BlockId, Span>,
    pub defers: Vec<Span>,
    pub opens: BTreeMap<OpenId, Span>,
    pub pattern_branches: Vec<Span>,
    /// Compiler-generated cursor increments, not user arithmetic.
    pub range_steps: BTreeSet<ValueId>,
    pub barrier_receivers: BTreeMap<InstId, ValueId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopOrigin {
    pub span: Span,
    pub body_span: Span,
    pub source_span: Span,
    pub entry: BlockId,
    pub binding: Option<LocalId>,
    pub source: Option<PlaceId>,
    pub bounded_range: bool,
}

/// Semantic tables attached to a MIR body. Plans record checked choices, never
/// source syntax recovery or native-only storage strategies.
#[derive(Clone, Debug)]
pub struct SemanticTables<Ty> {
    pub ownership: Option<Box<semantics::Ownership>>,
    pub provenance: Provenance,
    pub provider: Option<ProviderPlan<Ty>>,
    pub comptime_branches: IndexVec<ComptimeBranchId, ComptimeBranchPlan>,
    pub comptime_loops: IndexVec<ComptimeLoopId, ComptimeLoopPlan>,
    pub constants: IndexVec<ConstantId, MirConstant<Ty>>,
    pub accesses: IndexVec<AccessId, AccessPlan>,
    pub stores: IndexVec<StoreId, StorePlan>,
    /// Guard previews initialize readable storage without transferring ownership.
    pub tentative_stores: BTreeSet<StoreId>,
    pub calls: IndexVec<CallId, CallPlan<Ty>>,
    pub environments: IndexVec<EnvironmentId, EnvironmentPlan<Ty>>,
    pub exit_sites: IndexVec<ExitSiteId, ExitSite>,
    pub checked_ops: IndexVec<CheckedOpId, CheckedOp>,
    pub pending_specs: IndexVec<PendingExitId, PendingExitSpec<Ty>>,
    pub opens: IndexVec<OpenId, OpenPlan>,
    pub yields: IndexVec<YieldId, YieldPlan>,
    pub resumes: IndexVec<ResumeId, ResumePlan>,
    pub dispatches: IndexVec<DispatchId, DispatchPlan>,
    pub traps: IndexVec<TrapId, TrapPlan>,
}

impl<Ty> Default for SemanticTables<Ty> {
    fn default() -> Self {
        Self {
            ownership: None,
            provenance: Provenance::default(),
            provider: None,
            comptime_branches: IndexVec::new(),
            comptime_loops: IndexVec::new(),
            constants: IndexVec::new(),
            accesses: IndexVec::new(),
            stores: IndexVec::new(),
            tentative_stores: BTreeSet::new(),
            calls: IndexVec::new(),
            environments: IndexVec::new(),
            exit_sites: IndexVec::new(),
            checked_ops: IndexVec::new(),
            pending_specs: IndexVec::new(),
            opens: IndexVec::new(),
            yields: IndexVec::new(),
            resumes: IndexVec::new(),
            dispatches: IndexVec::new(),
            traps: IndexVec::new(),
        }
    }
}

/// Source origin table mapping body-local `OriginId` to source spans.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceInfo {
    pub spans: IndexVec<OriginId, Span>,
}

impl SourceInfo {
    pub fn push(&mut self, span: Span) -> OriginId {
        self.spans.push(span)
    }

    pub fn span(&self, origin: OriginId) -> Span {
        self.spans.get(origin).copied().unwrap_or(Span {
            file: crate::diag::FileId(u32::MAX),
            start: 0,
            end: 0,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct StableBodyKey {
    pub module_path: String,
    pub owner_name: String,
    pub signature_hash: String,
}

impl StableBodyKey {
    pub(crate) fn symbol_hash(&self) -> String {
        crate::util::sha256_hex16(&serde_json::to_vec(self).expect("serializable stable body key"))
    }
}

/// Core MIR function or test body.
#[derive(Clone, Debug)]
pub struct Body<Ty, P: Phase> {
    pub owner: BodyOwner,
    pub stable_key: StableBodyKey,
    next_inst: u32,
    pub return_ty: Ty,
    pub param_count: usize,
    pub locals: IndexVec<LocalId, Local<Ty>>,
    pub values: IndexVec<ValueId, ValueDef<Ty>>,
    pub places: IndexVec<PlaceId, Place<Ty>>,
    pub blocks: IndexVec<BlockId, Block>,
    pub entry: BlockId,
    pub scopes: IndexVec<ScopeId, Scope>,
    pub obligations: IndexVec<ObligationId, Obligation>,
    pub semantics: SemanticTables<Ty>,
    pub structure: Structure,
    pub source: SourceInfo,
    pub phase: PhantomData<P>,
}

impl<P: Phase> Body<Type, P> {
    /// Arithmetic (including comparisons) requires strict binary32 semantics;
    /// bit transport does not. Generic witnesses may specialize to binary32.
    pub fn strict_f32(&self) -> bool {
        use crate::checked::SimdOp;
        let f32 = |t: &Type| {
            matches!(t, Type::F32 | Type::Param(_) | Type::AssocProj { .. })
                || matches!(t, Type::Simd(e, _) if **e == Type::F32 || e.has_generic())
        };
        let value =
            |v| matches!(&self.values[v].ty, MirTy::Value(t) | MirTy::PlaceRef(t) if f32(t));
        self.blocks.iter().any(|bb| {
            if let Terminator::Checked { operation, .. } = bb.terminator
                && self.semantics.checked_ops[operation]
                    .operands
                    .first()
                    .is_some_and(|a| value(*a))
            {
                return true;
            }
            bb.instructions.iter().any(|i| match i.kind {
                InstKind::Binary(_, v, _) | InstKind::Unary(_, v) => value(v),
                InstKind::Store(s) => {
                    let s = &self.semantics.stores[s];
                    s.op.is_some() && value(s.value)
                }
                InstKind::Call(id) => {
                    let p = &self.semantics.calls[id];
                    let MirCallTarget::Builtin(MirBuiltinOp::Checked(op)) = &p.target else {
                        return false;
                    };
                    matches!(
                        op,
                        BuiltinOp::Math(_)
                            | BuiltinOp::MulAdd
                            | BuiltinOp::Min
                            | BuiltinOp::Max
                            | BuiltinOp::Simd(
                                SimdOp::Compare(_)
                                    | SimdOp::Widen
                                    | SimdOp::Exact
                                    | SimdOp::RoundTo
                                    | SimdOp::ReduceSum
                                    | SimdOp::ReduceMin
                                    | SimdOp::ReduceMax
                            )
                    ) && (f32(&p.return_ty) || p.args.iter().any(|a| value(a.value)))
                }
                _ => false,
            })
        })
    }
}

impl Body<Type, Generic> {
    pub(crate) fn operand_ty(&self, value: ValueId) -> &Type {
        match &self.values[value].ty {
            MirTy::Value(t) | MirTy::PlaceRef(t) => t,
            _ => unreachable!("internal control value used as an operand"),
        }
    }

    pub(crate) fn definition(&self, value: ValueId) -> Option<&InstKind> {
        let ValueKind::Inst { block, inst } = self.values[value].kind else {
            return None;
        };
        let instructions = &self.blocks[block].instructions;
        let index = instructions.binary_search_by_key(&inst, |i| i.id).ok()?;
        Some(&instructions[index].kind)
    }

    pub(crate) fn operand_place(&self, value: ValueId) -> Option<&Place<Type>> {
        match self.definition(value)? {
            InstKind::Acquire(a) => Some(&self.places[self.semantics.accesses[*a].place]),
            InstKind::AddressOf(p) => Some(&self.places[*p]),
            _ => None,
        }
    }
}

impl<Ty, P: Phase> Body<Ty, P> {
    pub fn new(owner: BodyOwner, return_ty: Ty, param_count: usize) -> Self {
        let owner_name = match &owner {
            BodyOwner::Function { name, .. } | BodyOwner::Test { name, .. } => name.clone(),
        };
        Self {
            stable_key: StableBodyKey {
                module_path: String::new(),
                owner_name,
                signature_hash: String::new(),
            },
            next_inst: 0,
            owner,
            return_ty,
            param_count,
            locals: IndexVec::new(),
            values: IndexVec::new(),
            places: IndexVec::new(),
            blocks: IndexVec::new(),
            entry: BlockId(0),
            scopes: IndexVec::new(),
            obligations: IndexVec::new(),
            semantics: SemanticTables::default(),
            structure: Structure::Structured(RegionTree::default()),
            source: SourceInfo::default(),
            phase: PhantomData,
        }
    }

    pub fn next_inst_id(&mut self) -> InstId {
        let id = InstId(self.next_inst);
        self.next_inst = self
            .next_inst
            .checked_add(1)
            .expect("MIR instruction overflow");
        id
    }

    /// Count how many accessor activations require a runtime continuation tag.
    pub fn tagged_continuation_count(&self) -> usize {
        self.semantics
            .opens
            .iter()
            .filter(|open| {
                self.semantics.pending_specs[open.pending_spec].needs_tag() || open.needs_site_tag()
            })
            .count()
    }
}

/// Wrapper enforcing structured region preservation (used before host legalization
/// and for all device/portable paths).
#[derive(Clone, Debug)]
pub struct StructuredBody<Ty, P: Phase>(pub Body<Ty, P>);

/// Wrapper representing host-legalized MIR (`Structure::General`).
#[derive(Clone, Debug)]
pub struct HostBody<Ty, P: Phase>(pub Body<Ty, P>);

/// Convert a structured specialized body into a host body by dropping the
/// region tree while keeping the CFG and verified semantic tables intact.
pub fn host_legalize<Ty>(mut body: StructuredBody<Ty, Specialized>) -> HostBody<Ty, Specialized> {
    body.0.structure = Structure::General;
    HostBody(body.0)
}

/// Complete MIR module for a checked or specialized program.
#[derive(Clone, Debug)]
pub struct MirModule<Ty, P: Phase> {
    pub host_functions: BTreeSet<FnId>,
    pub device_functions: BTreeSet<FnId>,
    pub functions: BTreeMap<FnId, StructuredBody<Ty, P>>,
    pub tests: BTreeMap<usize, StructuredBody<Ty, P>>,
    pub entry: Option<FnId>,
}

impl<Ty, P: Phase> Default for MirModule<Ty, P> {
    fn default() -> Self {
        Self {
            host_functions: BTreeSet::new(),
            device_functions: BTreeSet::new(),
            functions: BTreeMap::new(),
            tests: BTreeMap::new(),
            entry: None,
        }
    }
}
