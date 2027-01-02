use super::types::types_overlap;
use super::*;
use crate::diag::{DiagClass, Diagnostic, Result};
use crate::hir::{Binding, DeclId, Program};
use crate::pkg::{PackageGraph, Target};
use crate::syntax::ast;
use ast::{DeclKind, ExprKind, TypeArgument, TypeKind};
use std::collections::{BTreeMap, BTreeSet};

mod arena;
#[path = "body.rs"]
mod body;
mod builtins;
mod capabilities;
mod compute;
mod constant;
mod container;
mod deque;
mod ffi;
mod gpu_affine;
#[path = "check/gpu.rs"]
pub(super) mod gpu_decl;
mod gpu_graph;
mod gpu_proof;
mod header;
mod hosted;
mod io;
mod lane_bounds;
pub(super) mod lending;

// Mixed modules expose native names to the loader without allocating checker IDs.
type Intrinsic = (&'static str, fn(Builtins) -> Declaration);
const MIXED_MODULES: &[(&str, &[Intrinsic])] = &[
    ("compute", compute::MEMBERS),
    ("io", io::MEMBERS),
    ("ops", lookup::OPS),
];

pub(crate) fn intrinsic_names(module: &str) -> impl Iterator<Item = &'static str> {
    MIXED_MODULES
        .iter()
        .filter(move |(name, _)| *name == module)
        .flat_map(|(_, members)| members.iter().map(|(name, _)| *name))
        .chain(
            operators::OPERATORS
                .into_iter()
                .filter(move |_| module == "ops")
                .map(|(name, _, _)| name),
        )
        .chain(
            compute::SHARED_NAMES
                .iter()
                .copied()
                .filter(move |_| module == "compute"),
        )
}
mod list;
mod literal;
mod lookup;
mod map;
mod markers;
mod net;
mod pool;
mod restrictions;
mod result_sources;
pub(super) use result_sources::component as result_component;
mod set;
mod simd;
mod sync;
mod sync_chan;
mod table;
mod text;
mod time;
mod type_resolution;
mod validation;

pub use body::erasure::DynTrait;
pub(super) use header::param_intent;
pub(super) use literal::{binary_op, comparison, is_number, literal, scalar};
pub use lookup::PRELUDE_TYPES;
pub(super) use lookup::path;

#[derive(Clone, Default)]
pub(super) struct TypeEnv {
    pub generics: GenericParams,
    pub self_ty: Option<Type>,
    pub impl_trait: Option<(TraitId, Vec<(String, Type)>)>,
    pub allow_some: bool,
    pub infer_signature_constraints: bool,
}

impl TypeEnv {
    pub(super) fn from_generics(generics: GenericParams, self_ty: Option<Type>) -> Self {
        Self {
            generics,
            self_ty,
            impl_trait: None,
            allow_some: false,
            infer_signature_constraints: false,
        }
    }
}

struct PendingFn<'a> {
    id: FnId,
    decl: &'a ast::Decl,
    impl_generics: GenericParams,
    self_ty: Option<Type>,
    impl_trait: Option<(ImplId, TraitId, usize)>,
}

struct PendingTraitDefault<'a> {
    id: FnId,
    trait_id: TraitId,
    method_index: usize,
    decl: &'a ast::Decl,
}

type FnSignature = (
    Vec<CheckedParam>,
    Type,
    Option<Type>,
    Vec<DependencySource>,
    LendingContract,
);

pub type StandardLibrary = BTreeMap<&'static str, BTreeMap<String, Declaration>>;

/// Intrinsic names for tools, including when a user's program doesn't check.
/// Declaration IDs belong to this isolated registry, not to the user's package.
pub fn standard_library() -> &'static StandardLibrary {
    static LIBRARY: std::sync::LazyLock<StandardLibrary> =
        std::sync::LazyLock::new(|| BuiltinContext::default().prepare(Target::host()).standard);
    &LIBRARY
}

impl Checker<'_> {
    fn owns_core_type(&self, ty: &Type, span: Span) -> bool {
        matches!(
            ty,
            Type::U8
                | Type::Span(_)
                | Type::MutSpan(_)
                | Type::Array { .. }
                | Type::List(_)
                | Type::Box(_)
        ) && self.module(span.file) == crate::pkg::core_module()
    }

    fn require_method_owner(&self, ty: &Type, span: Span) -> Result<()> {
        let owner = match ty {
            Type::Struct(id, _) => self.checked.structs[id.0].span,
            Type::Enum(id, _) if !self.checked.enums[id.0].is_builtin => {
                self.checked.enums[id.0].span
            }
            _ if self.owns_core_type(ty, span) => return Ok(()),
            Type::Map { .. }
                if crate::pkg::standard_module("map").as_deref()
                    == Some(self.module(span.file)) =>
            {
                return Ok(());
            }
            _ => {
                return Err(invalid(
                    span,
                    "an inherent method requires a type declared in this module",
                ));
            }
        };
        if self.module(owner.file) != self.module(span.file) {
            return Err(invalid(
                span,
                "an inherent method must be in the type's declaring module",
            ));
        }
        Ok(())
    }

    fn check_method_name(&self, name: &str, ty: &Type, arity: usize, span: Span) -> Result<()> {
        if let Type::Enum(id, _) = ty
            && let Some(variant) = self.checked.enums[id.0]
                .variants
                .iter()
                .find(|v| v.name == name)
        {
            let mut error = invalid(
                span,
                format!("inherent method '{name}' conflicts with an enum variant"),
            );
            error
                .related
                .push((variant.span, format!("variant '{name}' is declared here")));
            return Err(error);
        }
        for method in &self.checked.functions {
            if method.name == name
                && let Some(target) = &method.inherent_on
                && types_overlap(
                    std::slice::from_ref(ty),
                    arity,
                    std::slice::from_ref(target),
                    method.impl_generic_count.max(method.generics.params.len()),
                )
            {
                return Err(invalid(span, "duplicate inherent method"));
            }
        }
        Ok(())
    }

    // Callable contracts can select fields while resolving aliases or earlier
    // declarations. Resolve the same layout once, regardless of declaration order.
    fn resolve_struct_fields(&mut self, index: StructId, span: Span) -> Result<()> {
        let Some(&id) = self.pending_structs.get(&index) else {
            return Ok(());
        };
        if !self.active_fields.insert((index, None)) {
            return Err(invalid(span, "cyclic field dependency in type signature"));
        }
        let DeclKind::Struct {
            fields, regions, ..
        } = &self.hir.declaration(id).kind
        else {
            unreachable!()
        };
        let mut env = TypeEnv::from_generics(self.checked.structs[index.0].generics.clone(), None);
        env.infer_signature_constraints = true;
        let fields = self.fields_in(fields, &mut env)?;
        let region_decls = regions::declarations(regions, &fields)?;
        for region in &region_decls {
            for &field_index in &region.fields {
                self.note_field(region.span, &fields[field_index].name, index, field_index);
            }
        }
        let item = &mut self.checked.structs[index.0];
        item.generics = env.generics;
        item.regions = region_decls;
        item.fields = fields;
        self.active_fields.remove(&(index, None));
        self.pending_structs.remove(&index);
        Ok(())
    }
}

// Intrinsic registration checks bodies, allocates IDs and queues obligations.
// It cannot see the package that will later use the resulting checker.
#[derive(Default)]
pub(crate) struct BuiltinContext {
    empty: Program,
    site: std::cell::Cell<Option<Span>>,
}

impl BuiltinContext {
    fn prepare(&self, target: Target<'static>) -> Checker<'_> {
        let mut checker = Checker {
            hir: &self.empty,
            checked: CheckedProgram {
                target,
                ..CheckedProgram::default()
            },
            reporting_entry: None,
            must_use_bindings: BTreeMap::new(),
            lending_resolved: false,
            provider_checks: Default::default(),
            declarations: BTreeMap::new(),
            active_aliases: BTreeSet::new(),
            pending_structs: BTreeMap::new(),
            active_fields: BTreeSet::new(),
            pending_consts: BTreeMap::new(),
            active_consts: BTreeSet::new(),
            constants: BTreeMap::new(),
            const_sources: BTreeMap::new(),
            const_headers_active: BTreeSet::new(),
            const_headers_done: BTreeSet::new(),
            const_bodies_started: BTreeSet::new(),
            const_context: 0,
            next_expr: 0,
            accessor_calls: BTreeMap::new(),
            validate_bounds: false,
            pending_type_bounds: Vec::new(),
            pending_map_keys: Vec::new(),
            pending_callbacks: BTreeMap::new(),
            pending_dyn: Vec::new(),
            pending_tables: Vec::new(),
            compute_callbacks: Vec::new(),
            default_capabilities: BTreeMap::new(),
            pending_c_signatures: Some(Vec::new()),
            references: Default::default(),
            import_site: &self.site,
            standard: BTreeMap::new(),
            pending_io_body: None,
            deferred_builtin_bodies: BTreeMap::new(),
        };
        checker.register_builtins();
        checker.register_io();
        checker.register_text();
        checker.register_presentation();
        checker.register_io_outputs();
        checker.register_net();
        checker.register_hosted();
        checker.register_set_and_map_traversals();
        checker.register_simd_helpers();
        checker.register_namespaces();
        checker.checked.rebuild_inherent_index();
        assert!(
            checker.pending_io_body.is_none(),
            "dangling check_io_body without push_io_function"
        );
        checker
    }

    pub(crate) fn session(&self) -> CheckSession<'_> {
        CheckSession {
            context: self,
            seeds: Default::default(),
        }
    }
}

// A long-lived client pays registration once per target. Clone the whole pre-package
// state so IDs, obligations and checked bodies always move together.
pub(crate) struct CheckSession<'a> {
    context: &'a BuiltinContext,
    seeds: std::cell::RefCell<BTreeMap<Target<'static>, Checker<'a>>>,
}

impl CheckSession<'_> {
    pub(crate) fn check(&self, hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
        let seed = self
            .seeds
            .borrow_mut()
            .entry(graph.target)
            .or_insert_with(|| self.context.prepare(graph.target))
            .clone();
        check_with(seed, hir, graph)
    }
}

pub fn check_package(hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
    // A one-shot check can consume its initial state without cloning it.
    let context = BuiltinContext::default();
    let seed = crate::util::time_phase("check::builtins", || context.prepare(graph.target));
    check_with(seed, hir, graph)
}

