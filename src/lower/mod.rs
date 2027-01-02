//! Instantiate reachable Generic MIR and concrete native metadata.
use crate::checked::types::{MAX_SUBSTITUTION_NODES, find_matching_impl, substitution_fits};
use crate::checked::{
    Acquisition, BinaryOp, BuiltinOp, Builtins, CheckedBlock, CheckedConst, CheckedEnum,
    CheckedField, CheckedFunction, CheckedParam, CheckedProgram, CheckedStruct, CheckedTest,
    CheckedVariant, Constant, EnumId, FnId, FunctionBoundary, GenericParams, LocalId, ParamIntent,
    PoolKind, StructId, TraitId, Type, VariantId, VariantPayload,
};
use crate::diag::{DiagClass, Diagnostic, Result, Span};
use crate::mir::{Generic, MirModule, Specialized, verify::Verify};
use std::collections::{BTreeMap, BTreeSet};

/// Fields of a concrete sum, in payload order.
pub fn variant_fields<'p>(
    program: &'p CheckedProgram,
    ty: &'p Type,
    variant: VariantId,
) -> Vec<&'p Type> {
    match (ty, variant) {
        (Type::Option(inner), VariantId::Some) => vec![inner],
        (Type::Result { ok, .. }, VariantId::Ok) => vec![ok],
        (Type::Result { err, .. }, VariantId::Err) => vec![err],
        (Type::Enum(id, _), VariantId::Enum(_, index)) => {
            match &program.enums[id.0].variants[index].payload {
                VariantPayload::Unit => Vec::new(),
                VariantPayload::Tuple(types) => types.iter().collect(),
                VariantPayload::Record(fields) => fields.iter().map(|f| &f.ty).collect(),
            }
        }
        _ => Vec::new(),
    }
}

fn specialize_admission(expr: &mut crate::checked::gpu::Admission, args: &[Type]) {
    use crate::checked::gpu::Admission::*;
    match expr {
        ConstParam(index) => {
            let Type::Const(value) = &args[*index] else {
                unreachable!("checked const argument")
            };
            *expr = match value.literal().expect("specialized admission constant") {
                Constant::Integer(n) => Integer(i64::try_from(n).expect("int argument")),
                Constant::Bool(b) => Bool(b),
                _ => unreachable!("checked admission constant type"),
            };
        }
        Not(child) => specialize_admission(child, args),
        Binary { left, right, .. } => {
            specialize_admission(left, args);
            specialize_admission(right, args);
        }
        _ => (),
    }
}

const MAX_SPECIALIZATION_DEPTH: usize = 32;

struct FnJob {
    key: FunctionInstance,
    mono_id: FnId,
    depth: usize,
    requested_at: Option<Span>,
}
mod calls;
mod derive;
mod erasure;
mod graph;
pub(crate) use graph::callees;
mod instance;

mod hash;
pub(crate) use erasure::{Vtable, VtableEntry};

// None denotes the entry diagnostic buffer; otherwise the key is the
// concrete sink's specialized write_str function.
pub(crate) type DebugHooks = BTreeMap<Option<FnId>, BTreeMap<Type, FnId>>;

pub struct NativeProgram {
    pub mir: MirModule<Type, Specialized>,
    /// Concrete instance to its checked definition (excludes synthesized helpers).
    pub(crate) definitions: BTreeMap<FnId, FnId>,
    /// Environment creator and concrete callback. Not a call or reachability edge.
    pub(crate) closure_sites: Vec<(FnId, FnId)>,
    pub checked: CheckedProgram,
    pub drop_hooks: BTreeMap<Type, FnId>,
    pub(crate) debug_hooks: DebugHooks,
    pub(crate) vtables: Vec<Vtable>,
    pub(crate) library_exports: BTreeSet<FnId>,
}

pub fn specialize(program: &CheckedProgram) -> Result<NativeProgram> {
    specialize_for_artifact(program, program.entry.is_none())
}

pub(crate) fn specialize_for_artifact(
    program: &CheckedProgram,
    library: bool,
) -> Result<NativeProgram> {
    specialize_from_generic(program, &program.mir, library)
}

/// Instantiate the supplied module without revisiting checked function bodies.
pub fn specialize_from_generic(
    program: &CheckedProgram,
    generic: &MirModule<Type, Generic>,
    library: bool,
) -> Result<NativeProgram> {
    specialize_with_layouts(program, generic, Roots::Hosted { library }, &[], None)
}

enum Roots<'a> {
    Hosted { library: bool },
    Exports(&'a BTreeSet<FnId>, &'a mut Requesters),
}

