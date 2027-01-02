//! Resolved types, operations, acquisitions, and exits for inspection and lowering.

mod check;
pub(crate) use check::intrinsic_names;
mod const_eval;
mod const_expr;
pub(crate) mod gpu;
pub use gpu::GpuOp;
pub mod inspect;
mod math;
mod operators;
pub(crate) use operators::Operator;
pub(crate) mod ownership;
mod regions;
pub(crate) mod representation;
mod transfer;
pub mod types;
pub(crate) mod walk;

pub(crate) use check::{BuiltinContext, CheckSession};
pub use check::{DynTrait, PRELUDE_TYPES, StandardLibrary, check_package, standard_library};

/// An unqualified name pattern binds a local rather than matching a value.
pub(crate) fn binds_local(name: &str) -> bool {
    !matches!(name, "None" | "Self") && check::scalar(name).is_none()
}

pub use crate::syntax::ast::{AdditionalCapabilities, SourceKind};
pub use const_expr::{ConstExpr, ConstExprKind};
pub use math::MathOp;
pub use types::{
    CallableAbi, CallableEffects, CallableMode, CallableSignature, ClosureShape, GenericParam,
    GenericParams, Origin, OriginSet, ParamIntent, TraitRef, Type,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum TableKind {
    Owned,
    Shared,
    Exclusive,
}

impl TableKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Owned => "Table",
            Self::Shared => "TableSpan",
            Self::Exclusive => "MutTableSpan",
        }
    }
}

use crate::diag::{FileId, Span};
use serde::Serialize;
use std::path::PathBuf;

macro_rules! ids {
    ($($id:ident),*) => {$(
        #[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd, Serialize)]
        pub struct $id(pub usize);
    )*};
}
ids!(
    StructId,
    EnumId,
    TraitId,
    ImplId,
    TypeParamId,
    ConstId,
    FnId,
    LocalId,
    ExprId,
    LoopId,
    DeferId,
    OpaqueId
);