fn check_with(seed: Checker<'_>, hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
    let t_headers = std::time::Instant::now();
    let import_site = std::cell::Cell::new(None);
    let mut checker = Checker {
        hir,
        import_site: &import_site,
        ..seed
    };
    for (span, _, binding) in &hir.import_references {
        if let Binding::Standard(path) = binding
            && !checker.standard_binding_exists(path)
        {
            return Err(Diagnostic::invalid(
                "V0402",
                format!("unresolved standard import std.{}", path.join(".")),
            )
            .at(*span)
            .hint("Check the module and item spelling in the standard library reference."));
        }
    }

    let mut tests = Vec::new();
    let mut functions: Vec<PendingFn<'_>> = Vec::new();
    let mut raw_inherent_impls = Vec::new();
    let mut raw_trait_impls = Vec::new();
    let mut trait_decls = Vec::new();

    // Pass 1: Reserve top-level declarations.
    for (&file, source) in &hir.files {
        for (index, decl) in source.declarations.iter().enumerate() {
            let id = DeclId { file, index };
            let name = decl.name().unwrap_or_default().to_owned();
            let span = decl.span;
            let is_pub = decl.public;
            let entry = match &decl.kind {
                DeclKind::Type { .. } => Declaration::Alias(id),
                DeclKind::Struct { view, generics, .. } => {
                    let generic_params = reserve_generic_names(generics, span)?;
                    validate_derive_names(decl)?;
                    let index = StructId(checker.checked.structs.len());
                    checker.pending_structs.insert(index, id);
                    if derives(decl, "Zeroable") {
                        checker.checked.zeroable_structs.insert(index);
                    }
                    if must_use(decl) {
                        checker.checked.must_use_structs.insert(index);
                    }
                    checker.checked.structs.push(CheckedStruct {
                        name,
                        is_pub,
                        is_view: *view,
                        repr_c: decl
                            .attributes
                            .iter()
                            .any(|a| matches!(a, ast::Attribute::ReprC)),
                        is_hash: derives(decl, "Hash"),
                        is_copy: derives(decl, "Copy"),
                        is_clone: derives(decl, "Clone"),
                        is_equal: derives(decl, "Equal"),
                        is_order: derives(decl, "Order"),
                        is_debug: derives(decl, "Debug"),
                        generics: generic_params,
                        fields: Vec::new(),
                        regions: Vec::new(),
                        span,
                    });
                    Declaration::Struct(index)
                }
                DeclKind::Enum { view, generics, .. } => {
                    let generic_params = reserve_generic_names(generics, span)?;
                    validate_derive_names(decl)?;
                    let index = EnumId(checker.checked.enums.len());
                    if derives(decl, "Zeroable") {
                        checker.checked.zeroable_enums.insert(index);
                    }
                    if must_use(decl) {
                        checker.checked.must_use_enums.insert(index);
                    }
                    checker.checked.enums.push(CheckedEnum {
                        name,
                        is_view: *view,
                        is_pub,
                        is_builtin: false,
                        is_hash: derives(decl, "Hash"),
                        is_copy: derives(decl, "Copy"),
                        is_clone: derives(decl, "Clone"),
                        is_equal: derives(decl, "Equal"),
                        is_order: derives(decl, "Order"),
                        is_debug: derives(decl, "Debug"),
                        generics: generic_params,
                        variants: Vec::new(),
                        span,
                    });
                    Declaration::Enum(index)
                }
                DeclKind::Trait { generics, .. } => {
                    let generic_params = reserve_trait_names(generics, span)?;
                    let index = TraitId(checker.checked.traits.len());
                    checker.checked.traits.push(CheckedTrait {
                        name,
                        is_pub,
                        is_builtin: false,
                        generics: generic_params,
                        supertraits: Vec::new(),
                        defaults: Vec::new(),
                        assoc_types: Vec::new(),
                        methods: Vec::new(),
                        span,
                    });
                    trait_decls.push((index, id));
                    Declaration::Trait(index)
                }
                DeclKind::Const { .. } => {
                    let index =
                        ConstId(checker.checked.consts.len() + checker.pending_consts.len());
                    checker.pending_consts.insert(id, index);
                    Declaration::Const(index)
                }
                DeclKind::Function(f) => {
                    let index = checker.reserve_function(decl, None, None, 0);
                    if f.flavor == ast::FunctionFlavor::Const {
                        checker.checked.const_functions.insert(index);
                        checker.checked.pending_const_bodies.insert(index);
                        checker.const_sources.insert(index, decl);
                    }
                    functions.push(PendingFn {
                        id: index,
                        decl,
                        impl_generics: GenericParams::default(),
                        self_ty: None,
                        impl_trait: None,
                    });
                    Declaration::Function(index)
                }
                DeclKind::Impl {
                    generics,
                    target,
                    trait_: None,
                    predicates,
                    members,
                } => {
                    raw_inherent_impls.push((generics, target, predicates, members, span));
                    continue;
                }
                DeclKind::Impl {
                    generics,
                    target,
                    trait_: Some(trait_ty),
                    predicates,
                    members,
                } => {
                    raw_trait_impls.push((generics, trait_ty, target, predicates, members, span));
                    continue;
                }
                DeclKind::Test { .. } => {
                    tests.push(id);
                    continue;
                }
                DeclKind::Import(_) => continue,
            };
            checker.declarations.insert(id, entry);
        }
    }

    let map_module = crate::pkg::standard_module("map").unwrap();
    let key = hir.modules[&map_module].declarations["Key"];
    let Declaration::Trait(key_trait) = checker.declarations[&key] else {
        unreachable!("std.map.Key must be a trait")
    };
    checker.register_map_lookup(key_trait);

    let declarations = checker.declarations.clone();
    // Pass 2a: Resolve generic parameter bounds on structs, enums, and traits.
    for (&id, &entry) in &declarations {
        let decl = hir.declaration(id);
        match (&decl.kind, entry) {
            (DeclKind::Struct { generics, .. }, Declaration::Struct(index)) => {
                let resolved = checker.resolve_generics(generics, &[], None, decl.span)?;
                checker.checked.structs[index.0].generics = resolved;
            }
            (DeclKind::Enum { generics, .. }, Declaration::Enum(index)) => {
                let resolved = checker.resolve_generics(generics, &[], None, decl.span)?;
                checker.checked.enums[index.0].generics = resolved;
            }
            (DeclKind::Trait { generics, .. }, Declaration::Trait(index)) => {
                let resolved = checker.resolve_generics(generics, &[], None, decl.span)?;
                checker.checked.traits[index.0].defaults =
                    resolved.params.iter().map(|p| p.default.clone()).collect();
                checker.checked.traits[index.0].generics = resolved;
            }
            _ => {}
        }
    }

    // Pass 2b: Resolve supertraits and associated types before nominal fields.
    let mut trait_defaults: Vec<PendingTraitDefault<'_>> = Vec::new();
    for &(trait_id, decl_id) in &trait_decls {
        let decl = hir.declaration(decl_id);
        let DeclKind::Trait {
            bounds, members, ..
        } = &decl.kind
        else {
            unreachable!()
        };
        let mut scope = checker.trait_scope_env(trait_id);
        let mut supertraits = Vec::new();
        for bound in bounds {
            let tr = checker.resolve_trait_ref(bound, &mut scope)?;
            supertraits.push(tr);
        }
        checker.checked.traits[trait_id.0].supertraits = supertraits;

        // First collect associated types so methods can reference `Self.Assoc`.
        let mut assoc_names = BTreeSet::new();
        let mut assoc_types = Vec::new();
        for member in members {
            if let DeclKind::Type {
                name,
                generics,
                bounds,
                value,
            } = &member.kind
            {
                if !generics.is_empty() || value.is_some() {
                    return Err(unsupported(
                        member.span,
                        "generic or defaulted associated type",
                    ));
                }
                if !assoc_names.insert(name.as_str()) {
                    return Err(invalid(
                        member.span,
                        format!("duplicate associated type {name}"),
                    ));
                }
                let mut assoc_bounds = Vec::new();
                for b in bounds {
                    assoc_bounds.push(checker.resolve_trait_ref(b, &mut scope)?);
                }
                assoc_types.push(CheckedAssocType {
                    name: name.clone(),
                    bounds: assoc_bounds,
                    span: member.span,
                });
            }
        }
        checker.checked.traits[trait_id.0].assoc_types = assoc_types;
    }

    checker.validate_trait_cycles()?;

    // Resolve unused aliases too. References can force earlier resolution.
    for (&id, entry) in &declarations {
        if matches!(entry, Declaration::Alias(_)) {
            checker.resolve_alias(id, hir.declaration(id).span)?;
        }
    }

    // Resolve struct fields and enum variants (within their own generic scopes).
    for (&id, &entry) in &declarations {
        match (&hir.declaration(id).kind, entry) {
            (DeclKind::Struct { .. }, Declaration::Struct(index)) => {
                checker.resolve_struct_fields(index, hir.declaration(id).span)?;
            }
            (DeclKind::Enum { variants, .. }, Declaration::Enum(index)) => {
                let mut env =
                    TypeEnv::from_generics(checker.checked.enums[index.0].generics.clone(), None);
                env.infer_signature_constraints = true;
                let mut names = BTreeSet::new();
                checker.checked.enums[index.0].variants = variants
                    .iter()
                    .map(|variant| {
                        if !names.insert(&variant.name) {
                            return Err(invalid(variant.span, "duplicate enum variant"));
                        }
                        let payload = match &variant.payload {
                            ast::VariantPayload::Unit => VariantPayload::Unit,
                            ast::VariantPayload::Tuple(types) => VariantPayload::Tuple(
                                types
                                    .iter()
                                    .map(|ty| checker.ty_in(ty, &mut env))
                                    .collect::<Result<_>>()?,
                            ),
                            ast::VariantPayload::Record(fields) => {
                                let enum_is_pub = checker.checked.enums[index.0].is_pub;
                                let mut checked = checker.fields_in(fields, &mut env)?;
                                for field in &mut checked {
                                    field.is_pub = enum_is_pub;
                                }
                                VariantPayload::Record(checked)
                            }
                        };
                        Ok(CheckedVariant {
                            name: variant.name.clone(),
                            payload,
                            span: variant.span,
                        })
                    })
                    .collect::<Result<_>>()?;
                checker.checked.enums[index.0].generics = env.generics;
            }
            _ => {}
        }
    }

    // Pass 3: Validate nominal storage, resolve trait methods and evaluate constants.
    checker.validate_nominal_layouts()?;
    checker.infer_nominal_storage()?;
    // Forward nominal targets now have their complete field layouts.
    for id in checker.checked.aliases.keys().copied().collect::<Vec<_>>() {
        let item = &checker.checked.aliases[&id];
        let mut env = TypeEnv::from_generics(item.generics.clone(), None);
        env.infer_signature_constraints = true;
        checker.require_view_storage(&item.target, &mut env, item.span)?;
        checker.checked.aliases.get_mut(&id).unwrap().generics = env.generics;
    }

    // Method contracts can select fields of types declared after the trait.
    for &(trait_id, decl_id) in &trait_decls {
        let decl = hir.declaration(decl_id);
        let DeclKind::Trait { members, .. } = &decl.kind else {
            unreachable!()
        };
        let mut method_names = BTreeSet::new();
        for member in members {
            match &member.kind {
                DeclKind::Type { .. } => {}
                DeclKind::Function(f) => {
                    if matches!(f.flavor, ast::FunctionFlavor::Accessor { .. }) {
                        return Err(invalid(
                            member.span,
                            "accessors cannot be declared as trait methods",
                        ));
                    }
                    let ast::FunctionFlavor::Native {
                        pure: false,
                        portable,
                    } = f.flavor
                    else {
                        return Err(unsupported(member.span, "trait method flavor"));
                    };
                    let portable = portable.map(|(profile, _)| profile);
                    if !method_names.insert(f.name.as_str()) {
                        return Err(invalid(
                            member.span,
                            format!("duplicate trait method {}", f.name),
                        ));
                    }
                    let mut method_env = checker.trait_scope_env(trait_id);
                    let base_len = method_env.generics.params.len();
                    let method_own = checker.append_generics(
                        &mut method_env,
                        &f.generics,
                        &f.predicates,
                        member.span,
                    )?;
                    let signature_predicates = method_env.generics.predicates.len();
                    let (params, ret, err, from, lending) = checker.resolve_fn_signature(
                        f,
                        member.span,
                        &mut method_env,
                        Some(Type::Param(0)),
                        None,
                        false,
                        decl.public,
                    )?;
                    let mut method_own = method_own;
                    method_own
                        .predicates
                        .extend_from_slice(&method_env.generics.predicates[signature_predicates..]);
                    let method_index = checker.checked.traits[trait_id.0].methods.len();
                    if must_use(member) {
                        checker
                            .checked
                            .must_use_trait_methods
                            .insert((trait_id, method_index));
                    }
                    let default_body = if f.body.is_some() {
                        let fn_id = checker.reserve_function(member, None, None, base_len);
                        if let Some(additions) = portable {
                            checker.checked.gpu.additions.insert(fn_id, additions);
                            checker.checked.portable_functions.insert(fn_id);
                        }
                        let checked = &mut checker.checked.functions[fn_id.0];
                        checked.generics = method_env.generics.clone();
                        checked.params = params.clone();
                        checked.return_ty = ret.clone();
                        checked.result_header_err = err.clone();
                        checked.lending = lending.clone();
                        checked.from_sources = from.clone();
                        trait_defaults.push(PendingTraitDefault {
                            id: fn_id,
                            trait_id,
                            method_index,
                            decl: member,
                        });
                        Some(fn_id)
                    } else {
                        None
                    };
                    checker.checked.traits[trait_id.0]
                        .methods
                        .push(CheckedTraitMethod {
                            lending,
                            name: f.name.clone(),
                            portable,
                            generics: method_own,
                            params,
                            return_ty: ret,
                            result_header_err: err,
                            from_sources: from,
                            default_body,
                            span: member.span,
                        });
                }
                _ => return Err(unsupported(member.span, "trait member")),
            }
        }
    }

    for (signature, span) in checker.pending_c_signatures.take().unwrap() {
        ffi::validate_signature(&checker.checked, &signature, span)?;
    }
    for &id in checker.pending_consts.clone().keys() {
        let (ty, value) = checker.constant(id)?;
        let decl = hir.declaration(id);
        checker.checked.consts.push(CheckedConst {
            name: decl.name().unwrap().into(),
            is_pub: decl.public,
            ty,
            value,
            span: decl.span,
        });
    }

    // Pass 4a: Inherent impls.
    for (generics, target, predicates, members, span) in raw_inherent_impls {
        let impl_generics = checker.resolve_generics(generics, predicates, None, span)?;
        let mut env = TypeEnv::from_generics(impl_generics.clone(), None);
        env.infer_signature_constraints = true;
        let ty = checker.ty_in(target, &mut env)?;
        // A sequence receiver already proves T is admissible (Copy or
        // Storable). Keep explicit bounds, but don't require independence
        // just to call a method. Constructors still need the target bounds.
        let receiver_generics = match &ty {
            Type::List(elem) | Type::Deque(elem) if matches!(**elem, Type::Param(_)) => {
                &impl_generics
            }
            _ => &env.generics,
        };
        checker.require_method_owner(&ty, span)?;
        // Check all impl generic params are determined by target_ty.
        for (i, gp) in impl_generics.params.iter().enumerate() {
            if !ty.contains_param(i) {
                return Err(invalid(
                    span,
                    format!("unconstrained impl type parameter {}", gp.name),
                ));
            }
        }
        checker
            .checked
            .source_index
            .inherent_impls
            .push((span, ty.display_in(&checker.checked, &impl_generics)));
        for member in members {
            let DeclKind::Function(method) = &member.kind else {
                return Err(unsupported(member.span, "inherent impl member"));
            };
            let bounds = if method.parameters.first().is_some_and(|p| p.name == "self") {
                receiver_generics
            } else {
                &env.generics
            };
            checker.check_method_name(
                member.name().unwrap(),
                &ty,
                impl_generics.params.len(),
                member.span,
            )?;
            let index = checker.reserve_function(
                member,
                Some(ty.clone()),
                None,
                impl_generics.params.len(),
            );
            functions.push(PendingFn {
                id: index,
                decl: member,
                impl_generics: bounds.clone(),
                self_ty: Some(ty.clone()),
                impl_trait: None,
            });
        }
    }

    // Pass 4b: Trait impls + coherence checking (orphan + overlap + assoc types).
    let mut binding_sites = BTreeMap::new();
    for (generics, trait_ty, target, predicates, members, span) in raw_trait_impls {
        let impl_generics = checker.resolve_generics(generics, predicates, None, span)?;
        let mut env = TypeEnv::from_generics(impl_generics.clone(), None);
        env.infer_signature_constraints = true;
        let trait_ref = checker.resolve_trait_ref(trait_ty, &mut env)?;
        let target_ty = checker.ty_in(target, &mut env)?;
        env.infer_signature_constraints = false;
        let impl_generics = env.generics.clone();
        let trait_id = trait_ref.trait_id;
        let b = checker.checked.builtins;
        if trait_id == b.simd_lane_trait {
            return Err(invalid(
                span,
                "SimdLane is sealed and cannot be implemented explicitly",
            ));
        }
        if [b.send_trait, b.share_trait].contains(&trait_id) {
            return Err(invalid(
                span,
                "Send and Share are structural markers and cannot be implemented explicitly",
            ));
        }

        if [
            b.diagnostic_trait,
            b.storable_trait,
            b.transfer_trait,
            b.real_trait,
            b.zeroable_trait,
        ]
        .contains(&trait_id)
        {
            return Err(invalid(
                span,
                format!(
                    "{} is a structural marker and cannot be implemented explicitly",
                    checker.checked.traits[trait_id.0].name
                ),
            ));
        }

        // Binder determination (Ch 5): every impl binder must appear in target_ty or trait_ref.args.
        for (i, gp) in impl_generics.params.iter().enumerate() {
            let used = target_ty.contains_param(i)
                || trait_ref.args.iter().any(|arg| arg.contains_param(i));
            if !used {
                return Err(invalid(
                    span,
                    format!("unconstrained impl type parameter {}", gp.name),
                ));
            }
        }

        // Coherence: orphan check (Ch 5).
        let trait_def = &checker.checked.traits[trait_id.0];
        let trait_is_local = !trait_def.is_builtin
            && checker.module(trait_def.span.file) == checker.module(span.file);
        let target_is_local = match &target_ty {
            Type::Struct(id, _) => {
                checker.module(checker.checked.structs[id.0].span.file) == checker.module(span.file)
            }
            Type::Enum(id, _) if !checker.checked.enums[id.0].is_builtin => {
                checker.module(checker.checked.enums[id.0].span.file) == checker.module(span.file)
            }
            _ => checker.owns_core_type(&target_ty, span),
        };
        if !trait_is_local && !target_is_local {
            return Err(invalid(
                span,
                format!(
                    "orphan impl: neither trait {} nor type {} is defined in this module",
                    trait_def.name,
                    target_ty.display_in(&checker.checked, &impl_generics)
                ),
            ));
        }

        // Reject Copy/Drop conflicts and duplicate impl vs @derive.
        let b = checker.checked.builtins;
        if trait_id == b.drop_trait {
            let is_copy_nominal = match &target_ty {
                Type::Struct(id, _) => checker.checked.structs[id.0].is_copy,
                Type::Enum(id, _) => checker.checked.enums[id.0].is_copy,
                _ => target_ty.is_copy_in(&checker.checked, &impl_generics),
            };
            if is_copy_nominal {
                return Err(invalid(span, "a Copy type cannot implement Drop"));
            }
        }
        if let Type::Struct(id, _) = &target_ty {
            let s = &checker.checked.structs[id.0];
            let derived = (trait_id == b.copy_trait && s.is_copy)
                || (trait_id == b.clone_trait && s.is_clone)
                || (trait_id == b.equal_trait && s.is_equal)
                || (trait_id == b.hash_trait && s.is_hash)
                || ([b.order_trait, b.partial_order_trait].contains(&trait_id) && s.is_order)
                || (trait_id == b.debug_trait && s.is_debug);
            if derived {
                return Err(invalid(
                    span,
                    format!(
                        "conflicting impl of {} for {} (already derived)",
                        checker.checked.traits[trait_id.0].name, s.name
                    ),
                ));
            }
        }
        if let Type::Enum(id, _) = &target_ty {
            let e = &checker.checked.enums[id.0];
            let derived = (trait_id == b.copy_trait && e.is_copy)
                || (trait_id == b.clone_trait && e.is_clone)
                || (trait_id == b.equal_trait && e.is_equal)
                || (trait_id == b.hash_trait && e.is_hash)
                || ([b.order_trait, b.partial_order_trait].contains(&trait_id) && e.is_order)
                || (trait_id == b.debug_trait && e.is_debug);
            if derived {
                return Err(invalid(
                    span,
                    format!(
                        "conflicting impl of {} for {} (already derived)",
                        checker.checked.traits[trait_id.0].name, e.name
                    ),
                ));
            }
        }

        // Coherence: overlap check against all previously registered impls of this trait.
        let mut new_key = vec![target_ty.clone()];
        new_key.extend(trait_ref.args.iter().cloned());
        for existing in &checker.checked.impls {
            let old_trait = existing.trait_ref.trait_id;
            if ((trait_id == b.drop_trait && old_trait == b.copy_trait)
                || (trait_id == b.copy_trait && old_trait == b.drop_trait))
                && types_overlap(
                    std::slice::from_ref(&target_ty),
                    impl_generics.params.len(),
                    std::slice::from_ref(&existing.target_ty),
                    existing.generics.params.len(),
                )
            {
                let mut diagnostic = invalid(span, "a Copy type cannot implement Drop");
                diagnostic
                    .related
                    .push((existing.span, "conflicting impl declared here".into()));
                return Err(diagnostic);
            }
            // Order already supplies the unique PartialOrder witness.
            let ordering = [b.order_trait, b.partial_order_trait];
            if old_trait != trait_id
                && !(ordering.contains(&old_trait) && ordering.contains(&trait_id))
            {
                continue;
            }
            let mut old_key = vec![existing.target_ty.clone()];
            old_key.extend(existing.trait_ref.args.iter().cloned());
            if types_overlap(
                &new_key,
                impl_generics.params.len(),
                &old_key,
                existing.generics.params.len(),
            ) {
                let mut error = invalid(
                    span,
                    format!(
                        "overlapping impl of {} for {}",
                        checker.checked.traits[trait_id.0].name,
                        target_ty.display_in(&checker.checked, &impl_generics)
                    ),
                );
                error
                    .related
                    .push((existing.span, "conflicting impl declared here".into()));
                return Err(error);
            }
        }

        // Resolve associated type bindings. Keep sites until all impls are available.
        let impl_id = ImplId(checker.checked.impls.len());
        let mut assoc_env = TypeEnv::from_generics(impl_generics.clone(), Some(target_ty.clone()));
        let mut assoc_bindings = Vec::new();
        let mut seen_assocs = BTreeSet::new();
        for member in members {
            if let DeclKind::Type {
                name,
                generics,
                bounds,
                value,
            } = &member.kind
            {
                if !generics.is_empty() || !bounds.is_empty() {
                    return Err(unsupported(member.span, "generic associated type binding"));
                }
                let Some(value_ast) = value else {
                    return Err(invalid(member.span, "associated type binding requires `=`"));
                };
                if !checker.checked.traits[trait_id.0]
                    .assoc_types
                    .iter()
                    .any(|a| a.name == *name)
                {
                    return Err(invalid(
                        member.span,
                        format!(
                            "associated type {name} is not a member of trait {}",
                            checker.checked.traits[trait_id.0].name
                        ),
                    ));
                }
                if !seen_assocs.insert(name.as_str()) {
                    return Err(invalid(
                        member.span,
                        format!("duplicate associated type binding {name}"),
                    ));
                }
                let bound_ty = checker.ty_in(value_ast, &mut assoc_env)?;
                binding_sites.insert((impl_id, name.as_str()), member.span);
                assoc_bindings.push((name.clone(), bound_ty));
            }
        }
        // Verify all required associated types are provided.
        for req in &checker.checked.traits[trait_id.0].assoc_types {
            if !seen_assocs.contains(req.name.as_str()) {
                return Err(invalid(
                    span,
                    format!(
                        "missing associated type {} in impl of {}",
                        req.name, checker.checked.traits[trait_id.0].name
                    ),
                ));
            }
        }

        // Reserve impl methods.
        let mut seen_methods = BTreeSet::new();
        let mut impl_methods = Vec::new();
        for member in members {
            match &member.kind {
                DeclKind::Type { .. } => {}
                DeclKind::Function(f) => {
                    if !matches!(
                        f.flavor,
                        ast::FunctionFlavor::Native { pure: false, .. }
                            | ast::FunctionFlavor::Accessor { .. }
                    ) {
                        return Err(unsupported(member.span, "impl method flavor"));
                    }
                    let Some(method_idx) = checker.checked.traits[trait_id.0]
                        .methods
                        .iter()
                        .position(|m| m.name == f.name)
                    else {
                        return Err(invalid(
                            member.span,
                            format!(
                                "method {} is not a member of trait {}",
                                f.name, checker.checked.traits[trait_id.0].name
                            ),
                        ));
                    };
                    if !seen_methods.insert(f.name.as_str()) {
                        return Err(invalid(
                            member.span,
                            format!("duplicate impl method {}", f.name),
                        ));
                    }
                    let fn_id = checker.reserve_function(
                        member,
                        None,
                        Some(impl_id),
                        impl_generics.params.len(),
                    );
                    impl_methods.push((f.name.clone(), fn_id));
                    functions.push(PendingFn {
                        id: fn_id,
                        decl: member,
                        impl_generics: impl_generics.clone(),
                        self_ty: Some(target_ty.clone()),
                        impl_trait: Some((impl_id, trait_id, method_idx)),
                    });
                }
                _ => return Err(unsupported(member.span, "trait impl member")),
            }
        }
        // Verify all required trait methods (those without default_body) are implemented.
        for req in &checker.checked.traits[trait_id.0].methods {
            if req.default_body.is_none() && !seen_methods.contains(req.name.as_str()) {
                return Err(invalid(
                    span,
                    format!(
                        "missing required method {} in impl of {}",
                        req.name, checker.checked.traits[trait_id.0].name
                    ),
                ));
            }
        }
        checker.checked.push_impl(CheckedImpl {
            generics: impl_generics,
            trait_ref,
            target_ty,
            assoc_bindings,
            methods: impl_methods,
            span,
        });
    }

    // Pass 4c: Validate derives (now that all impls exist), supertraits, and assoc bounds.
    checker.validate_bounds = true;
    checker.validate_derives()?;
    checker.validate_zeroable_derives()?;
    checker.validate_explicit_copy()?;
    checker.validate_impl_supertraits_and_assocs(&binding_sites)?;
    for (params, args, env, span) in std::mem::take(&mut checker.pending_type_bounds) {
        checker.check_type_bounds(&params, &args, &env, span)?;
    }
    for (interface, generics, span) in std::mem::take(&mut checker.pending_dyn) {
        checker.validate_dyn(&interface, &generics, span)?;
    }
    for (key, generics, span) in std::mem::take(&mut checker.pending_map_keys) {
        checker.check_map_key_traits(&key, &generics, span)?;
    }

    for (row, generics, span) in std::mem::take(&mut checker.pending_tables) {
        checker.check_table_row(&row, &generics, span)?;
    }

    // Pass 5: Resolve function & impl method headers.
    for pending in &functions {
        if checker.const_sources.contains_key(&pending.id) {
            checker.prepare_const_header(pending.id)?;
        } else {
            checker.header(pending)?;
        }
    }

    // A typed first self parameter exposes the same module function to
    // dot lookup. No import, wrapper or second body participates.
    for pending in &functions {
        if pending.self_ty.is_some() || pending.impl_trait.is_some() {
            continue;
        }
        let f = &checker.checked.functions[pending.id.0];
        let Some(receiver) = f.params.first().filter(|p| p.name == "self") else {
            continue;
        };
        let ty = &receiver.ty;
        checker.require_method_owner(ty, receiver.span)?;
        checker.check_method_name(&f.name, ty, f.generics.params.len(), f.span)?;
        let ty = ty.clone();
        checker.checked.functions[pending.id.0].inherent_on = Some(ty);
    }

    let selected: BTreeSet<_> = graph.selected.iter().collect();
    let routes = graph.stable_routes();
    for (path, module) in &hir.modules {
        let package = graph.package(&module.package);
        let mut exports = Vec::new();
        let mut module_exports = Vec::new();
        let (bindings, ambiguous_exports) = checker.public_bindings(path)?;
        for (name, binding) in bindings {
            match binding {
                Binding::Declaration(id) => exports.push((name, declarations[&id])),
                Binding::Module(path) => {
                    let package = graph.package(&hir.modules[&path].package);
                    module_exports.push((
                        name,
                        Some(package.id.clone()),
                        package.module_identity(&path),
                    ));
                }
                Binding::Standard(path) => match checker.resolve_standard(&path) {
                    Some(decl) => exports.push((name, decl)),
                    None => module_exports.push((name, None, path.join("."))),
                },
            }
        }
        let module_id = package.module_identity(path);
        let route = &routes[package.id.as_path()];
        let stable_path = if package.name.is_some() {
            format!("{route}::{module_id}")
        } else {
            route.clone()
        };
        checker.checked.modules.push(CheckedModule {
            path: path.clone(),
            package_id: package.id.clone(),
            module_id,
            stable_path,
            files: module.files.clone(),
            exports,
            module_exports,
            ambiguous_exports,
        });
        if selected.contains(path)
            && (package.name.is_none() || package.entry.as_ref() == Some(path))
            && let Some(&main) = module.declarations.get("main")
            && let Some(&Declaration::Function(id)) = declarations.get(&main)
        {
            let f = &checker.checked.functions[id.0];
            if f.boundary != FunctionBoundary::Safe
                || !f.generics.params.is_empty()
                || !f.params.is_empty()
                || !matches!(f.return_ty, Type::Void | Type::I64)
            {
                return Err(invalid(
                    f.span,
                    "main must take no generic or value parameters and return void or i64, optionally with a fallible header",
                ));
            }
            checker.require_debug(f.result_header_err.as_ref(), f.span)?;
            checker.checked.entry = Some(id);
            if let DeclKind::Function(entry) = &hir.declaration(main).kind
                && entry.result.is_none()
            {
                checker.reporting_entry = Some(id);
            }
        }
    }

    for pending in &functions {
        let DeclKind::Function(f) = &pending.decl.kind else {
            unreachable!()
        };
        if let Some(source) = &f.requires
            && checker.checked.gpu.kernels.contains_key(&pending.id)
        {
            let params = checker.checked.functions[pending.id.0].params.clone();
            let generics = checker.checked.functions[pending.id.0].generics.clone();
            let value = body::gpu_admission(&mut checker, &params, generics, source)?;
            checker
                .checked
                .gpu
                .kernels
                .get_mut(&pending.id)
                .unwrap()
                .requires = Some(value);
        }
    }

    // Pass 6: Check each required body once, before specialization. Check
    // deferred stdlib and builtin bodies only when reachability demands them.
    checker.checked.rebuild_inherent_index();
    crate::util::timing(|t| {
        t.phase(
            "check::passes_1_5",
            t_headers.elapsed().as_secs_f64() * 1000.0,
        )
    });
    let t_pass6 = std::time::Instant::now();
    lending::validate(&mut checker)?;
    checker.lending_resolved = true;
    checker.provider_checks.enabled = checker
        .checked
        .functions
        .iter()
        .any(|f| !f.lending.bounds(None).is_empty());
    #[cfg(not(feature = "qualification-hooks"))]
    let mut trace: Option<std::fs::File> = None;
    #[cfg(feature = "qualification-hooks")]
    let mut trace = std::env::var_os("VERO_GATE1_BODY_TRACE").map(|path| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .expect("open semantic body trace")
    });
    let mut stdlib_body_ns: u128 = 0;
    let mut user_body_ns: u128 = 0;
    let mut stdlib_fns = 0usize;
    let mut user_fns = 0usize;
    let stdlib_id = crate::pkg::standard_library().id.clone();
    let defer_stdlib = graph.root != stdlib_id;
    let mut deferred_stdlib: BTreeMap<FnId, PendingFn<'_>> = BTreeMap::new();
    let mut checked_eager_fns: Vec<FnId> = Vec::new();
    ffi::validate_symbols(&checker.checked)?;
    // A default's body can call functions declared later in the module.
    // Check even defaults that no call site uses.
    while let Some(&key) = checker.pending_callbacks.keys().next() {
        checker.prepare_callback_default(key)?;
    }
    // Calls between publishers use signatures only. Validate their saved
    // graphs together before ordinary functions unless a publishing trait
    // default still needs checking. Preserve source order within each group.
    let (publishers, ordinary): (Vec<_>, Vec<_>) = functions.into_iter().partition(|pending| {
        !checker.checked.functions[pending.id.0]
            .lending
            .bounds(None)
            .is_empty()
    });
    let last_publisher = publishers.len();
    for (index, pending) in publishers.into_iter().chain(ordinary).enumerate() {
        if index == last_publisher
            && trait_defaults.iter().all(|d| {
                !checker
                    .provider_checks
                    .publishes_default(d.trait_id, d.method_index)
                    && checker.checked.functions[d.id.0]
                        .lending
                        .bounds(None)
                        .is_empty()
            })
        {
            std::mem::take(&mut checker.provider_checks).validate(&mut checker.checked)?;
        }
        if checker.const_sources.contains_key(&pending.id) {
            checker.prepare_const_fn(pending.id)?;
            checked_eager_fns.push(pending.id);
            continue;
        }
        let DeclKind::Function(f) = &pending.decl.kind else {
            unreachable!()
        };
        if f.body.is_none() {
            continue;
        }
        let is_std = hir
            .files
            .get(&pending.decl.span.file)
            .and_then(|file| hir.modules.get(&file.module))
            .is_some_and(|m| m.package == stdlib_id);
        let signature = &checker.checked.functions[pending.id.0];
        let must_check_eager = !defer_stdlib
            || !is_std
            || !signature.lending.bounds(None).is_empty()
            || matches!(signature.return_ty, Type::Opaque(..))
            || signature.accessor.is_some()
            || signature.boundary != FunctionBoundary::Safe;
        if !must_check_eager {
            deferred_stdlib.insert(pending.id, pending);
            continue;
        }
        let t_fn = if crate::util::timings_enabled() {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let id = pending.id;
        let trace = trace.as_mut().and_then(|out| {
            let module = &hir.files.get(&pending.decl.span.file)?.module;
            (hir.modules.get(module)?.package == graph.root)
                .then(|| (out, graph.package(&graph.root).module_identity(module)))
        });
        checker.check_pending_fn(pending, trace)?;
        checked_eager_fns.push(id);
        if let Some(t_fn) = t_fn {
            let ns = t_fn.elapsed().as_nanos();
            if is_std {
                stdlib_body_ns += ns;
                stdlib_fns += 1;
            } else {
                user_body_ns += ns;
                user_fns += 1;
            }
        }
    }

    for default in trait_defaults {
        let DeclKind::Function(f) = &default.decl.kind else {
            unreachable!()
        };
        let signature = &checker.checked.functions[default.id.0];
        let generics = signature.generics.clone();
        let params = signature.params.clone();
        let from = signature.from_sources.clone();
        let ret = signature.return_ty.clone();
        let err = signature.result_header_err.clone();
        let (locals, body) = body::check(
            &mut checker,
            generics,
            Some(Type::Param(0)),
            None,
            &params,
            &from,
            ret,
            err,
            None,
            body::Owner::Function(default.id),
            f.body.as_ref().unwrap(),
        )?;
        checker.checked.functions[default.id.0].locals = locals;
        checker.checked.functions[default.id.0].body = body;
        checked_eager_fns.push(default.id);
    }

    for id in tests {
        let decl = hir.declaration(id);
        let DeclKind::Test { name, result, body } = &decl.kind else {
            unreachable!()
        };
        let mut env = TypeEnv::default();
        let (ret, err) = checker.result_in(result.as_ref(), &mut env)?;
        checker.require_debug(err.as_ref(), decl.span)?;
        let module = &hir.files[&id.file].module;
        let index = checker.checked.tests.len();
        checker.checked.tests.push(CheckedTest {
            name: name.clone(),
            id_json: graph
                .package(&hir.modules[module].package)
                .test_id(module, name),
            err_ty: err.clone(),
            locals: vec![],
            body: empty_block(decl.span),
            span: decl.span,
        });
        let (locals, body) = body::check(
            &mut checker,
            GenericParams::default(),
            None,
            None,
            &[],
            &[],
            ret,
            err,
            None,
            body::Owner::Test(index),
            body,
        )?;
        checker.checked.tests[index].locals = locals;
        checker.checked.tests[index].body = body;
    }

    let library_roots = native_library_roots(&checker.checked, &selected);
    let (deferred_checked_std, deferred_checked_builtins, deferred_ns) = checker
        .check_reachable_deferred(&checked_eager_fns, &library_roots, &mut deferred_stdlib)?;
    checker.checked.deferred_bodies = deferred_stdlib
        .keys()
        .chain(checker.deferred_builtin_bodies.keys())
        .copied()
        .collect();
    stdlib_body_ns += deferred_ns;
    stdlib_fns += deferred_checked_std + deferred_checked_builtins;

    check_accessor_cycles(&checker.accessor_calls)?;
    checker.check_opaque_cycles()?;
    crate::util::timing(|t| {
        t.phase(
            "check::pass6_bodies",
            t_pass6.elapsed().as_secs_f64() * 1000.0,
        );
        t.phase("check::stdlib", stdlib_body_ns as f64 / 1e6);
        t.phase("check::user", user_body_ns as f64 / 1e6);
        t.stdlib_fns = stdlib_fns;
        t.user_fns = user_fns;
    });
    std::mem::take(&mut checker.provider_checks).validate(&mut checker.checked)?;
    crate::mir::lower::finish_module(&mut checker.checked);
    let t_post = std::time::Instant::now();
    capabilities::check(
        &mut checker.checked,
        &mut checker.compute_callbacks,
        std::mem::take(&mut checker.default_capabilities),
    )?;
    gpu_graph::check(&mut checker.checked)?;
    let mut bounds = lane_bounds::Proofs::default();
    gpu_proof::check(&mut checker.checked, &mut bounds)?;
    checker.checked.portable_obligations =
        restrictions::check_portable(&checker.checked, &checker.compute_callbacks, &mut bounds)?;
    checker.checked.action_obligations =
        restrictions::check_actions(&checker.checked, &mut bounds)?;
    checker.checked.wrapping_reducers =
        compute::check_wrapping_reducers(&checker.checked, &checker.compute_callbacks)?;
    time::check_effects(&mut checker.checked)?;
    for (span, name, binding) in &hir.import_references {
        checker.note_binding(*span, name, binding);
    }
    checker.checked.source_index.declarations = checker.declarations.values().copied().collect();
    checker.checked.source_index.references = checker.references.into_inner();
    checker.checked.library_roots = library_roots;
    crate::util::timing(|t| {
        t.phase(
            "check::post_passes",
            t_post.elapsed().as_secs_f64() * 1000.0,
        )
    });
    // Only advise on the selected package, not a dependency's implementation.
    checker.checked.warnings.retain(|warning| {
        warning
            .primary
            .and_then(|span| hir.files.get(&span.file))
            .is_some_and(|file| hir.modules[&file.module].package == graph.root)
    });
    checker.checked.warnings.sort_by_key(|w| w.primary);
    checker.checked.warnings.dedup_by_key(|w| w.primary);
    Ok(checker.checked)
}

