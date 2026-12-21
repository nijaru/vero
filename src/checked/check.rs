use super::types::types_overlap;
use super::*;
use crate::diag::{DiagClass, Diagnostic, Result};
use crate::hir::{Binding, DeclId, Program};
use crate::pkg::PackageGraph;
use crate::syntax::ast;
use ast::{DeclKind, ExprKind, TypeArgument, TypeKind};
use std::collections::{BTreeMap, BTreeSet};

mod arena;
#[path = "body.rs"]
mod body;
mod builtins;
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

// Mixed modules expose native names to the loader without allocating checker IDs.
type Intrinsic = (&'static str, fn(Builtins) -> Declaration);
const MIXED_MODULES: &[(&str, &[Intrinsic])] = &[("io", io::MEMBERS), ("ops", lookup::OPS)];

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
#[path = "search.rs"]
mod search;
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

type FnSignature = (Vec<CheckedParam>, Type, Option<Type>, Vec<DependencySource>);

pub type StandardLibrary = BTreeMap<&'static str, BTreeMap<String, Declaration>>;

/// Intrinsic names for tools, including when a user's program doesn't check.
/// Declaration IDs belong to this isolated registry, not to the user's package.
pub fn standard_library() -> &'static StandardLibrary {
    static LIBRARY: std::sync::LazyLock<StandardLibrary> =
        std::sync::LazyLock::new(|| BuiltinContext::default().prepare().standard);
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
    fn prepare(&self) -> Checker<'_> {
        let mut checker = Checker {
            hir: &self.empty,
            checked: CheckedProgram::default(),
            reporting_entry: None,
            visit_exits: BTreeMap::new(),
            resume_sites: BTreeSet::new(),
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
            pending_maps: Vec::new(),
            pending_callbacks: BTreeMap::new(),
            pending_dyn: Vec::new(),
            pending_tables: Vec::new(),
            compute_callbacks: Vec::new(),
            pending_c_signatures: Some(Vec::new()),
            references: Default::default(),
            import_site: &self.site,
            standard: BTreeMap::new(),
        };
        checker.register_builtins();
        checker.register_io();
        checker.register_text();
        checker.register_presentation();
        checker.register_io_outputs();
        checker.register_net();
        checker.register_hosted();
        checker.register_set_and_map_traversals();
        checker.register_namespaces();
        checker
    }

    pub(crate) fn session(&self) -> CheckSession<'_> {
        CheckSession {
            context: self,
            seed: Default::default(),
        }
    }
}

// A long-lived client pays registration once. Clone the whole pre-package
// state so IDs, obligations and checked bodies always move together.
pub(crate) struct CheckSession<'a> {
    context: &'a BuiltinContext,
    seed: std::cell::OnceCell<Checker<'a>>,
}

impl CheckSession<'_> {
    pub(crate) fn check(&self, hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
        let seed = self.seed.get_or_init(|| self.context.prepare());
        check_with(seed.clone(), hir, graph)
    }
}

pub fn check_package(hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
    // A one-shot check can consume its initial state without cloning it.
    check_with(BuiltinContext::default().prepare(), hir, graph)
}