/// The first requesting instance and call site, including implicit requests
/// such as a destructor needed by a concrete local type.
pub(crate) type Requesters = BTreeMap<FnId, (FnId, Option<Span>)>;

pub(crate) fn specialize_exports(
    program: &CheckedProgram,
    exports: &BTreeSet<FnId>,
) -> Result<(NativeProgram, Requesters)> {
    let mut requests = Requesters::new();
    let native = specialize_with_layouts(
        program,
        &program.mir,
        Roots::Exports(exports, &mut requests),
        &[],
        None,
    )?;
    Ok((native, requests))
}

/// Add concrete declaration roots even when dead in the artifact. Generic
/// definitions enter the layout set only through real substitutions.
pub(crate) fn layout_instances(
    program: &CheckedProgram,
    roots: &[Type],
) -> Result<(CheckedProgram, BTreeMap<Type, Type>)> {
    let mut instances = BTreeMap::new();
    let native = specialize_with_layouts(
        program,
        &program.mir,
        Roots::Hosted {
            library: program.entry.is_none(),
        },
        roots,
        Some(&mut instances),
    )?;
    Ok((native.checked, instances))
}

fn specialize_with_layouts(
    program: &CheckedProgram,
    generic: &MirModule<Type, Generic>,
    artifact: Roots<'_>,
    roots: &[Type],
    layouts: Option<&mut BTreeMap<Type, Type>>,
) -> Result<NativeProgram> {
    let mut spec = Specializer {
        generic,
        mir: MirModule::default(),
        src: program,
        out: CheckedProgram {
            target: program.target,
            mir: MirModule::default(),
            provider_invariants: vec![],
            warnings: vec![],
            modules: program.modules.clone(),
            aliases: Default::default(),
            structs: Vec::new(),
            enums: Vec::new(),
            traits: Vec::new(),
            impls: Vec::new(),
            consts: Vec::new(),
            const_functions: Default::default(),
            action_bounds: Default::default(),
            conditional_effects: Default::default(),
            portable_functions: Default::default(),
            unsafe_blocks: Default::default(),
            pending_const_bodies: Default::default(),
            deferred_bodies: Default::default(),
            parameter_defaults: Default::default(),
            parameter_binders: Default::default(),
            pack_uses: Default::default(),
            pack_visits: Default::default(),
            functions: Vec::new(),
            opaques: Vec::new(),
            tests: Vec::new(),
            entry: None,
            library_roots: Default::default(),
            inspected_exprs: Vec::new(),
            source_index: Default::default(),
            portable_obligations: Default::default(),
            action_obligations: Default::default(),
            wrapping_reducers: Default::default(),
            zeroable_structs: Default::default(),
            zeroable_enums: Default::default(),
            must_use_functions: Default::default(),
            must_use_structs: Default::default(),
            must_use_enums: Default::default(),
            must_use_trait_methods: Default::default(),
            proven_indexes: Default::default(),
            builtins: Builtins::default(),
            gpu: Default::default(),
            impls_by_trait: Vec::new(),
            inherent_by_name: Default::default(),
        },
        drop_hooks: BTreeMap::new(),
        debug_hooks: BTreeMap::new(),
        vtables: Vec::new(),
        vtable_ids: BTreeMap::new(),
        callable_tables: BTreeMap::new(),
        struct_map: BTreeMap::new(),
        enum_map: BTreeMap::new(),
        fn_map: BTreeMap::new(),
        closure_sites: Vec::new(),
        derive_eq_map: BTreeMap::new(),
        derive_hash_map: BTreeMap::new(),
        native_hasher_write: None,
        builtin_operators: BTreeMap::new(),
        derive_cmp_map: BTreeMap::new(),
        derive_clone_map: BTreeMap::new(),
        functions: Vec::new(),
        worklist: Vec::new(),
        active_compute_callbacks: BTreeMap::new(),
        depth: 0,
        call_site: None,
        const_error: Default::default(),
        expansion_left: MAX_EXPANDED_ITERATIONS,
    };

    let hosted = matches!(artifact, Roots::Hosted { .. });
    for ty in roots {
        spec.mono_type(ty);
    }
    // Hosted inspection preserves ConstIds. MIR already contains resolved
    // constant values; unrelated declarations are not restricted roots.
    if hosted {
        for c in &program.consts {
            let ty = spec.mono_type(&c.ty);
            spec.out.consts.push(CheckedConst {
                name: c.name.clone(),
                is_pub: c.is_pub,
                ty,
                value: c.value.clone(),
                span: c.span,
            });
        }

        // A restricted library starts at exactly the requested definitions. A
        // hosted entry, other C exports and tests must not become implicit roots.
        if let Some(entry) = program.entry {
            spec.out.entry = Some(spec.request_fn(entry, Vec::new()));
            if let Some(err) = &program.functions[entry.0].result_header_err {
                spec.register_debug(err, &Type::TextBuilder, None);
            }
        }
    }
    let (exports, mut requests) = match artifact {
        Roots::Hosted { library: true } => (Some(&program.library_roots), None),
        Roots::Hosted { library: false } => (None, None),
        Roots::Exports(exports, requests) => (Some(exports), Some(requests)),
    };
    let library_exports = exports
        .into_iter()
        .flatten()
        .map(|id| spec.request_fn(*id, Vec::new()))
        .collect();
    if hosted {
        for (i, f) in program.functions.iter().enumerate() {
            if f.boundary == FunctionBoundary::CExport {
                spec.request_fn(FnId(i), Vec::new());
            }
        }

        for (index, test) in program.tests.iter().enumerate() {
            let err_ty = test.err_ty.as_ref().map(|t| {
                spec.register_debug(t, &Type::TextBuilder, None);
                spec.mono_type(t)
            });
            let body = &generic.tests[&index].0;
            let instance = spec.instantiate(body, body.owner.clone(), vec![], &BTreeMap::new())?;
            spec.mir.tests.insert(index, instance);
            spec.out.tests.push(CheckedTest {
                name: test.name.clone(),
                id_json: test.id_json.clone(),
                err_ty,
                locals: vec![],
                body: empty_block(test.span),
                span: test.span,
            });
        }
    }

    // Explore depth first so a branching expansion hits the path limit
    // without first materializing an entire breadth-first frontier.
    while let Some(job) = spec.worklist.pop() {
        if let Some(error) = spec.const_error.take() {
            return Err(error);
        }
        let caller = job.mono_id;
        let pending = spec.worklist.len();
        spec.specialize_fn(job)?;
        if let Some(requests) = &mut requests {
            for child in &spec.worklist[pending..] {
                requests.insert(child.mono_id, (caller, child.requested_at));
            }
        }
    }

    if let Some(error) = spec.const_error.take() {
        return Err(error);
    }
    spec.out.functions = spec
        .functions
        .into_iter()
        .map(|f| f.expect("every reserved function slot was filled"))
        .collect();
    spec.mir.entry = spec.out.entry;
    graph::classify(
        &mut spec.mir,
        &mut spec.out,
        &library_exports,
        &spec.drop_hooks,
        &spec.debug_hooks,
        &spec.vtables,
    );
    let env = crate::mir::ConcreteTypeEnv::new(&spec.out);
    // Concrete signatures erase unused type/const arguments and callable shapes.
    // Keep the request identity before discarding the specialization map.
    let mut identities = BTreeMap::new();
    for (key, &id) in &spec.fn_map {
        identities.insert(id, key.identity(spec.src));
    }
    // Synthesized helpers already carry their source-space operand keys.
    for (key, id) in &spec.fn_map {
        if let Some(body) = spec.mir.functions.get_mut(id) {
            let callbacks = key
                .compute_callbacks
                .iter()
                .map(|(slot, target)| (slot, &identities[target]))
                .collect::<Vec<_>>();
            body.0.stable_key.signature_hash = crate::cache::digest(&(&identities[id], callbacks));
        }
    }
    let ctx = crate::mir::verify::VerifyContext::structured(&env);
    for body in spec.mir.functions.values().chain(spec.mir.tests.values()) {
        body.verify(&ctx).map_err(|errs| {
            Diagnostic::invalid(
                "V0901",
                format!("invalid specialized MIR for {:?}: {errs:?}", body.0.owner),
            )
        })?;
    }
    if let Some(layouts) = layouts {
        for ((id, args), concrete) in spec.struct_map {
            layouts.insert(Type::Struct(id, args), Type::Struct(concrete, vec![]));
        }
        for ((id, args), concrete) in spec.enum_map {
            layouts.insert(Type::Enum(id, args), Type::Enum(concrete, vec![]));
        }
    }
    Ok(NativeProgram {
        mir: spec.mir,
        closure_sites: spec
            .closure_sites
            .into_iter()
            .filter_map(|(creator, key)| spec.fn_map.get(&key).map(|&callback| (creator, callback)))
            .collect(),
        definitions: spec
            .fn_map
            .into_iter()
            .map(|(key, id)| (id, key.function))
            .collect(),
        checked: spec.out,
        drop_hooks: spec.drop_hooks,
        debug_hooks: spec.debug_hooks,
        vtables: spec.vtables,
        library_exports,
    })
}

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct FunctionInstance {
    function: FnId,
    type_args: Vec<Type>,
    shapes: BTreeMap<LocalId, Type>,
    compute_callbacks: BTreeMap<LocalId, FnId>,
}