// Import resolution has already applied visibility and wildcard precedence.
// Follow those checked exports rather than treating every loaded module as
// part of the native library's public surface.
fn native_library_roots(
    program: &CheckedProgram,
    selected: &BTreeSet<&std::path::PathBuf>,
) -> BTreeSet<FnId> {
    let by_identity: BTreeMap<_, _> = program
        .modules
        .iter()
        .map(|module| ((&module.package_id, &module.module_id), module))
        .collect();
    let mut modules: Vec<_> = program
        .modules
        .iter()
        .filter(|module| selected.contains(&module.path))
        .collect();
    let mut seen = BTreeSet::new();
    let mut exposed_structs = BTreeSet::new();
    let mut exposed_enums = BTreeSet::new();
    let mut roots = BTreeSet::new();
    while let Some(module) = modules.pop() {
        if !seen.insert(&module.path) {
            continue;
        }
        for (_, declaration) in &module.exports {
            match declaration {
                Declaration::Function(id) => {
                    roots.insert(*id);
                }
                Declaration::Struct(id) => {
                    exposed_structs.insert(*id);
                }
                Declaration::Enum(id) => {
                    exposed_enums.insert(*id);
                }
                _ => {}
            }
        }
        for (_, package, id) in &module.module_exports {
            if let Some(package) = package {
                modules.push(by_identity[&(package, id)]);
            }
        }
    }
    for (i, f) in program.functions.iter().enumerate() {
        if f.is_pub
            && match &f.inherent_on {
                Some(Type::Struct(id, _)) => exposed_structs.contains(id),
                Some(Type::Enum(id, _)) => exposed_enums.contains(id),
                _ => false,
            }
        {
            roots.insert(FnId(i));
        }
    }
    roots.retain(|id| {
        let f = &program.functions[id.0];
        !f.is_builtin
            && f.boundary.abi() != CallableAbi::C
            && f.accessor.is_none()
            && f.generics.params.is_empty()
            && f.params.iter().all(|p| !matches!(p.ty, Type::Callable(_)))
    });
    roots
}