#[derive(Clone, Copy, Debug, Default)]
pub struct Builtins {
    pub pool_error_enum: EnumId,
    pub copy_trait: TraitId,
    pub real_trait: TraitId,
    pub simd_lane_trait: TraitId,
    /// Internal obligation over a const argument, not a source trait.
    pub simd_width_trait: TraitId,
    pub simd_preferred_width: FnId,
    pub clone_trait: TraitId,
    pub equal_trait: TraitId,
    pub hash_trait: TraitId,
    pub hasher_trait: TraitId,
    pub allocation_error_enum: EnumId,
    pub(crate) replace: FnId,
    pub order_trait: TraitId,
    pub partial_order_trait: TraitId,
    operator_traits: [TraitId; operators::OPERATORS.len()],
    compound_updates: [Option<FnId>; operators::OPERATORS.len()],
    pub debug_trait: TraitId,
    pub drop_trait: TraitId,
    pub write_trait: TraitId,
    pub progress_write_trait: TraitId,
    pub control_enum: EnumId,
    pub cursor_trait: TraitId,
    pub ordering_enum: EnumId,
    pub io_error_enum: EnumId,
    pub utf8_error: EnumId,
    pub parse_int_error: EnumId,
    pub text_view: FnId,
    pub builder_view: FnId,
    pub env_args: FnId,
    pub set_struct: StructId,
    pub display_trait: TraitId,
    pub format_nodes: [StructId; 3],
    pub text_sink_trait: TraitId,
    pub writer_sink: StructId,
    pub output_trait: TraitId,
    pub send_trait: TraitId,
    pub share_trait: TraitId,
    pub diagnostic_trait: TraitId,
    pub storable_trait: TraitId,
    pub transfer_trait: TraitId,
    pub zeroable_trait: TraitId,
    pub sync_ordering_enum: EnumId,
    pub channel_error: EnumId,
    pub send_error: EnumId,
    pub recv_error: EnumId,
    pub try_send_error: EnumId,
    pub try_recv_error: EnumId,
    pub cancelled_enum: EnumId,
    pub spawn_error: EnumId,
    pub duration_struct: StructId,
    pub instant_struct: StructId,
    pub sleep_fn: FnId,
    pub sleep_until_fn: FnId,
    pub(crate) compute: ComputeBuiltins,
    pub(crate) net: Option<NetBuiltins>,
    pub(crate) math_constants: math::MathConstants,
    pub(crate) streams: [StandardStreamBuiltin; 3],
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct StandardStreamBuiltin {
    pub ty: StructId,
    pub constructor: FnId,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct NetBuiltins {
    pub address: StructId,
    pub listener: StructId,
    pub stream: StructId,
    pub reader: StructId,
    pub writer: StructId,
    pub udp: StructId,
}

impl NetBuiltins {
    fn direction(self, id: StructId) -> bool {
        id == self.reader || id == self.writer
    }

    fn socket(self, id: StructId) -> bool {
        [self.listener, self.stream, self.udp].contains(&id) || self.direction(id)
    }

    fn contains(self, id: StructId) -> bool {
        id == self.address || self.socket(id)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ComputeBuiltins {
    tensor: StructId,
    gpu_target: StructId,
    tensor_target: StructId,
    target: EnumId,
    policy: EnumId,
    error: EnumId,
    accelerator: FnId,
    pub(crate) map_reduce: FnId,
    pub(crate) map_to_host: FnId,
    histogram: FnId,
}

/// A parameter whose representation is supplied by each call. The generic
/// slot is inference-only; only the declared interface is visible in the body.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ParameterBinder {
    Pack { slot: usize, witness_end: usize },
    Owned { slot: usize, opaque: OpaqueId },
}

impl Builtins {
    fn control_case(&self, stop: bool) -> VariantId {
        VariantId::Enum(self.control_enum, usize::from(stop))
    }
}

impl CheckedProgram {
    pub(crate) fn parameter_binder(&self, span: Span) -> Option<ParameterBinder> {
        self.parameter_binders
            .get(&(span.file, span.start))
            .copied()
    }

    pub(crate) fn pack(&self, params: &[CheckedParam]) -> Option<(usize, usize)> {
        params
            .iter()
            .enumerate()
            .find_map(|(index, p)| match self.parameter_binder(p.span) {
                Some(ParameterBinder::Pack { slot, .. }) => Some((index, slot)),
                _ => None,
            })
    }
}

#[derive(Clone, Debug)]
pub enum ParameterDefault {
    Scalar(ConstExpr),
    Absent,
    Present(ConstExpr),
    Callback(Box<ClosureShape>),
}

#[derive(Clone, Debug, Default)]
pub struct CheckedProgram {
    pub target: crate::pkg::Target<'static>,
    pub warnings: Vec<crate::diag::Diagnostic>,
    pub mir: crate::mir::MirModule<Type, crate::mir::Generic>,
    pub(crate) provider_invariants: Vec<ownership::Invariant>,
    pub modules: Vec<CheckedModule>,
    pub aliases: std::collections::BTreeMap<crate::hir::DeclId, CheckedAlias>,
    pub structs: Vec<CheckedStruct>,
    pub enums: Vec<CheckedEnum>,
    pub traits: Vec<CheckedTrait>,
    pub impls: Vec<CheckedImpl>,
    pub consts: Vec<CheckedConst>,
    pub functions: Vec<CheckedFunction>,
    pub const_functions: std::collections::BTreeSet<FnId>,
    pub(crate) action_bounds: std::collections::BTreeMap<FnId, ActionBound>,
    pub(crate) conditional_effects: std::collections::BTreeMap<FnId, ConditionalEffects>,
    pub(crate) portable_functions: std::collections::BTreeSet<FnId>,
    pub(crate) unsafe_blocks: std::collections::BTreeSet<ExprId>,
    pub(crate) pending_const_bodies: std::collections::BTreeSet<FnId>,
    /// Unreachable library declarations whose bodies were not requested by checking.
    pub(crate) deferred_bodies: std::collections::BTreeSet<FnId>,
    pub parameter_defaults: std::collections::BTreeMap<FnId, Vec<Option<ParameterDefault>>>,
    pub(crate) parameter_binders: std::collections::BTreeMap<(FileId, u32), ParameterBinder>,
    /// Only spread operands and comptime iteration can read a pack as a whole.
    pub(crate) pack_uses: std::collections::BTreeSet<ExprId>,
    /// Lexical slots introduced inside each visit; their layouts can differ.
    pub(crate) pack_visits: std::collections::BTreeMap<ExprId, std::ops::Range<usize>>,
    pub opaques: Vec<CheckedOpaque>,
    pub tests: Vec<CheckedTest>,
    pub entry: Option<FnId>,
    /// Concrete native entry points of the selected module's public surface.
    pub(crate) library_roots: std::collections::BTreeSet<FnId>,
    pub inspected_exprs: Vec<InspectedExpr>,
    pub(crate) source_index: inspect::SourceIndex,
    /// Implementations visited by the cross-module proof passes, including helpers.
    pub(crate) portable_obligations: std::collections::BTreeSet<FnId>,
    pub(crate) action_obligations: std::collections::BTreeSet<FnId>,
    pub(crate) wrapping_reducers: std::collections::BTreeSet<FnId>,
    /// Nominal declarations whose defining modules opt in to zero initialization.
    pub(crate) zeroable_structs: std::collections::BTreeSet<StructId>,
    pub(crate) zeroable_enums: std::collections::BTreeSet<EnumId>,
    /// Declarations annotated with `@must_use`.
    pub(crate) must_use_functions: std::collections::BTreeSet<FnId>,
    pub(crate) must_use_structs: std::collections::BTreeSet<StructId>,
    pub(crate) must_use_enums: std::collections::BTreeSet<EnumId>,
    pub(crate) must_use_trait_methods: std::collections::BTreeSet<(TraitId, usize)>,
    /// Array index operands proved in bounds by checking, not by lowering.
    pub(crate) proven_indexes: std::collections::BTreeSet<ExprId>,
    pub builtins: Builtins,
    pub(crate) gpu: gpu::GpuProgram,
    pub(crate) impls_by_trait: Vec<Vec<ImplId>>,
    pub(crate) inherent_by_name: std::collections::HashMap<String, Vec<FnId>>,
}

pub(crate) enum FunctionOwner<'a> {
    Free,
    Inherent(&'a Type),
    Implementation(&'a CheckedImpl),
    Default(&'a CheckedTrait),
}

impl CheckedProgram {
    pub(crate) fn function_owner(&self, id: FnId) -> FunctionOwner<'_> {
        let f = &self.functions[id.0];
        if let Some(imp) = f.impl_trait {
            FunctionOwner::Implementation(&self.impls[imp.0])
        } else if let Some(ty) = &f.inherent_on {
            FunctionOwner::Inherent(ty)
        } else if let Some(tr) = self
            .traits
            .iter()
            .find(|tr| tr.methods.iter().any(|m| m.default_body == Some(id)))
        {
            FunctionOwner::Default(tr)
        } else {
            FunctionOwner::Free
        }
    }

    pub(crate) fn push_impl(&mut self, imp: CheckedImpl) -> ImplId {
        let trait_idx = imp.trait_ref.trait_id.0;
        let id = ImplId(self.impls.len());
        self.impls.push(imp);
        if self.impls_by_trait.len() <= trait_idx {
            self.impls_by_trait.resize_with(trait_idx + 1, Vec::new);
        }
        self.impls_by_trait[trait_idx].push(id);
        id
    }

    pub(crate) fn impls_for_trait(&self, trait_id: TraitId) -> &[ImplId] {
        self.impls_by_trait
            .get(trait_id.0)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub(crate) fn rebuild_inherent_index(&mut self) {
        self.inherent_by_name.clear();
        for (idx, f) in self.functions.iter().enumerate() {
            if f.inherent_on.is_some() {
                self.inherent_by_name
                    .entry(f.name.clone())
                    .or_default()
                    .push(FnId(idx));
            }
        }
    }

    pub(crate) fn inherent_methods(&self, name: &str) -> &[FnId] {
        self.inherent_by_name
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

#[derive(Clone, Debug)]
pub struct CheckedModule {
    pub path: PathBuf,
    pub package_id: PathBuf,
    pub module_id: String,
    /// Logical package and module, without the manifest's checkout path.
    pub(crate) stable_path: String,
    pub files: Vec<FileId>,
    pub exports: Vec<(String, Declaration)>,
    pub(crate) module_exports: Vec<(String, Option<PathBuf>, String)>,
    pub(crate) ambiguous_exports: std::collections::BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct CheckedAlias {
    pub name: String,
    pub is_pub: bool,
    pub generics: GenericParams,
    pub target: Type,
    pub span: Span,
}

#[derive(Clone, Copy, Debug)]
pub enum Declaration {
    Alias(crate::hir::DeclId),
    File,
    Text(TextType),
    RawPtr(bool),
    Mut,
    CVoid,
    CInteger(CInteger),
    Arena,
    ArenaVal,
    List,
    Deque,
    Box,
    Map,
    Pool(PoolKind),
    Sync(SyncKind),
    Scope,
    TaskHandle,
    Index,
    Simd,
    Mask,
    Table(TableKind),
    Struct(StructId),
    Enum(EnumId),
    Trait(TraitId),
    Const(ConstId),
    Function(FnId),
    Report,
    Math(MathOp),
}

#[derive(Clone, Copy, Debug)]
pub enum TextType {
    Str,
    Bytes,
    Text,
    Builder,
    Args,
}

impl TextType {
    pub fn ty(self) -> Type {
        match self {
            Self::Str => Type::Str,
            Self::Bytes => Type::List(Box::new(Type::U8)),
            Self::Text => Type::Text,
            Self::Builder => Type::TextBuilder,
            Self::Args => Type::Args,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CheckedStruct {
    pub name: String,
    pub is_pub: bool,
    pub is_view: bool,
    pub repr_c: bool,
    pub is_hash: bool,
    pub is_copy: bool,
    pub is_clone: bool,
    pub is_equal: bool,
    pub is_order: bool,
    pub is_debug: bool,
    pub generics: GenericParams,
    pub fields: Vec<CheckedField>,
    pub regions: Vec<CheckedRegion>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedRegion {
    pub name: String,
    pub fields: Vec<usize>,
    pub span: Span,
}

/// Identity in the source checked program, shared by all specializations of
/// the declaring struct. A region's field indices are unchanged by lowering.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize)]
pub struct RegionId(pub StructId, pub usize);

#[derive(Clone, Debug)]
pub struct RegionGrant {
    pub region: RegionId,
    pub intent: ProjectionIntent,
    pub writeback_from: Vec<DependencySource>,
}

#[derive(Clone, Debug)]
pub struct CheckedField {
    pub name: String,
    pub is_pub: bool,
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedEnum {
    pub name: String,
    pub is_view: bool,
    pub is_pub: bool,
    pub is_builtin: bool,
    pub is_hash: bool,
    pub is_copy: bool,
    pub is_clone: bool,
    pub is_equal: bool,
    pub is_order: bool,
    pub is_debug: bool,
    pub generics: GenericParams,
    pub variants: Vec<CheckedVariant>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedVariant {
    pub name: String,
    pub payload: VariantPayload,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum VariantPayload {
    Unit,
    Tuple(Vec<Type>),
    Record(Vec<CheckedField>),
}

#[derive(Clone, Debug)]
pub struct CheckedTrait {
    pub name: String,
    pub is_pub: bool,
    pub is_builtin: bool,
    /// Trait type parameters (`Param(0)` is `Self`, trait params are `Param(1..)`).
    pub generics: GenericParams,
    pub supertraits: Vec<TraitRef>,
    pub defaults: Vec<Option<Type>>,
    pub assoc_types: Vec<CheckedAssocType>,
    pub methods: Vec<CheckedTraitMethod>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedAssocType {
    pub name: String,
    pub bounds: Vec<TraitRef>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedTraitMethod {
    pub name: String,
    pub portable: Option<AdditionalCapabilities>,
    /// Method-own type parameters (indexed starting at `1 + trait.generics.params.len()`).
    pub generics: GenericParams,
    pub params: Vec<CheckedParam>,
    pub return_ty: Type,
    pub result_header_err: Option<Type>,
    pub lending: LendingContract,
    pub from_sources: Vec<DependencySource>,
    pub default_body: Option<FnId>,
    pub span: Span,
}

impl CheckedTraitMethod {
    fn call_type(&self) -> Type {
        self.return_ty.call_result(self.result_header_err.as_ref())
    }
}

#[derive(Clone, Debug)]
pub struct CheckedImpl {
    pub generics: GenericParams,
    pub trait_ref: TraitRef,
    pub target_ty: Type,
    pub assoc_bindings: Vec<(String, Type)>,
    pub methods: Vec<(String, FnId)>,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedConst {
    pub name: String,
    pub is_pub: bool,
    pub ty: Type,
    pub value: Constant,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Constant {
    Integer(i128),
    Float(f64),
    Bool(bool),
    Str(String),
    Bytes(Vec<u8>),
}

/// One declared dependency source term: a parameter, either broad
/// (storage accessible through the parameter plus inherited dependencies)
/// or inherited-only (`value`), with an optional checked selector path
/// (`Field(n)` / wildcard `Index(None)`) into the incoming value.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct LendingContract(pub std::collections::BTreeMap<Option<usize>, Vec<LendingBound>>);

impl LendingContract {
    // Closure bodies have hidden capture parameters before invocation inputs.
    pub(crate) fn after_captures(&self, count: usize) -> Self {
        Self(
            self.0
                .iter()
                .map(|(&i, bounds)| {
                    let mut bounds = bounds.clone();
                    for b in &mut bounds {
                        for src in &mut b.sources {
                            src.shift_params(count);
                        }
                    }
                    (i.map(|i| i + count), bounds)
                })
                .collect(),
        )
    }

    pub(crate) fn render(&self, input: Option<usize>, name: &dyn Fn(usize) -> String) -> String {
        let clauses = self
            .bounds(input)
            .iter()
            .map(|b| {
                let op = if b.growth { "<=" } else { "from" };
                format!(
                    "{} {op} {}",
                    b.path.join("."),
                    DependencySource::terms(&b.sources, name)
                )
            })
            .collect::<Vec<_>>();
        if clauses.is_empty() {
            String::new()
        } else {
            format!(" lends({})", clauses.join(", "))
        }
    }

    pub(crate) fn display(&self, input: Option<usize>, params: &[CheckedParam]) -> String {
        self.render(input, &|i| params[i].name.clone())
    }

    pub fn bounds(&self, input: Option<usize>) -> &[LendingBound] {
        self.0.get(&input).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn accepts(&self, actual: &Self) -> bool {
        fn included(narrow: &LendingBound, broad: &LendingBound) -> bool {
            narrow.operation == broad.operation
                && narrow.path == broad.path
                && narrow.growth == broad.growth
                && narrow.sources.iter().all(|s| s.covered_by(&broad.sources))
        }
        // The implementation may require less and grow less. The caller
        // may rely on every result guarantee, but not on extra ones.
        actual.0.iter().all(|(&input, bounds)| {
            input.is_none()
                || bounds.iter().all(|b| {
                    self.bounds(input).iter().any(|a| {
                        if b.growth {
                            included(b, a)
                        } else {
                            included(a, b)
                        }
                    })
                })
        }) && self
            .bounds(None)
            .iter()
            .all(|b| actual.bounds(None).iter().any(|a| included(a, b)))
    }
}

// Keep the checked declaration for transfer and compatibility. The path
// spelling is also needed for diagnostics and dispatch through erasure.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LendingOperation {
    Function(FnId),
    Method(TraitRef, usize),
    Invocation,
}

impl LendingOperation {
    fn map_types(&mut self, map: &mut impl FnMut(&Type) -> Type) {
        if let Self::Method(tr, _) = self {
            for arg in &mut tr.args {
                *arg = map(arg);
            }
        }
    }

    // Provider bodies are checked once for the whole declaration. Their
    // binders need not be in the constructor's parameter coordinates.
    fn same_slot(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Method(a, i), Self::Method(b, j)) => a.trait_id == b.trait_id && i == j,
            _ => self == other,
        }
    }

    // Calling an implementation directly or through its trait projects
    // the same checked operation, regardless of parameter names.
    fn function(program: &CheckedProgram, id: FnId) -> Self {
        let f = &program.functions[id.0];
        let Some(imp) = f.impl_trait else {
            return Self::Function(id);
        };
        let tr = &program.impls[imp.0].trait_ref;
        let slot = program.traits[tr.trait_id.0]
            .methods
            .iter()
            .position(|m| m.name == f.name)
            .expect("checked trait method");
        Self::Method(tr.clone(), slot)
    }
}

#[derive(Clone, Debug)]
pub struct LendingBound {
    pub operation: Option<LendingOperation>,
    pub path: Vec<String>,
    pub growth: bool,
    pub sources: Vec<DependencySource>,
    pub span: Span,
}

// Source locations are diagnostic metadata, not part of a callable type.
impl LendingBound {
    fn map_types(&mut self, map: &mut impl FnMut(&Type) -> Type) {
        if let Some(op) = &mut self.operation {
            op.map_types(map);
        }
        for source in &mut self.sources {
            source.map_types(map);
        }
    }

    fn key(
        &self,
    ) -> (
        &Option<LendingOperation>,
        &[String],
        bool,
        &[DependencySource],
    ) {
        (&self.operation, &self.path, self.growth, &self.sources)
    }
}
impl PartialEq for LendingBound {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}
impl Eq for LendingBound {}
impl Ord for LendingBound {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}
impl PartialOrd for LendingBound {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct LendingInput {
    pub name: String,
    pub param_index: usize,
    pub terms: Vec<DependencySource>,
}

#[derive(Clone, Debug)]
pub struct DependencySource {
    pub resolved: Option<LendingOperation>,
    pub operation: Vec<String>,
    pub bindings: Vec<LendingInput>,
    /// Prefix in the call result; empty for a whole-result bound or writeback.
    pub component: Vec<LoanProjection>,
    pub param: usize,
    pub kind: SourceKind,
    pub selector: Vec<LoanProjection>,
    /// Canonical rendering for inspect/diagnostics; empty for builtins.
    pub label: String,
}

impl DependencySource {
    fn map_types(&mut self, map: &mut impl FnMut(&Type) -> Type) {
        if let Some(op) = &mut self.resolved {
            op.map_types(map);
        }
        for term in self.bindings.iter_mut().flat_map(|b| &mut b.terms) {
            term.map_types(map);
        }
    }

    pub(crate) fn shift_params(&mut self, count: usize) {
        self.param += count;
        for term in self.bindings.iter_mut().flat_map(|b| &mut b.terms) {
            term.shift_params(count);
        }
    }

    pub(crate) fn references(&self, param: usize) -> bool {
        self.param == param || self.inputs().any(|term| term.references(param))
    }

    fn inputs(&self) -> impl Iterator<Item = &Self> {
        self.bindings.iter().flat_map(|b| &b.terms)
    }

    /// Widening an application to its receiver alone would erase its inputs.
    pub(crate) fn covered_by(&self, allowed: &[Self]) -> bool {
        self.covered_at(allowed, &self.component)
    }

    fn covered_at(&self, allowed: &[Self], component: &[LoanProjection]) -> bool {
        allowed.iter().any(|maximum| {
            maximum.param == self.param
                && component.starts_with(&maximum.component)
                && match maximum.kind {
                    SourceKind::Broad => true,
                    SourceKind::Value => {
                        self.kind.inherited() && self.selector.starts_with(&maximum.selector)
                    }
                    SourceKind::Shape => {
                        self.kind == SourceKind::Shape
                            && self.selector == maximum.selector
                            && component == maximum.component
                    }
                }
                && if maximum.operation.is_empty() {
                    self.inputs()
                        .all(|term| term.covered_at(allowed, component))
                } else {
                    self.operation.starts_with(&maximum.operation)
                        && self.resolved == maximum.resolved
                        && self.bindings == maximum.bindings
                }
        })
    }

    pub fn broad(param: usize) -> Self {
        Self {
            component: Vec::new(),
            param,
            resolved: None,
            operation: vec![],
            bindings: vec![],
            kind: SourceKind::Broad,
            selector: Vec::new(),
            label: String::new(),
        }
    }

    pub fn inherited(param: usize, selector: Vec<LoanProjection>) -> Self {
        Self {
            component: Vec::new(),
            param,
            resolved: None,
            operation: vec![],
            bindings: vec![],
            kind: SourceKind::Value,
            selector,
            label: String::new(),
        }
    }

    pub fn display(&self, params: &[CheckedParam]) -> String {
        self.render(&|i| params.get(i).map_or("?", |p| p.name.as_str()).to_owned())
    }

    fn terms(terms: &[Self], name: &dyn Fn(usize) -> String) -> String {
        let mut terms = terms.iter().map(|s| s.render(name)).collect::<Vec<_>>();
        if terms.len() == 1 {
            terms.remove(0)
        } else {
            format!("({})", terms.join(", "))
        }
    }

    pub(crate) fn render(&self, name: &dyn Fn(usize) -> String) -> String {
        let prefix = self.kind.prefix();
        let suffix = self.label.find(['.', '[']).map_or("", |i| &self.label[i..]);
        let mut text = format!("{prefix}{}{suffix}", name(self.param));
        for part in &self.operation {
            text.push('.');
            text.push_str(part);
        }
        if !self.bindings.is_empty() {
            let args = self
                .bindings
                .iter()
                .map(|input| {
                    format!(
                        "value {} from {}",
                        input.name,
                        Self::terms(&input.terms, name)
                    )
                })
                .collect::<Vec<_>>();
            text.push_str(&format!("({})", args.join(", ")));
        }
        text
    }
}

impl PartialEq for DependencySource {
    fn eq(&self, other: &Self) -> bool {
        self.param == other.param
            && self.operation == other.operation
            && self.resolved == other.resolved
            && self.bindings == other.bindings
            && self.component == other.component
            && self.kind == other.kind
            && self.selector == other.selector
    }
}

impl Eq for DependencySource {}

impl Ord for DependencySource {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (
            &self.operation,
            &self.resolved,
            &self.bindings,
            &self.component,
            self.param,
            self.kind,
            &self.selector,
        )
            .cmp(&(
                &other.operation,
                &other.resolved,
                &other.bindings,
                &other.component,
                other.param,
                other.kind,
                &other.selector,
            ))
    }
}

impl PartialOrd for DependencySource {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug)]
pub struct CheckedParam {
    pub local: LocalId,
    pub name: String,
    pub intent: ParamIntent,
    /// Empty for whole-place access. `intent` still selects the receiver ABI.
    pub regions: Vec<RegionGrant>,
    /// Declared publication sources for this `mut`/`take` place.
    pub writeback_from: Vec<DependencySource>,
    pub ty: Type,
    pub span: Span,
}

impl CheckedParam {
    pub(crate) fn writeback_sources(&self) -> impl Iterator<Item = &DependencySource> {
        self.writeback_from
            .iter()
            .chain(self.regions.iter().flat_map(|g| &g.writeback_from))
    }
}

#[derive(Clone, Debug)]
pub struct CheckedOpaque {
    pub collection: Option<CollectionView>,
    pub bounds: Vec<TraitRef>,
    pub callable: Option<CallableSignature>,
    pub dependent: bool,
    // In the defining function's generic environment. Only lowering reveals it.
    pub(crate) hidden: Option<Type>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FunctionBoundary {
    #[default]
    Safe,
    Unsafe,
    CImport,
    CExport,
}

impl FunctionBoundary {
    pub fn abi(self) -> CallableAbi {
        match self {
            Self::Safe => CallableAbi::Native,
            Self::Unsafe => CallableAbi::Unsafe,
            Self::CImport | Self::CExport => CallableAbi::C,
        }
    }
}

/// Direct callers inherit these base effects plus the requirements that
/// remain after substituting their type and value arguments.
#[derive(Clone, Debug)]
pub(crate) struct ConditionalEffects {
    pub parks: bool,
    pub blocks: bool,
    pub requirements: Vec<(usize, EffectRequirement)>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum EffectRequirement {
    Method(TraitRef, usize),
    Drop,
    // Indexed by value parameter rather than type parameter.
    Callback,
}

#[derive(Clone, Debug)]
pub enum ActionBound {
    Pure,
    /// Index in the declared parameter list, not the supplied argument order.
    Via(usize),
}

#[derive(Clone, Debug)]
pub struct CheckedFunction {
    pub name: String,
    pub inherent_on: Option<Type>,
    pub impl_trait: Option<ImplId>,
    /// Number of leading generic parameters inherited from an enclosing `impl[...]` or trait.
    pub impl_generic_count: usize,
    pub is_pub: bool,
    pub is_builtin: bool,
    pub generics: GenericParams,
    pub params: Vec<CheckedParam>,
    pub accessor: Option<CheckedAccessor>,
    /// Success type for a written fallible header, otherwise the full return type.
    pub return_ty: Type,
    pub result_header_err: Option<Type>,
    pub lending: LendingContract,
    pub from_sources: Vec<DependencySource>,
    pub locals: Vec<CheckedLocal>,
    pub body: CheckedBlock,
    pub boundary: FunctionBoundary,
    pub may_suspend: bool,
    pub may_park: bool,
    pub may_block: bool,
    /// Captures consumed by a once invocation even when the body only reads or mutates them.
    pub(crate) closure: Option<Box<ownership::ClosureContext>>,
    pub once_captures: Vec<LocalId>,
    pub span: Span,
}

/// Public accessor contract. The receiver footprint is its first parameter
/// (whole or regional); the yielded type is independent of the activation's
/// void return.
#[derive(Clone, Debug)]
pub struct CheckedAccessor {
    /// Publish a replaced shared descriptor to every possible receiver carrier.
    pub publish_receiver: bool,
    /// Every normal completion lends a place exactly once.
    pub always: bool,
    pub intent: ProjectionIntent,
    pub ty: Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectionIntent {
    Read,
    Mut,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DefinitionOwner {
    Function(FnId),
    Test(usize),
}

impl CheckedFunction {
    /// Lending projections select a receiver by access. An
    /// ordinary method with `mut self` still has a single, fixed contract.
    pub(crate) fn builtin_projection_intent(&self) -> Option<ProjectionIntent> {
        if !self.is_builtin {
            return None;
        }
        let CheckedExprKind::Call(CallTarget::Builtin(op), _) = &self.body.tail.as_ref()?.kind
        else {
            return None;
        };
        match op {
            BuiltinOp::Net(NetOp::Split) => Some(ProjectionIntent::Mut),
            BuiltinOp::MapView | BuiltinOp::Gpu(gpu::GpuOp::Span | gpu::GpuOp::SpanMut) => Some(
                if self.params.first()?.intent.access() == ParamIntent::Mut {
                    ProjectionIntent::Mut
                } else {
                    ProjectionIntent::Read
                },
            ),
            _ => None,
        }
    }

    /// Even a required projection can bypass its body on acquisition failure.
    pub fn guaranteed_yield(&self) -> bool {
        self.accessor.as_ref().unwrap().always && self.result_header_err.is_none()
    }

    pub fn call_type(&self) -> Type {
        self.return_ty.call_result(self.result_header_err.as_ref())
    }
}

#[derive(Clone, Debug)]
pub struct CheckedTest {
    pub name: String,
    pub id_json: String,
    pub err_ty: Option<Type>,
    pub locals: Vec<CheckedLocal>,
    pub body: CheckedBlock,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedLocal {
    pub name: String,
    pub ty: Type,
    pub mutable: bool,
    pub borrowed: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct InspectedExpr {
    pub span: Span,
    pub(crate) target: Option<inspect::SourceTarget>,
    pub ty: Type,
    pub origins: OriginSet,
    pub loans: Vec<CheckedLoan>,
    pub acquisition: Option<Acquisition>,
    pub call: Option<CallTarget>,
    pub arguments: Vec<Acquisition>,
    pub captures: Vec<InspectedCapture>,
}

#[derive(Clone, Debug, Serialize)]
pub struct InspectedCapture {
    pub name: String,
    pub root: LocalId,
    pub path: Vec<LoanProjection>,
    pub intent: ParamIntent,
    pub formation: Acquisition,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accesses: Vec<CaptureAccess>,
}

#[derive(Clone, Debug)]
pub struct CheckedBlock {
    pub span: Span,
    pub statements: Vec<CheckedStmt>,
    pub tail: Option<Box<CheckedExpr>>,
    pub ty: Type,
    pub exit: Option<Exit>,
}

#[derive(Clone, Debug)]
pub enum CheckedStmt {
    Bind {
        pattern: CheckedPattern,
        value: CheckedExpr,
        otherwise: Option<CheckedBlock>,
    },
    Assign {
        place: CheckedPlace,
        op: Option<BinaryOp>,
        value: CheckedExpr,
    },
    Defer(DeferId, CheckedExpr),
    Yield(CheckedExpr),
    /// Built-in accessors can lend a checked nullable native place.
    YieldIfPresent(CheckedExpr),
    Expression(CheckedExpr),
}

#[derive(Clone, Debug)]
pub struct CheckedExpr {
    pub id: ExprId,
    pub span: Span,
    pub ty: Type,
    pub acquisition: Option<Acquisition>,
    pub kind: CheckedExprKind,
}

#[derive(Clone, Debug)]
pub enum CheckedExprKind {
    Literal(Constant),
    Const(ConstId),
    ConstParam(usize),
    ConstValue(Box<ConstExpr>),
    Place(CheckedPlace),
    Block(CheckedBlock),
    Scope {
        registrar: Option<LocalId>,
        deadline: Option<Box<CheckedExpr>>,
        body: CheckedBlock,
    },
    Spawn {
        registrar: Box<CheckedExpr>,
        task: Box<CheckedExpr>,
        direct: FnId,
    },
    Tuple(Vec<CheckedExpr>),
    Array(Vec<CheckedExpr>),
    Repeat(Box<CheckedExpr>, Box<Type>),
    Record(StructId, Vec<(usize, CheckedExpr)>),
    Variant(VariantId, Vec<(usize, CheckedExpr)>),
    Project(Box<CheckedExpr>, Projection),
    Call(CallTarget, Vec<CheckedArgument>),
    Closure(Vec<Capture>),
    FunctionAddress(FnId, Vec<Type>),
    Unary(UnaryOp, Box<CheckedExpr>),
    Binary(BinaryOp, Box<CheckedExpr>, Box<CheckedExpr>),
    Range {
        inclusive: bool,
        start: Option<Box<CheckedExpr>>,
        end: Option<Box<CheckedExpr>>,
    },
    Propagate {
        value: Box<CheckedExpr>,
        failure: Option<Exit>,
    },
    Catch(Box<CheckedExpr>, Box<CheckedArm>),
    Coalesce(Box<CheckedExpr>, Box<CheckedExpr>),
    If(
        Box<CheckedCondition>,
        CheckedBlock,
        Option<Box<CheckedExpr>>,
    ),
    WithProjection {
        accessor: FnId,
        type_args: Vec<Type>,
        args: Vec<CheckedArgument>,
        binding: LocalId,
        body: CheckedBlock,
        otherwise: Option<Box<CheckedExpr>>,
    },
    Match(Box<CheckedExpr>, Vec<CheckedArm>),
    Loop(LoopId, Box<CheckedLoopHead>, CheckedBlock),
    Transfer {
        exit: Exit,
        value: Option<Box<CheckedExpr>>,
    },
}

#[derive(Clone, Debug)]
pub struct CheckedPlace {
    pub root: LocalId,
    pub projections: Vec<Projection>,
    pub ty: Type,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Projection {
    BoxPayload,
    Field(usize),
    /// A synthesized span descriptor over one column, not a stored struct field.
    Column(usize, Type),
    Index(Box<CheckedExpr>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Acquisition {
    Read,
    Mut,
    Copy,
    Move,
    Span,
    MutSpan,
    MatchRead,
}

/// A checked region carried by an expression or prepared argument.
/// A dynamic index covers every possible element at that projection.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
pub struct CheckedLoan {
    pub root: LocalId,
    pub path: Vec<LoanProjection>,
    pub exclusive: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LoanProjection {
    BoxPayload,
    Field(usize),
    Region(RegionId),
    Column(usize),
    Variant(VariantId),
    Index(Option<i128>),
    Split {
        operation: ExprId,
        right: bool,
    },
    /// A span/slice window over the preceding container projection.
    /// `start`/`len` are absolute within that container when known.
    SpanWindow {
        operation: ExprId,
        start: Option<i128>,
        len: Option<i128>,
    },
    Referent,
    /// Backing carried by a task's result, as distinct from its registrar.
    TaskResult,
}

#[derive(Clone, Debug)]
pub struct Capture {
    pub requirements: Vec<LendingBound>,
    pub name: String,
    pub intent: ParamIntent,
    pub formation: Acquisition,
    pub value: CheckedExpr,
    /// Logical borrows relative to the address stored in a scoped environment.
    /// Empty means the ordinary whole-place formation acquisition.
    pub accesses: Vec<CaptureAccess>,
    /// Owner paths this visitor may move, relative to the captured address.
    pub(crate) moves: Vec<(Vec<LoanProjection>, Span)>,
    /// On this pending exit, paths still moved after visitor cleanup.
    pub(crate) exit_holes: Vec<ownership::VisitHole>,
    /// Sources by result component for a visitor's synthetic exit slot.
    /// Parameter indices refer to the visitor's captures, never the item.
    pub(crate) exit_sources: Option<Vec<ownership::VisitSource>>,
    /// Captured-to-captured writebacks proven in a scoped closure body.
    /// Parameter indices refer to the closure's captures.
    pub(crate) writebacks: Vec<ownership::CaptureWriteback>,
}

#[derive(Clone, Debug, Serialize)]
pub struct CaptureAccess {
    pub path: Vec<LoanProjection>,
    pub acquisition: Acquisition,
    #[serde(skip)]
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct CheckedArgument {
    // Print arguments use the roles in `print_slot`.
    pub parameter: usize,
    pub acquisition: Acquisition,
    pub value: CheckedExpr,
}

// A direct format literal is one value, even after expanding its fields.
pub(crate) mod print_slot {
    pub const VALUE: usize = 2;
    pub const WRITER: usize = 3;
    pub const CONTINUATION: usize = 4;
    pub const SINK: usize = 5;

    pub fn renders(slot: usize) -> bool {
        matches!(slot, VALUE | CONTINUATION)
    }
}

#[derive(Clone, Debug)]
pub enum CheckedCondition {
    Value(CheckedExpr),
    Let(CheckedPattern, CheckedExpr),
    Comptime(ComptimePredicate),
}

#[derive(Clone, Debug)]
pub enum ComptimePredicate {
    Scalar(Box<CheckedExpr>),
    Capability(Type, TraitRef),
    Target(bool),
}

#[derive(Clone, Debug)]
pub enum CheckedLoopHead {
    Loop,
    While(CheckedCondition),
    /// Like `while let`, but the receiver loan ends with each step.
    Cursor(CheckedCondition),
    For(CheckedPattern, CheckedExpr),
    /// A half-open range with two checked compile-time endpoints.
    ComptimeFor(CheckedPattern, CheckedExpr),
    /// Present only in a native program. Each iteration already has its induction binding.
    Expanded(Vec<CheckedBlock>),
}

#[derive(Clone, Debug)]
pub struct CheckedArm {
    pub pattern: CheckedPattern,
    pub guard: Option<CheckedExpr>,
    pub body: CheckedExpr,
}

#[derive(Clone, Debug)]
pub struct CheckedPattern {
    pub ty: Type,
    pub span: Span,
    pub kind: CheckedPatternKind,
}

#[derive(Clone, Debug)]
pub enum CheckedPatternKind {
    Wildcard,
    Bind(LocalId),
    Literal(Constant),
    /// Checked inclusive bounds in the scrutinee's integer domain.
    IntegerRange(i128, i128),
    Tuple(Vec<CheckedPattern>),
    Record(StructId, Vec<(usize, CheckedPattern)>),
    Variant(VariantId, Vec<(usize, CheckedPattern)>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VariantId {
    Enum(EnumId, usize),
    None,
    Some,
    Ok,
    Err,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Exit {
    Return,
    ReturnOk,
    ReturnNone,
    Report,
    Fail,
    Break(LoopId),
    Continue(LoopId),
}

#[derive(Clone, Debug)]
pub enum CallTarget {
    Callable {
        callee: Box<CheckedExpr>,
        acquisition: Acquisition,
        signature: CallableSignature,
        /// Populated only by specialization. Otherwise the callee is a native pointer.
        direct: Option<FnId>,
    },
    Function(FnId, Vec<Type>),
    TraitMethod {
        trait_id: TraitId,
        method_index: usize,
        receiver_ty: Type,
        trait_args: Vec<Type>,
        fn_args: Vec<Type>,
    },
    DynMethod {
        trait_id: TraitId,
        trait_args: Vec<Type>,
        method_index: usize,
        slot: usize,
        params: Vec<CheckedParam>,
    },
    Erase(Erasure),
    Builtin(BuiltinOp),
}

#[derive(Clone, Debug)]
pub enum Erasure {
    Concrete(Box<DynTrait>),
    Callable(Box<CallableSignature>),
    Reborrow,
    Native(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BoxOp {
    NewRecover,
    Inspect,
    IntoInner,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PoolKind {
    Pool,
    Id,
    PoolView,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PoolOp {
    InsertRecover,
    Get,
    Project,
    Remove,
}

/// Discriminants shared by the checked IoError definition and native lowering.
#[derive(Clone, Copy, Debug)]
pub enum IoErrorTag {
    Argument,
    Open,
    Read,
    TooLarge,
    Write,
    Cancelled,
    InvalidPath,
    Close,
    InvalidUtf8,
    Timeout,
    Sync,
}

/// Mode argument of the native __vero_fs_open ABI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum FileOpenMode {
    Read = 0,
    Truncate = 1,
    Append = 2,
    CreateNew = 3,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IoOp {
    Open(FileOpenMode),
    Read,
    Write,
    Flush,
    SyncAll,
    Close,
    DropFile,
    Lines,
    NextLine,
    DropLines,
    StandardStream,
    StdinRead,
    StdinLines,
    StandardWrite { stderr: bool },
    StandardFlush,
}

impl IoOp {
    pub(crate) fn may_block(self) -> bool {
        matches!(
            self,
            Self::Open(_)
                | Self::Read
                | Self::Write
                | Self::Flush
                | Self::SyncAll
                | Self::Close
                | Self::DropFile
                | Self::NextLine
                | Self::StdinRead
                | Self::StandardWrite { .. }
                | Self::StandardFlush
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum HostedOp {
    ReadFile { text: bool },
    WriteFile,
    Probe(FsProbe),
    Change(FsChange),
    ReadDir,
    SyncDir,
    OpenDirEntries,
    NextDirEntry,
    OpenRawDirEntries,
    NextDirEntryWithKind,
    DropDirEntries,
    FileSize,
    Metadata,
    EnvGetVar,
    CurrentDir,
    TempDir,
    CommandNew,
    CommandArg,
    CommandOutput,
    CommandStreamStart,
    CommandStreamNext,
    CommandStreamFinish,
    CommandStreamStop,
    CommandStreamDrop,
    CommandDrop,
    ProcessSuccess,
    Exit,
}

impl HostedOp {
    pub(crate) fn may_block(self) -> bool {
        matches!(
            self,
            Self::ReadFile { .. }
                | Self::WriteFile
                | Self::Probe(_)
                | Self::Change(_)
                | Self::ReadDir
                | Self::SyncDir
                | Self::OpenDirEntries
                | Self::NextDirEntry
                | Self::OpenRawDirEntries
                | Self::NextDirEntryWithKind
                | Self::DropDirEntries
                | Self::FileSize
                | Self::Metadata
                | Self::CurrentDir
                | Self::CommandOutput
                | Self::CommandStreamStart
                | Self::CommandStreamNext
                | Self::CommandStreamFinish
                | Self::CommandStreamStop
                | Self::CommandStreamDrop
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub enum FsProbe {
    Exists,
    IsFile,
    IsDir,
}

#[derive(Clone, Copy, Debug)]
pub enum FsChange {
    CreateDir,
    RemoveFile,
    RemoveDir,
    Rename,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetOp {
    V4,
    Parse,
    Port,
    Format,
    Bind { tcp: bool },
    Connect,
    Addr { peer: bool },
    Accept,
    Split,
    ReadInto,
    WriteAll,
    WriteSome,
    Flush,
    SendTo,
    RecvFrom,
    Close,
    Drop,
}

impl NetOp {
    fn may_suspend(self) -> bool {
        matches!(
            self,
            Self::Connect
                | Self::Accept
                | Self::ReadInto
                | Self::WriteAll
                | Self::WriteSome
                | Self::SendTo
                | Self::RecvFrom
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SyncKind {
    Atomic,
    Shared,
    Weak,
    Arc,
    ArcWeak,
    Mutex,
    MutexGuard,
    Channel,
    Sender,
    Receiver,
}

impl SyncKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Atomic => "Atomic",
            Self::Shared => "Shared",
            Self::Weak => "Weak",
            Self::Arc => "Arc",
            Self::ArcWeak => "ArcWeak",
            Self::Mutex => "Mutex",
            Self::MutexGuard => "MutexGuard",
            Self::Channel => "Channel",
            Self::Sender => "Sender",
            Self::Receiver => "Receiver",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncOp {
    AtomicNew,
    Atomic(AtomicOp),
    NewRecover,
    Share,
    Downgrade,
    Inspect,
    Upgrade,
    Hosted(HostedSyncOp),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostedSyncOp {
    MutexNewRecover,
    Lock,
    TryLock,
    GuardPayload,
    Unlock,
    Bounded,
    Send,
    TrySend,
    CloneSender,
    CloseSender,
    Recv,
    TryRecv,
    CloseReceiver,
    AvailableParallelism,
    Checkpoint,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum AtomicOp {
    Load,
    Store,
    Swap,
    CompareExchange,
    FetchAdd,
    FetchSub,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeOp {
    Duration(u64),
    AsNs,
    AsMs,
    Now,
    After,
    Since,
    Elapsed,
    Sleep,
    SleepUntil,
}

#[derive(Clone, Copy, Debug)]
pub enum CInteger {
    Char,
    Int,
    UInt,
    Long,
    ULong,
    Size,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RawOp {
    Null,
    IsNull,
    Cast,
    SpanAddress,
    Read,
    ReadVolatile,
    WriteVolatile,
    WriteInit,
    WriteReplace,
    Offset(Type),
    FromRawParts,
    FromStaticRawParts,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollectionView {
    Map(EntryVisit),
    Simd { mutable: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryVisit {
    Pair,
    Key,
    Value,
    ValueMut,
    EntryMut,
    Set,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetOp {
    Contains,
    Insert,
    InsertRecover,
    Remove,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextOp {
    FormatRadix,
    AsciiCase,
    Replace,
    Validate,
    StrView,
    Retain,
    Release,
    Compact,
    IntoBytes,
    BuilderCapacity,
    BuilderAppend,
    BuilderFinish,
    Trim,
    StartsWith,
    EndsWith,
    Contains,
    StripPrefix,
    StripSuffix,
    SplitOnce,
    Args,
    ArgsLen,
    ArgsGet,
    ArgsBytes,
    ArgsProgram,
    ArgsProgramBytes,
    ArgsByteTraversal,
    Lines,
    Split,
    SplitNext,
}

#[derive(Clone, Debug)]
pub enum BuiltinOp {
    EmptyCollection,
    Report,
    Compute(ComputeOp),
    Gpu(gpu::GpuOp),
    /// A checked launch interface and its inferred or explicit generic arguments.
    GpuSubmit(FnId, Vec<Type>),
    IndexNew,
    IndexWiden,
    Simd(SimdOp),
    Math(MathOp),
    Raw(RawOp),
    Box(BoxOp),
    Io(IoOp),
    Net(NetOp),
    Hosted(HostedOp),
    Print {
        sink: Option<Type>,
        write: Option<FnId>,
        renders: Vec<FnId>,
    },
    DisplayScalar(Option<FnId>),
    WriteSink(Option<FnId>),
    Text(TextOp),
    Set(SetOp, Option<MapDispatch>),
    HashTableEqual(Option<(FnId, Option<FnId>)>),
    MapView,
    HashTraverse {
        item: EntryVisit,
        intent: ParamIntent,
        visit: Option<FnId>,
    },
    SimdPreferredWidth(Option<u64>),
    SimdChunks {
        mutable: bool,
        width: u64,
    },
    SimdChunksVisit {
        mutable: bool,
        width: u64,
        visit: Option<FnId>,
    },
    SequenceReorder(ReorderOp),
    ParseNumber,
    Trap,
    Arena(ArenaOp),
    List(ListOp),
    Deque(DequeOp),
    Map(MapOp, Option<MapDispatch>),
    Pool(PoolOp),
    Sync(SyncOp),
    Table(TableOp),
    Time(TimeOp),
    ScopeCancel,
    ScopeIsCancelled,
    TaskJoin,
    Hash(HashPlan),
    HasherWrite,
    Traverse {
        intent: ParamIntent,
        visit: Option<FnId>,
    },
    Assert,
    Drop,
    Min,
    Max,
    Integer(IntegerOp),
    Len,
    IsEmpty,
    Span,
    SpanMut,
    MutView,
    MutTarget,
    Get,
    SpanInspect,
    Slice {
        fallible: bool,
    },
    SplitAt,
    BytesView,
    IntegerBytes {
        width: u8,
        little: bool,
    },
    ReadEndian {
        width: u8,
        little: bool,
    },
    /// Reinterpret float bits as u32/u64.
    ToBits,
    /// Reinterpret u32/u64 bits as a float.
    FromBits,
    /// Fused multiply-add on floats.
    MulAdd,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComputeOp {
    FromSpan,
    Accelerator,
    MapToHost {
        map: Option<FnId>,
    },
    MapReduce {
        map: Option<FnId>,
        reduce: Option<FnId>,
    },
    HistogramU8,
}

impl ComputeOp {
    pub(crate) const CPU: usize = 0;
    pub(crate) const GPU: usize = 1;
    pub(crate) const FIXED_TREE: usize = 0;
    pub(crate) const ALLOCATION: usize = 0;
    pub(crate) const UNAVAILABLE: usize = 1;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IntegerOp {
    WrappingAdd,
    WrappingSub,
    WrappingMul,
    WrappingShl,
    WrappingShr,
    CountOnes,
}

impl IntegerOp {
    fn method(name: &str) -> Option<Self> {
        Some(match name {
            "wrapping_add" => Self::WrappingAdd,
            "wrapping_sub" => Self::WrappingSub,
            "wrapping_mul" => Self::WrappingMul,
            "wrapping_shl" => Self::WrappingShl,
            "wrapping_shr" => Self::WrappingShr,
            "count_ones" => Self::CountOnes,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SimdOp {
    MaskFrom,
    MaskPrefix,
    MaskCount,
    MaskFirst,
    FromArray,
    ToArray,
    Widen,
    Exact,
    /// Fused unsigned `exact.[D]().or_trap()`. Device lowering requires proof.
    ExactOrTrap,
    RoundTo,
    Splat,
    Compare(BinaryOp),
    Select,
    Extract,
    Replace,
    ReduceSum,
    ReduceWrappingSum,
    ReduceMin,
    ReduceMax,
    Load,
    Store,
    LoadOr,
    LoadPartial,
    MaskedLoad,
    MaskedStore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArenaOp {
    New,
    AllocRecover,
    Reset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListOp {
    WithCapacity,
    Filled,
    Reserve,
    Resize,
    From,
    PushRecover,
    Pop,
    Clear,
    Truncate,
    SwapRemove,
    Append,
    Extend,
    ExtendReserved,
}

/// Growable ring-buffer queue operations from `std.collections`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DequeOp {
    PushFrontRecover,
    PushBackRecover,
    PopFront,
    PopBack,
    Front,
    Back,
    InspectFront,
    InspectBack,
    Clear,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TableOp {
    PushRecover,
    SwapRemove,
    Span,
    SpanMut,
    SplitAt,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MapOp {
    Contains,
    Get,
    Project,
    EntryOrInsert,
    Insert,
    InsertRecover,
    Remove,
}

#[derive(Clone, Copy, Debug)]
pub enum ReorderOp {
    Reverse,
    Swap,
    Sort(SortKind, Option<FnId>),
    SortBy(SortKind, Option<FnId>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SortKind {
    Stable,
    Unstable,
}

#[derive(Clone, Copy, Debug)]
pub struct MapDispatch {
    pub hash: FnId,
    pub equal: FnId,
}

#[derive(Clone, Debug)]
pub enum HashPlan {
    Box(FnId),
    Leaf(FnId),
    Fields(Vec<FnId>),
    Sum {
        tag_writer: FnId,
        variants: Vec<Vec<FnId>>,
    },
    Array(FnId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    BitAnd,
    BitOr,
    BitXor,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum UnaryOp {
    Negate,
    BitNot,
    Not,
}

impl CheckedExpr {
    pub(crate) fn is_scoped_closure_literal(&self) -> bool {
        matches!(self.kind, CheckedExprKind::Closure(_))
            && matches!(&self.ty, Type::Closure(shape) if !shape.signature.owned)
    }

    pub(crate) fn place(&self) -> Option<&CheckedPlace> {
        match &self.kind {
            CheckedExprKind::Place(place) => Some(place),
            _ => None,
        }
    }
}