impl FunctionInstance {
    fn identity(&self, p: &CheckedProgram) -> String {
        let args = self
            .type_args
            .iter()
            .map(|t| crate::cache::instance_type(p, t))
            .collect::<Vec<_>>();
        let params = &p.functions[self.function.0].params;
        let shapes = self
            .shapes
            .iter()
            .map(|(slot, t)| {
                let index = params
                    .iter()
                    .position(|param| param.local == *slot)
                    .expect("callable shape slot must match a parameter");
                (index, crate::cache::instance_type(p, t))
            })
            .collect::<Vec<_>>();
        let definition =
            crate::mir::lower::function_key(&crate::mir::GenericTypeEnv::new(p), self.function);
        crate::cache::digest(&(definition, args, shapes))
    }
}

struct Specializer<'a> {
    generic: &'a MirModule<Type, Generic>,
    mir: MirModule<Type, Specialized>,
    src: &'a CheckedProgram,
    out: CheckedProgram,
    drop_hooks: BTreeMap<Type, FnId>,
    debug_hooks: DebugHooks,
    struct_map: BTreeMap<(StructId, Vec<Type>), StructId>,
    enum_map: BTreeMap<(EnumId, Vec<Type>), EnumId>,
    fn_map: BTreeMap<FunctionInstance, FnId>,
    closure_sites: Vec<(FnId, FunctionInstance)>,
    vtables: Vec<Vtable>,
    vtable_ids: BTreeMap<(Type, crate::checked::DynTrait), usize>,
    callable_tables: BTreeMap<(Type, crate::checked::CallableMode, bool), usize>,
    derive_eq_map: BTreeMap<Type, FnId>,
    derive_hash_map: BTreeMap<(Type, Type), FnId>,
    native_hasher_write: Option<FnId>,
    builtin_operators: BTreeMap<(TraitId, Type), FnId>,
    derive_cmp_map: BTreeMap<Type, FnId>,
    derive_clone_map: BTreeMap<Type, FnId>,
    // Requests reserve stable IDs before their signatures or bodies are lowered.
    functions: Vec<Option<CheckedFunction>>,
    worklist: Vec<FnJob>,
    active_compute_callbacks: BTreeMap<LocalId, FnId>,
    depth: usize,
    // The checked call currently being resolved, also used by its derived helpers.
    call_site: Option<Span>,
    const_error: std::cell::RefCell<Option<Diagnostic>>,
    expansion_left: usize,
}
const MAX_EXPANDED_ITERATIONS: usize = 16384;
fn empty_block(span: Span) -> CheckedBlock {
    CheckedBlock {
        span,
        statements: Vec::new(),
        tail: None,
        ty: Type::Void,
        exit: None,
    }
}