// Accessor activations are inlined as stack slots and static continuation
// blocks. Calls through ordinary functions have their own native frames.
fn check_accessor_cycles(edges: &BTreeMap<FnId, Vec<(FnId, Span)>>) -> Result<()> {
    let mut active = BTreeSet::new();
    let mut done = BTreeSet::new();
    for root in edges.keys() {
        if done.contains(root) {
            continue;
        }
        active.insert(*root);
        let mut stack = vec![(*root, edges[root].iter())];
        while let Some((caller, calls)) = stack.last_mut() {
            if let Some(&(callee, span)) = calls.next() {
                if active.contains(&callee) {
                    return Err(unsupported(span, "recursive accessor continuations"));
                }
                if !done.contains(&callee)
                    && let Some(calls) = edges.get(&callee)
                {
                    active.insert(callee);
                    stack.push((callee, calls.iter()));
                }
            } else {
                active.remove(caller);
                done.insert(*caller);
                stack.pop();
            }
        }
    }
    Ok(())
}

fn builtin_span() -> Span {
    Span {
        file: FileId(u32::MAX),
        start: 0,
        end: 0,
    }
}

pub(super) fn empty_block(span: Span) -> CheckedBlock {
    CheckedBlock {
        span,
        statements: Vec::new(),
        tail: None,
        ty: Type::Void,
        exit: None,
    }
}

