use super::{
    Acquisition, CheckedParam, CheckedProgram, DependencySource, DynTrait, EnumId, FnId, ImplId,
    LocalId, OpaqueId, PoolKind, StructId, SyncKind, TableKind, TraitId, VariantPayload,
};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Type {
    Void,
    Never,
    Bool,
    Int,
    UInt,
    I8,
    I16,
    I32,
    I64,
    U8,
    U16,
    U32,
    U64,
    F32,
    F64,
    Index(Box<Type>),
    Simd(Box<Type>, Box<Type>),
    Mask(Box<Type>),
    Str,
    Text,
    TextBuilder,
    Args,
    File,
    /// Hidden backing type of `File.lines()`.
    FileLines,
    Array {
        elem: Box<Type>,
        len: Box<Type>,
    },
    Const(Box<super::ConstExpr>),
    Span(Box<Type>),
    MutSpan(Box<Type>),
    Mut(Box<Type>),
    Table(TableKind, Box<Type>),
    /// Growable ring-buffer ownership queue from `std.collections`.
    Deque(Box<Type>),
    Map {
        key: Box<Type>,
        value: Box<Type>,
    },
    Pool(PoolKind, Box<Type>),
    /// Private native accumulator used when specializing Map's Hash calls.
    NativeHasher,
    Range(Box<Type>),
    Option(Box<Type>),
    Result {
        ok: Box<Type>,
        err: Box<Type>,
    },
    Tuple(Vec<Type>),
    Struct(StructId, Vec<Type>),
    Enum(EnumId, Vec<Type>),
    Param(usize),
    Opaque(OpaqueId, Vec<Type>),
    AssocProj {
        base: Box<Type>,
        trait_ref: TraitRef,
        assoc: String,
    },
    NumericError,
    SliceError,
    Callable(Box<CallableSignature>),
    FnPointer(Box<CallableSignature>),
    RawPtr(bool, Box<Type>),
    CVoid,
    Closure(Box<ClosureShape>),
    /// A compiler-internal address, used for captures and intrinsic projections.
    CaptureAddress,
    Arena,
    ArenaVal(Box<Type>),
    List(Box<Type>),
    Box(Box<Type>),
    Dyn(Box<DynTrait>),
    Sync(SyncKind, Box<Type>),
    Scope,
    TaskHandle(Box<Type>),
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CallableMode {
    Serial,
    Mut,
    Once,
}

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum CallableAbi {
    #[default]
    Native,
    Unsafe,
    C,
}

impl CallableAbi {
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Native => "fn",
            Self::Unsafe => "unsafe fn",
            Self::C => "extern \"C\" fn",
        }
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CallableSignature {
    pub effects: CallableEffects,
    pub abi: CallableAbi,
    pub owned: bool,
    pub send: bool,
    pub share: bool,
    pub mode: CallableMode,
    pub params: Vec<(ParamIntent, Type)>,
    pub result: Type,
}

pub(crate) const MAX_SUBSTITUTION_NODES: usize = 4096;
pub(super) const MAX_STORAGE_DEPTH: usize = 128;

// Depth alone does not contain substitutions such as T -> (T, T).
// Count the concrete argument tree, not the layout of nominal types.
pub(crate) fn substitution_fits<'a>(
    roots: impl IntoIterator<Item = &'a Type>,
    args: &'a [Type],
) -> bool {
    count_nodes(roots, args).is_some()
}

fn count_nodes<'a>(roots: impl IntoIterator<Item = &'a Type>, args: &'a [Type]) -> Option<usize> {
    let mut pending: Vec<&Type> = roots.into_iter().collect();
    let mut remaining = MAX_SUBSTITUTION_NODES;
    while let Some(ty) = pending.pop() {
        remaining = remaining.checked_sub(1)?;
        match ty {
            Type::Param(i) if *i < args.len() => {
                // Count the argument without substituting its own binders.
                let size = count_nodes([&args[*i]], &[])?;
                remaining = remaining.checked_sub(size - 1)?;
            }
            Type::AssocProj {
                base, trait_ref, ..
            } => {
                pending.push(base);
                pending.extend(&trait_ref.args);
            }
            Type::Opaque(_, args) => pending.extend(args),
            Type::Simd(elem, _)
            | Type::Array { elem, .. }
            | Type::Span(elem)
            | Type::MutSpan(elem)
            | Type::Mut(elem)
            | Type::Table(_, elem)
            | Type::ArenaVal(elem)
            | Type::List(elem)
            | Type::Deque(elem)
            | Type::Box(elem)
            | Type::Range(elem)
            | Type::Option(elem)
            | Type::Pool(_, elem)
            | Type::Sync(_, elem)
            | Type::TaskHandle(elem)
            | Type::RawPtr(_, elem) => pending.push(elem),
            Type::Dyn(interface) => pending.extend(interface.types()),
            Type::Map { key, value } => pending.extend([key.as_ref(), value.as_ref()]),
            Type::Result { ok, err } => pending.extend([ok.as_ref(), err.as_ref()]),
            Type::Tuple(args) | Type::Struct(_, args) | Type::Enum(_, args) => pending.extend(args),
            Type::Callable(sig) | Type::FnPointer(sig) => {
                pending.extend(sig.params.iter().map(|(_, t)| t));
                pending.push(&sig.result);
            }
            Type::Closure(shape) => {
                pending.extend(&shape.type_args);
                pending.extend(shape.fields.iter().map(|(_, t)| t));
                pending.extend(shape.signature.params.iter().map(|(_, t)| t));
                pending.push(&shape.signature.result);
            }
            _ => {}
        }
    }
    Some(MAX_SUBSTITUTION_NODES - remaining)
}

/// Invocation inputs are positional; capture parameters are never part of
/// this contract. Source labels are presentation only.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct CallableEffects {
    pub lending: super::LendingContract,
    /// Invocation only; formation and cleanup are separate operations.
    pub pure: bool,
    pub from: Vec<DependencySource>,
    pub writes: std::collections::BTreeMap<usize, Vec<DependencySource>>,
}

impl CallableEffects {
    pub(crate) fn new(params: &[CheckedParam], from: Vec<DependencySource>) -> Self {
        let writes = params
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.writeback_from.is_empty())
            .map(|(i, p)| (i, p.writeback_from.clone()))
            .collect();
        Self {
            from,
            writes,
            pure: false,
            lending: Default::default(),
        }
    }

    pub(crate) fn covers(&self, actual: &Self) -> bool {
        self.lending.accepts(&actual.lending)
            && (!self.pure || actual.pure)
            && actual.from.iter().all(|s| s.covered_by(&self.from))
            && actual.writes.iter().all(|(i, terms)| {
                self.writes
                    .get(i)
                    .is_some_and(|allowed| terms.iter().all(|s| s.covered_by(allowed)))
            })
    }
}

fn result_clause(terms: Vec<String>) -> String {
    match terms.as_slice() {
        [term] => format!("from {term}"),
        _ => format!("from ({})", terms.join(", ")),
    }
}

pub(super) struct ResultDisplay<'a> {
    pub program: &'a CheckedProgram,
    pub generics: &'a GenericParams,
    pub public: bool,
    pub sources: &'a [DependencySource],
    pub needs_bound: &'a dyn Fn(&Type) -> bool,
    pub name: &'a dyn Fn(&Type) -> String,
    pub label: &'a dyn Fn(&DependencySource) -> String,
}

impl ResultDisplay<'_> {
    pub fn display(&self, ret: &Type, err: Option<&Type>) -> String {
        match err {
            None => self.render(ret, &[], false),
            Some(err) => self.render(&Type::result(ret.clone(), err.clone()), &[], true),
        }
        .0
    }

    fn terms(&self, path: &[super::LoanProjection]) -> Vec<String> {
        self.sources
            .iter()
            .filter(|s| s.component == path)
            .map(self.label)
            .collect()
    }

    fn below(&self, path: &[super::LoanProjection]) -> bool {
        self.sources
            .iter()
            .any(|s| s.component.len() > path.len() && s.component.starts_with(path))
    }

    fn field_entries(
        &self,
        ty: &Type,
        path: &[super::LoanProjection],
        prefix: &str,
        out: &mut Vec<String>,
    ) {
        let Type::Struct(id, args) = ty.normalize(self.program, self.generics) else {
            return;
        };
        let def = &self.program.structs[id.0];
        for (index, field) in def.fields.iter().enumerate() {
            // Private siblings follow elision, never spell them in a public contract.
            if self.public && !field.is_pub {
                continue;
            }
            let mut next = path.to_vec();
            next.push(super::LoanProjection::Field(index));
            let name = format!("{prefix}{}", field.name);
            let terms = self.terms(&next);
            if !terms.is_empty() {
                out.push(format!("{name} {}", result_clause(terms)));
                continue;
            }
            let field_ty = field
                .ty
                .substitute_and_normalize(self.program, self.generics, &args);
            if self.below(&next) {
                self.field_entries(&field_ty, &next, &format!("{name}."), out);
            } else if (self.needs_bound)(&field_ty) {
                out.push(format!("{name} from ()"));
            }
        }
    }

    fn render(&self, ty: &Type, path: &[super::LoanProjection], implicit: bool) -> (String, bool) {
        use super::LoanProjection::{Field, Variant};
        use super::VariantId;
        let below = self.below(path);
        let mut terms = self.terms(path);
        let child = |ty: &Type, suffix: &[super::LoanProjection]| {
            // A whole-result clause already covers both operands of `!`.
            if !below {
                return (self.name)(ty);
            }
            let mut next = path.to_vec();
            next.extend_from_slice(suffix);
            let (text, qualified) = self.render(ty, &next, false);
            if implicit && qualified {
                format!("({text})")
            } else {
                text
            }
        };
        let mut result = match ty {
            Type::Result { ok, err } if implicit || below => {
                let ok = child(ok, &[Variant(VariantId::Ok), Field(0)]);
                let err = child(err, &[Variant(VariantId::Err), Field(0)]);
                if implicit {
                    format!("{ok} ! {err}")
                } else {
                    format!("Result[{ok}, {err}]")
                }
            }
            Type::Option(t) if below => format!(
                "Option[{}]",
                child(t, &[Variant(VariantId::Some), Field(0)])
            ),
            Type::Tuple(items) if below => {
                let fields = items
                    .iter()
                    .enumerate()
                    .map(|(i, t)| child(t, &[Field(i)]))
                    .collect::<Vec<_>>()
                    .join(", ");
                if items.len() == 1 {
                    format!("({fields},)")
                } else {
                    format!("({fields})")
                }
            }
            Type::Struct(id, _) if below => {
                if self.public && !self.program.structs[id.0].is_pub {
                    // An opaque result can only advertise a whole-value bound.
                    for source in self
                        .sources
                        .iter()
                        .filter(|s| s.component.starts_with(path))
                    {
                        let text = (self.label)(source);
                        if !terms.contains(&text) {
                            terms.push(text);
                        }
                    }
                    (self.name)(ty)
                } else {
                    let mut entries = Vec::new();
                    self.field_entries(ty, path, "", &mut entries);
                    format!("{}({})", (self.name)(ty), entries.join(", "))
                }
            }
            _ => (self.name)(ty),
        };
        match terms.as_slice() {
            [] if !below && (self.needs_bound)(ty) => result.push_str(" from ()"),
            [] => return (result, false),
            _ => result.push_str(&format!(" {}", result_clause(terms))),
        }
        (result, true)
    }
}

impl CallableSignature {
    pub fn map_types(&self, mut map: impl FnMut(&Type) -> Type) -> Self {
        let mut effects = self.effects.clone();
        for source in effects
            .from
            .iter_mut()
            .chain(effects.writes.values_mut().flatten())
        {
            source.map_types(&mut map);
        }
        for bound in effects.lending.0.values_mut().flatten() {
            bound.map_types(&mut map);
        }
        Self {
            effects,
            abi: self.abi,
            owned: self.owned,
            send: self.send,
            share: self.share,
            mode: self.mode,
            params: self
                .params
                .iter()
                .map(|(intent, ty)| (*intent, map(ty)))
                .collect(),
            result: map(&self.result),
        }
    }