impl Specializer<'_> {
    fn reserve_iterations(&mut self, count: Option<usize>, span: Span) -> Result<usize> {
        let count = count.filter(|count| *count <= self.expansion_left)
            .ok_or_else(|| Diagnostic::new(
                "V0610",
                DiagClass::ImplementationLimit,
                format!("comptime for exceeds the program's {MAX_EXPANDED_ITERATIONS}-iteration expansion limit"),
            ).at(span))?;
        self.expansion_left -= count;
        Ok(count)
    }
    fn concrete(&self, ty: &Type, src_subst: &[Type]) -> Type {
        let empty = GenericParams::default();
        let ty = self.reveal(&ty.substitute(src_subst));
        if let Err(e) = self
            .src
            .validate_const_type(&ty, self.call_site.unwrap_or_else(|| self.src.const_span()))
        {
            self.const_error.borrow_mut().get_or_insert(e);
        }
        ty.normalize(self.src, &empty)
    }

    fn repeat_length(&mut self, concrete: &Type, span: Span) -> Result<u64> {
        // Array validation may already have diagnosed the selected expression.
        let error = self.const_error.get_mut();
        if let Some(e) = error {
            return Err(e.clone());
        }
        concrete
            .as_const_integer()
            .and_then(|n| u64::try_from(n).ok())
            .ok_or_else(|| {
                error
                    .insert(
                        Diagnostic::invalid("V1010", "invalid specialized array repeat length")
                            .at(span),
                    )
                    .clone()
            })
    }

    fn reveal(&self, ty: &Type) -> Type {
        if let Type::Opaque(id, args) = ty {
            let hidden = self.src.opaques[id.0]
                .hidden
                .as_ref()
                .expect("checked opaque representation");
            self.reveal(&hidden.substitute(args))
        } else {
            ty.map_children(|ty| self.reveal(ty))
        }
    }

    /// Convert a concrete `src`-space type (no `Param`, no `AssocProj`) into an `out`-space monomorphic type.
    fn mono_type(&mut self, ty: &Type) -> Type {
        match ty {
            Type::Closure(shape) => Type::Tuple(
                shape
                    .fields
                    .iter()
                    .map(|(formation, ty)| {
                        if matches!(formation, Acquisition::Read | Acquisition::Mut) {
                            Type::CaptureAddress
                        } else {
                            self.mono_type(ty)
                        }
                    })
                    .collect(),
            ),
            // An address has no stored pointee. In particular, a pointer must
            // not instantiate a potentially unbounded chain of nominal layouts.
            Type::RawPtr(m, _) => Type::RawPtr(*m, Box::new(Type::CVoid)),
            Type::CVoid => Type::CVoid,
            Type::FnPointer(signature) => {
                Type::FnPointer(Box::new(signature.map_types(|t| self.mono_type(t))))
            }
            Type::CaptureAddress | Type::NativeHasher | Type::Arena | Type::Scope => ty.clone(),
            Type::TaskHandle(result) => Type::TaskHandle(Box::new(self.mono_type(result))),
            Type::File | Type::FileLines | Type::Text | Type::TextBuilder => {
                if !self.drop_hooks.contains_key(ty) {
                    self.register_drop_hook(ty.clone(), ty.clone());
                }
                ty.clone()
            }
            // A dyn slot specializes its scoped inputs to a borrowed fat value.
            Type::Callable(sig) if !sig.owned => {
                Type::ScopedCallback(Box::new(sig.map_types(|t| self.mono_type(t))))
            }
            Type::Callable(_) | Type::ScopedCallback(_) => {
                unreachable!("expected a source scoped signature or a concrete owned shape")
            }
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
            | Type::Str
            | Type::NumericError
            | Type::SliceError
            | Type::Args => ty.clone(),
            Type::Array { elem, len } => Type::Array {
                elem: Box::new(self.mono_type(elem)),
                len: len.clone(),
            },
            Type::Span(elem) => Type::Span(Box::new(self.mono_type(elem))),
            Type::MutSpan(elem) => Type::MutSpan(Box::new(self.mono_type(elem))),
            Type::Mut(elem) => Type::Mut(Box::new(self.mono_type(elem))),
            Type::Table(kind, row) => Type::Table(*kind, Box::new(self.mono_type(row))),
            Type::ArenaVal(elem) => Type::ArenaVal(Box::new(self.mono_type(elem))),
            Type::List(elem) => Type::List(Box::new(self.mono_type(elem))),
            Type::Deque(elem) => Type::Deque(Box::new(self.mono_type(elem))),
            // Bounds are compile-time identity, not stored values.
            Type::Index(_) => ty.clone(),
            Type::Mask(n) => {
                if n.as_const_integer() == Some(1) {
                    Type::Bool
                } else {
                    ty.clone()
                }
            }
            Type::Simd(elem, n) => {
                let elem = self.mono_type(elem);
                if n.as_const_integer() == Some(1) {
                    elem
                } else {
                    Type::Simd(Box::new(elem), n.clone())
                }
            }
            Type::Box(elem) => Type::Box(Box::new(match elem.as_ref() {
                Type::Callable(sig) => {
                    Type::Callable(Box::new(sig.map_types(|t| self.mono_type(t))))
                }
                ty => self.mono_type(ty),
            })),
            Type::Dyn(_) => ty.map_children(|t| self.mono_type(t)),
            Type::Sync(kind, elem) => Type::Sync(*kind, Box::new(self.mono_type(elem))),
            Type::Range(elem) => Type::Range(Box::new(self.mono_type(elem))),
            Type::Option(elem) => Type::Option(Box::new(self.mono_type(elem))),
            Type::Result { ok, err } => Type::result(self.mono_type(ok), self.mono_type(err)),
            // The checked token parameter is phantom. Erase it only after
            // type/trait dispatch, without specializing the payload's layout.
            Type::Pool(PoolKind::Id, _) => Type::U32,
            Type::Pool(kind, elem) => Type::pool(*kind, self.mono_type(elem)),
            Type::Map { key, value } => Type::map(self.mono_type(key), self.mono_type(value)),
            Type::Tuple(types) => Type::Tuple(types.iter().map(|t| self.mono_type(t)).collect()),
            Type::Struct(id, args) => {
                let mono_id = self.mono_struct(*id, args);
                Type::Struct(mono_id, Vec::new())
            }
            Type::Enum(id, args) => {
                let mono_id = self.mono_enum(*id, args);
                Type::Enum(mono_id, Vec::new())
            }
            Type::Const(_) | Type::Param(_) | Type::AssocProj { .. } | Type::Opaque(..) => {
                unreachable!("unresolved generic type reached monomorphization: {ty:?}")
            }
        }
    }

    fn mono_struct(&mut self, id: StructId, src_args: &[Type]) -> StructId {
        let key = (id, src_args.to_vec());
        if let Some(&existing) = self.struct_map.get(&key) {
            return existing;
        }
        let s = &self.src.structs[id.0];
        let mono_id = StructId(self.out.structs.len());
        self.struct_map.insert(key, mono_id);
        if self.src.zeroable_structs.contains(&id) {
            self.out.zeroable_structs.insert(mono_id);
        }
        self.out.structs.push(CheckedStruct {
            name: s.name.clone(),
            is_pub: s.is_pub,
            is_view: s.is_view,
            repr_c: s.repr_c,
            is_copy: s.is_copy,
            is_clone: s.is_clone,
            is_equal: s.is_equal,
            is_hash: s.is_hash,
            is_order: s.is_order,
            is_debug: s.is_debug,
            generics: GenericParams::default(),
            fields: Vec::new(),
            regions: s.regions.clone(),
            span: s.span,
        });
        let fields = s
            .fields
            .iter()
            .map(|f| {
                let concrete_ty = self.concrete(&f.ty, src_args);
                CheckedField {
                    name: f.name.clone(),
                    is_pub: f.is_pub,
                    ty: self.mono_type(&concrete_ty),
                    span: f.span,
                }
            })
            .collect();
        self.out.structs[mono_id.0].fields = fields;
        if let Some((kind, _)) = self.src.gpu.types.get(&id) {
            let args = src_args
                .iter()
                .map(|arg| {
                    if matches!(arg, Type::Const(_)) {
                        arg.clone()
                    } else {
                        self.mono_type(arg)
                    }
                })
                .collect();
            self.out.gpu.types.insert(mono_id, (*kind, args));
        }
        self.register_drop_hook(
            Type::Struct(id, src_args.to_vec()),
            Type::Struct(mono_id, vec![]),
        );
        mono_id
    }

    fn mono_enum(&mut self, id: EnumId, src_args: &[Type]) -> EnumId {
        let key = (id, src_args.to_vec());
        if let Some(&existing) = self.enum_map.get(&key) {
            return existing;
        }
        let e = &self.src.enums[id.0];
        let mono_id = EnumId(self.out.enums.len());
        self.enum_map.insert(key, mono_id);
        // Hosted lowering checks the native identity, not the source enum index.
        if id == self.src.builtins.io_error_enum {
            self.out.builtins.io_error_enum = mono_id;
        }
        if self.src.zeroable_enums.contains(&id) {
            self.out.zeroable_enums.insert(mono_id);
        }
        self.out.enums.push(CheckedEnum {
            name: e.name.clone(),
            is_view: e.is_view,
            is_pub: e.is_pub,
            is_builtin: e.is_builtin,
            is_copy: e.is_copy,
            is_clone: e.is_clone,
            is_equal: e.is_equal,
            is_hash: e.is_hash,
            is_order: e.is_order,
            is_debug: e.is_debug,
            generics: GenericParams::default(),
            variants: Vec::new(),
            span: e.span,
        });
        let variants = e
            .variants
            .iter()
            .map(|v| {
                let payload = match &v.payload {
                    VariantPayload::Unit => VariantPayload::Unit,
                    VariantPayload::Tuple(types) => VariantPayload::Tuple(
                        types
                            .iter()
                            .map(|t| {
                                let concrete_ty = self.concrete(t, src_args);
                                self.mono_type(&concrete_ty)
                            })
                            .collect(),
                    ),
                    VariantPayload::Record(fields) => VariantPayload::Record(
                        fields
                            .iter()
                            .map(|f| {
                                let concrete_ty = self.concrete(&f.ty, src_args);
                                CheckedField {
                                    name: f.name.clone(),
                                    is_pub: f.is_pub,
                                    ty: self.mono_type(&concrete_ty),
                                    span: f.span,
                                }
                            })
                            .collect(),
                    ),
                };
                CheckedVariant {
                    name: v.name.clone(),
                    payload,
                    span: v.span,
                }
            })
            .collect();
        self.out.enums[mono_id.0].variants = variants;
        self.register_drop_hook(
            Type::Enum(id, src_args.to_vec()),
            Type::Enum(mono_id, vec![]),
        );
        mono_id
    }

    // Resolve custom witnesses while source identities and generic arguments
    // are still available. A custom formatter owns the entire subtree.
    fn register_debug(&mut self, root: &Type, sink: &Type, write: Option<FnId>) {
        let debug = self.src.builtins.debug_trait;
        if !self
            .src
            .impls
            .iter()
            .any(|imp| imp.trait_ref.trait_id == debug)
        {
            return;
        }
        let mut pending = vec![self.concrete(root, &[])];
        let mut seen = BTreeSet::new();
        while let Some(ty) = pending.pop() {
            if !seen.insert(ty.clone()) {
                continue;
            }
            if let Some((id, mut args)) =
                find_matching_impl(self.src, &GenericParams::default(), debug, &ty, &[])
                && self.src.impls[id.0].trait_ref.trait_id == debug
            {
                args.push(sink.clone());
                let hook = self.request_fn(self.src.impls[id.0].methods[0].1, args);
                let mono = self.mono_type(&ty);
                self.debug_hooks
                    .entry(write)
                    .or_default()
                    .insert(mono, hook);
                continue;
            }
            match ty {
                Type::Struct(id, args) => {
                    for field in &self.src.structs[id.0].fields {
                        pending.push(self.concrete(&field.ty, &args));
                    }
                }
                Type::Enum(id, args) => {
                    for field in
                        crate::checked::types::enum_payload_types(&self.src.enums[id.0], &args)
                    {
                        pending.push(self.concrete(&field, &[]));
                    }
                }
                Type::Tuple(items) => pending.extend(items),
                Type::Map { key, value } => pending.extend([*key, *value]),
                Type::Result { ok, err } => pending.extend([*ok, *err]),
                Type::List(t)
                | Type::Box(t)
                | Type::Option(t)
                | Type::Span(t)
                | Type::MutSpan(t)
                | Type::Array { elem: t, .. } => pending.push(*t),
                _ => {}
            }
        }
    }

    fn register_drop_hook(&mut self, source: Type, mono: Type) {
        if let Some((id, args)) = find_matching_impl(
            self.src,
            &GenericParams::default(),
            self.src.builtins.drop_trait,
            &source,
            &[],
        ) {
            let hook = self.src.impls[id.0].methods[0].1;
            let function = &self.src.functions[hook.0];
            debug_assert_eq!(function.call_type(), Type::Void);
            debug_assert!(function.is_builtin || !function.may_suspend);
            let hook = self.request_fn(hook, args);
            self.drop_hooks.insert(mono, hook);
        }
    }

    fn request_fn(&mut self, orig: FnId, src_subst: Vec<Type>) -> FnId {
        self.request_shaped_fn(orig, src_subst, BTreeMap::new(), BTreeMap::new())
    }

    fn request_shaped_fn(
        &mut self,
        orig: FnId,
        src_subst: Vec<Type>,
        shapes: BTreeMap<LocalId, Type>,
        compute_callbacks: BTreeMap<LocalId, FnId>,
    ) -> FnId {
        self.request_instance(FunctionInstance {
            function: orig,
            type_args: src_subst,
            shapes,
            compute_callbacks,
        })
    }

    fn request_instance(&mut self, key: FunctionInstance) -> FnId {
        if let Some(&existing) = self.fn_map.get(&key) {
            return existing;
        }
        let mono_id = self.reserve_fn();
        // Inherit the requester’s path depth, not the number of jobs seen so far.
        // Exact cache hits never extend that path, even when the body is pending.
        let parameterized = !key.type_args.is_empty() || !key.shapes.is_empty();
        let depth = self.depth + usize::from(parameterized);
        self.worklist.push(FnJob {
            key: key.clone(),
            mono_id,
            depth,
            requested_at: self.call_site,
        });
        self.fn_map.insert(key, mono_id);
        mono_id
    }

    fn reserve_fn(&mut self) -> FnId {
        let id = FnId(self.functions.len());
        self.functions.push(None);
        id
    }

    fn specialize_fn(&mut self, job: FnJob) -> Result<()> {
        let FnJob {
            key,
            mono_id,
            depth,
            requested_at,
        } = job;
        let orig = key.function;
        let mut type_args = key.type_args;
        let src_subst = &type_args;
        let f = &self.src.functions[orig.0];
        if self.src.gpu.device_functions.contains(&orig) {
            self.out.gpu.device_functions.insert(mono_id);
        }
        let limit = if depth > MAX_SPECIALIZATION_DEPTH {
            Some(format!(
                "{MAX_SPECIALIZATION_DEPTH} generic instances on one discovery path"
            ))
        } else if !substitution_fits(src_subst.iter().chain(key.shapes.values()), &[]) {
            Some(format!(
                "{MAX_SUBSTITUTION_NODES} type nodes in the substitution"
            ))
        } else {
            None
        };
        if let Some(limit) = limit {
            let mut diagnostic = Diagnostic::new(
                "V0609",
                DiagClass::ImplementationLimit,
                format!("native specialization of `{}` exceeds {limit}", f.name),
            )
            .at(requested_at.unwrap_or(f.span));
            diagnostic
                .related
                .push((f.span, "function being specialized".into()));
            return Err(diagnostic);
        }

        self.depth = depth;
        if let Some(kernel) = self.src.gpu.kernels.get(&orig) {
            let mut kernel = kernel.clone();
            kernel.shape = kernel.shape.map(|ty| self.concrete(&ty, src_subst));
            if let Some(requires) = &mut kernel.requires {
                specialize_admission(requires, src_subst);
            }
            self.out.gpu.kernels.insert(mono_id, kernel);
        }
        let mut params = Vec::new();
        // Header local IDs key once-capture cleanup and need not equal ABI
        // positions. Only the expanded pack needs fresh identities.
        let mut from_sources = f.from_sources.clone();
        let mut pack = None;
        for (index, p) in f.params.iter().enumerate() {
            if let Some(crate::checked::ParameterBinder::Pack { slot, witness_end }) =
                self.src.parameter_binder(p.span)
            {
                let Type::Tuple(elements) = &src_subst[slot] else {
                    unreachable!("checked pack instance")
                };
                pack = Some((index, witness_end, elements.len()));
                let first = self.generic.functions[&orig].0.locals.len();
                for (offset, element) in elements.iter().enumerate() {
                    let local = LocalId(first + offset);
                    let ty = self.mono_type(element);
                    params.push(CheckedParam {
                        local,
                        ty,
                        ..p.clone()
                    });
                }
            } else {
                let c = key
                    .shapes
                    .get(&p.local)
                    .cloned()
                    .unwrap_or_else(|| self.concrete(&p.ty, src_subst));
                params.push(CheckedParam {
                    ty: self.mono_type(&c),
                    ..p.clone()
                });
            }
        }
        let ret_c = self.concrete(&f.return_ty, src_subst);
        let return_ty = self.mono_type(&ret_c);
        let result_header_err = f.result_header_err.as_ref().map(|e| {
            let ec = self.concrete(e, src_subst);
            self.mono_type(&ec)
        });
        let accessor = f
            .accessor
            .as_ref()
            .map(|a| crate::checked::CheckedAccessor {
                always: a.always,
                publish_receiver: a.publish_receiver,
                ty: self.mono_type(&self.concrete(&a.ty, src_subst)),
                intent: a.intent,
            });
        let is_pub = f.is_pub && src_subst.is_empty() && key.shapes.is_empty();
        self.active_compute_callbacks = key.compute_callbacks;
        // Body-only witnesses have no caller-supplied representation. Each
        // visit fills its own slot while instantiating the loop region.
        if let Some((index, witness_end, count)) = pack {
            type_args.resize(type_args.len().max(witness_end), Type::Void);
            // Dependencies on named tail parameters follow the same ABI
            // shift as arguments. The pack itself cannot be a source.
            for source in from_sources
                .iter_mut()
                .chain(params.iter_mut().flat_map(|p| &mut p.writeback_from))
            {
                if source.param > index {
                    source.param = source.param - 1 + count;
                }
            }
        }
        let mut specialized_name = f.name.clone();
        if f.boundary != FunctionBoundary::CImport && f.accessor.is_none() {
            let body = self.generic.functions.get(&orig).ok_or_else(|| {
                Diagnostic::invalid("V0901", format!("missing Generic MIR for {}", f.name))
            })?;
            if f.closure.is_some() {
                specialized_name = body.0.stable_key.owner_name.clone();
            }
            let owner = crate::mir::BodyOwner::Function {
                id: mono_id,
                name: body.0.stable_key.owner_name.clone(),
            };
            let instance = self.instantiate(&body.0, owner, type_args, &key.shapes)?;
            self.mir.functions.insert(mono_id, instance);
        }
        self.functions[mono_id.0] = Some(CheckedFunction {
            lending: f.lending.clone(),
            accessor,
            name: specialized_name,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 0,
            is_pub,
            is_builtin: f.is_builtin,
            generics: GenericParams::default(),
            params,
            return_ty,
            result_header_err,
            from_sources,
            locals: vec![],
            body: empty_block(f.span),
            boundary: f.boundary,
            may_suspend: f.may_suspend,
            may_park: f.may_park,
            may_block: f.may_block,
            // A descendant may borrow through a task parameter after this task returns.
            // Keep the original storage identity, even for normally by-value reads.
            closure: f
                .closure
                .as_ref()
                .filter(|c| c.task.is_some() || !c.owner_captures.is_empty())
                .cloned(),
            once_captures: f.once_captures.clone(),
            span: f.span,
        });
        Ok(())
    }
}