pub(super) fn invalid(span: Span, message: impl Into<String>) -> Diagnostic {
    let error = Diagnostic::invalid("V1010", message).at(span);
    if error.message.contains("is private") {
        error.hint("Use a public member or make the member `pub` in its defining module.")
    } else if error.message.starts_with("unknown method") {
        error.hint("Check the receiver type and import the trait that declares this method, not just its module.")
    } else if error.message.starts_with("unknown type")
        || error.message.starts_with("unknown trait")
        || error.message.starts_with("unresolved ")
    {
        error.hint(
            "Check the spelling and import the declaration in this file or an enclosing block.",
        )
    } else {
        error
    }
}

fn unsupported(span: Span, feature: &str) -> Diagnostic {
    Diagnostic::new(
        "V0501",
        DiagClass::Unsupported,
        format!("{feature} is not supported by the checker"),
    )
    .at(span)
}

fn must_use(decl: &ast::Decl) -> bool {
    decl.attributes
        .iter()
        .any(|a| matches!(a, ast::Attribute::MustUse))
}

fn derives(decl: &ast::Decl, marker: &str) -> bool {
    decl.attributes.iter().any(|attr| {
        matches!(attr, ast::Attribute::Derive(markers) if markers.iter().any(|name| name == marker))
    })
}