fn check_with(seed: Checker<'_>, hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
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

    // Pass 2b: Resolve trait supertraits, associated types, and method signatures.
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

    // Check for cyclic supertraits.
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
                    .enumerate()
                    .map(|(ordinal, variant)| {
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
                        if let Some(attribute) = variant.from {
                            if !matches!(&payload, VariantPayload::Tuple(types) if types.len() == 1)
                            {
                                return Err(invalid(
                                    variant.span,
                                    "@from requires a single-payload tuple variant",
                                ));
                            }
                            checker
                                .checked
                                .source_index
                                .from_variants
                                .insert((index, ordinal), variant.span);
                            checker.note_from_variant(attribute, index, ordinal);
                        }
                        Ok(CheckedVariant {
                            name: variant.name.clone(),
                            from: variant.from.is_some(),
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

    // Pass 3: Validate nominal layouts & views, evaluate constants.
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

    // Now resolve trait method signatures (with all traits' supertraits and assoc types populated).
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
                    let portable = f.flavor == ast::FunctionFlavor::Portable;
                    if !matches!(
                        f.flavor,
                        ast::FunctionFlavor::Normal | ast::FunctionFlavor::Portable
                    ) {
                        return Err(unsupported(member.span, "trait method flavor"));
                    }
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
                    let (params, ret, err, from) = checker.resolve_fn_signature(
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
                    let default_body = if f.body.is_some() {
                        let fn_id = checker.reserve_function(member, None, None, base_len);
                        if portable {
                            checker.checked.portable_functions.insert(fn_id);
                        }
                        let checked = &mut checker.checked.functions[fn_id.0];
                        checked.generics = method_env.generics.clone();
                        checked.params = params.clone();
                        checked.return_ty = ret.clone();
                        checked.result_header_err = err.clone();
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
                            name: f.name.clone(),
                            portable,
                            generics: method_own,
                            params,
                            return_ty: ret,
                            result_header_err: err,
                            from_sources: from,
                            default_body: default_body.map(MethodDefault::Function),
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
        let impl_generics = env.generics;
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
            if !matches!(member.kind, DeclKind::Function(_)) {
                return Err(unsupported(member.span, "inherent impl member"));
            }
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
                impl_generics: impl_generics.clone(),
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
                        ast::FunctionFlavor::Normal | ast::FunctionFlavor::Portable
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
                    if matches!(
                        checker.checked.traits[trait_id.0].methods[method_idx].default_body,
                        Some(MethodDefault::EachAdapter)
                    ) {
                        return Err(invalid(
                            member.span,
                            "traversal adapters cannot be overridden",
                        ));
                    }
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
        checker.checked.impls.push(CheckedImpl {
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
    for (&id, &entry) in &declarations {
        if let (DeclKind::Enum { variants, .. }, Declaration::Enum(index)) =
            (&hir.declaration(id).kind, entry)
        {
            checker.validate_from_variants(index, variants)?;
        }
    }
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
    for (key, value, generics, span) in std::mem::take(&mut checker.pending_maps) {
        checker.check_map_arguments(&key, &value, &generics, span)?;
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
    for (path, module) in &hir.modules {
        let package = graph.package(&module.package);
        let mut exports = Vec::new();
        let mut module_exports = Vec::new();
        for (name, binding) in checker.public_bindings(path)? {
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
        checker.checked.modules.push(CheckedModule {
            path: path.clone(),
            package_id: package.id.clone(),
            module_id: package.module_identity(path),
            files: module.files.clone(),
            exports,
            module_exports,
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

    // Pass 6: Check every function, impl method, default trait method, and test body ONCE!
    ffi::validate_symbols(&checker.checked)?;
    // A default's body can call functions declared later in the module.
    // Check even defaults that no call site uses.
    while let Some(&key) = checker.pending_callbacks.keys().next() {
        checker.prepare_callback_default(key)?;
    }
    checker.check_search_defaults()?;
    for pending in functions {
        if checker.const_sources.contains_key(&pending.id) {
            checker.prepare_const_fn(pending.id)?;
            continue;
        }
        let DeclKind::Function(f) = &pending.decl.kind else {
            unreachable!()
        };
        let Some(source) = &f.body else { continue };
        let signature = &checker.checked.functions[pending.id.0];
        let generics = signature.generics.clone();
        let mut params = signature.params.clone();
        for param in &mut params {
            if let Some(ParameterBinder::Owned { opaque, .. }) =
                checker.checked.parameter_binder(param.span)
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
                checker.checked.impls[impl_id.0].assoc_bindings.clone(),
            )
        });
        let (locals, body) = body::check(
            &mut checker,
            generics,
            pending.self_ty,
            impl_trait_info,
            &params,
            &from,
            ret,
            err,
            accessor,
            Some(pending.id),
            source,
        )?;
        let checked = &checker.checked.functions[pending.id.0];
        if let Type::Opaque(id, _) = &checked.return_ty
            && let Some((index, _)) = checker.checked.pack(&params)
            && let Some(ParameterBinder::Pack { witness_end, .. }) =
                checker.checked.parameter_binder(params[index].span)
            && let Some(hidden) = &checker.checked.opaques[id.0].hidden
            && (checked.generics.params.len()..witness_end).any(|slot| hidden.contains_param(slot))
        {
            return Err(invalid(
                checked.span,
                "an opaque result cannot depend on a pack visit's element type",
            ));
        }
        if checked.boundary == FunctionBoundary::Safe {
            checker.checked.source_index.runtime_bodies.push(body.span);
        }
        checker.checked.functions[pending.id.0].locals = locals;
        checker.checked.functions[pending.id.0].body = body;
    }

    check_accessor_cycles(&checker.accessor_calls)?;
    checker.check_opaque_cycles()?;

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
            None,
            f.body.as_ref().unwrap(),
        )?;
        checker.checked.functions[default.id.0].locals = locals;
        checker.checked.functions[default.id.0].body = body;
        let _ = (default.trait_id, default.method_index);
    }

    for id in tests {
        let decl = hir.declaration(id);
        let DeclKind::Test { name, result, body } = &decl.kind else {
            unreachable!()
        };
        let mut env = TypeEnv::default();
        let (ret, err) = checker.result_in(result.as_ref(), &mut env)?;
        checker.require_debug(err.as_ref(), decl.span)?;
        let (locals, body) = body::check(
            &mut checker,
            GenericParams::default(),
            None,
            None,
            &[],
            &[],
            ret,
            err.clone(),
            None,
            None,
            body,
        )?;
        let module = &hir.files[&id.file].module;
        checker.checked.tests.push(CheckedTest {
            name: name.clone(),
            id_json: graph
                .package(&hir.modules[module].package)
                .test_id(module, name),
            err_ty: err,
            locals,
            body,
            span: decl.span,
        });
    }
    gpu_graph::check(&mut checker.checked)?;
    gpu_proof::check(&mut checker.checked)?;
    restrictions::check_portable(&checker.checked, &checker.compute_callbacks)?;
    restrictions::check_actions(&checker.checked)?;
    compute::check_wrapping_reducers(&checker.checked, &checker.compute_callbacks)?;
    let stream_calls = time::check_effects(&mut checker.checked, &checker.resume_sites)?;
    let checks_cleanup = super::stop::check(&checker.checked, &stream_calls, &checker.visit_exits)?;
    checker.checked.body_sensitive_checks = checks_cleanup
        || !checker.checked.action_bounds.is_empty()
        || !checker.compute_callbacks.is_empty()
        || !checker.checked.gpu.kernels.is_empty();
    for (span, name, binding) in &hir.import_references {
        checker.note_binding(*span, name, binding);
    }
    checker.checked.source_index.declarations = checker.declarations.values().copied().collect();
    checker.checked.source_index.references = checker.references.into_inner();
    checker.checked.library_roots = native_library_roots(&checker.checked, &selected);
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

fn empty_block(span: Span) -> CheckedBlock {
    CheckedBlock {
        span,
        statements: Vec::new(),
        tail: None,
        ty: Type::Void,
        cleanup: Vec::new(),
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
        predicates: Vec::new(),
    })
}
#[derive(Clone)]
pub(super) struct Checker<'a> {
    pub(super) hir: &'a Program,
    pub(super) checked: CheckedProgram,
    pub(super) reporting_entry: Option<FnId>,
    pub(super) visit_exits: BTreeMap<FnId, BTreeSet<LocalId>>,
    pub(super) resume_sites: BTreeSet<ExprId>,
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
    pending_maps: Vec<(Type, Type, GenericParams, Span)>,
    pending_callbacks: BTreeMap<(FnId, usize), (ast::Expr, TypeEnv)>,
    pending_dyn: Vec<(DynTrait, GenericParams, Span)>,
    pending_tables: Vec<(Type, GenericParams, Span)>,
    compute_callbacks: Vec<compute::Callback>,
    standard: StandardLibrary,
    references: std::cell::RefCell<Vec<inspect::SourceReference>>,
    // Receiver lookup takes a file ID; the body scope stack supplies the
    // innermost active import, even while branch inference suspends a scope.
    import_site: &'a std::cell::Cell<Option<Span>>,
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
            && !ffi::widens_safety(&expected_n, &actual_n)
        {
            let mut error = invalid(
                span,
                format!(
                    "expected {}, found {}",
                    expected_n.display_in(program, generics),
                    actual_n.display_in(program, generics)
                ),
            );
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