    /// Only the invocation ABI and effects belong to the pointer value.
    /// Ownership, mode and concurrency markers constrain the callback use.
    pub(super) fn into_pointer(self) -> Type {
        Type::FnPointer(Box::new(Self {
            owned: false,
            send: false,
            share: false,
            mode: CallableMode::Serial,
            ..self
        }))
    }

    /// Pointers have no environment and can be copied for each invocation.
    pub(crate) fn accepts_pointer(&self, source: &Self) -> bool {
        (self.abi == source.abi
            || (self.abi == CallableAbi::Unsafe && source.abi == CallableAbi::Native))
            && self.params == source.params
            && self.result == source.result
            && self.effects.covers(&source.effects)
    }

    pub fn accepts(&self, source: &Self) -> bool {
        self.accepts_with(source, Type::eq)
    }

    pub(crate) fn accepts_with(
        &self,
        source: &Self,
        compatible: impl Fn(&Type, &Type) -> bool,
    ) -> bool {
        self.abi == source.abi
            && (!self.owned || source.owned)
            && source.mode <= self.mode
            && self.params.len() == source.params.len()
            && self
                .params
                .iter()
                .zip(&source.params)
                .all(|((i, a), (j, b))| i == j && compatible(a, b))
            && compatible(&self.result, &source.result)
            && self.effects.covers(&source.effects)
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ClosureShape {
    pub function: FnId,
    /// A named `take(...)` environment retains its captured backing.
    pub named_captures: bool,
    pub type_args: Vec<Type>,
    pub signature: CallableSignature,
    pub fields: Vec<(Acquisition, Type)>,
}

impl ClosureShape {
    // A function item adapted to a callback also has a ClosureShape.
    pub(super) fn is_scoped_literal(&self, program: &CheckedProgram) -> bool {
        !self.signature.owned
            && program
                .functions
                .get(self.function.0)
                .is_some_and(|f| f.closure.is_some())
    }

    /// A scoped literal can owe a pure invocation proof without changing
    /// the type of its storage. Only use this for callback compatibility.
    pub(crate) fn argument_signature(
        &self,
        program: &CheckedProgram,
    ) -> std::borrow::Cow<'_, CallableSignature> {
        let mut sig = std::borrow::Cow::Borrowed(&self.signature);
        if !sig.effects.pure
            && self.is_scoped_literal(program)
            && matches!(
                program.action_bounds.get(&self.function),
                Some(super::ActionBound::Pure)
            )
        {
            sig.to_mut().effects.pure = true;
        }
        sig
    }

    fn map_types(&self, mut map: impl FnMut(&Type) -> Type) -> Self {
        Self {
            function: self.function,
            named_captures: self.named_captures,
            type_args: self.type_args.iter().map(&mut map).collect(),
            signature: self.signature.map_types(&mut map),
            fields: self.fields.iter().map(|(a, ty)| (*a, map(ty))).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TraitRef {
    pub trait_id: TraitId,
    pub args: Vec<Type>,
}

impl TraitRef {
    pub fn substitute(&self, args: &[Type]) -> Self {
        Self {
            trait_id: self.trait_id,
            args: self.args.iter().map(|ty| ty.substitute(args)).collect(),
        }
    }

    pub fn substitute_and_normalize(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
        args: &[Type],
    ) -> Self {
        Self {
            trait_id: self.trait_id,
            args: self
                .args
                .iter()
                .map(|ty| ty.substitute_and_normalize(program, env, args))
                .collect(),
        }
    }

    pub fn normalize(&self, program: &CheckedProgram, env: &GenericParams) -> Self {
        Self {
            trait_id: self.trait_id,
            args: self
                .args
                .iter()
                .map(|ty| ty.normalize(program, env))
                .collect(),
        }
    }

    pub fn display_in(&self, program: &CheckedProgram, generics: &GenericParams) -> String {
        self.display_with(&|id| program.traits[id.0].name.clone(), &|ty| {
            ty.display_in(program, generics)
        })
    }

    pub(super) fn display_with(
        &self,
        trait_name: &impl Fn(TraitId) -> String,
        type_name: &impl Fn(&Type) -> String,
    ) -> String {
        let name = trait_name(self.trait_id);
        if self.args.is_empty() {
            name
        } else {
            let args = self
                .args
                .iter()
                .map(type_name)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{name}[{args}]")
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GenericParam {
    pub callable: Option<(Vec<String>, CallableSignature)>,
    pub name: String,
    pub bounds: Vec<TraitRef>,
    /// True for inline `some Trait` parameters (inference-only, occupy no explicit type arg slot).
    pub implicit: bool,
    pub const_ty: Option<Type>,
    pub default: Option<Type>,
}

impl GenericParam {
    pub fn argument(&self, index: usize) -> Type {
        match &self.const_ty {
            Some(ty) => {
                super::ConstExpr::typed_argument(ty.clone(), super::ConstExprKind::Param(index))
            }
            None => Type::Param(index),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GenericParams {
    /// Inclusive scalar evidence local to a checked `comptime if` arm.
    pub const_bounds: Vec<(super::ConstExpr, i128, i128)>,
    pub const_ne: Vec<(super::ConstExpr, i128)>,
    pub params: Vec<GenericParam>,
    pub predicates: Vec<(Type, Vec<TraitRef>)>,
}

impl GenericParams {
    pub(super) fn arguments(&self) -> Vec<Type> {
        self.params
            .iter()
            .enumerate()
            .map(|(i, p)| p.argument(i))
            .collect()
    }

    pub(crate) fn assume_trait(&mut self, ty: &Type, witness: &TraitRef) {
        if let Type::Param(index) = ty {
            self.params[*index].bounds.push(witness.clone());
        } else {
            self.predicates.push((ty.clone(), vec![witness.clone()]));
        }
    }

    pub fn explicit_count(&self) -> usize {
        self.params.iter().filter(|p| !p.implicit).count()
    }

    pub fn is_empty(&self) -> bool {
        self.params.is_empty() && self.predicates.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Param(usize),
    Local(LocalId),
    Static,
}

pub type OriginSet = BTreeSet<Origin>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamIntent {
    Read,
    Mut,
    Take,
    // Range parameters borrow elements. The body uses the same two-word
    // representation as a stored view, but never owns a replaceable slot.
    #[serde(rename = "read")]
    RangeRead,
    #[serde(rename = "mut")]
    RangeMut,
}

impl ParamIntent {
    pub(crate) fn access(self) -> Self {
        match self {
            Self::RangeRead => Self::Read,
            Self::RangeMut => Self::Mut,
            other => other,
        }
    }

    pub(crate) fn borrows_range(self) -> bool {
        matches!(self, Self::RangeRead | Self::RangeMut)
    }

    pub(crate) fn parameter_type(self, ty: &Type, display: impl Fn(&Type) -> String) -> String {
        match (self, ty) {
            (Self::RangeRead, Type::Span(elem)) | (Self::RangeMut, Type::MutSpan(elem)) => {
                format!("[{}]", display(elem))
            }
            _ => display(ty),
        }
    }
}

impl Type {
    /// Value conversion only: a mutable pointer slot is invariant.
    pub(crate) fn widens_pointer(&self, source: &Type) -> bool {
        matches!((self, source), (Self::FnPointer(want), Self::FnPointer(got)) if want.accepts_pointer(got))
    }

    pub(crate) fn boxed_callable(&self) -> Option<&CallableSignature> {
        if let Self::Box(elem) = self
            && let Self::Callable(sig) = elem.as_ref()
        {
            Some(sig)
        } else {
            None
        }
    }

    pub(crate) fn indirect_signature(&self) -> &CallableSignature {
        match self {
            Self::FnPointer(sig) => sig,
            _ => self.boxed_callable().expect("checked indirect callable"),
        }
    }

    pub(crate) fn is_erased_box(&self) -> bool {
        matches!(self, Self::Box(elem) if matches!(**elem, Self::Dyn(_) | Self::Callable(_)))
    }

    // The written header determines the outer constructor, even for ! never.
    pub(super) fn call_result(&self, error: Option<&Self>) -> Self {
        match error {
            Some(err) => Self::result(self.clone(), err.clone()),
            None => self.clone(),
        }
    }

    pub fn result(ok: Self, err: Self) -> Self {
        Self::Result {
            ok: Box::new(ok),
            err: Box::new(err),
        }
    }

    /// Transform the immediate components of a type, preserving its constructor.
    pub(crate) fn map_children(&self, mut map: impl FnMut(&Type) -> Type) -> Type {
        match self {
            Self::Opaque(id, args) => Self::Opaque(*id, args.iter().map(map).collect()),
            Self::Struct(id, args) => Self::Struct(*id, args.iter().map(map).collect()),
            Self::Enum(id, args) => Self::Enum(*id, args.iter().map(map).collect()),
            Self::Tuple(args) => Self::Tuple(args.iter().map(map).collect()),
            Self::Callable(sig) => Self::Callable(Box::new(sig.map_types(map))),
            Self::FnPointer(sig) => Self::FnPointer(Box::new(sig.map_types(map))),
            Self::Closure(shape) => Self::Closure(Box::new(shape.map_types(map))),
            Self::Array { elem, len } => Self::Array {
                elem: Box::new(map(elem)),
                len: Box::new(map(len)),
            },
            Self::Const(e) => e.map_types(map),
            Self::Index(n) => Self::Index(Box::new(map(n))),
            Self::Mask(n) => Self::Mask(Box::new(map(n))),
            Self::Simd(elem, n) => Self::Simd(Box::new(map(elem)), Box::new(map(n))),
            Self::Span(elem) => Self::Span(Box::new(map(elem))),
            Self::RawPtr(m, elem) => Self::RawPtr(*m, Box::new(map(elem))),
            Self::MutSpan(elem) => Self::MutSpan(Box::new(map(elem))),
            Self::Mut(elem) => Self::Mut(Box::new(map(elem))),
            Self::Table(kind, row) => Self::Table(*kind, Box::new(map(row))),
            Self::ArenaVal(elem) => Self::ArenaVal(Box::new(map(elem))),
            Self::List(elem) => Self::List(Box::new(map(elem))),
            Self::Deque(elem) => Self::Deque(Box::new(map(elem))),
            Self::Box(elem) => Self::Box(Box::new(map(elem))),
            Self::Dyn(interface) => Self::Dyn(Box::new(interface.map_types(map))),
            Self::Sync(kind, elem) => Self::Sync(*kind, Box::new(map(elem))),
            Self::TaskHandle(result) => Self::TaskHandle(Box::new(map(result))),
            Self::Range(elem) => Self::Range(Box::new(map(elem))),
            Self::Option(elem) => Self::Option(Box::new(map(elem))),
            Self::Result { ok, err } => Self::result(map(ok), map(err)),
            Self::Pool(kind, elem) => Self::pool(*kind, map(elem)),
            Self::Map { key, value } => Self::Map {
                key: Box::new(map(key)),
                value: Box::new(map(value)),
            },
            Self::AssocProj {
                base,
                trait_ref,
                assoc,
            } => Self::AssocProj {
                base: Box::new(map(base)),
                trait_ref: TraitRef {
                    trait_id: trait_ref.trait_id,
                    args: trait_ref.args.iter().map(map).collect(),
                },
                assoc: assoc.clone(),
            },
            _ => self.clone(),
        }
    }

    pub fn substitute(&self, args: &[Self]) -> Self {
        if args.is_empty() {
            return self.clone();
        }
        match self {
            Self::Callable(sig) => Self::Callable(Box::new(sig.map_types(|t| t.substitute(args)))),
            Self::FnPointer(sig) => {
                Self::FnPointer(Box::new(sig.map_types(|t| t.substitute(args))))
            }
            Self::Closure(shape) => {
                Self::Closure(Box::new(shape.map_types(|t| t.substitute(args))))
            }
            Self::Param(i) => args.get(*i).cloned().unwrap_or(Self::Param(*i)),
            Self::Opaque(id, types) => {
                Self::Opaque(*id, types.iter().map(|t| t.substitute(args)).collect())
            }
            Self::Const(e) if let super::ConstExprKind::Param(i) = e.kind => {
                args.get(i).cloned().unwrap_or_else(|| self.clone())
            }
            Self::Const(_) | Self::Array { .. } => self.map_children(|t| t.substitute(args)),
            Self::Span(elem) => Self::Span(Box::new(elem.substitute(args))),
            Self::RawPtr(m, elem) => Self::RawPtr(*m, Box::new(elem.substitute(args))),
            Self::MutSpan(elem) => Self::MutSpan(Box::new(elem.substitute(args))),
            Self::Mut(elem) => Self::Mut(Box::new(elem.substitute(args))),
            Self::Table(kind, row) => Self::Table(*kind, Box::new(row.substitute(args))),
            Self::Deque(elem) => Self::Deque(Box::new(elem.substitute(args))),
            Self::ArenaVal(elem) => Self::ArenaVal(Box::new(elem.substitute(args))),
            Self::List(elem) => Self::List(Box::new(elem.substitute(args))),
            Self::Box(_) | Self::Dyn(_) | Self::Index(_) | Self::Simd(..) | Self::Mask(_) => {
                self.map_children(|t| t.substitute(args))
            }
            Self::Sync(kind, elem) => Self::Sync(*kind, Box::new(elem.substitute(args))),
            Self::TaskHandle(result) => Self::TaskHandle(Box::new(result.substitute(args))),
            Self::Range(elem) => Self::Range(Box::new(elem.substitute(args))),
            Self::Option(elem) => Self::Option(Box::new(elem.substitute(args))),
            Self::Pool(kind, elem) => Self::pool(*kind, elem.substitute(args)),
            Self::Map { key, value } => Self::map(key.substitute(args), value.substitute(args)),
            Self::Result { ok, err } => Self::Result {
                ok: Box::new(ok.substitute(args)),
                err: Box::new(err.substitute(args)),
            },
            Self::Tuple(types) => Self::Tuple(types.iter().map(|t| t.substitute(args)).collect()),
            Self::Struct(id, type_args) => {
                Self::Struct(*id, type_args.iter().map(|t| t.substitute(args)).collect())
            }
            Self::Enum(id, type_args) => {
                Self::Enum(*id, type_args.iter().map(|t| t.substitute(args)).collect())
            }
            Self::AssocProj {
                base,
                trait_ref,
                assoc,
            } => Self::AssocProj {
                base: Box::new(base.substitute(args)),
                trait_ref: trait_ref.substitute(args),
                assoc: assoc.clone(),
            },
            _ => self.clone(),
        }
    }

    pub fn shift_params(&self, offset: usize) -> Self {
        if offset == 0 {
            return self.clone();
        }
        match self {
            Self::Callable(sig) => {
                Self::Callable(Box::new(sig.map_types(|t| t.shift_params(offset))))
            }
            Self::FnPointer(sig) => {
                Self::FnPointer(Box::new(sig.map_types(|t| t.shift_params(offset))))
            }
            Self::Closure(shape) => {
                Self::Closure(Box::new(shape.map_types(|t| t.shift_params(offset))))
            }
            Self::Param(i) => Self::Param(i + offset),
            Self::Opaque(id, args) => {
                Self::Opaque(*id, args.iter().map(|t| t.shift_params(offset)).collect())
            }
            Self::Const(e) if let super::ConstExprKind::Param(i) = e.kind => {
                super::ConstExpr::typed_argument(
                    e.ty.shift_params(offset),
                    super::ConstExprKind::Param(i + offset),
                )
            }
            Self::Const(_) | Self::Array { .. } => self.map_children(|t| t.shift_params(offset)),
            Self::Span(elem) => Self::Span(Box::new(elem.shift_params(offset))),
            Self::RawPtr(m, elem) => Self::RawPtr(*m, Box::new(elem.shift_params(offset))),
            Self::MutSpan(elem) => Self::MutSpan(Box::new(elem.shift_params(offset))),
            Self::Mut(elem) => Self::Mut(Box::new(elem.shift_params(offset))),
            Self::Table(kind, row) => Self::Table(*kind, Box::new(row.shift_params(offset))),
            Self::ArenaVal(elem) => Self::ArenaVal(Box::new(elem.shift_params(offset))),
            Self::List(elem) => Self::List(Box::new(elem.shift_params(offset))),
            Self::Deque(elem) => Self::Deque(Box::new(elem.shift_params(offset))),
            Self::Box(_) | Self::Dyn(_) | Self::Index(_) | Self::Simd(..) | Self::Mask(_) => {
                self.map_children(|t| t.shift_params(offset))
            }
            Self::Sync(kind, elem) => Self::Sync(*kind, Box::new(elem.shift_params(offset))),
            Self::TaskHandle(result) => Self::TaskHandle(Box::new(result.shift_params(offset))),
            Self::Range(elem) => Self::Range(Box::new(elem.shift_params(offset))),
            Self::Option(elem) => Self::Option(Box::new(elem.shift_params(offset))),
            Self::Pool(kind, elem) => Self::pool(*kind, elem.shift_params(offset)),
            Self::Map { key, value } => {
                Self::map(key.shift_params(offset), value.shift_params(offset))
            }
            Self::Result { ok, err } => Self::Result {
                ok: Box::new(ok.shift_params(offset)),
                err: Box::new(err.shift_params(offset)),
            },
            Self::Tuple(types) => {
                Self::Tuple(types.iter().map(|t| t.shift_params(offset)).collect())
            }
            Self::Struct(id, type_args) => Self::Struct(
                *id,
                type_args.iter().map(|t| t.shift_params(offset)).collect(),
            ),
            Self::Enum(id, type_args) => Self::Enum(
                *id,
                type_args.iter().map(|t| t.shift_params(offset)).collect(),
            ),
            Self::AssocProj {
                base,
                trait_ref,
                assoc,
            } => Self::AssocProj {
                base: Box::new(base.shift_params(offset)),
                trait_ref: TraitRef {
                    trait_id: trait_ref.trait_id,
                    args: trait_ref
                        .args
                        .iter()
                        .map(|ty| ty.shift_params(offset))
                        .collect(),
                },
                assoc: assoc.clone(),
            },
            _ => self.clone(),
        }
    }

    // FFI also uses is_atomic_scalar, but must validate pointer pointees separately.
    pub fn is_atomic_item(&self) -> bool {
        self.is_atomic_scalar() || matches!(self, Self::RawPtr(..))
    }

    pub fn is_atomic_scalar(&self) -> bool {
        matches!(
            self,
            Self::Bool
                | Self::I8
                | Self::I16
                | Self::I32
                | Self::I64
                | Self::U8
                | Self::U16
                | Self::U32
                | Self::U64
                | Self::Int
                | Self::UInt
        )
    }

    pub(crate) fn any_child(&self, mut predicate: impl FnMut(&Type) -> bool) -> bool {
        let mut found = false;
        self.map_children(|t| {
            found |= predicate(t);
            t.clone()
        });
        found
    }

    pub fn contains_param(&self, idx: usize) -> bool {
        match self {
            Self::Callable(sig) | Self::FnPointer(sig) => {
                sig.result.contains_param(idx)
                    || sig.params.iter().any(|(_, t)| t.contains_param(idx))
            }
            Self::Closure(shape) => shape.type_args.iter().any(|t| t.contains_param(idx)),
            Self::Param(i) => *i == idx,
            Self::Const(e) => {
                matches!(e.kind, super::ConstExprKind::Param(i) if i == idx)
                    || self.any_child(|t| t.contains_param(idx))
            }
            Self::Array { elem, len } | Self::Simd(elem, len) => {
                elem.contains_param(idx) || len.contains_param(idx)
            }
            Self::Box(elem) | Self::Index(elem) | Self::Mask(elem) => elem.contains_param(idx),
            Self::Dyn(interface) => interface.types().any(|ty| ty.contains_param(idx)),
            Self::Span(elem)
            | Self::MutSpan(elem)
            | Self::Mut(elem)
            | Self::ArenaVal(elem)
            | Self::List(elem)
            | Self::Deque(elem)
            | Self::Range(elem)
            | Self::Option(elem)
            | Self::Table(_, elem)
            | Self::Pool(_, elem)
            | Self::Sync(_, elem)
            | Self::TaskHandle(elem)
            | Self::RawPtr(_, elem) => elem.contains_param(idx),
            Self::Map { key, value } => key.contains_param(idx) || value.contains_param(idx),
            Self::Result { ok, err } => ok.contains_param(idx) || err.contains_param(idx),
            Self::Tuple(types)
            | Self::Struct(_, types)
            | Self::Enum(_, types)
            | Self::Opaque(_, types) => types.iter().any(|t| t.contains_param(idx)),
            Self::AssocProj {
                base, trait_ref, ..
            } => base.contains_param(idx) || trait_ref.args.iter().any(|ty| ty.contains_param(idx)),
            _ => false,
        }
    }

    pub fn has_generic(&self) -> bool {
        match self {
            Self::Callable(sig) | Self::FnPointer(sig) => {
                sig.result.has_generic() || sig.params.iter().any(|(_, t)| t.has_generic())
            }
            Self::Closure(shape) => shape.type_args.iter().any(Self::has_generic),
            Self::Param(_) | Self::AssocProj { .. } => true,
            Self::Const(e) => {
                matches!(e.kind, super::ConstExprKind::Param(_))
                    || self.any_child(Self::has_generic)
            }
            Self::Array { elem, len } | Self::Simd(elem, len) => {
                elem.has_generic() || len.has_generic()
            }
            Self::Box(elem) | Self::Index(elem) | Self::Mask(elem) => elem.has_generic(),
            Self::Dyn(interface) => interface.types().any(Self::has_generic),
            Self::Span(elem)
            | Self::MutSpan(elem)
            | Self::Mut(elem)
            | Self::ArenaVal(elem)
            | Self::List(elem)
            | Self::Deque(elem)
            | Self::Range(elem)
            | Self::Option(elem)
            | Self::Table(_, elem)
            | Self::Pool(_, elem)
            | Self::Sync(_, elem)
            | Self::TaskHandle(elem)
            | Self::RawPtr(_, elem) => elem.has_generic(),
            Self::Map { key, value } => key.has_generic() || value.has_generic(),
            Self::Result { ok, err } => ok.has_generic() || err.has_generic(),
            Self::Tuple(types)
            | Self::Struct(_, types)
            | Self::Enum(_, types)
            | Self::Opaque(_, types) => types.iter().any(Self::has_generic),
            _ => false,
        }
    }

    pub fn normalize(&self, program: &CheckedProgram, env: &GenericParams) -> Self {
        self.normalize_depth(program, env, 0)
    }

    fn normalize_depth(&self, program: &CheckedProgram, env: &GenericParams, depth: usize) -> Self {
        if depth > 32 {
            return self.clone();
        }
        let normalize = |t: &Type| t.normalize_depth(program, env, depth + 1);
        match self {
            Self::Callable(sig) => Self::Callable(Box::new(sig.map_types(normalize))),
            Self::FnPointer(sig) => Self::FnPointer(Box::new(sig.map_types(normalize))),
            Self::Closure(shape) => Self::Closure(Box::new(shape.map_types(normalize))),
            Self::Opaque(id, args) => Self::Opaque(*id, args.iter().map(normalize).collect()),
            Self::Const(e) if e.literal().is_none() && !self.has_generic() => program
                .eval_const_type(self, program.const_span())
                .unwrap_or_else(|_| self.clone()),
            Self::Const(_) | Self::Array { .. } | Self::Index(_) => self.map_children(normalize),
            Self::Simd(elem, width) => {
                let elem = normalize(elem);
                let width = normalize(width);
                if width.as_const_integer() == Some(1) {
                    elem
                } else {
                    Self::Simd(Box::new(elem), Box::new(width))
                }
            }
            Self::Mask(width) => {
                let width = normalize(width);
                if width.as_const_integer() == Some(1) {
                    Self::Bool
                } else {
                    Self::Mask(Box::new(width))
                }
            }
            Self::Span(elem) => Self::Span(Box::new(elem.normalize_depth(program, env, depth + 1))),
            Self::MutSpan(elem) => {
                Self::MutSpan(Box::new(elem.normalize_depth(program, env, depth + 1)))
            }
            Self::Mut(elem) => Self::Mut(Box::new(elem.normalize_depth(program, env, depth + 1))),
            Self::Range(elem) => {
                Self::Range(Box::new(elem.normalize_depth(program, env, depth + 1)))
            }
            Self::Option(elem) => {
                Self::Option(Box::new(elem.normalize_depth(program, env, depth + 1)))
            }
            Self::RawPtr(m, elem) => Self::RawPtr(*m, Box::new(normalize(elem))),
            Self::ArenaVal(elem) => Self::ArenaVal(Box::new(normalize(elem))),
            Self::List(elem) => Self::List(Box::new(normalize(elem))),
            Self::Deque(elem) => Self::Deque(Box::new(normalize(elem))),
            Self::Box(_) | Self::Dyn(_) => self.map_children(normalize),
            Self::Sync(kind, elem) => Self::Sync(*kind, Box::new(normalize(elem))),
            Self::TaskHandle(result) => Self::TaskHandle(Box::new(normalize(result))),
            Self::Pool(kind, elem) => Self::pool(*kind, normalize(elem)),
            Self::Map { key, value } => Self::map(normalize(key), normalize(value)),
            Self::Table(kind, row) => Self::Table(*kind, Box::new(normalize(row))),
            Self::Result { ok, err } => Self::Result {
                ok: Box::new(ok.normalize_depth(program, env, depth + 1)),
                err: Box::new(err.normalize_depth(program, env, depth + 1)),
            },
            Self::Tuple(types) => Self::Tuple(
                types
                    .iter()
                    .map(|t| t.normalize_depth(program, env, depth + 1))
                    .collect(),
            ),
            Self::Struct(id, args) => Self::Struct(
                *id,
                args.iter()
                    .map(|t| t.normalize_depth(program, env, depth + 1))
                    .collect(),
            ),
            Self::Enum(id, args) => Self::Enum(
                *id,
                args.iter()
                    .map(|t| t.normalize_depth(program, env, depth + 1))
                    .collect(),
            ),
            Self::AssocProj {
                base,
                trait_ref,
                assoc,
            } => {
                let norm_base = base.normalize_depth(program, env, depth + 1);
                let trait_ref = TraitRef {
                    trait_id: trait_ref.trait_id,
                    args: trait_ref
                        .args
                        .iter()
                        .map(|ty| ty.normalize_depth(program, env, depth + 1))
                        .collect(),
                };
                if let Self::Dyn(interface) = &norm_base
                    && let Some((_, ty)) = interface.bindings.iter().find(|(name, _)| name == assoc)
                {
                    return normalize(ty);
                }
                if let Some((impl_id, impl_args)) = find_matching_impl_depth(
                    program,
                    env,
                    trait_ref.trait_id,
                    &norm_base,
                    &trait_ref.args,
                    depth + 1,
                ) && let Some((_, bound_ty)) = program.impls[impl_id.0]
                    .assoc_bindings
                    .iter()
                    .find(|(name, _)| name == assoc)
                {
                    return bound_ty.substitute(&impl_args).normalize_depth(
                        program,
                        env,
                        depth + 1,
                    );
                }
                Self::AssocProj {
                    base: Box::new(norm_base),
                    trait_ref,
                    assoc: assoc.clone(),
                }
            }
            _ => self.clone(),
        }
    }

    pub fn substitute_and_normalize(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
        args: &[Self],
    ) -> Self {
        self.substitute(args).normalize(program, env)
    }

    pub fn is_copy(&self, program: &CheckedProgram) -> bool {
        self.is_copy_in(program, &GenericParams::default())
    }

    pub fn is_copy_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.implements_trait(
            program,
            env,
            &TraitRef {
                trait_id: program.builtins.copy_trait,
                args: Vec::new(),
            },
        )
    }

    pub fn is_clone_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.implements_trait(
            program,
            env,
            &TraitRef {
                trait_id: program.builtins.clone_trait,
                args: Vec::new(),
            },
        )
    }

    pub fn is_equal_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.implements_trait(
            program,
            env,
            &TraitRef {
                trait_id: program.builtins.equal_trait,
                args: Vec::new(),
            },
        )
    }

    pub fn is_order_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.implements_trait(
            program,
            env,
            &TraitRef {
                trait_id: program.builtins.order_trait,
                args: Vec::new(),
            },
        )
    }

    /// A device view or TCP direction is an intrinsic loan, regardless of
    /// its private representation (e.g. an integer file descriptor).
    pub(super) fn is_structural_view(&self, program: &CheckedProgram) -> bool {
        match self {
            Self::Struct(id, _) => {
                program.structs[id.0].is_view
                    && program.gpu.kind(self).is_none()
                    && !program.builtins.net.is_some_and(|net| net.direction(*id))
            }
            Self::Enum(id, _) => program.enums[id.0].is_view,
            _ => false,
        }
    }

    pub(super) fn nominal_components(&self, program: &CheckedProgram) -> Vec<Type> {
        match self {
            Self::Struct(id, args) => program.structs[id.0]
                .fields
                .iter()
                .map(|f| f.ty.substitute(args))
                .collect(),
            Self::Enum(id, args) => enum_payload_types(&program.enums[id.0], args),
            _ => unreachable!("nominal type"),
        }
    }

    pub fn is_view(&self, program: &CheckedProgram) -> bool {
        self.is_view_in(program, &GenericParams::default())
    }

    pub fn is_view_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.storage_obligations(program, env)
            .any(|ty| !matches!(ty, Self::Param(_) | Self::AssocProj { .. }))
    }

    pub(crate) fn may_carry_view(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        !self.is_storable(program, env)
    }

    pub(super) fn is_storable(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.storage_obligations(program, env).next().is_none()
    }

    /// Dependency clauses describe what a declaration admits, even in a
    /// forward callable signature where its private fields aren't known yet.
    pub(super) fn admits_dependencies(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
    ) -> bool {
        self.dependency_leaves(program, env, false).next().is_some()
    }

    /// Leaves that prevent independent storage. Only a signature may require
    /// abstract leaves to be Storable. Ordinary nominal declarations already
    /// impose those requirements; view aggregates forward their actual fields.
    pub(super) fn storage_obligations<'a>(
        &self,
        program: &'a CheckedProgram,
        env: &'a GenericParams,
    ) -> impl Iterator<Item = Type> + 'a {
        self.dependency_leaves(program, env, true)
    }

    fn dependency_leaves<'a>(
        &self,
        program: &'a CheckedProgram,
        env: &'a GenericParams,
        expand_views: bool,
    ) -> impl Iterator<Item = Type> + 'a {
        let mut pending = vec![(self.normalize(program, env), 0)];
        let mut seen = BTreeSet::new();
        std::iter::from_fn(move || {
            while let Some((ty, depth)) = pending.pop() {
                match ty {
                    Self::Str
                    | Self::Dyn(_)
                    | Self::Span(_)
                    | Self::MutSpan(_)
                    | Self::Mut(_)
                    | Self::ArenaVal(_)
                    | Self::FileLines
                    | Self::Scope
                    | Self::TaskHandle(_)
                    | Self::Sync(SyncKind::MutexGuard, _)
                    | Self::Pool(PoolKind::PoolView, _) => return Some(ty),
                    Self::Table(kind, _) if kind != TableKind::Owned => return Some(ty),
                    Self::Param(_) | Self::AssocProj { .. } => {
                        if !collect_bound_traits(program, env, &ty).iter().any(|bound| {
                            bound.trait_id == program.builtins.storable_trait
                                || bound.trait_id == program.builtins.real_trait
                                || bound.trait_id == program.builtins.simd_lane_trait
                        }) {
                            return Some(ty);
                        }
                    }
                    Self::Opaque(id, _) if program.opaques[id.0].dependent => return Some(ty),
                    Self::Struct(id, _) if !program.structs[id.0].is_view => {}
                    Self::Enum(id, _) if !program.enums[id.0].is_view => {}
                    Self::Struct(..) | Self::Enum(..) => {
                        if !expand_views || !ty.is_structural_view(program) {
                            return Some(ty);
                        }
                        // Storage queries can precede layout validation. Bound
                        // both recursive depth and growing type substitutions.
                        if depth > MAX_STORAGE_DEPTH || !substitution_fits([&ty], &[]) {
                            return Some(ty);
                        }
                        if !seen.insert(ty.clone()) {
                            continue;
                        }
                        pending.extend(
                            ty.nominal_components(program)
                                .into_iter()
                                .map(|field| (field.normalize(program, env), depth + 1)),
                        );
                    }
                    Self::Map { value, .. }
                    | Self::List(value)
                    | Self::Deque(value)
                    | Self::Array { elem: value, .. }
                    | Self::Option(value) => pending.push((*value, depth)),
                    Self::Tuple(types) => pending.extend(types.into_iter().map(|t| (t, depth))),
                    Self::Result { ok, err } => pending.extend([(*ok, depth), (*err, depth)]),
                    Self::Callable(ref sig) if !sig.owned => return Some(ty),
                    Self::Closure(ref shape) => {
                        if shape
                            .fields
                            .iter()
                            .any(|(mode, _)| !matches!(mode, Acquisition::Copy | Acquisition::Move))
                        {
                            return Some(ty);
                        }
                        pending.extend(shape.fields.iter().map(|(_, ty)| (ty.clone(), depth)));
                    }
                    _ => {}
                }
            }
            None
        })
    }

    pub fn is_debug(&self, program: &CheckedProgram) -> bool {
        self.is_debug_in(program, &GenericParams::default())
    }

    pub fn is_debug_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.implements_trait(
            program,
            env,
            &TraitRef {
                trait_id: program.builtins.debug_trait,
                args: Vec::new(),
            },
        )
    }

    pub fn implements_trait(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
        target: &TraitRef,
    ) -> bool {
        implements_trait_depth(program, env, self, target, 0)
    }

    pub fn display_name(&self, program: &CheckedProgram) -> String {
        self.display_in(program, &GenericParams::default())
    }

    pub fn display_in(&self, program: &CheckedProgram, generics: &GenericParams) -> String {
        self.display_with_generics(program, generics, false, &|_| None, &|id| {
            program.traits[id.0].name.clone()
        })
    }

    pub(crate) fn display_with_generics(
        &self,
        program: &CheckedProgram,
        generics: &GenericParams,
        public: bool,
        nominal_name: &impl Fn(&Self) -> Option<String>,
        trait_name: &impl Fn(TraitId) -> String,
    ) -> String {
        if let Some(name) = nominal_name(self) {
            return name;
        }
        let name = |ty: &Self| {
            ty.display_with_generics(program, generics, public, nominal_name, trait_name)
        };
        match self {
            Self::Opaque(id, args) => {
                let opaque = &program.opaques[id.0];
                let bounds = opaque
                    .bounds
                    .iter()
                    .map(|bound| bound.substitute(args).display_with(trait_name, &name))
                    .collect::<Vec<_>>()
                    .join(" + ");
                if let Some(sig) = &opaque.callable {
                    let mut invocation = sig.map_types(|t| t.substitute(args));
                    invocation.owned = false;
                    let text = name(&Self::Callable(Box::new(invocation)));
                    if bounds.is_empty() {
                        text
                    } else {
                        format!("({text}) + {bounds}")
                    }
                } else {
                    format!("opaque {bounds}")
                }
            }
            Self::Callable(sig) | Self::FnPointer(sig) => {
                let is_ptr = matches!(self, Self::FnPointer(_));
                let pure = if !is_ptr && sig.effects.pure {
                    "pure "
                } else {
                    ""
                };
                let owned = if sig.owned { "own " } else { "" };
                let mode = if is_ptr {
                    sig.abi.prefix()
                } else {
                    match sig.mode {
                        CallableMode::Serial => "",
                        CallableMode::Mut => "mut ",
                        CallableMode::Once => "once ",
                    }
                };
                let effects = &sig.effects;
                let needs_bound =
                    |ty: &Type| !sig.params.is_empty() && ty.admits_dependencies(program, generics);
                let named = !effects.lending.0.is_empty()
                    || !effects.from.is_empty()
                    || !effects.writes.is_empty()
                    || needs_bound(&sig.result);
                let binder_name = |i| format!("arg{i}");
                let label = |s: &DependencySource| s.render(&binder_name);
                let params = sig
                    .params
                    .iter()
                    .enumerate()
                    .map(|(i, (intent, ty))| {
                        let access = match intent {
                            ParamIntent::Read | ParamIntent::RangeRead => "",
                            ParamIntent::Mut | ParamIntent::RangeMut => "mut ",
                            ParamIntent::Take => "take ",
                        };
                        let binder = if named {
                            format!("arg{i}: ")
                        } else {
                            String::new()
                        };
                        let mut text =
                            format!("{access}{binder}{}", intent.parameter_type(ty, name));
                        if let Some(terms) = effects.writes.get(&i) {
                            let terms = terms.iter().map(label).collect::<Vec<_>>();
                            if terms.len() == 1 {
                                text.push_str(&format!(" <= {}", terms[0]));
                            } else {
                                text.push_str(&format!(" <= ({})", terms.join(", ")));
                            }
                        }
                        text.push_str(&effects.lending.render(Some(i), &binder_name));
                        text
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut base = format!(
                    "{pure}{owned}{mode}({params}) -> {}",
                    ResultDisplay {
                        program,
                        generics,
                        public,
                        sources: &effects.from,
                        needs_bound: &needs_bound,
                        name: &name,
                        label: &label,
                    }
                    .display(&sig.result, None)
                );
                base.push_str(&effects.lending.render(None, &binder_name));
                let mut markers = Vec::new();
                if sig.send {
                    markers.push("Send");
                }
                if sig.share {
                    markers.push("Share");
                }
                if markers.is_empty() {
                    base
                } else {
                    format!("({base}) + {}", markers.join(" + "))
                }
            }
            Self::Closure(shape) => format!(
                "closure {}",
                name(&Self::Callable(Box::new(shape.signature.clone())))
            ),
            Self::Index(n) => format!("Index[{}]", name(n)),
            Self::Simd(elem, n) => format!("Simd[{}, {}]", name(elem), name(n)),
            Self::Mask(n) => format!("Mask[{}]", name(n)),
            Self::Array { elem, len } => format!("Array[{}, {}]", name(elem), name(len)),
            Self::Const(e) => e.display(program, generics),
            Self::RawPtr(m, elem) => {
                format!("{}[{}]", if *m { "MutPtr" } else { "Ptr" }, name(elem))
            }
            Self::CVoid => "CVoid".into(),
            Self::Span(elem) => format!("view [{}]", name(elem)),
            Self::MutSpan(elem) => format!("view mut [{}]", name(elem)),
            Self::Mut(elem) => format!("Mut[{}]", name(elem)),
            Self::Table(kind, row) => format!("{}[{}]", kind.name(), name(row)),
            Self::Arena => "Arena".into(),
            Self::File => "File".into(),
            Self::FileLines => "<file line cursor>".into(),
            Self::ArenaVal(elem) => format!("ArenaVal[{}]", name(elem)),
            Self::List(elem) => format!("List[{}]", name(elem)),
            Self::Deque(elem) => format!("Deque[{}]", name(elem)),
            Self::Box(elem) => format!("Box[{}]", name(elem)),
            Self::Dyn(interface) => {
                let mut text = format!("dyn {}", trait_name(interface.primary.trait_id));
                let args = interface
                    .primary
                    .args
                    .iter()
                    .map(name)
                    .chain(
                        interface
                            .bindings
                            .iter()
                            .map(|(binding, ty)| format!("{binding} = {}", name(ty))),
                    )
                    .collect::<Vec<_>>();
                if !args.is_empty() {
                    text.push_str(&format!("[{}]", args.join(", ")));
                }
                if interface.send {
                    text.push_str(" + Send");
                }
                if interface.share {
                    text.push_str(" + Share");
                }
                text
            }
            Self::Sync(kind, elem) => format!("{}[{}]", kind.name(), name(elem)),
            Self::Scope => "Scope".into(),
            Self::TaskHandle(result) => format!("TaskHandle[{}]", name(result)),
            Self::Map { key, value } => format!("Map[{}, {}]", name(key), name(value)),
            Self::Pool(kind, elem) => format!("{kind:?}[{}]", name(elem)),
            Self::NativeHasher => "<native hasher>".into(),
            Self::Range(elem) => format!("Range[{}]", name(elem)),
            Self::Option(elem) => format!("Option[{}]", name(elem)),
            Self::Result { ok, err } => format!("Result[{}, {}]", name(ok), name(err)),
            Self::Tuple(types) => {
                let names = types.iter().map(name).collect::<Vec<_>>().join(", ");
                if types.len() == 1 {
                    format!("({names},)")
                } else {
                    format!("({names})")
                }
            }
            Self::Struct(id, args) => {
                let base = &program.structs[id.0].name;
                if args.is_empty() {
                    base.clone()
                } else {
                    let args = args.iter().map(name).collect::<Vec<_>>().join(", ");
                    format!("{base}[{args}]")
                }
            }
            Self::Enum(id, args) => {
                let base = &program.enums[id.0].name;
                if args.is_empty() {
                    base.clone()
                } else {
                    let args = args.iter().map(name).collect::<Vec<_>>().join(", ");
                    format!("{base}[{args}]")
                }
            }
            Self::Param(index) => generics
                .params
                .get(*index)
                .map(|p| {
                    if p.implicit && !p.bounds.is_empty() {
                        let bounds = p
                            .bounds
                            .iter()
                            .map(|b| b.display_with(trait_name, &name))
                            .collect::<Vec<_>>()
                            .join(" + ");
                        format!("some {bounds}")
                    } else {
                        p.name.clone()
                    }
                })
                .unwrap_or_else(|| format!("T{index}")),
            Self::AssocProj {
                base,
                trait_ref,
                assoc,
            } if !trait_ref.args.is_empty() => {
                let trait_name = trait_name(trait_ref.trait_id);
                let args = trait_ref
                    .args
                    .iter()
                    .map(name)
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("type[{} as {trait_name}[{args}]].{assoc}", name(base))
            }
            Self::AssocProj { base, assoc, .. } => format!("{}.{assoc}", name(base)),
            Self::Str => "Str".into(),
            Self::Text => "Text".into(),
            Self::TextBuilder => "TextBuilder".into(),
            Self::Args => "Args".into(),
            Self::NumericError => "NumericError".into(),
            Self::SliceError => "SliceError".into(),
            _ => format!("{self:?}").to_ascii_lowercase(),
        }
    }

    pub(crate) fn mask_width(&self) -> Option<Type> {
        match self {
            Self::Mask(n) => Some(*n.clone()),
            Self::Bool => Some(Self::const_integer(1)),
            _ => None,
        }
    }

    pub(crate) fn is_real_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.implements_trait(
            program,
            env,
            &TraitRef {
                trait_id: program.builtins.real_trait,
                args: vec![],
            },
        )
    }

    /// The caller supplies the normalized type in its own generic environment.
    pub(crate) fn is_simd_lane_in(&self, program: &CheckedProgram, env: &GenericParams) -> bool {
        self.is_simd_lane()
            || (matches!(
                self,
                Self::Param(_) | Self::AssocProj { .. } | Self::Opaque(..)
            ) && collect_bound_traits(program, env, self)
                .iter()
                .any(|bound| bound.trait_id == program.builtins.simd_lane_trait))
    }

    pub(crate) fn is_simd_lane(&self) -> bool {
        self.integer_layout().is_some() || matches!(self, Self::F32 | Self::F64)
    }

    pub(crate) fn unsigned_lane_bits(&self) -> Option<u32> {
        let lane = match self {
            Self::Simd(lane, _) => lane.as_ref(),
            _ => self,
        };
        let (signed, bits) = lane.integer_layout()?;
        (!signed).then_some(bits)
    }

    pub(crate) fn integer_layout(&self) -> Option<(bool, u32)> {
        self.integer_layout_for_native_bits(usize::BITS)
    }

    fn integer_layout_for_native_bits(&self, native_bits: u32) -> Option<(bool, u32)> {
        Some(match self {
            Self::Int => (true, native_bits),
            Self::UInt => (false, native_bits),
            Self::I8 => (true, 8),
            Self::I16 => (true, 16),
            Self::I32 => (true, 32),
            Self::I64 => (true, 64),
            Self::U8 => (false, 8),
            Self::U16 => (false, 16),
            Self::U32 => (false, 32),
            Self::U64 => (false, 64),
            _ => return None,
        })
    }

    fn integer_bounds_for_native_bits(&self, native_bits: u32) -> Option<(i128, i128)> {
        let (signed, bits) = self.integer_layout_for_native_bits(native_bits)?;
        let high = 1_i128 << (bits - u32::from(signed));
        Some((if signed { -high } else { 0 }, high - 1))
    }

    pub(crate) fn integer_bounds(&self) -> Option<(i128, i128)> {
        self.integer_bounds_for_native_bits(usize::BITS)
    }

    /// Statically lossless widening between distinct numeric types, guaranteed
    /// across both 32-bit and 64-bit native `int`/`uint` targets.
    pub(crate) fn can_widen_to(&self, dest: &Type) -> bool {
        if self == dest {
            return false;
        }
        if matches!(self, Self::Index(_)) {
            return matches!(dest, Self::Int | Self::UInt | Self::I64 | Self::U64);
        }
        if let (Some((lo32, hi32)), Some((dlo32, dhi32))) = (
            self.integer_bounds_for_native_bits(32),
            dest.integer_bounds_for_native_bits(32),
        ) && let (Some((lo64, hi64)), Some((dlo64, dhi64))) = (
            self.integer_bounds_for_native_bits(64),
            dest.integer_bounds_for_native_bits(64),
        ) {
            return dlo32 <= lo32 && hi32 <= dhi32 && dlo64 <= lo64 && hi64 <= dhi64;
        }
        matches!(
            (self, dest),
            (
                Self::I8 | Self::U8 | Self::I16 | Self::U16,
                Self::F32 | Self::F64
            ) | (Self::I32 | Self::U32, Self::F64)
                | (Self::F32, Self::F64)
        )
    }

    /// Hash and equality dispatch use the resident key, not the probe type.
    pub(crate) fn hash_table_key(&self) -> &Self {
        match self {
            Self::Map { key, .. } => key,
            Self::Struct(_, args) => &args[0], // Set
            _ => unreachable!("checked map or set receiver"),
        }
    }

    pub(crate) fn element(&self) -> Option<&Self> {
        match self {
            Self::Array { elem, .. }
            | Self::Span(elem)
            | Self::MutSpan(elem)
            | Self::List(elem) => Some(elem),
            _ => None,
        }
    }

    pub fn pool(kind: PoolKind, elem: Self) -> Self {
        Self::Pool(kind, Box::new(elem))
    }

    pub fn map(key: Self, value: Self) -> Self {
        Self::Map {
            key: Box::new(key),
            value: Box::new(value),
        }
    }

    pub(crate) fn project_field(
        &self,
        program: &CheckedProgram,
        env: &GenericParams,
        index: usize,
    ) -> Type {
        match self.normalize(program, env) {
            Self::ArenaVal(elem) | Self::Pool(PoolKind::PoolView, elem) => {
                elem.project_field(program, env, index)
            }
            Self::Struct(id, args) => program.structs[id.0].fields[index]
                .ty
                .substitute_and_normalize(program, env, &args),
            Self::Tuple(fields) => fields[index].clone(),
            _ => unreachable!("checked field projection"),
        }
    }
}

// Registered together, like the paired parse errors. Private providers are
// witnesses for dispatch, not blanket impls in the source coherence check.
impl super::Builtins {
    pub(crate) fn structural_debug(self) -> TraitId {
        TraitId(self.debug_trait.0 + 1)
    }
    pub(crate) fn try_clone_trait(self) -> TraitId {
        TraitId(self.debug_trait.0 + 2)
    }
    pub(crate) fn infallible_try_clone(self) -> TraitId {
        TraitId(self.debug_trait.0 + 3)
    }
}

/// Collect all traits (including transitive supertraits) declared in `env` for `ty`.
pub fn collect_bound_traits(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
) -> Vec<TraitRef> {
    let mut direct = Vec::new();
    match ty {
        Type::Opaque(id, args) => {
            direct.extend(
                program.opaques[id.0]
                    .bounds
                    .iter()
                    .map(|b| b.substitute(args)),
            );
        }
        Type::Param(idx) => {
            if let Some(gp) = env.params.get(*idx) {
                direct.extend(gp.bounds.iter().cloned());
            }
        }
        Type::AssocProj {
            base,
            trait_ref,
            assoc,
        } => {
            if let Some(tr) = program.traits.get(trait_ref.trait_id.0)
                && let Some(at) = tr.assoc_types.iter().find(|a| a.name == *assoc)
            {
                let mut sub = vec![(**base).clone()];
                sub.extend(trait_ref.args.iter().cloned());
                for b in &at.bounds {
                    direct.push(b.substitute_and_normalize(program, env, &sub));
                }
            }
        }
        _ => {}
    }
    for (pred_ty, bounds) in &env.predicates {
        if pred_ty.normalize(program, env) == ty.normalize(program, env) {
            direct.extend(bounds.iter().cloned());
        }
    }
    let mut all = Vec::new();
    let mut queue = direct;
    while let Some(tr) = queue.pop() {
        let tr = tr.normalize(program, env);
        if all.contains(&tr) {
            continue;
        }
        all.push(tr.clone());
        if [program.builtins.copy_trait, program.builtins.clone_trait].contains(&tr.trait_id) {
            queue.push(TraitRef {
                trait_id: program.builtins.try_clone_trait(),
                args: vec![],
            });
        }
        let builtins = &program.builtins;
        if tr.trait_id == builtins.real_trait || tr.trait_id == builtins.simd_lane_trait {
            for (_, _, op) in super::operators::OPERATORS {
                if op.all_lanes() || (tr.trait_id == builtins.real_trait && op.real()) {
                    queue.push(TraitRef {
                        trait_id: builtins.operator_trait(op).expect("builtin operator"),
                        args: vec![],
                    });
                }
            }
        }
        let trait_def = &program.traits[tr.trait_id.0];
        let mut sub = Vec::with_capacity(1 + tr.args.len());
        sub.push(ty.clone());
        sub.extend(tr.args.iter().cloned());
        for sup in &trait_def.supertraits {
            queue.push(sup.substitute_and_normalize(program, env, &sub));
        }
    }
    all
}

fn implements_trait_depth(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: &Type,
    target: &TraitRef,
    depth: usize,
) -> bool {
    if depth > 32 {
        return false;
    }
    let ty = ty.normalize(program, env);
    let target = target.normalize(program, env);

    if target.args.is_empty()
        && let Some(op) = program.builtins.operator(target.trait_id)
        && (op.scalar(&ty)
            || matches!(&ty, Type::Simd(lane, _) if
                implements_trait_depth(program, env, lane, &target, depth + 1)))
    {
        return true;
    }
    if target.args.is_empty()
        && target.trait_id == program.builtins.partial_order_trait
        && (matches!(ty, Type::F32 | Type::F64)
            || implements_trait_depth(
                program,
                env,
                &ty,
                &TraitRef {
                    trait_id: program.builtins.order_trait,
                    args: vec![],
                },
                depth + 1,
            ))
    {
        return true;
    }
    if target.args.is_empty()
        && target.trait_id == program.builtins.try_clone_trait()
        && [program.builtins.copy_trait, program.builtins.clone_trait]
            .into_iter()
            .any(|trait_id| {
                implements_trait_depth(
                    program,
                    env,
                    &ty,
                    &TraitRef {
                        trait_id,
                        args: vec![],
                    },
                    depth + 1,
                )
            })
    {
        return true;
    }
    if target.args.is_empty() && target.trait_id == program.builtins.storable_trait {
        return ty.is_storable(program, env);
    }
    if target.args.is_empty() && target.trait_id == program.builtins.simd_width_trait {
        return super::const_expr::const_integer_interval(program, env, &ty)
            .is_some_and(|(lo, hi)| lo <= hi && lo >= 1 && hi <= 64);
    }
    if target.args.is_empty() && target.trait_id == program.builtins.simd_lane_trait {
        return ty.is_simd_lane_in(program, env);
    }

    if target.args.is_empty()
        && [program.builtins.send_trait, program.builtins.share_trait].contains(&target.trait_id)
    {
        return concurrency_marker(program, env, ty, target.trait_id, &mut BTreeSet::new());
    }
    if target.args.is_empty()
        && [
            program.builtins.transfer_trait,
            program.builtins.zeroable_trait,
        ]
        .contains(&target.trait_id)
    {
        let facts = super::transfer::facts(program, env, &ty);
        return if target.trait_id == program.builtins.transfer_trait {
            facts.transfer
        } else {
            facts.zeroable
        };
    }
    if matches!(ty, Type::Opaque(..)) {
        return collect_bound_traits(program, env, &ty).contains(&target);
    }

    // 1. Check declared bounds & predicates in `env` (plus transitive supertraits).
    if matches!(ty, Type::Param(_) | Type::AssocProj { .. }) {
        let bounds = collect_bound_traits(program, env, &ty);
        if bounds.contains(&target) {
            return true;
        }
    } else {
        for (pred_ty, bounds) in &env.predicates {
            if pred_ty.normalize(program, env) == ty {
                for b in bounds {
                    let mut all = Vec::new();
                    let mut stack = vec![b.normalize(program, env)];
                    while let Some(cur) = stack.pop() {
                        if cur == target {
                            return true;
                        }
                        if all.contains(&cur) {
                            continue;
                        }
                        all.push(cur.clone());
                        let mut sub = vec![ty.clone()];
                        sub.extend(cur.args.iter().cloned());
                        for sup in &program.traits[cur.trait_id.0].supertraits {
                            stack.push(sup.substitute_and_normalize(program, env, &sub));
                        }
                    }
                }
            }
        }
    }

    // Structural reporting never delegates to user implementations or Debug.
    if target.trait_id == program.builtins.diagnostic_trait {
        let accepts =
            |field: &Type| implements_trait_depth(program, env, field, &target, depth + 1);
        return target.args.is_empty()
            && match &ty {
                Type::Void
                | Type::Never
                | Type::Bool
                | Type::Str
                | Type::Text
                | Type::NumericError
                | Type::SliceError => true,
                Type::Struct(id, args) => program.structs[id.0]
                    .fields
                    .iter()
                    .all(|field| field.is_pub && accepts(&field.ty.substitute(args))),
                Type::Enum(id, args) => enum_payload_types(&program.enums[id.0], args)
                    .iter()
                    .all(accepts),
                Type::Option(item) => accepts(item),
                Type::Result { ok, err } => accepts(ok) && accepts(err),
                Type::Tuple(fields) => fields.iter().all(accepts),
                _ => ty.integer_layout().is_some(),
            };
    }

    // 2. Built-in / structural / derived implementations for core traits.
    let b = program.builtins;
    if target.trait_id == b.real_trait {
        return target.args.is_empty()
            && match &ty {
                Type::F32 | Type::F64 => true,
                Type::Simd(lane, _) => {
                    implements_trait_depth(program, env, lane, &target, depth + 1)
                }
                _ => false,
            };
    }
    if ty == Type::NativeHasher {
        return target.trait_id == b.hasher_trait && target.args.is_empty();
    }
    if matches!(ty, Type::Callable(_) | Type::Closure(_)) {
        return false;
    }
    if matches!(ty, Type::FnPointer(_)) {
        return target.trait_id == b.copy_trait && target.args.is_empty();
    }
    if matches!(ty, Type::RawPtr(..)) {
        return target.args.is_empty()
            && [
                b.copy_trait,
                b.clone_trait,
                b.equal_trait,
                b.order_trait,
                b.hash_trait,
                b.debug_trait,
            ]
            .contains(&target.trait_id);
    }
    if ty == Type::CVoid {
        return false;
    }
    if matches!(ty, Type::Simd(..) | Type::Mask(_))
        && [b.equal_trait, b.order_trait].contains(&target.trait_id)
    {
        return false;
    }
    if let Type::Table(kind, _) = ty
        && [b.copy_trait, b.clone_trait].contains(&target.trait_id)
    {
        return kind == TableKind::Shared && target.args.is_empty();
    }
    if let Type::Pool(kind, _) = ty {
        return target.args.is_empty()
            && match kind {
                PoolKind::Pool => false,
                PoolKind::PoolView => target.trait_id == b.copy_trait,
                PoolKind::Id => [
                    b.copy_trait,
                    b.clone_trait,
                    b.equal_trait,
                    b.hash_trait,
                    b.debug_trait,
                ]
                .contains(&target.trait_id),
            };
    }
    if let Type::Dyn(_) = ty {
        return false;
    }
    let id = target.trait_id;
    if target.args.is_empty()
        && [
            b.copy_trait,
            b.clone_trait,
            b.equal_trait,
            b.order_trait,
            b.hash_trait,
            b.debug_trait,
        ]
        .contains(&id)
    {
        let supports = |t: &Type| implements_trait_depth(program, env, t, &target, depth + 1);
        let copy = id == b.copy_trait;
        let clone = id == b.clone_trait;
        let eq = id == b.equal_trait;
        let order = id == b.order_trait;
        let hash = id == b.hash_trait;
        let debug = id == b.debug_trait;
        // Only shapes with native structural lowering belong here. Sequence
        // ordering, dynamic sequence hashing and Map equality
        // instead use the ordinary checked implementations below.
        let structural = match &ty {
            Type::Bool | Type::Str | Type::Index(_) => true,
            Type::Text => !copy,
            Type::NumericError | Type::SliceError | Type::Void | Type::Never => !hash,
            Type::F32 | Type::F64 | Type::Simd(..) | Type::Mask(_) => copy || clone || debug,
            Type::Args => copy || clone,
            Type::Range(_) | Type::CaptureAddress => copy,
            Type::Struct(sid, args) => {
                let s = &program.structs[sid.0];
                let derived = (copy && s.is_copy)
                    || (clone && s.is_clone)
                    || (eq && s.is_equal)
                    || (order && s.is_order)
                    || (hash && s.is_hash)
                    || (debug && s.is_debug);
                derived && s.fields.iter().all(|f| supports(&f.ty.substitute(args)))
            }
            Type::Enum(eid, args) => {
                let e = &program.enums[eid.0];
                let derived = (copy && e.is_copy)
                    || (clone && e.is_clone)
                    || (eq && e.is_equal)
                    || (order && e.is_order)
                    || (hash && e.is_hash)
                    || (debug && e.is_debug);
                derived && enum_payload_types(e, args).iter().all(supports)
            }
            Type::Box(elem) => !copy && !clone && supports(elem),
            Type::Array { elem, .. } => !order && supports(elem),
            Type::Span(_) if copy || clone => true,
            Type::Span(elem) | Type::MutSpan(elem) | Type::List(elem) => {
                (eq || debug) && supports(elem)
            }
            Type::Map { key, value } => debug && supports(key) && supports(value),
            Type::Option(elem) => supports(elem),
            Type::Tuple(types) => types.iter().all(supports),
            Type::Result { ok, err } => supports(ok) && supports(err),
            t => t.integer_bounds().is_some(),
        };
        if structural
            && (!hash
                || implements_trait_depth(
                    program,
                    env,
                    &ty,
                    &TraitRef {
                        trait_id: b.equal_trait,
                        args: vec![],
                    },
                    depth + 1,
                ))
        {
            return true;
        }
    }

    // 3. Explicit trait impl blocks.
    find_matching_impl_depth(program, env, target.trait_id, &ty, &target.args, depth + 1).is_some()
}

fn concurrency_marker(
    program: &CheckedProgram,
    env: &GenericParams,
    ty: Type,
    marker: TraitId,
    active: &mut BTreeSet<(Type, TraitId)>,
) -> bool {
    let ty = ty.normalize(program, env);
    let bound = TraitRef {
        trait_id: marker,
        args: vec![],
    };
    if collect_bound_traits(program, env, &ty).contains(&bound) {
        return true;
    }
    let key = (ty, marker);
    // Recursive owners satisfy the marker coinductively; every other field
    // on the path still has to satisfy its own obligation.
    if active.contains(&key) {
        return true;
    }
    if active.len() >= 128 {
        return false;
    }
    active.insert(key.clone());
    let b = program.builtins;
    let mut need = |ty: &Type, marker| concurrency_marker(program, env, ty.clone(), marker, active);
    let result = match &key.0 {
        Type::Void
        | Type::Never
        | Type::Bool
        | Type::Int
        | Type::UInt
        | Type::I8
        | Type::I16
        | Type::I32
        | Type::I64
        | Type::U8
        | Type::U16
        | Type::U32
        | Type::U64
        | Type::F32
        | Type::F64
        | Type::Index(_)
        | Type::Simd(..)
        | Type::Mask(_)
        | Type::Str
        | Type::NumericError
        | Type::SliceError
        | Type::FnPointer(_)
        | Type::Pool(PoolKind::Id, _) => true,
        Type::Text | Type::Args => true,
        Type::File | Type::FileLines => marker == b.send_trait,
        Type::Box(elem) => need(elem, marker),
        Type::Dyn(interface) => {
            if marker == b.send_trait {
                interface.send
            } else {
                interface.share
            }
        }
        Type::Callable(sig) => {
            if marker == b.send_trait {
                sig.send
            } else {
                sig.share
            }
        }
        Type::Scope => marker == b.share_trait,
        Type::Array { elem, .. }
        | Type::Option(elem)
        | Type::List(elem)
        | Type::Deque(elem)
        | Type::Range(elem)
        | Type::MutSpan(elem)
        | Type::Mut(elem)
        | Type::Table(TableKind::Owned | TableKind::Exclusive, elem)
        | Type::Pool(PoolKind::Pool, elem) => need(elem, marker),
        Type::Span(elem)
        | Type::Table(TableKind::Shared, elem)
        | Type::Pool(PoolKind::PoolView, elem) => need(elem, b.share_trait),
        Type::Map { key, value }
        | Type::Result {
            ok: key,
            err: value,
        } => need(key, marker) && need(value, marker),
        Type::Tuple(fields) => fields.iter().all(|ty| need(ty, marker)),
        Type::Struct(id, _) if b.net.is_some_and(|net| net.socket(*id)) => marker == b.send_trait,
        Type::Struct(id, args) => program.structs[id.0]
            .fields
            .iter()
            .all(|f| need(&f.ty.substitute(args), marker)),
        Type::Enum(id, args) => enum_payload_types(&program.enums[id.0], args)
            .iter()
            .all(|ty| need(ty, marker)),
        Type::Sync(SyncKind::Arc | SyncKind::ArcWeak, elem) => {
            need(elem, b.send_trait) && need(elem, b.share_trait)
        }
        Type::Sync(SyncKind::Mutex | SyncKind::Sender | SyncKind::Receiver, elem) => {
            need(elem, b.send_trait)
        }
        Type::Sync(SyncKind::Atomic, elem) => elem.is_atomic_item(),
        Type::Closure(shape)
            if marker != b.share_trait || shape.signature.mode != CallableMode::Mut =>
        {
            shape
                .fields
                .iter()
                .all(|(intent, ty)| match (marker == b.share_trait, intent) {
                    (true, Acquisition::Mut | Acquisition::MutSpan) => false,
                    (_, Acquisition::Read | Acquisition::Span | Acquisition::MatchRead) => {
                        need(ty, b.share_trait)
                    }
                    _ => need(ty, marker),
                })
        }
        _ => false,
    };
    active.remove(&key);
    result
}

pub fn enum_payload_types(e: &super::CheckedEnum, args: &[Type]) -> Vec<Type> {
    e.variants
        .iter()
        .flat_map(|v| match &v.payload {
            VariantPayload::Unit => Vec::new(),
            VariantPayload::Tuple(types) => types.iter().map(|t| t.substitute(args)).collect(),
            VariantPayload::Record(fields) => {
                fields.iter().map(|f| f.ty.substitute(args)).collect()
            }
        })
        .collect()
}

pub fn find_matching_impl(
    program: &CheckedProgram,
    env: &GenericParams,
    trait_id: TraitId,
    receiver_ty: &Type,
    trait_args: &[Type],
) -> Option<(ImplId, Vec<Type>)> {
    let resolve = |id| find_matching_impl_depth(program, env, id, receiver_ty, trait_args, 0);
    resolve(trait_id).or_else(|| {
        let b = program.builtins;
        if trait_id == b.debug_trait {
            resolve(b.structural_debug())
        } else {
            None
        }
    })
}

fn find_matching_impl_depth(
    program: &CheckedProgram,
    env: &GenericParams,
    trait_id: TraitId,
    receiver_ty: &Type,
    trait_args: &[Type],
    depth: usize,
) -> Option<(ImplId, Vec<Type>)> {
    if depth > 32 {
        return None;
    }
    for &impl_id in program.impls_for_trait(trait_id) {
        let imp = &program.impls[impl_id.0];
        if imp.trait_ref.args.len() != trait_args.len() {
            continue;
        }
        let mut bindings = vec![None; imp.generics.params.len()];
        if !unify_pattern(program, env, &imp.target_ty, receiver_ty, &mut bindings) {
            continue;
        }
        let mut ok = true;
        for (pat, arg) in imp.trait_ref.args.iter().zip(trait_args) {
            if !unify_pattern(program, env, pat, arg, &mut bindings) {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        let Some(subst): Option<Vec<Type>> = bindings.into_iter().collect() else {
            continue;
        };
        if check_impl_bounds(program, env, &imp.generics, &subst, depth + 1) {
            return Some((impl_id, subst));
        }
    }
    // A concrete Copy or Clone value has an infallible fallback, unless
    // its owner supplied a more specific TryClone witness. Leave an abstract
    // receiver's associated Error open until specialization.
    if trait_id == program.builtins.try_clone_trait()
        && !receiver_ty.has_generic()
        && !matches!(receiver_ty, Type::Opaque(..))
    {
        return find_matching_impl_depth(
            program,
            env,
            program.builtins.infallible_try_clone(),
            receiver_ty,
            trait_args,
            depth + 1,
        );
    }
    None
}

fn check_impl_bounds(
    program: &CheckedProgram,
    env: &GenericParams,
    impl_generics: &GenericParams,
    subst: &[Type],
    depth: usize,
) -> bool {
    for (i, gp) in impl_generics.params.iter().enumerate() {
        for bound in &gp.bounds {
            let sub_bound = bound.substitute(subst);
            if !implements_trait_depth(program, env, &subst[i], &sub_bound, depth + 1) {
                return false;
            }
        }
    }
    for (pred_ty, bounds) in &impl_generics.predicates {
        let sub_ty = pred_ty.substitute(subst);
        for bound in bounds {
            let sub_bound = bound.substitute(subst);
            if !implements_trait_depth(program, env, &sub_ty, &sub_bound, depth + 1) {
                return false;
            }
        }
    }
    true
}

/// Match `pattern` (which may contain `Type::Param(0..bindings.len())`) against `target`.
pub fn unify_pattern(
    program: &CheckedProgram,
    env: &GenericParams,
    pattern: &Type,
    target: &Type,
    bindings: &mut [Option<Type>],
) -> bool {
    let unify_pattern =
        |a: &Type, b: &Type, slots: &mut [Option<Type>]| unify_pattern(program, env, a, b, slots);
    match (pattern, target) {
        (Type::Param(_), Type::Dyn(_) | Type::CVoid | Type::Const(_) | Type::Callable(_)) => false,
        (Type::Const(a), Type::Const(b)) => unify_const(a, b, bindings),
        (Type::Param(idx), target) => {
            if *idx >= bindings.len() {
                return pattern == target;
            }
            match &bindings[*idx] {
                Some(existing) => existing == target,
                None => {
                    bindings[*idx] = Some(target.clone());
                    true
                }
            }
        }
        (Type::Array { elem: a, len: la }, Type::Array { elem: b, len: lb }) => {
            let elements = unify_pattern(a, b, bindings);
            unify_pattern(la, lb, bindings) && elements
        }
        (Type::Simd(a, n), Type::Simd(b, m)) => {
            unify_pattern(a, b, bindings) && unify_pattern(n, m, bindings)
        }
        (Type::Simd(a, n), target) if target.is_simd_lane_in(program, env) => {
            let lane = unify_pattern(a, target, bindings);
            unify_pattern(n, &Type::const_integer(1), bindings) && lane
        }
        (Type::Mask(n), Type::Bool) => unify_pattern(n, &Type::const_integer(1), bindings),
        (Type::Index(a), Type::Index(b))
        | (Type::Mask(a), Type::Mask(b))
        | (Type::Span(a), Type::Span(b))
        | (Type::MutSpan(a), Type::MutSpan(b))
        | (Type::Mut(a), Type::Mut(b))
        | (Type::ArenaVal(a), Type::ArenaVal(b))
        | (Type::List(a), Type::List(b))
        | (Type::Deque(a), Type::Deque(b))
        | (Type::Box(a), Type::Box(b))
        | (Type::Range(a), Type::Range(b))
        | (Type::Option(a), Type::Option(b)) => unify_pattern(a, b, bindings),
        (
            Type::Result {
                ok: ok_a,
                err: err_a,
            },
            Type::Result {
                ok: ok_b,
                err: err_b,
            },
        ) => unify_pattern(ok_a, ok_b, bindings) && unify_pattern(err_a, err_b, bindings),
        (Type::RawPtr(ma, a), Type::RawPtr(mb, b)) => ma == mb && unify_pattern(a, b, bindings),
        (Type::Table(ka, a), Type::Table(kb, b)) => ka == kb && unify_pattern(a, b, bindings),
        (Type::Pool(ka, a), Type::Pool(kb, b)) => ka == kb && unify_pattern(a, b, bindings),
        (Type::Sync(ka, a), Type::Sync(kb, b)) => ka == kb && unify_pattern(a, b, bindings),
        (Type::TaskHandle(a), Type::TaskHandle(b)) => unify_pattern(a, b, bindings),
        (Type::Map { key: a, value: av }, Type::Map { key: b, value: bv }) => {
            unify_pattern(a, b, bindings) && unify_pattern(av, bv, bindings)
        }
        (Type::Callable(a), Type::Callable(b)) => {
            a.abi == b.abi
                && a.mode == b.mode
                && a.owned == b.owned
                && a.send == b.send
                && a.share == b.share
                && a.effects == b.effects
                && a.params.len() == b.params.len()
                && a.params
                    .iter()
                    .zip(&b.params)
                    .all(|((ia, ta), (ib, tb))| ia == ib && unify_pattern(ta, tb, bindings))
                && unify_pattern(&a.result, &b.result, bindings)
        }
        (Type::Dyn(a), Type::Dyn(b))
            if a.send == b.send && a.share == b.share && a.same_shape(b) =>
        {
            a.types()
                .zip(b.types())
                .all(|(x, y)| unify_pattern(x, y, bindings))
        }
        (Type::Tuple(a), Type::Tuple(b)) if a.len() == b.len() => {
            a.iter().zip(b).all(|(x, y)| unify_pattern(x, y, bindings))
        }
        (Type::Struct(id_a, args_a), Type::Struct(id_b, args_b))
            if id_a == id_b && args_a.len() == args_b.len() =>
        {
            args_a
                .iter()
                .zip(args_b)
                .all(|(x, y)| unify_pattern(x, y, bindings))
        }
        (Type::Opaque(a, aa), Type::Opaque(b, ba)) if a == b && aa.len() == ba.len() => aa
            .iter()
            .zip(ba)
            .all(|(x, y)| unify_pattern(x, y, bindings)),
        (Type::Enum(id_a, args_a), Type::Enum(id_b, args_b))
            if id_a == id_b && args_a.len() == args_b.len() =>
        {
            args_a
                .iter()
                .zip(args_b)
                .all(|(x, y)| unify_pattern(x, y, bindings))
        }
        (
            Type::AssocProj {
                base: ba,
                trait_ref: ta,
                assoc: aa,
            },
            Type::AssocProj {
                base: bb,
                trait_ref: tb,
                assoc: ab,
            },
        ) => {
            ta.trait_id == tb.trait_id
                && aa == ab
                && unify_pattern(ba, bb, bindings)
                && ta.args.len() == tb.args.len()
                && ta
                    .args
                    .iter()
                    .zip(&tb.args)
                    .all(|(a, b)| unify_pattern(a, b, bindings))
        }
        (a, b) => a == b,
    }
}

fn unify_const(
    pattern: &super::ConstExpr,
    target: &super::ConstExpr,
    bindings: &mut [Option<Type>],
) -> bool {
    use super::{BinaryOp as B, ConstExprKind as K, Constant, UnaryOp};
    if pattern.ty != target.ty {
        return false;
    }
    if let K::Param(i) = pattern.kind
        && let Some(slot) = bindings.get_mut(i)
    {
        let target = Type::Const(Box::new(target.clone()));
        if let Some(existing) = slot {
            return existing == &target;
        }
        *slot = Some(target);
        return true;
    }
    if pattern == target {
        return true;
    }
    // Invert arithmetic only where the result determines a unique operand.
    // The ordinary substituted signature check still verifies the expression.
    let Some(Constant::Integer(n)) = target.literal() else {
        return false;
    };
    let (operand, inferred) = match &pattern.kind {
        K::Unary(UnaryOp::Negate, operand) => (&**operand, n.checked_neg()),
        K::Binary(op @ (B::Add | B::Sub | B::Mul), a, b) => match (a.literal(), b.literal()) {
            (None, Some(Constant::Integer(c))) => (
                &**a,
                match op {
                    B::Add => n.checked_sub(c),
                    B::Sub => n.checked_add(c),
                    B::Mul if c != 0 && n % c == 0 => n.checked_div(c),
                    _ => None,
                },
            ),
            (Some(Constant::Integer(c)), None) => (
                &**b,
                match op {
                    B::Add => n.checked_sub(c),
                    B::Sub => c.checked_sub(n),
                    B::Mul if c != 0 && n % c == 0 => n.checked_div(c),
                    _ => None,
                },
            ),
            _ => return false,
        },
        _ => return false,
    };
    if let Some(n) = inferred
        && operand
            .ty
            .integer_bounds()
            .is_some_and(|(min, max)| (min..=max).contains(&n))
    {
        unify_const(
            operand,
            &super::ConstExpr {
                ty: operand.ty.clone(),
                kind: K::Integer(n),
            },
            bindings,
        )
    } else {
        false
    }
}

/// First-order unification to test whether two generic impl headers can overlap.
pub fn types_overlap(a: &[Type], a_params: usize, b: &[Type], b_params: usize) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let total = a_params + b_params;
    let mut env: Vec<Option<Type>> = vec![None; total];
    let b_shifted: Vec<Type> = b.iter().map(|t| t.shift_params(a_params)).collect();
    a.iter()
        .zip(&b_shifted)
        .all(|(x, y)| unify_two(x, y, &mut env))
}

fn resolve_var(ty: &Type, env: &[Option<Type>]) -> Type {
    let mut cur = ty.clone();
    while let Some(i) = variable(&cur) {
        if let Some(next) = env.get(i).and_then(|v| v.as_ref()) {
            cur = next.clone();
        } else {
            break;
        }
    }
    cur
}

fn variable(ty: &Type) -> Option<usize> {
    match ty {
        Type::Param(i) => Some(*i),
        Type::Const(e) if let super::ConstExprKind::Param(i) = e.kind => Some(i),
        _ => None,
    }
}

fn occurs(var: usize, ty: &Type, env: &[Option<Type>]) -> bool {
    match resolve_var(ty, env) {
        Type::Param(i) => i == var,
        Type::FnPointer(sig) | Type::Callable(sig) => {
            sig.params.iter().any(|(_, ty)| occurs(var, ty, env)) || occurs(var, &sig.result, env)
        }
        ty @ Type::Const(_) => ty.contains_param(var),
        Type::Array { elem, len } | Type::Simd(elem, len) => {
            occurs(var, &elem, env) || occurs(var, &len, env)
        }
        Type::Box(elem) | Type::Index(elem) | Type::Mask(elem) => occurs(var, &elem, env),
        Type::Dyn(interface) => interface.types().any(|t| occurs(var, t, env)),
        Type::Span(elem)
        | Type::MutSpan(elem)
        | Type::Mut(elem)
        | Type::ArenaVal(elem)
        | Type::List(elem)
        | Type::Deque(elem)
        | Type::Range(elem)
        | Type::Option(elem)
        | Type::Table(_, elem)
        | Type::Pool(_, elem)
        | Type::Sync(_, elem)
        | Type::TaskHandle(elem)
        | Type::RawPtr(_, elem) => occurs(var, &elem, env),
        Type::Map { key, value } => occurs(var, &key, env) || occurs(var, &value, env),
        Type::Result { ok, err } => occurs(var, &ok, env) || occurs(var, &err, env),
        Type::Tuple(items) | Type::Struct(_, items) | Type::Enum(_, items) => {
            items.iter().any(|t| occurs(var, t, env))
        }
        Type::AssocProj {
            base, trait_ref, ..
        } => occurs(var, &base, env) || trait_ref.args.iter().any(|ty| occurs(var, ty, env)),
        _ => false,
    }
}

fn unify_two(a: &Type, b: &Type, env: &mut [Option<Type>]) -> bool {
    let a = resolve_var(a, env);
    let b = resolve_var(b, env);
    if a == b {
        return true;
    }
    match (a, b) {
        (Type::Param(_), Type::CVoid | Type::Const(_))
        | (Type::CVoid | Type::Const(_), Type::Param(_)) => false,
        (Type::Const(a), Type::Const(b)) if a.ty != b.ty => false,
        (lhs, rhs) if variable(&lhs).is_some_and(|i| i < env.len()) => {
            let i = variable(&lhs).unwrap();
            if occurs(i, &rhs, env) {
                return false;
            }
            env[i] = Some(rhs);
            true
        }
        (lhs, rhs) if variable(&rhs).is_some_and(|i| i < env.len()) => {
            let i = variable(&rhs).unwrap();
            if occurs(i, &lhs, env) {
                return false;
            }
            env[i] = Some(lhs);
            true
        }
        (Type::Const(a), Type::Const(b)) => {
            // Nontrivial symbolic arithmetic may overlap. Do not certify such
            // implementations as disjoint without a proof.
            a.literal().is_none() || b.literal().is_none()
        }
        (Type::FnPointer(a), Type::FnPointer(b)) | (Type::Callable(a), Type::Callable(b)) => {
            a.abi == b.abi
                && a.mode == b.mode
                && a.owned == b.owned
                && a.send == b.send
                && a.share == b.share
                && a.params.len() == b.params.len()
                && a.params
                    .iter()
                    .zip(&b.params)
                    .all(|((ia, ta), (ib, tb))| ia == ib && unify_two(ta, tb, env))
                && unify_two(&a.result, &b.result, env)
        }
        (Type::Array { elem: a, len: la }, Type::Array { elem: b, len: lb }) => {
            unify_two(&a, &b, env) && unify_two(&la, &lb, env)
        }
        (Type::Simd(a, n), Type::Simd(b, m)) => unify_two(&a, &b, env) && unify_two(&n, &m, env),
        (Type::Simd(a, n), b) if b.is_simd_lane() => {
            unify_two(&a, &b, env) && unify_two(&n, &Type::const_integer(1), env)
        }
        (a, Type::Simd(b, n)) if a.is_simd_lane() => {
            unify_two(&a, &b, env) && unify_two(&Type::const_integer(1), &n, env)
        }
        (Type::Mask(n), Type::Bool) => unify_two(&n, &Type::const_integer(1), env),
        (Type::Bool, Type::Mask(n)) => unify_two(&Type::const_integer(1), &n, env),
        (Type::Index(a), Type::Index(b))
        | (Type::Mask(a), Type::Mask(b))
        | (Type::Span(a), Type::Span(b))
        | (Type::MutSpan(a), Type::MutSpan(b))
        | (Type::Mut(a), Type::Mut(b))
        | (Type::ArenaVal(a), Type::ArenaVal(b))
        | (Type::List(a), Type::List(b))
        | (Type::Deque(a), Type::Deque(b))
        | (Type::Box(a), Type::Box(b))
        | (Type::Range(a), Type::Range(b))
        | (Type::Option(a), Type::Option(b)) => unify_two(&a, &b, env),
        (Type::Result { ok: oa, err: ea }, Type::Result { ok: ob, err: eb }) => {
            unify_two(&oa, &ob, env) && unify_two(&ea, &eb, env)
        }
        (Type::RawPtr(ma, a), Type::RawPtr(mb, b)) => ma == mb && unify_two(&a, &b, env),
        (Type::Table(ka, a), Type::Table(kb, b)) => ka == kb && unify_two(&a, &b, env),
        (Type::Pool(ka, a), Type::Pool(kb, b)) => ka == kb && unify_two(&a, &b, env),
        (Type::Sync(ka, a), Type::Sync(kb, b)) => ka == kb && unify_two(&a, &b, env),
        (Type::TaskHandle(a), Type::TaskHandle(b)) => unify_two(&a, &b, env),
        (Type::Map { key: a, value: av }, Type::Map { key: b, value: bv }) => {
            unify_two(&a, &b, env) && unify_two(&av, &bv, env)
        }
        (Type::Dyn(a), Type::Dyn(b))
            if a.send == b.send && a.share == b.share && a.same_shape(&b) =>
        {
            a.types().zip(b.types()).all(|(x, y)| unify_two(x, y, env))
        }
        (Type::Tuple(a), Type::Tuple(b)) if a.len() == b.len() => {
            a.iter().zip(&b).all(|(x, y)| unify_two(x, y, env))
        }
        (Type::Struct(ia, aa), Type::Struct(ib, ab)) if ia == ib && aa.len() == ab.len() => {
            aa.iter().zip(&ab).all(|(x, y)| unify_two(x, y, env))
        }
        (Type::Enum(ia, aa), Type::Enum(ib, ab)) if ia == ib && aa.len() == ab.len() => {
            aa.iter().zip(&ab).all(|(x, y)| unify_two(x, y, env))
        }
        (
            Type::AssocProj {
                base: ba,
                trait_ref: ta,
                assoc: aa,
            },
            Type::AssocProj {
                base: bb,
                trait_ref: tb,
                assoc: ab,
            },
        ) => {
            ta.trait_id == tb.trait_id
                && aa == ab
                && unify_two(&ba, &bb, env)
                && ta.args.len() == tb.args.len()
                && ta
                    .args
                    .iter()
                    .zip(&tb.args)
                    .all(|(a, b)| unify_two(a, b, env))
        }
        _ => false,
    }
}