fn validate_derive_names(decl: &ast::Decl) -> Result<()> {
    for attr in &decl.attributes {
        if let ast::Attribute::Derive(markers) = attr {
            for marker in markers {
                if marker == "Transfer" {
                    return Err(invalid(
                        decl.span,
                        "Transfer is structural and cannot be derived",
                    ));
                }
                if !matches!(
                    marker.as_str(),
                    "Copy" | "Clone" | "Equal" | "Hash" | "Order" | "Debug" | "Zeroable"
                ) {
                    return Err(unsupported(decl.span, &format!("@derive({marker})")));
                }
            }
        }
    }
    Ok(())
}

fn reserve_generic_names(generics: &[ast::Generic], span: Span) -> Result<GenericParams> {
    reserve_trait_names(generics, span)
}

fn reserve_trait_names(generics: &[ast::Generic], span: Span) -> Result<GenericParams> {
    let mut seen = BTreeSet::new();
    let mut params = Vec::with_capacity(generics.len());
    for g in generics {
        if g.pack {
            return Err(unsupported(span, "variadic packs"));
        }
        if !seen.insert(g.name.as_str()) {
            return Err(invalid(
                span,
                format!("duplicate generic parameter {}", g.name),
            ));
        }
        params.push(GenericParam {
            callable: None,
            name: g.name.clone(),
            bounds: Vec::new(),
            implicit: false,
            const_ty: g.constant.then(|| {
                if let [
                    ast::Type {
                        kind: TypeKind::Path(parts),
                        ..
                    },
                ] = g.bounds.as_slice()
                    && let [part] = parts.as_slice()
                    && part.arguments.is_empty()
                    && let Some(ty) = scalar(&part.name)
                {
                    return ty;
                }
                Type::Never // resolved and validated in the binder's declaration environment
            }),
            default: None,
        });
    }
    Ok(GenericParams {
        params,
        ..Default::default()
    })
}
#[derive(Clone)]
pub(super) struct Checker<'a> {
    pub(super) hir: &'a Program,
    pub(super) checked: CheckedProgram,
    pub(super) reporting_entry: Option<FnId>,
    pub(super) must_use_bindings: BTreeMap<Span, Span>,
    lending_resolved: bool,
    pub(super) provider_checks: ownership::ProviderChecks,
    pub(super) declarations: BTreeMap<DeclId, Declaration>,
    active_aliases: BTreeSet<DeclId>,
    pending_structs: BTreeMap<StructId, DeclId>,
    active_fields: BTreeSet<(StructId, Option<usize>)>,
    pending_consts: BTreeMap<DeclId, ConstId>,
    active_consts: BTreeSet<DeclId>,
    constants: BTreeMap<DeclId, (Type, Constant)>,
    const_sources: BTreeMap<FnId, &'a ast::Decl>,
    const_headers_active: BTreeSet<FnId>,
    const_headers_done: BTreeSet<FnId>,
    const_bodies_started: BTreeSet<FnId>,
    const_context: usize,
    pub(super) next_expr: usize,
    pub(super) accessor_calls: BTreeMap<FnId, Vec<(FnId, Span)>>,
    validate_bounds: bool,
    pending_c_signatures: Option<Vec<(CallableSignature, Span)>>,
    pending_type_bounds: Vec<(GenericParams, Vec<Type>, TypeEnv, Span)>,
    pending_map_keys: Vec<(Type, GenericParams, Span)>,
    pending_callbacks: BTreeMap<(FnId, usize), (ast::Expr, TypeEnv)>,
    pending_dyn: Vec<(DynTrait, GenericParams, Span)>,
    pending_tables: Vec<(Type, GenericParams, Span)>,
    compute_callbacks: Vec<compute::Callback>,
    default_capabilities: BTreeMap<FnId, capabilities::Facts>,
    standard: StandardLibrary,
    references: std::cell::RefCell<Vec<inspect::SourceReference>>,
    // Receiver lookup takes a file ID; the body scope stack supplies the
    // innermost active import, even while branch inference suspends a scope.
    import_site: &'a std::cell::Cell<Option<Span>>,
    pending_io_body: Option<std::rc::Rc<str>>,
    deferred_builtin_bodies: BTreeMap<FnId, std::rc::Rc<str>>,
}
pub(super) fn payload_types(payload: &VariantPayload) -> Vec<&Type> {
    match payload {
        VariantPayload::Unit => Vec::new(),
        VariantPayload::Tuple(types) => types.iter().collect(),
        VariantPayload::Record(fields) => fields.iter().map(|field| &field.ty).collect(),
    }
}

pub(super) fn expect_in(
    program: &CheckedProgram,
    generics: &GenericParams,
    span: Span,
    actual: &Type,
    expected: Option<&Type>,
) -> Result<()> {
    if let Some(expected) = expected {
        let actual_n = actual.normalize(program, generics);
        let expected_n = expected.normalize(program, generics);
        if actual_n != expected_n
            && actual_n != Type::Never
            && !expected_n.widens_pointer(&actual_n)
        {
            let mut expected_name = expected_n.display_in(program, generics);
            let mut actual_name = actual_n.display_in(program, generics);
            if expected_name == actual_name {
                expected_name = inspect::nominal_display(program, generics, &expected_n);
                actual_name = inspect::nominal_display(program, generics, &actual_n);
            }
            let mut error = invalid(
                span,
                format!("expected {expected_name}, found {actual_name}"),
            );
            if expected_n == Type::Bool && matches!(actual_n, Type::Mask(_)) {
                error = error.hint("Use `.any()` or `.all()` to reduce a SIMD mask to `bool`.");
            }
            if let (Type::Opaque(want, _), Type::Opaque(got, _)) = (&expected_n, &actual_n)
                && want != got
            {
                error.related.extend([
                    (
                        program.opaques[want.0].span,
                        "expected opaque type defined here".into(),
                    ),
                    (
                        program.opaques[got.0].span,
                        "actual opaque type defined here".into(),
                    ),
                ]);
            }
            return Err(error);
        }
    }
    Ok(())
}

impl<'a> Checker<'a> {
    fn check_pending_fn(
        &mut self,
        pending: PendingFn<'a>,
        trace: Option<(&mut std::fs::File, String)>,
    ) -> Result<()> {
        let DeclKind::Function(f) = &pending.decl.kind else {
            unreachable!()
        };
        let Some(source) = &f.body else {
            return Ok(());
        };
        let signature = &self.checked.functions[pending.id.0];
        let generics = signature.generics.clone();
        if !generics.params.is_empty()
            && let Some((out, module)) = trace
        {
            use std::io::Write;
            let module = if module == "." { "main" } else { &module };
            let owner = match &pending.self_ty {
                Some(Type::Struct(id, _)) => format!("{}.", self.checked.structs[id.0].name),
                Some(Type::Enum(id, _)) => format!("{}.", self.checked.enums[id.0].name),
                _ => String::new(),
            };
            writeln!(
                out,
                "{}",
                serde_json::json!(format!("{module}.{owner}{}", f.name))
            )
            .expect("write semantic body trace");
        }
        let mut params = signature.params.clone();
        for param in &mut params {
            if let Some(ParameterBinder::Owned { opaque, .. }) =
                self.checked.parameter_binder(param.span)
            {
                param.ty = Type::Opaque(opaque, generics.arguments());
            }
        }
        let from = signature.from_sources.clone();
        let ret = signature.return_ty.clone();
        let err = signature.result_header_err.clone();
        let accessor = signature.accessor.clone().map(|a| (pending.id, a));
        let impl_trait_info = pending.impl_trait.map(|(impl_id, trait_id, _)| {
            (
                trait_id,
                self.checked.impls[impl_id.0].assoc_bindings.clone(),
            )
        });
        let (locals, body) = body::check(
            self,
            generics,
            pending.self_ty,
            impl_trait_info,
            &params,
            &from,
            ret,
            err,
            accessor,
            body::Owner::Function(pending.id),
            source,
        )?;
        let checked = &self.checked.functions[pending.id.0];
        if let Type::Opaque(id, _) = &checked.return_ty
            && let Some((index, _)) = self.checked.pack(&params)
            && let Some(ParameterBinder::Pack { witness_end, .. }) =
                self.checked.parameter_binder(params[index].span)
            && let Some(hidden) = &self.checked.opaques[id.0].hidden
            && (checked.generics.params.len()..witness_end).any(|slot| hidden.contains_param(slot))
        {
            return Err(invalid(
                checked.span,
                "an opaque result cannot depend on a pack visit's element type",
            ));
        }
        self.checked.functions[pending.id.0].locals = locals;
        self.checked.functions[pending.id.0].body = body;
        Ok(())
    }

    fn check_reachable_deferred(
        &mut self,
        eager_fns: &[FnId],
        library_roots: &BTreeSet<FnId>,
        deferred_stdlib: &mut BTreeMap<FnId, PendingFn<'a>>,
    ) -> Result<(usize, usize, u128)> {
        let mut queue: std::collections::VecDeque<FnId> = std::collections::VecDeque::new();
        let mut seen_fns: BTreeSet<FnId> = BTreeSet::new();
        let mut seen_traits: BTreeSet<TraitId> = BTreeSet::new();
        let mut scanned_fn_end = self.checked.functions.len();

        let mut enqueue_fn = |id: FnId, queue: &mut std::collections::VecDeque<FnId>| {
            if seen_fns.insert(id) {
                queue.push_back(id);
            }
        };

        // Seed with all eagerly checked functions, library roots, and callback defaults.
        for &id in eager_fns {
            enqueue_fn(id, &mut queue);
        }
        for &id in library_roots {
            enqueue_fn(id, &mut queue);
        }
        for defaults in self.checked.parameter_defaults.values() {
            for default in defaults.iter().flatten() {
                if let ParameterDefault::Callback(shape) = default {
                    enqueue_fn(shape.function, &mut queue);
                }
            }
        }
        // Include bodies created during eager checking, such as closures.
        for (idx, f) in self.checked.functions.iter().enumerate() {
            let id = FnId(idx);
            if !self.deferred_builtin_bodies.contains_key(&id)
                && !deferred_stdlib.contains_key(&id)
                && (!f.body.statements.is_empty() || f.body.tail.is_some())
            {
                enqueue_fn(id, &mut queue);
            }
        }

        // Cleanup and test reporting can invoke trait methods without an
        // explicit call in the checked body. Seed those traits here.
        let b = self.checked.builtins;
        let mut seed_traits = vec![b.drop_trait];
        if !self.checked.tests.is_empty() {
            seed_traits.push(b.debug_trait);
            seed_traits.push(b.display_trait);
            seed_traits.push(b.text_sink_trait);
            seed_traits.push(b.write_trait);
        }

        let mut pending_traits: Vec<TraitId> = seed_traits;
        let mut collected_fns = Vec::new();
        let mut collected_traits = Vec::new();

        // Scan all test bodies once.
        for test in &self.checked.tests {
            collect_block_refs(
                &test.body,
                &self.checked,
                &mut collected_fns,
                &mut collected_traits,
            );
        }
        for id in collected_fns.drain(..) {
            enqueue_fn(id, &mut queue);
        }
        pending_traits.append(&mut collected_traits);

        let mut std_count = 0usize;
        let mut builtin_count = 0usize;
        let mut total_ns: u128 = 0;

        loop {
            while let Some(trait_id) = pending_traits.pop() {
                if !seen_traits.insert(trait_id) {
                    continue;
                }
                if trait_id == b.try_clone_trait() {
                    pending_traits.push(b.infallible_try_clone());
                    pending_traits.push(b.clone_trait);
                } else if trait_id == b.order_trait {
                    pending_traits.push(b.partial_order_trait);
                    pending_traits.push(b.equal_trait);
                } else if trait_id == b.debug_trait {
                    pending_traits.push(b.structural_debug());
                    pending_traits.push(b.display_trait);
                } else if trait_id == b.hash_trait {
                    pending_traits.push(b.hasher_trait);
                    pending_traits.push(b.equal_trait);
                }
                for super_ref in &self.checked.traits[trait_id.0].supertraits {
                    pending_traits.push(super_ref.trait_id);
                }
                for &impl_id in self.checked.impls_for_trait(trait_id) {
                    for &(_, fn_id) in &self.checked.impls[impl_id.0].methods {
                        enqueue_fn(fn_id, &mut queue);
                    }
                }
                for method in &self.checked.traits[trait_id.0].methods {
                    if let Some(fn_id) = method.default_body {
                        enqueue_fn(fn_id, &mut queue);
                    }
                }
            }

            // Also scan any newly created closure functions appended to `functions`.
            while scanned_fn_end < self.checked.functions.len() {
                let id = FnId(scanned_fn_end);
                scanned_fn_end += 1;
                enqueue_fn(id, &mut queue);
            }

            let Some(id) = queue.pop_front() else {
                break;
            };

            if let Some(source) = self.deferred_builtin_bodies.remove(&id) {
                let t = if crate::util::timings_enabled() {
                    Some(std::time::Instant::now())
                } else {
                    None
                };
                self.check_deferred_builtin_body(id, &source);
                if let Some(t) = t {
                    total_ns += t.elapsed().as_nanos();
                }
                builtin_count += 1;
            } else if let Some(pending) = deferred_stdlib.remove(&id) {
                let t = if crate::util::timings_enabled() {
                    Some(std::time::Instant::now())
                } else {
                    None
                };
                self.check_pending_fn(pending, None)?;
                if let Some(t) = t {
                    total_ns += t.elapsed().as_nanos();
                }
                std_count += 1;
            }

            collect_block_refs(
                &self.checked.functions[id.0].body,
                &self.checked,
                &mut collected_fns,
                &mut collected_traits,
            );
            for fn_id in collected_fns.drain(..) {
                enqueue_fn(fn_id, &mut queue);
            }
            pending_traits.append(&mut collected_traits);
        }

        Ok((std_count, builtin_count, total_ns))
    }
}

fn collect_block_refs(
    block: &CheckedBlock,
    program: &CheckedProgram,
    fns: &mut Vec<FnId>,
    traits: &mut Vec<TraitId>,
) {
    for stmt in &block.statements {
        match stmt {
            CheckedStmt::Bind {
                value, otherwise, ..
            } => {
                collect_expr_refs(value, program, fns, traits);
                if let Some(otherwise) = otherwise {
                    collect_block_refs(otherwise, program, fns, traits);
                }
            }
            CheckedStmt::Assign { place, value, .. } => {
                collect_place_refs(place, program, fns, traits);
                collect_expr_refs(value, program, fns, traits);
            }
            CheckedStmt::Defer(_, expr)
            | CheckedStmt::Yield(expr)
            | CheckedStmt::YieldIfPresent(expr)
            | CheckedStmt::Expression(expr) => collect_expr_refs(expr, program, fns, traits),
        }
    }
    if let Some(tail) = &block.tail {
        collect_expr_refs(tail, program, fns, traits);
    }
}

fn collect_place_refs(
    place: &CheckedPlace,
    program: &CheckedProgram,
    fns: &mut Vec<FnId>,
    traits: &mut Vec<TraitId>,
) {
    for proj in &place.projections {
        if let Projection::Index(idx) = proj {
            collect_expr_refs(idx, program, fns, traits);
        }
    }
}

fn collect_cond_refs(
    cond: &CheckedCondition,
    program: &CheckedProgram,
    fns: &mut Vec<FnId>,
    traits: &mut Vec<TraitId>,
) {
    match cond {
        CheckedCondition::Value(e) | CheckedCondition::Let(_, e) => {
            collect_expr_refs(e, program, fns, traits)
        }
        CheckedCondition::Comptime(ComptimePredicate::Scalar(e)) => {
            collect_expr_refs(e, program, fns, traits)
        }
        CheckedCondition::Comptime(ComptimePredicate::Capability(_, tr)) => {
            traits.push(tr.trait_id);
        }
        CheckedCondition::Comptime(ComptimePredicate::Target(_)) => {}
    }
}

fn collect_type_fns(ty: &Type, program: &CheckedProgram, fns: &mut Vec<FnId>, depth: usize) {
    if depth > 16 {
        return;
    }
    match ty {
        Type::Closure(shape) => {
            fns.push(shape.function);
            for arg in &shape.type_args {
                collect_type_fns(arg, program, fns, depth + 1);
            }
            for (_, field_ty) in &shape.fields {
                collect_type_fns(field_ty, program, fns, depth + 1);
            }
            for (_, param_ty) in &shape.signature.params {
                collect_type_fns(param_ty, program, fns, depth + 1);
            }
            collect_type_fns(&shape.signature.result, program, fns, depth + 1);
        }
        Type::Opaque(id, args) => {
            if let Some(hidden) = &program.opaques[id.0].hidden {
                collect_type_fns(hidden, program, fns, depth + 1);
            }
            for arg in args {
                collect_type_fns(arg, program, fns, depth + 1);
            }
        }
        Type::Struct(_, args) | Type::Enum(_, args) => {
            for arg in args {
                collect_type_fns(arg, program, fns, depth + 1);
            }
        }
        Type::Tuple(items) => {
            for item in items {
                collect_type_fns(item, program, fns, depth + 1);
            }
        }
        Type::Option(inner)
        | Type::List(inner)
        | Type::Deque(inner)
        | Type::Span(inner)
        | Type::MutSpan(inner)
        | Type::Box(inner)
        | Type::Pool(_, inner)
        | Type::Table(_, inner)
        | Type::Array { elem: inner, .. } => collect_type_fns(inner, program, fns, depth + 1),
        Type::Result { ok, err }
        | Type::Map {
            key: ok,
            value: err,
            ..
        } => {
            collect_type_fns(ok, program, fns, depth + 1);
            collect_type_fns(err, program, fns, depth + 1);
        }
        Type::Callable(sig) => {
            for (_, param_ty) in &sig.params {
                collect_type_fns(param_ty, program, fns, depth + 1);
            }
            collect_type_fns(&sig.result, program, fns, depth + 1);
        }
        Type::AssocProj {
            base, trait_ref, ..
        } => {
            collect_type_fns(base, program, fns, depth + 1);
            for arg in &trait_ref.args {
                collect_type_fns(arg, program, fns, depth + 1);
            }
        }
        _ => {}
    }
}

fn collect_expr_refs(
    expr: &CheckedExpr,
    program: &CheckedProgram,
    fns: &mut Vec<FnId>,
    traits: &mut Vec<TraitId>,
) {
    let b = &program.builtins;
    collect_type_fns(&expr.ty, program, fns, 0);
    if matches!(
        expr.kind,
        CheckedExprKind::Propagate {
            failure: Some(Exit::Report),
            ..
        } | CheckedExprKind::Transfer {
            exit: Exit::Report,
            ..
        }
    ) {
        traits.extend([
            b.debug_trait,
            b.display_trait,
            b.text_sink_trait,
            b.write_trait,
        ]);
    }
    match &expr.kind {
        CheckedExprKind::Literal(_)
        | CheckedExprKind::Const(_)
        | CheckedExprKind::ConstParam(_)
        | CheckedExprKind::ConstValue(_) => {}
        CheckedExprKind::Place(place) => collect_place_refs(place, program, fns, traits),
        CheckedExprKind::Block(block) => collect_block_refs(block, program, fns, traits),
        CheckedExprKind::Scope { deadline, body, .. } => {
            if let Some(d) = deadline {
                collect_expr_refs(d, program, fns, traits);
            }
            collect_block_refs(body, program, fns, traits);
        }
        CheckedExprKind::Spawn {
            registrar,
            task,
            direct,
        } => {
            fns.push(*direct);
            collect_expr_refs(registrar, program, fns, traits);
            collect_expr_refs(task, program, fns, traits);
        }
        CheckedExprKind::Tuple(items) | CheckedExprKind::Array(items) => {
            for item in items {
                collect_expr_refs(item, program, fns, traits);
            }
        }
        CheckedExprKind::Repeat(val, _) => collect_expr_refs(val, program, fns, traits),
        CheckedExprKind::Record(_, fields) | CheckedExprKind::Variant(_, fields) => {
            for (_, val) in fields {
                collect_expr_refs(val, program, fns, traits);
            }
        }
        CheckedExprKind::Project(base, proj) => {
            collect_expr_refs(base, program, fns, traits);
            if let Projection::Index(idx) = proj {
                collect_expr_refs(idx, program, fns, traits);
            }
        }
        CheckedExprKind::Call(target, args) => {
            match target {
                CallTarget::Callable { callee, direct, .. } => {
                    collect_expr_refs(callee, program, fns, traits);
                    if let Some(id) = direct {
                        fns.push(*id);
                    }
                }
                CallTarget::Function(id, _) => fns.push(*id),
                CallTarget::TraitMethod { trait_id, .. }
                | CallTarget::DynMethod { trait_id, .. } => {
                    traits.push(*trait_id);
                }
                CallTarget::Erase(Erasure::Concrete(dyn_trait)) => {
                    traits.push(dyn_trait.primary.trait_id);
                }
                CallTarget::Erase(_) => {}
                CallTarget::Builtin(op) => collect_builtin_refs(op, b, fns, traits),
            }
            for arg in args {
                collect_expr_refs(&arg.value, program, fns, traits);
            }
        }
        CheckedExprKind::Closure(captures) => {
            for cap in captures {
                collect_expr_refs(&cap.value, program, fns, traits);
            }
        }
        CheckedExprKind::FunctionAddress(id, _) => fns.push(*id),
        CheckedExprKind::Unary(_, e) | CheckedExprKind::Propagate { value: e, .. } => {
            collect_expr_refs(e, program, fns, traits)
        }
        CheckedExprKind::Binary(op, lhs, rhs) => {
            match op {
                BinaryOp::Eq | BinaryOp::Ne => traits.push(b.equal_trait),
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                    traits.push(b.order_trait);
                    traits.push(b.partial_order_trait);
                }
                _ => {}
            }
            collect_expr_refs(lhs, program, fns, traits);
            collect_expr_refs(rhs, program, fns, traits);
        }
        CheckedExprKind::Coalesce(lhs, rhs) => {
            collect_expr_refs(lhs, program, fns, traits);
            collect_expr_refs(rhs, program, fns, traits);
        }
        CheckedExprKind::Range { start, end, .. } => {
            if let Some(s) = start {
                collect_expr_refs(s, program, fns, traits);
            }
            if let Some(e) = end {
                collect_expr_refs(e, program, fns, traits);
            }
        }
        CheckedExprKind::Catch(val, arm) => {
            collect_expr_refs(val, program, fns, traits);
            if let Some(g) = &arm.guard {
                collect_expr_refs(g, program, fns, traits);
            }
            collect_expr_refs(&arm.body, program, fns, traits);
        }
        CheckedExprKind::If(cond, then_block, else_expr) => {
            collect_cond_refs(cond, program, fns, traits);
            collect_block_refs(then_block, program, fns, traits);
            if let Some(e) = else_expr {
                collect_expr_refs(e, program, fns, traits);
            }
        }
        CheckedExprKind::WithProjection {
            accessor,
            args,
            body,
            otherwise,
            ..
        } => {
            fns.push(*accessor);
            for arg in args {
                collect_expr_refs(&arg.value, program, fns, traits);
            }
            collect_block_refs(body, program, fns, traits);
            if let Some(e) = otherwise {
                collect_expr_refs(e, program, fns, traits);
            }
        }
        CheckedExprKind::Match(scrutinee, arms) => {
            collect_expr_refs(scrutinee, program, fns, traits);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_expr_refs(g, program, fns, traits);
                }
                collect_expr_refs(&arm.body, program, fns, traits);
            }
        }
        CheckedExprKind::Loop(_, head, body) => {
            match head.as_ref() {
                CheckedLoopHead::Loop => {}
                CheckedLoopHead::While(cond) | CheckedLoopHead::Cursor(cond) => {
                    collect_cond_refs(cond, program, fns, traits)
                }
                CheckedLoopHead::For(_, iter) => {
                    collect_expr_refs(iter, program, fns, traits);
                }
                CheckedLoopHead::ComptimeFor(_, iter) => {
                    collect_expr_refs(iter, program, fns, traits);
                }
                CheckedLoopHead::Expanded(blocks) => {
                    for blk in blocks {
                        collect_block_refs(blk, program, fns, traits);
                    }
                }
            }
            collect_block_refs(body, program, fns, traits);
        }
        CheckedExprKind::Transfer { value, .. } => {
            if let Some(v) = value {
                collect_expr_refs(v, program, fns, traits);
            }
        }
    }
}

fn collect_builtin_refs(
    op: &BuiltinOp,
    b: &Builtins,
    fns: &mut Vec<FnId>,
    traits: &mut Vec<TraitId>,
) {
    match op {
        BuiltinOp::GpuSubmit(id, _) => fns.push(*id),
        BuiltinOp::Print { write, renders, .. } => {
            if let Some(id) = write {
                fns.push(*id);
            }
            fns.extend(renders.iter().copied());
            traits.push(b.display_trait);
            traits.push(b.debug_trait);
            traits.push(b.text_sink_trait);
            traits.push(b.write_trait);
        }
        BuiltinOp::DisplayScalar(id) => {
            if let Some(id) = id {
                fns.push(*id);
            }
            traits.push(b.display_trait);
        }
        BuiltinOp::WriteSink(id) => {
            if let Some(id) = id {
                fns.push(*id);
            }
            traits.push(b.write_trait);
            traits.push(b.text_sink_trait);
        }
        BuiltinOp::HashTableEqual(pair) => {
            if let Some((f1, f2)) = pair {
                fns.push(*f1);
                if let Some(f2) = f2 {
                    fns.push(*f2);
                }
            }
            traits.push(b.equal_trait);
        }
        BuiltinOp::HashTraverse { visit, .. }
        | BuiltinOp::SimdChunksVisit { visit, .. }
        | BuiltinOp::Traverse { visit, .. } => {
            if let Some(id) = visit {
                fns.push(*id);
            }
        }
        BuiltinOp::SequenceReorder(ReorderOp::Sort(_, id) | ReorderOp::SortBy(_, id)) => {
            if let Some(id) = id {
                fns.push(*id);
            }
            traits.push(b.order_trait);
        }
        BuiltinOp::Set(_, dispatch) | BuiltinOp::Map(_, dispatch) => {
            if let Some(d) = dispatch {
                fns.push(d.hash);
                fns.push(d.equal);
            }
            traits.push(b.hash_trait);
            traits.push(b.equal_trait);
        }
        BuiltinOp::Hash(plan) => match plan {
            HashPlan::Box(id) | HashPlan::Leaf(id) | HashPlan::Array(id) => fns.push(*id),
            HashPlan::Fields(ids) => fns.extend(ids.iter().copied()),
            HashPlan::Sum {
                tag_writer,
                variants,
            } => {
                fns.push(*tag_writer);
                for v in variants {
                    fns.extend(v.iter().copied());
                }
            }
        },
        _ => {}
    }
}

#[cfg(test)]
mod deferred_tests {
    use super::*;

    #[test]
    fn all_builtin_bodies_check() {
        let context = BuiltinContext::default();
        for target in [Target::host(), Target::AARCH64_NONE] {
            let mut checker = context.prepare(target);
            let all = std::mem::take(&mut checker.deferred_builtin_bodies);
            assert!(!all.is_empty());
            for (id, source) in all {
                checker.check_deferred_builtin_body(id, &source);
            }
        }
    }
}
