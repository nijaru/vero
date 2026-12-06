use super::types::{collect_bound_traits, types_overlap};
use super::*;
use crate::diag::{DiagClass, Diagnostic, Result};
use crate::hir::{Binding, DeclId, Program};
use crate::pkg::PackageGraph;
use crate::syntax::{ast, lexer::Literal};
use ast::{DeclKind, ExprKind, TypeArgument, TypeKind};
use std::collections::{BTreeMap, BTreeSet};

#[path = "body.rs"]
mod body;
pub use body::erasure::DynTrait;
#[path = "search.rs"]
mod search;

#[derive(Clone, Default)]
pub(super) struct TypeEnv {
    pub generics: GenericParams,
    pub self_ty: Option<Type>,
    pub impl_trait: Option<(TraitId, Vec<(String, Type)>)>,
    pub allow_some: bool,
}

impl TypeEnv {
    pub(super) fn from_generics(generics: GenericParams, self_ty: Option<Type>) -> Self {
        Self {
            generics,
            self_ty,
            impl_trait: None,
            allow_some: false,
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

type FnSignature = (Vec<CheckedParam>, Type, Option<Type>, Vec<usize>);

pub fn check_package(hir: &Program, graph: &PackageGraph) -> Result<CheckedProgram> {
    let mut checker = Checker {
        hir,
        checked: CheckedProgram::default(),
        declarations: BTreeMap::new(),
        pending_consts: BTreeMap::new(),
        active_consts: BTreeSet::new(),
        constants: BTreeMap::new(),
        next_expr: 0,
        accessor_calls: BTreeMap::new(),
        validate_bounds: false,
        pending_maps: Vec::new(),
        pending_dyn: Vec::new(),
        pending_tables: Vec::new(),
        pending_c_signatures: Some(Vec::new()),
    };
    checker.register_builtins();
    checker.register_io();
    checker.register_text();
    checker.register_presentation();
    checker.register_set_and_map_traversals();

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
                DeclKind::Struct { view, generics, .. } => {
                    let generic_params = reserve_generic_names(generics, span)?;
                    validate_derive_names(decl)?;
                    let index = StructId(checker.checked.structs.len());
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
                DeclKind::Enum { generics, .. } => {
                    let generic_params = reserve_generic_names(generics, span)?;
                    validate_derive_names(decl)?;
                    let index = EnumId(checker.checked.enums.len());
                    checker.checked.enums.push(CheckedEnum {
                        name,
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
                    let index = ConstId(checker.pending_consts.len());
                    checker.pending_consts.insert(id, index);
                    Declaration::Const(index)
                }
                DeclKind::Function(_) => {
                    let index = checker.reserve_function(decl, None, None, 0);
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
                _ => return Err(unsupported(span, "declaration")),
            };
            checker.declarations.insert(id, entry);
        }
    }

    let declarations = checker.declarations.clone();
    for (&id, &entry) in &declarations {
        let decl = hir.declaration(id);
        if let (DeclKind::Trait { generics, .. }, Declaration::Trait(index)) = (&decl.kind, entry) {
            let params = checker.checked.traits[index.0].generics.clone();
            let mut env = TypeEnv::from_generics(GenericParams::default(), None);
            let mut defaults = Vec::new();
            for (g, param) in generics.iter().zip(params.params) {
                defaults.push(match &g.default {
                    Some(TypeArgument::Type(ty)) => Some(checker.ty_in(ty, &mut env)?),
                    Some(_) => return Err(invalid(decl.span, "expected a type default for trait")),
                    None if defaults.iter().any(Option::is_some) => {
                        return Err(invalid(decl.span, "trait defaults must be trailing"));
                    }
                    None => None,
                });
                env.generics.params.push(param);
            }
            checker.checked.traits[index.0].defaults = defaults;
        }
    }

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
                let mut env =
                    TypeEnv::from_generics(reserve_trait_names(generics, decl.span)?, None);
                for (i, param) in generics.iter().enumerate() {
                    for bound in &param.bounds {
                        let bound = checker.resolve_trait_ref(bound, &mut env)?;
                        env.generics.params[i].bounds.push(bound);
                    }
                }
                checker.checked.traits[index.0].generics = env.generics;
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
                    if matches!(f.flavor, ast::FunctionFlavor::Accessor) {
                        return Err(invalid(
                            member.span,
                            "accessors cannot be declared as trait methods",
                        ));
                    }
                    if !matches!(f.flavor, ast::FunctionFlavor::Normal) {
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
                    let (params, ret, err, from) = checker.resolve_fn_signature(
                        f,
                        member.span,
                        &mut method_env,
                        Some(Type::Param(0)),
                        None,
                        false,
                    )?;
                    let method_index = checker.checked.traits[trait_id.0].methods.len();
                    let default_body = if f.body.is_some() {
                        let fn_id = checker.reserve_function(member, None, None, base_len);
                        let checked = &mut checker.checked.functions[fn_id.0];
                        checked.generics = method_env.generics.clone();
                        checked.params = params.clone();
                        checked.return_ty = ret.clone();
                        checked.result_header_err = err.clone();
                        checked.from_params = from.clone();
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
                            generics: method_own,
                            params,
                            return_ty: ret,
                            result_header_err: err,
                            from_params: from,
                            default_body,
                            span: member.span,
                        });
                }
                _ => return Err(unsupported(member.span, "trait member")),
            }
        }
    }

    // Pass 2c: Resolve struct fields and enum variants (within their own generic scopes).
    for (&id, &entry) in &declarations {
        match (&hir.declaration(id).kind, entry) {
            (
                DeclKind::Struct {
                    fields, regions, ..
                },
                Declaration::Struct(index),
            ) => {
                let mut env =
                    TypeEnv::from_generics(checker.checked.structs[index.0].generics.clone(), None);
                let fields = checker.fields_in(fields, &mut env)?;
                let item = &mut checker.checked.structs[index.0];
                item.regions = regions::declarations(regions, &fields)?;
                item.fields = fields;
            }
            (DeclKind::Enum { variants, .. }, Declaration::Enum(index)) => {
                let mut env =
                    TypeEnv::from_generics(checker.checked.enums[index.0].generics.clone(), None);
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
                        })
                    })
                    .collect::<Result<_>>()?;
            }
            _ => {}
        }
    }

    // Pass 3: Validate nominal layouts & views, evaluate constants.
    checker.validate_nominal_layouts()?;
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
        let ty = checker.ty_in(target, &mut env)?;
        let owner = match &ty {
            Type::Struct(id, _) => checker.checked.structs[id.0].span,
            Type::Enum(id, _) if !checker.checked.enums[id.0].is_builtin => {
                checker.checked.enums[id.0].span
            }
            _ => return Err(invalid(span, "inherent impl requires a local nominal type")),
        };
        if checker.module(owner.file) != checker.module(span.file) {
            return Err(invalid(
                span,
                "inherent impl must be in the type's declaring module",
            ));
        }
        // Check all impl generic params are determined by target_ty.
        for (i, gp) in impl_generics.params.iter().enumerate() {
            if !ty.contains_param(i) {
                return Err(invalid(
                    span,
                    format!("unconstrained impl type parameter {}", gp.name),
                ));
            }
        }
        for member in members {
            if !matches!(member.kind, DeclKind::Function(_)) {
                return Err(unsupported(member.span, "inherent impl member"));
            }
            let member_name = member.name().unwrap();
            let overlaps = checker.checked.functions.iter().any(|method| {
                if method.name != member_name {
                    return false;
                }
                let Some(existing_target) = &method.inherent_on else {
                    return false;
                };
                types_overlap(
                    std::slice::from_ref(&ty),
                    impl_generics.params.len(),
                    std::slice::from_ref(existing_target),
                    method.impl_generic_count,
                )
            });
            if overlaps {
                return Err(invalid(member.span, "duplicate inherent method"));
            }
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
    for (generics, trait_ty, target, predicates, members, span) in raw_trait_impls {
        let impl_generics = checker.resolve_generics(generics, predicates, None, span)?;
        let mut env = TypeEnv::from_generics(impl_generics.clone(), None);
        let trait_ref = checker.resolve_trait_ref(trait_ty, &mut env)?;
        let target_ty = checker.ty_in(target, &mut env)?;
        let trait_id = trait_ref.trait_id;
        let b = checker.checked.builtins;
        if [b.send_trait, b.share_trait].contains(&trait_id) {
            return Err(invalid(
                span,
                "Send and Share are structural markers and cannot be implemented explicitly",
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
            _ => false,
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
                || (trait_id == b.order_trait && s.is_order)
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
                || (trait_id == b.order_trait && e.is_order)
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
            if old_trait != trait_id {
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

        // Resolve associated type bindings.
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
                checker.check_io_error_binding(
                    trait_id,
                    name,
                    &bound_ty,
                    &assoc_env,
                    member.span,
                )?;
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
        let impl_id = ImplId(checker.checked.impls.len());
        let mut seen_methods = BTreeSet::new();
        let mut impl_methods = Vec::new();
        for member in members {
            match &member.kind {
                DeclKind::Type { .. } => {}
                DeclKind::Function(f) => {
                    if !matches!(f.flavor, ast::FunctionFlavor::Normal) {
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
    checker.validate_derives()?;
    checker.validate_explicit_copy()?;
    checker.validate_impl_supertraits_and_assocs()?;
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
        checker.header(pending)?;
    }

    for (path, module) in &hir.modules {
        let package = &graph.packages[&module.package];
        checker.checked.modules.push(CheckedModule {
            path: path.clone(),
            package_id: package.id.clone(),
            module_id: package.module_identity(path),
            files: module.files.clone(),
            exports: checker.exports(path)?,
        });
        if graph.selected.contains(path)
            && (package.name.is_none() || package.entry.as_ref() == Some(path))
            && let Some(&Declaration::Function(id)) = module
                .declarations
                .get("main")
                .and_then(|id| declarations.get(id))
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
        }
    }

    // Pass 6: Check every function, impl method, default trait method, and test body ONCE!
    ffi::validate_symbols(&checker.checked)?;
    checker.check_search_defaults()?;
    for pending in functions {
        let DeclKind::Function(f) = &pending.decl.kind else {
            unreachable!()
        };
        let Some(source) = &f.body else { continue };
        let signature = &checker.checked.functions[pending.id.0];
        let in_unsafe = signature.boundary == FunctionBoundary::Unsafe;
        let generics = signature.generics.clone();
        let params = signature.params.clone();
        let from = signature.from_params.clone();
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
            in_unsafe,
            source,
        )?;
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
        let from = signature.from_params.clone();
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
            false,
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
            false,
            body,
        )?;
        let module = &hir.files[&id.file].module;
        checker.checked.tests.push(CheckedTest {
            name: name.clone(),
            id_json: graph.packages[&hir.modules[module].package].test_id(module, name),
            err_ty: err,
            locals,
            body,
            span: decl.span,
        });
    }
    time::check_suspension(&mut checker.checked)?;
    super::stop::check(&checker.checked)?;
    Ok(checker.checked)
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
    Diagnostic::invalid("V1010", message).at(span)
}

fn unsupported(span: Span, feature: &str) -> Diagnostic {
    Diagnostic::new(
        "V0501",
        DiagClass::Unsupported,
        format!("{feature} is outside the Slice 2 checker"),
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
                if !matches!(
                    marker.as_str(),
                    "Copy" | "Clone" | "Equal" | "Hash" | "Order" | "Debug"
                ) {
                    return Err(unsupported(decl.span, &format!("@derive({marker})")));
                }
            }
        }
    }
    Ok(())
}

fn reserve_generic_names(generics: &[ast::Generic], span: Span) -> Result<GenericParams> {
    if generics.iter().any(|g| g.default.is_some()) {
        return Err(unsupported(span, "generic defaults outside traits"));
    }
    reserve_trait_names(generics, span)
}

fn reserve_trait_names(generics: &[ast::Generic], span: Span) -> Result<GenericParams> {
    let mut seen = BTreeSet::new();
    let mut params = Vec::with_capacity(generics.len());
    for g in generics {
        if g.constant || g.pack {
            return Err(unsupported(span, "const generics or variadic packs"));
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
        });
    }
    Ok(GenericParams {
        params,
        predicates: Vec::new(),
    })
}
pub(super) struct Checker<'a> {
    pub(super) hir: &'a Program,
    pub(super) checked: CheckedProgram,
    pub(super) declarations: BTreeMap<DeclId, Declaration>,
    pending_consts: BTreeMap<DeclId, ConstId>,
    active_consts: BTreeSet<DeclId>,
    constants: BTreeMap<DeclId, (Type, Constant)>,
    pub(super) next_expr: usize,
    pub(super) accessor_calls: BTreeMap<FnId, Vec<(FnId, Span)>>,
    validate_bounds: bool,
    pending_c_signatures: Option<Vec<(CallableSignature, Span)>>,
    pending_maps: Vec<(Type, Type, GenericParams, Span)>,
    pending_dyn: Vec<(DynTrait, GenericParams, Span)>,
    pending_tables: Vec<(Type, GenericParams, Span)>,
}
mod arena;
mod container;
mod ffi;
mod io;
mod list;
mod map;
mod pool;
mod set;
mod sync;
mod sync_chan;
mod table;
mod text;
mod time;
impl Checker<'_> {
    fn register_builtins(&mut self) {
        let span = builtin_span();
        let unit_variant = |name: &str| CheckedVariant {
            name: name.into(),
            payload: VariantPayload::Unit,
        };

        // Built-in enums: Control, Ordering, IoError
        let control_enum = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            name: "Control".into(),
            is_pub: true,
            is_builtin: true,
            is_hash: false,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_order: true,
            is_debug: true,
            generics: GenericParams::default(),
            variants: vec![unit_variant("More"), unit_variant("Stop")],
            span,
        });

        let ordering_enum = EnumId(self.checked.enums.len());
        self.checked.enums.push(CheckedEnum {
            name: "Ordering".into(),
            is_pub: true,
            is_builtin: true,
            is_hash: false,
            is_copy: true,
            is_clone: true,
            is_equal: true,
            is_order: true,
            is_debug: true,
            generics: GenericParams::default(),
            variants: vec![
                unit_variant("Less"),
                unit_variant("Equal"),
                unit_variant("Greater"),
            ],
            span,
        });

        let io_error_enum = self.register_io_error();

        // Built-in traits: Copy, Clone, Equal, Order, Debug, Drop, Write, ProgressWrite
        let copy_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Copy".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: Vec::new(),
            span,
        });

        let clone_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Clone".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: vec![CheckedTraitMethod {
                name: "clone".into(),
                generics: GenericParams::default(),
                params: vec![CheckedParam {
                    local: LocalId(0),
                    name: "self".into(),
                    intent: ParamIntent::Read,
                    regions: Vec::new(),
                    ty: Type::Param(0),
                    span,
                }],
                return_ty: Type::Param(0),
                result_header_err: None,
                from_params: vec![0],
                default_body: None,
                span,
            }],
            span,
        });

        let equal_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Equal".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: vec![CheckedTraitMethod {
                name: "eq".into(),
                generics: GenericParams::default(),
                params: vec![
                    CheckedParam {
                        local: LocalId(0),
                        name: "self".into(),
                        intent: ParamIntent::Read,
                        regions: Vec::new(),
                        ty: Type::Param(0),
                        span,
                    },
                    CheckedParam {
                        local: LocalId(1),
                        name: "other".into(),
                        intent: ParamIntent::Read,
                        regions: Vec::new(),
                        ty: Type::Param(0),
                        span,
                    },
                ],
                return_ty: Type::Bool,
                result_header_err: None,
                from_params: Vec::new(),
                default_body: None,
                span,
            }],
            span,
        });

        let order_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Order".into(),
            is_pub: true,
            is_builtin: true,
            generics: GenericParams::default(),
            defaults: Vec::new(),
            supertraits: vec![TraitRef {
                trait_id: equal_trait,
                args: Vec::new(),
            }],
            assoc_types: Vec::new(),
            methods: vec![CheckedTraitMethod {
                name: "cmp".into(),
                generics: GenericParams::default(),
                params: vec![
                    CheckedParam {
                        local: LocalId(0),
                        name: "self".into(),
                        intent: ParamIntent::Read,
                        regions: Vec::new(),
                        ty: Type::Param(0),
                        span,
                    },
                    CheckedParam {
                        local: LocalId(1),
                        name: "other".into(),
                        intent: ParamIntent::Read,
                        regions: Vec::new(),
                        ty: Type::Param(0),
                        span,
                    },
                ],
                return_ty: Type::Enum(ordering_enum, Vec::new()),
                result_header_err: None,
                from_params: Vec::new(),
                default_body: None,
                span,
            }],
            span,
        });

        let debug_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Debug".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: Vec::new(),
            span,
        });

        let drop_trait = TraitId(self.checked.traits.len());
        self.checked.traits.push(CheckedTrait {
            name: "Drop".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: Vec::new(),
            methods: vec![CheckedTraitMethod {
                name: "drop".into(),
                generics: GenericParams::default(),
                params: vec![CheckedParam {
                    local: LocalId(0),
                    name: "self".into(),
                    intent: ParamIntent::Mut,
                    regions: Vec::new(),
                    ty: Type::Param(0),
                    span,
                }],
                return_ty: Type::Void,
                result_header_err: None,
                from_params: Vec::new(),
                default_body: None,
                span,
            }],
            span,
        });

        let write_trait = TraitId(self.checked.traits.len());
        let write_err = Type::AssocProj {
            base: Box::new(Type::Param(0)),
            trait_ref: TraitRef {
                trait_id: write_trait,
                args: Vec::new(),
            },
            assoc: "Error".into(),
        };
        self.checked.traits.push(CheckedTrait {
            name: "Write".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: vec![CheckedAssocType {
                name: "Error".into(),
                bounds: Vec::new(),
                span,
            }],
            methods: vec![CheckedTraitMethod {
                name: "write_all".into(),
                generics: GenericParams::default(),
                params: vec![
                    CheckedParam {
                        local: LocalId(0),
                        name: "self".into(),
                        intent: ParamIntent::Mut,
                        regions: Vec::new(),
                        ty: Type::Param(0),
                        span,
                    },
                    CheckedParam {
                        local: LocalId(1),
                        name: "input".into(),
                        intent: ParamIntent::Read,
                        regions: Vec::new(),
                        ty: Type::Span(Box::new(Type::U8)),
                        span,
                    },
                ],
                return_ty: Type::Void,
                result_header_err: Some(write_err),
                from_params: Vec::new(),
                default_body: None,
                span,
            }],
            span,
        });

        let progress_write_trait = TraitId(self.checked.traits.len());
        let pw_err = Type::AssocProj {
            base: Box::new(Type::Param(0)),
            trait_ref: TraitRef {
                trait_id: progress_write_trait,
                args: Vec::new(),
            },
            assoc: "Error".into(),
        };
        let pw_default_fn = self.build_write_progress_default(progress_write_trait, &pw_err, span);
        self.checked.traits.push(CheckedTrait {
            name: "ProgressWrite".into(),
            is_pub: true,
            is_builtin: true,
            defaults: Vec::new(),
            generics: GenericParams::default(),
            supertraits: Vec::new(),
            assoc_types: vec![CheckedAssocType {
                name: "Error".into(),
                bounds: Vec::new(),
                span,
            }],
            methods: vec![
                CheckedTraitMethod {
                    name: "write_some".into(),
                    generics: GenericParams::default(),
                    params: vec![
                        CheckedParam {
                            local: LocalId(0),
                            name: "self".into(),
                            intent: ParamIntent::Mut,
                            regions: Vec::new(),
                            ty: Type::Param(0),
                            span,
                        },
                        CheckedParam {
                            local: LocalId(1),
                            name: "input".into(),
                            intent: ParamIntent::Read,
                            regions: Vec::new(),
                            ty: Type::Span(Box::new(Type::U8)),
                            span,
                        },
                    ],
                    return_ty: Type::Tuple(vec![
                        Type::Int,
                        Type::result(Type::Void, pw_err.clone()),
                    ]),
                    result_header_err: None,
                    from_params: Vec::new(),
                    default_body: None,
                    span,
                },
                CheckedTraitMethod {
                    name: "write_progress".into(),
                    generics: GenericParams::default(),
                    params: vec![
                        CheckedParam {
                            local: LocalId(0),
                            name: "self".into(),
                            intent: ParamIntent::Mut,
                            regions: Vec::new(),
                            ty: Type::Param(0),
                            span,
                        },
                        CheckedParam {
                            local: LocalId(1),
                            name: "bytes".into(),
                            intent: ParamIntent::Read,
                            regions: Vec::new(),
                            ty: Type::Span(Box::new(Type::U8)),
                            span,
                        },
                    ],
                    return_ty: Type::Int,
                    result_header_err: Some(pw_err),
                    from_params: Vec::new(),
                    default_body: Some(pw_default_fn),
                    span,
                },
            ],
            span,
        });

        let mut traversal = |name: &str, method: &str, receiver, item| {
            let id = TraitId(self.checked.traits.len());
            self.checked.traits.push(CheckedTrait {
                name: name.into(),
                is_pub: true,
                is_builtin: true,
                generics: GenericParams {
                    params: ["Item", "E"]
                        .into_iter()
                        .map(|name| GenericParam {
                            name: name.into(),
                            bounds: Vec::new(),
                            implicit: false,
                        })
                        .collect(),
                    predicates: Vec::new(),
                },
                defaults: vec![None, Some(Type::Never)],
                supertraits: Vec::new(),
                assoc_types: Vec::new(),
                methods: vec![CheckedTraitMethod {
                    name: method.into(),
                    generics: GenericParams::default(),
                    params: vec![
                        CheckedParam {
                            local: LocalId(0),
                            name: "self".into(),
                            intent: receiver,
                            regions: Vec::new(),
                            ty: Type::Param(0),
                            span,
                        },
                        CheckedParam {
                            local: LocalId(1),
                            name: "visit".into(),
                            intent: ParamIntent::Read,
                            regions: Vec::new(),
                            ty: Type::Callable(Box::new(CallableSignature {
                                abi: CallableAbi::Native,
                                owned: false,
                                mode: CallableMode::Serial,
                                params: vec![(item, Type::Param(1))],
                                result: Type::Enum(control_enum, Vec::new()),
                            })),
                            span,
                        },
                    ],
                    return_ty: Type::Void,
                    result_header_err: Some(Type::Param(2)),
                    from_params: Vec::new(),
                    default_body: None,
                    span,
                }],
                span,
            });
            id
        };
        use ParamIntent::{Mut, Read, Take};
        let each_trait = traversal("Each", "each", Read, Read);
        let each_stream_trait = traversal("EachStream", "each_stream", Mut, Read);
        let each_mut_trait = traversal("EachMut", "each_mut", Mut, Mut);
        let each_take_trait = traversal("EachTake", "each_take", Take, Take);

        let (hash_trait, hasher_trait, allocation_error_enum) = self.register_hash(equal_trait);
        let pool_error_enum = self.register_pool_error();
        self.checked.builtins = Builtins {
            pool_error_enum,
            copy_trait,
            clone_trait,
            equal_trait,
            hash_trait,
            hasher_trait,
            allocation_error_enum,
            order_trait,
            debug_trait,
            drop_trait,
            write_trait,
            progress_write_trait,
            control_enum,
            each_trait,
            each_stream_trait,
            each_mut_trait,
            each_take_trait,
            ordering_enum,
            io_error_enum,
            ..Builtins::default()
        };
        self.register_sync();
        self.register_hosted_sync();
        self.register_scope();
        self.register_time();
        self.register_map();
        self.register_pool();
        self.register_arena();
        self.register_list();
        self.register_box();
        self.register_search_defaults();
    }

    fn build_write_progress_default(
        &mut self,
        progress_write_trait: TraitId,
        pw_err: &Type,
        span: Span,
    ) -> FnId {
        let mut next_id = || {
            let id = ExprId(self.next_expr);
            self.next_expr += 1;
            id
        };
        let bytes_ty = Type::Span(Box::new(Type::U8));
        let outcome_ty = Type::result(Type::Void, pw_err.clone());
        let pair_ty = Type::Tuple(vec![Type::Int, outcome_ty.clone()]);
        let make_expr =
            |id: ExprId, ty: Type, acq: Option<Acquisition>, kind: CheckedExprKind| CheckedExpr {
                id,
                span,
                ty,
                origins: OriginSet::new(),
                loans: Vec::new(),
                acquisition: acq,
                kind,
            };
        let self_arg = make_expr(
            next_id(),
            Type::Param(0),
            Some(Acquisition::Mut),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(0),
                projections: Vec::new(),
                ty: Type::Param(0),
                span,
            }),
        );
        let bytes_arg = make_expr(
            next_id(),
            bytes_ty.clone(),
            Some(Acquisition::Read),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(1),
                projections: Vec::new(),
                ty: bytes_ty.clone(),
                span,
            }),
        );
        let call_write_some = make_expr(
            next_id(),
            pair_ty.clone(),
            None,
            CheckedExprKind::Call(
                CallTarget::TraitMethod {
                    trait_id: progress_write_trait,
                    method_index: 0,
                    receiver_ty: Type::Param(0),
                    trait_args: Vec::new(),
                    fn_args: Vec::new(),
                },
                vec![
                    CheckedArgument {
                        parameter: 0,
                        acquisition: Acquisition::Mut,
                        value: self_arg,
                    },
                    CheckedArgument {
                        parameter: 1,
                        acquisition: Acquisition::Read,
                        value: bytes_arg,
                    },
                ],
            ),
        );
        let bind_stmt = CheckedStmt::Bind {
            pattern: CheckedPattern {
                ty: pair_ty,
                span,
                kind: CheckedPatternKind::Tuple(vec![
                    CheckedPattern {
                        ty: Type::Int,
                        span,
                        kind: CheckedPatternKind::Bind(LocalId(2)),
                    },
                    CheckedPattern {
                        ty: outcome_ty.clone(),
                        span,
                        kind: CheckedPatternKind::Bind(LocalId(3)),
                    },
                ]),
            },
            value: call_write_some,
            otherwise: None,
        };
        let outcome_place = make_expr(
            next_id(),
            outcome_ty,
            Some(Acquisition::Move),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(3),
                projections: Vec::new(),
                ty: Type::result(Type::Void, pw_err.clone()),
                span,
            }),
        );
        let prop_expr = make_expr(
            next_id(),
            Type::Void,
            None,
            CheckedExprKind::Propagate {
                value: Box::new(outcome_place),
                failure: Some(Exit::Fail),
                cleanup: Vec::new(),
            },
        );
        let accepted_tail = make_expr(
            next_id(),
            Type::Int,
            Some(Acquisition::Copy),
            CheckedExprKind::Place(CheckedPlace {
                root: LocalId(2),
                projections: Vec::new(),
                ty: Type::Int,
                span,
            }),
        );
        let id = FnId(self.checked.functions.len());
        self.checked.functions.push(CheckedFunction {
            name: "write_progress".into(),
            accessor: None,
            inherent_on: None,
            impl_trait: None,
            impl_generic_count: 1,
            is_pub: true,
            is_builtin: true,
            generics: GenericParams {
                params: vec![GenericParam {
                    name: "Self".into(),
                    bounds: vec![TraitRef {
                        trait_id: progress_write_trait,
                        args: Vec::new(),
                    }],
                    implicit: false,
                }],
                predicates: Vec::new(),
            },
            params: vec![
                CheckedParam {
                    local: LocalId(0),
                    name: "self".into(),
                    intent: ParamIntent::Mut,
                    regions: Vec::new(),
                    ty: Type::Param(0),
                    span,
                },
                CheckedParam {
                    local: LocalId(1),
                    name: "bytes".into(),
                    intent: ParamIntent::Read,
                    regions: Vec::new(),
                    ty: bytes_ty.clone(),
                    span,
                },
            ],
            return_ty: Type::Int,
            result_header_err: Some(pw_err.clone()),
            from_params: Vec::new(),
            locals: vec![
                CheckedLocal {
                    name: "self".into(),
                    ty: Type::Param(0),
                    mutable: true,
                    borrowed: false,
                    span,
                },
                CheckedLocal {
                    name: "bytes".into(),
                    ty: bytes_ty,
                    mutable: false,
                    borrowed: false,
                    span,
                },
                CheckedLocal {
                    name: "accepted".into(),
                    ty: Type::Int,
                    mutable: false,
                    borrowed: false,
                    span,
                },
                CheckedLocal {
                    name: "outcome".into(),
                    ty: Type::result(Type::Void, pw_err.clone()),
                    mutable: false,
                    borrowed: false,
                    span,
                },
            ],
            body: CheckedBlock {
                span,
                statements: vec![bind_stmt, CheckedStmt::Expression(prop_expr)],
                tail: Some(Box::new(accepted_tail)),
                ty: Type::Int,
                cleanup: Vec::new(),
                exit: Some(Exit::ReturnOk),
            },
            boundary: FunctionBoundary::Safe,
            may_suspend: false,
            once_captures: Vec::new(),
            span,
        });
        id
    }

    pub(super) fn resolve_standard(&self, path: &[String]) -> Option<Declaration> {
        let b = self.checked.builtins;
        let parts: Vec<&str> = path.iter().map(String::as_str).collect();
        match parts.as_slice() {
            ["io", "read_file"] => Some(Declaration::Function(b.read_file)),
            ["io", name] => io::io_declaration(name, b),
            ["text", name] => text::text_declaration(name, b),
            ["env", "Args"] => Some(Declaration::Text(TextType::Args)),
            ["env", "args"] => Some(Declaration::Function(b.env_args)),
            ["collections", name] => self.resolve_collection(name),
            ["sync", name] => self.resolve_scope(name).or_else(|| self.resolve_sync(name)),
            ["time", name] => self.resolve_time(name),
            ["Send" | "Share"] => self.resolve_sync(parts[0]),
            ["ops", "Ordering"] => Some(Declaration::Enum(b.ordering_enum)),
            ["ops", "Equal"] | ["Equal"] => Some(Declaration::Trait(b.equal_trait)),
            ["ops", "Hash"] | ["Hash"] => Some(Declaration::Trait(b.hash_trait)),
            ["mem", "Box"] => Some(Declaration::Box),
            ["mem", "Arena"] => Some(Declaration::Arena),
            ["mem", "ArenaVal"] => Some(Declaration::ArenaVal),
            ["mem", "AllocationError"] | ["AllocationError"] => {
                Some(Declaration::Enum(b.allocation_error_enum))
            }
            ["ffi", name] => ffi::ffi_declaration(name),
            ["mem", name] => {
                ffi::pointer_declaration(name).or_else(|| pool::pool_declaration(name, b))
            }
            ["ops", "Order"] | ["Order"] => Some(Declaration::Trait(b.order_trait)),
            ["ops", "Clone"] | ["Clone"] => Some(Declaration::Trait(b.clone_trait)),
            ["Copy"] => Some(Declaration::Trait(b.copy_trait)),
            ["Debug"] => Some(Declaration::Trait(b.debug_trait)),
            ["Drop"] => Some(Declaration::Trait(b.drop_trait)),
            ["prelude", name] => self.resolve_prelude(name),
            _ => None,
        }
    }

    fn resolve_collection(&self, name: &str) -> Option<Declaration> {
        let b = self.checked.builtins;
        Some(match name {
            "Control" => Declaration::Enum(b.control_enum),
            "Map" => Declaration::Map,
            "Set" => Declaration::Struct(b.set_struct),
            "List" => Declaration::List,
            "Box" => Declaration::Box,
            "Hasher" => Declaration::Trait(b.hasher_trait),
            "AllocationError" => Declaration::Enum(b.allocation_error_enum),
            "Each" => Declaration::Trait(b.each_trait),
            "EachStream" => Declaration::Trait(b.each_stream_trait),
            "EachMut" => Declaration::Trait(b.each_mut_trait),
            "EachTake" => Declaration::Trait(b.each_take_trait),
            _ => return Self::table_declaration(name).or_else(|| pool::pool_declaration(name, b)),
        })
    }

    pub(super) fn resolve_prelude(&self, name: &str) -> Option<Declaration> {
        if let Some(table) = Self::table_declaration(name) {
            return Some(table);
        }
        let b = self.checked.builtins;
        match name {
            "Span" => Some(Declaration::RawSpan(false)),
            "MutSpan" => Some(Declaration::RawSpan(true)),
            "Control" => Some(Declaration::Enum(b.control_enum)),
            "Ordering" => Some(Declaration::Enum(b.ordering_enum)),
            "Copy" => Some(Declaration::Trait(b.copy_trait)),
            "Clone" => Some(Declaration::Trait(b.clone_trait)),
            "Equal" => Some(Declaration::Trait(b.equal_trait)),
            "Hash" => Some(Declaration::Trait(b.hash_trait)),
            "Order" => Some(Declaration::Trait(b.order_trait)),
            "Debug" => Some(Declaration::Trait(b.debug_trait)),
            "Drop" => Some(Declaration::Trait(b.drop_trait)),
            "Arena" => Some(Declaration::Arena),
            "ArenaVal" => Some(Declaration::ArenaVal),
            "Hasher" => None,
            "Send" | "Share" => self.resolve_sync(name),
            _ => self
                .resolve_scope(name)
                .or_else(|| self.resolve_collection(name))
                .or_else(|| text::text_declaration(name, b)),
        }
    }

    pub(super) fn lookup_decl(&self, span: Span, names: &[&str]) -> Result<Option<Declaration>> {
        match self.lookup(span, names.iter().copied())? {
            Some(Binding::Declaration(id)) => Ok(self.declarations.get(&id).copied()),
            Some(Binding::Standard(path)) => Ok(self.resolve_standard(&path)),
            None if names.len() == 1 => Ok(self.resolve_prelude(names[0])),
            _ => Ok(None),
        }
    }

    fn trait_scope_env(&self, trait_id: TraitId) -> TypeEnv {
        let tr = &self.checked.traits[trait_id.0];
        let mut params = Vec::with_capacity(1 + tr.generics.params.len());
        let trait_args: Vec<Type> = (0..tr.generics.params.len())
            .map(|i| Type::Param(i + 1))
            .collect();
        params.push(GenericParam {
            name: "Self".into(),
            bounds: vec![TraitRef {
                trait_id,
                args: trait_args,
            }],
            implicit: false,
        });
        for gp in &tr.generics.params {
            params.push(GenericParam {
                name: gp.name.clone(),
                bounds: gp
                    .bounds
                    .iter()
                    .map(|b| TraitRef {
                        trait_id: b.trait_id,
                        args: b.args.iter().map(|t| t.shift_params(1)).collect(),
                    })
                    .collect(),
                implicit: gp.implicit,
            });
        }
        TypeEnv::from_generics(
            GenericParams {
                params,
                predicates: Vec::new(),
            },
            Some(Type::Param(0)),
        )
    }

    fn resolve_generics(
        &mut self,
        generics: &[ast::Generic],
        predicates: &[(ast::Type, Vec<ast::Type>)],
        self_ty: Option<Type>,
        span: Span,
    ) -> Result<GenericParams> {
        let mut env = TypeEnv::from_generics(reserve_generic_names(generics, span)?, self_ty);
        for (i, g) in generics.iter().enumerate() {
            let mut bounds = Vec::new();
            for b in &g.bounds {
                bounds.push(self.resolve_trait_ref(b, &mut env)?);
            }
            env.generics.params[i].bounds = bounds;
        }
        self.apply_predicates(&mut env, predicates)?;
        Ok(env.generics)
    }

    fn append_generics(
        &mut self,
        env: &mut TypeEnv,
        generics: &[ast::Generic],
        predicates: &[(ast::Type, Vec<ast::Type>)],
        span: Span,
    ) -> Result<GenericParams> {
        let base = env.generics.params.len();
        let mut own = reserve_generic_names(generics, span)?;
        for gp in &own.params {
            if env
                .generics
                .params
                .iter()
                .any(|existing| existing.name == gp.name)
            {
                return Err(invalid(
                    span,
                    format!("duplicate generic parameter {}", gp.name),
                ));
            }
            env.generics.params.push(gp.clone());
        }
        for (i, g) in generics.iter().enumerate() {
            let mut bounds = Vec::new();
            for b in &g.bounds {
                bounds.push(self.resolve_trait_ref(b, env)?);
            }
            env.generics.params[base + i].bounds = bounds.clone();
            own.params[i].bounds = bounds;
        }
        let inherited_bounds = env.generics.params[..base]
            .iter()
            .map(|param| param.bounds.len())
            .collect::<Vec<_>>();
        let inherited_predicates = env.generics.predicates.len();
        self.apply_predicates(env, predicates)?;
        own.params = env.generics.params[base..].to_vec();
        own.predicates = env.generics.predicates[inherited_predicates..].to_vec();
        for (index, len) in inherited_bounds.into_iter().enumerate() {
            let bounds = &env.generics.params[index].bounds[len..];
            if !bounds.is_empty() {
                own.predicates.push((Type::Param(index), bounds.to_vec()));
            }
        }
        Ok(own)
    }

    fn apply_predicates(
        &mut self,
        env: &mut TypeEnv,
        predicates: &[(ast::Type, Vec<ast::Type>)],
    ) -> Result<()> {
        for (lhs, rhs_bounds) in predicates {
            let ty = self.ty_in(lhs, env)?;
            let mut resolved = Vec::new();
            for b in rhs_bounds {
                resolved.push(self.resolve_trait_ref(b, env)?);
            }
            if let Type::Param(idx) = ty
                && idx < env.generics.params.len()
            {
                env.generics.params[idx].bounds.extend(resolved);
            } else {
                env.generics.predicates.push((ty, resolved));
            }
        }
        Ok(())
    }

    pub(super) fn resolve_trait_ref(
        &mut self,
        ty: &ast::Type,
        env: &mut TypeEnv,
    ) -> Result<TraitRef> {
        let span = ty.span;
        let TypeKind::Path(segments) = &ty.kind else {
            return Err(invalid(span, "expected a trait name"));
        };
        let end = segments.last().unwrap();
        if segments[..segments.len() - 1]
            .iter()
            .any(|s| !s.arguments.is_empty())
        {
            return Err(unsupported(span, "generic qualification in trait bound"));
        }
        let names: Vec<&str> = segments.iter().map(|s| s.name.as_str()).collect();
        let Some(Declaration::Trait(trait_id)) = self.lookup_decl(span, &names)? else {
            return Err(invalid(span, format!("unknown trait {}", end.name)));
        };
        let mut args = Vec::with_capacity(end.arguments.len());
        for arg in &end.arguments {
            match arg {
                TypeArgument::Type(ty) => args.push(self.ty_in(ty, env)?),
                _ => return Err(invalid(span, "expected a type argument for trait")),
            }
        }
        self.complete_trait_args(trait_id, &mut args, span)?;
        Ok(TraitRef { trait_id, args })
    }

    pub(super) fn complete_trait_args(
        &self,
        trait_id: TraitId,
        args: &mut Vec<Type>,
        span: Span,
    ) -> Result<()> {
        let tr = &self.checked.traits[trait_id.0];
        let arity = tr.generics.params.len();
        if args.len() <= arity {
            while args.len() < arity {
                let Some(Some(default)) = tr.defaults.get(args.len()) else {
                    break;
                };
                args.push(default.substitute(args));
            }
            if args.len() == arity {
                return Ok(());
            }
        }
        Err(invalid(
            span,
            format!("trait {} expects {arity} type arguments", tr.name),
        ))
    }

    fn validate_trait_cycles(&self) -> Result<()> {
        for start in 0..self.checked.traits.len() {
            let mut visited = BTreeSet::new();
            let mut stack: Vec<TraitId> = self.checked.traits[start]
                .supertraits
                .iter()
                .map(|s| s.trait_id)
                .collect();
            while let Some(cur) = stack.pop() {
                if cur.0 == start {
                    return Err(invalid(
                        self.checked.traits[start].span,
                        "cyclic supertrait hierarchy",
                    ));
                }
                if visited.insert(cur) {
                    stack.extend(
                        self.checked.traits[cur.0]
                            .supertraits
                            .iter()
                            .map(|s| s.trait_id),
                    );
                }
            }
        }
        Ok(())
    }

    fn exports(&self, root: &std::path::Path) -> Result<Vec<(String, Declaration)>> {
        let mut names = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(path) = pending.pop() {
            if !visited.insert(path) {
                continue;
            }
            let module = &self.hir.modules[path];
            names.extend(module.exports.keys());
            pending.extend(module.wildcards.iter().filter_map(|binding| match binding {
                Binding::Module(path) => Some(path.as_path()),
                _ => None,
            }));
        }
        let Some(&file) = self.hir.modules[root].files.first() else {
            return Ok(Vec::new());
        };
        let site = Span {
            file,
            start: 0,
            end: 0,
        };
        let mut exports = Vec::new();
        for name in names {
            match self.hir.public_member(root, name, site) {
                Ok(Some(Binding::Declaration(id))) => {
                    exports.push((name.clone(), self.declarations[&id]))
                }
                Ok(Some(Binding::Standard(path))) => {
                    if let Some(decl) = self.resolve_standard(&path) {
                        exports.push((name.clone(), decl));
                    }
                }
                // Wildcard ambiguity is diagnosed when a source use resolves it.
                Err(error) if error.code != "V0404" => return Err(error),
                _ => {}
            }
        }
        Ok(exports)
    }

    pub(super) fn module(&self, file: FileId) -> &std::path::Path {
        if file == builtin_span().file {
            std::path::Path::new("std")
        } else {
            &self.hir.files[&file].module
        }
    }

    pub(super) fn lookup<'a>(
        &self,
        span: Span,
        mut path: impl Iterator<Item = &'a str>,
    ) -> Result<Option<Binding>> {
        if span.file == builtin_span().file {
            return Ok(None);
        }
        let Some(first) = path.next() else {
            return Ok(None);
        };
        let mut binding = self.hir.lookup(span.file, first, span)?;
        for name in path {
            binding = match binding {
                Some(Binding::Module(module)) => {
                    match self.hir.public_member(&module, name, span)? {
                        Some(found) => Some(found),
                        None => {
                            return Err(invalid(
                                span,
                                format!("{name} is private or absent in this module"),
                            ));
                        }
                    }
                }
                Some(Binding::Standard(mut prefix)) => {
                    prefix.push(name.into());
                    Some(Binding::Standard(prefix))
                }
                _ => return Ok(None),
            };
        }
        Ok(binding)
    }

    fn callable_signature(
        &mut self,
        ty: &ast::Type,
        env: &mut TypeEnv,
    ) -> Result<CallableSignature> {
        let TypeKind::Callable {
            mode,
            parameters,
            result,
        } = &ty.kind
        else {
            unreachable!()
        };
        let owned = matches!(mode, Some("own" | "own mut" | "own once"));
        let abi = match *mode {
            Some("unsafe fn") => CallableAbi::Unsafe,
            Some("extern C fn") => CallableAbi::C,
            _ => CallableAbi::Native,
        };
        let mode = match *mode {
            None | Some("fn" | "unsafe fn" | "extern C fn" | "own") => CallableMode::Serial,
            Some("mut" | "own mut") => CallableMode::Mut,
            Some("once" | "own once") => CallableMode::Once,
            _ => {
                return Err(unsupported(
                    ty.span,
                    "owned callable interfaces or unsafe function pointers",
                ));
            }
        };
        let saved = std::mem::replace(&mut env.allow_some, false);
        let signature: Result<_> = (|| {
            Ok(CallableSignature {
                abi,
                owned,
                mode,
                params: parameters
                    .iter()
                    .map(|(intent, ty)| Ok((param_intent(*intent), self.ty_in(ty, env)?)))
                    .collect::<Result<_>>()?,
                result: self.ty_in(result, env)?,
            })
        })();
        env.allow_some = saved;
        let signature = signature?;
        if abi == CallableAbi::C {
            if let Some(pending) = &mut self.pending_c_signatures {
                pending.push((signature.clone(), ty.span));
            } else {
                ffi::validate_signature(&self.checked, &signature, ty.span)?;
            }
        }
        Ok(signature)
    }

    pub(super) fn ty_in(&mut self, ty: &ast::Type, env: &mut TypeEnv) -> Result<Type> {
        let span = ty.span;
        Ok(match &ty.kind {
            TypeKind::Void => Type::Void,
            TypeKind::Never => Type::Never,
            TypeKind::Callable {
                mode: Some("fn" | "unsafe fn" | "extern C fn"),
                ..
            } => Type::FnPointer(Box::new(self.callable_signature(ty, env)?)),
            TypeKind::Callable { .. } => {
                return Err(unsupported(
                    span,
                    "callable types outside a scoped parameter or safe native function pointer",
                ));
            }
            TypeKind::Bound { mode: "dyn", .. } => {
                return Err(invalid(
                    span,
                    "bare dyn is only permitted as a borrowed parameter or inside Box",
                ));
            }
            TypeKind::Bound { mode: "opaque", .. } => {
                return Err(invalid(
                    span,
                    "`opaque` is only permitted in a function result",
                ));
            }
            TypeKind::Tuple(types) => {
                if types.is_empty() {
                    Type::Void
                } else {
                    Type::Tuple(
                        types
                            .iter()
                            .map(|ty| self.ty_in(ty, env))
                            .collect::<Result<_>>()?,
                    )
                }
            }
            TypeKind::Option(elem) => Type::Option(Box::new(self.ty_in(elem, env)?)),
            TypeKind::Result(ok, err) => Type::result(self.ty_in(ok, env)?, self.ty_in(err, env)?),
            TypeKind::Bound {
                mode: "some",
                bounds,
            } => {
                if !env.allow_some {
                    return Err(invalid(
                        span,
                        "`some Trait` is only permitted in function parameter types",
                    ));
                }
                let mut resolved_bounds = Vec::with_capacity(bounds.len());
                for b in bounds {
                    resolved_bounds.push(self.resolve_trait_ref(b, env)?);
                }
                let idx = env.generics.params.len();
                env.generics.params.push(GenericParam {
                    name: format!("$some{idx}"),
                    bounds: resolved_bounds,
                    implicit: true,
                });
                Type::Param(idx)
            }
            TypeKind::Projection {
                receiver,
                trait_,
                name,
            } => {
                let base = self.ty_in(receiver, env)?;
                let trait_ref = self.resolve_trait_ref(trait_, env)?;
                let tr = &self.checked.traits[trait_ref.trait_id.0];
                if !tr.assoc_types.iter().any(|a| a.name == *name) {
                    return Err(invalid(
                        span,
                        format!("trait {} has no associated type {name}", tr.name),
                    ));
                }
                if self.validate_bounds
                    && !base.implements_trait(&self.checked, &env.generics, &trait_ref)
                {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            base.display_in(&self.checked, &env.generics),
                            trait_ref.display_in(&self.checked, &env.generics)
                        ),
                    ));
                }
                Type::AssocProj {
                    base: Box::new(base),
                    trait_ref,
                    assoc: name.clone(),
                }
                .normalize(&self.checked, &env.generics)
            }
            TypeKind::Path(segments) => {
                // 1. Check `Self` / `Self.Assoc`
                if segments[0].name == "Self" && segments[0].arguments.is_empty() {
                    let Some(self_ty) = env.self_ty.clone() else {
                        return Err(invalid(
                            span,
                            "`Self` is only available in traits and impls",
                        ));
                    };
                    if segments.len() == 1 {
                        return Ok(self_ty);
                    }
                    if segments.len() == 2 && segments[1].arguments.is_empty() {
                        return self.resolve_assoc_proj(self_ty, &segments[1].name, env, span);
                    }
                    return Err(invalid(span, "invalid `Self` type path"));
                }

                // 2. Check generic type parameter `T` or associated projection `T.Assoc`
                if let Some(idx) = env
                    .generics
                    .params
                    .iter()
                    .position(|gp| gp.name == segments[0].name)
                    && segments[0].arguments.is_empty()
                {
                    let base = Type::Param(idx);
                    if segments.len() == 1 {
                        return Ok(base);
                    }
                    if segments.len() == 2 && segments[1].arguments.is_empty() {
                        return self.resolve_assoc_proj(base, &segments[1].name, env, span);
                    }
                    return Err(invalid(span, "invalid associated type path"));
                }

                let end = segments.last().unwrap();
                if segments[..segments.len() - 1]
                    .iter()
                    .any(|segment| !segment.arguments.is_empty())
                {
                    return Err(unsupported(span, "generic qualification"));
                }
                let names: Vec<&str> = segments.iter().map(|s| s.name.as_str()).collect();
                let binding = self.lookup(span, names.iter().copied())?;
                let decl = match &binding {
                    Some(Binding::Declaration(id)) => self.declarations.get(id).copied(),
                    Some(Binding::Standard(path)) => self.resolve_standard(path),
                    None if segments.len() == 1 => self.resolve_prelude(&end.name),
                    _ => None,
                };
                let args = &end.arguments;
                if let Some(decl) = decl {
                    match decl {
                        Declaration::RawPtr(_)
                        | Declaration::RawSpan(_)
                        | Declaration::CVoid
                        | Declaration::CInteger(_) => self.ffi_type(decl, args, env, span)?,
                        Declaration::Table(kind) => self.table_type(kind, args, env, span)?,
                        Declaration::Arena => {
                            if !args.is_empty() {
                                return Err(invalid(span, "Arena does not take type arguments"));
                            }
                            Type::Arena
                        }
                        Declaration::Box => self.box_type(args, env, span)?,
                        Declaration::List | Declaration::ArenaVal => {
                            let [elem] = self
                                .resolve_type_args(args, env, span)?
                                .try_into()
                                .map_err(|_| {
                                    invalid(span, format!("{} expects one type argument", end.name))
                                })?;
                            let list = matches!(decl, Declaration::List);
                            self.check_region_item(
                                if list { "List" } else { "Arena" },
                                &elem,
                                env,
                                span,
                            )?;
                            if list {
                                Type::List(Box::new(elem))
                            } else {
                                Type::ArenaVal(Box::new(elem))
                            }
                        }
                        Declaration::Text(kind) => {
                            if !args.is_empty() {
                                return Err(invalid(span, "type does not take arguments"));
                            }
                            kind.ty()
                        }
                        Declaration::File => {
                            if !args.is_empty() {
                                return Err(invalid(span, "File does not take type arguments"));
                            }
                            Type::File
                        }
                        Declaration::Scope | Declaration::TaskHandle => body::scope::scope_type(
                            decl,
                            self.resolve_type_args(args, env, span)?,
                            span,
                        )?,
                        Declaration::Sync(kind) => {
                            let ty = sync::sync_type(
                                kind,
                                self.resolve_type_args(args, env, span)?,
                                span,
                            )?;
                            self.check_view_storage(&ty, env, span)?;
                            ty
                        }
                        Declaration::Pool(kind) => {
                            let ty = pool::pool_type(
                                kind,
                                self.resolve_type_args(args, env, span)?,
                                span,
                            )?;
                            self.check_view_storage(&ty, env, span)?;
                            ty
                        }
                        Declaration::Map => {
                            let [key, value] = self
                                .resolve_type_args(args, env, span)?
                                .try_into()
                                .map_err(|_| invalid(span, "Map expects two type arguments"))?;
                            if self.validate_bounds {
                                self.check_map_arguments(&key, &value, &env.generics, span)?;
                            } else {
                                // Key implementations may be declared later in this package.
                                self.pending_maps.push((
                                    key.clone(),
                                    value.clone(),
                                    env.generics.clone(),
                                    span,
                                ));
                            }
                            Type::map(key, value)
                        }
                        Declaration::Struct(id) => {
                            let expected_arity = self.checked.structs[id.0].generics.params.len();
                            if args.len() != expected_arity {
                                return Err(invalid(
                                    span,
                                    format!(
                                        "{} expects {expected_arity} type arguments, found {}",
                                        end.name,
                                        args.len()
                                    ),
                                ));
                            }
                            let resolved = self.resolve_type_args(args, env, span)?;
                            self.check_nominal_struct_instantiation(id, &resolved, env, span)?;
                            Type::Struct(id, resolved)
                        }
                        Declaration::Enum(id) => {
                            let expected_arity = self.checked.enums[id.0].generics.params.len();
                            if args.len() != expected_arity {
                                return Err(invalid(
                                    span,
                                    format!(
                                        "{} expects {expected_arity} type arguments, found {}",
                                        end.name,
                                        args.len()
                                    ),
                                ));
                            }
                            let resolved = self.resolve_type_args(args, env, span)?;
                            self.check_nominal_enum_instantiation(id, &resolved, env, span)?;
                            Type::Enum(id, resolved)
                        }
                        _ => {
                            return Err(invalid(span, format!("{} is not a type", end.name)));
                        }
                    }
                } else {
                    let name = match &binding {
                        Some(Binding::Standard(path)) => path.last().map(String::as_str),
                        None if segments.len() == 1 => Some(end.name.as_str()),
                        _ => None,
                    };
                    if let Some(name) = name {
                        if args.is_empty() {
                            return scalar(name)
                                .ok_or_else(|| invalid(span, format!("unknown type {name}")));
                        }
                        match (name, args.as_slice()) {
                            ("Array", [elem, len]) => {
                                let TypeArgument::Type(elem) = elem else {
                                    return Err(invalid(span, "expected a type argument"));
                                };
                                let elem = Box::new(self.ty_in(elem, env)?);
                                let len = match len {
                                    TypeArgument::Constant(expr) => self.length(expr)?,
                                    TypeArgument::Type(ast::Type {
                                        kind: TypeKind::Path(parts),
                                        ..
                                    }) => {
                                        let Some(Binding::Declaration(id)) = self
                                            .lookup(span, parts.iter().map(|p| p.name.as_str()))?
                                        else {
                                            return Err(invalid(
                                                span,
                                                "unknown array length constant",
                                            ));
                                        };
                                        let (_, value) = self.constant(id)?;
                                        as_length(value, span)?
                                    }
                                    _ => {
                                        return Err(invalid(
                                            span,
                                            "expected an integer array length",
                                        ));
                                    }
                                };
                                Type::Array { elem, len }
                            }
                            ("Span", [TypeArgument::Type(arg)]) => {
                                Type::Span(Box::new(self.ty_in(arg, env)?))
                            }
                            ("MutSpan", [TypeArgument::Type(arg)]) => {
                                Type::MutSpan(Box::new(self.ty_in(arg, env)?))
                            }
                            ("Option", [TypeArgument::Type(arg)]) => {
                                Type::Option(Box::new(self.ty_in(arg, env)?))
                            }
                            ("Range", [TypeArgument::Type(arg)]) => {
                                Type::Range(Box::new(self.ty_in(arg, env)?))
                            }
                            ("Result", [TypeArgument::Type(ok), TypeArgument::Type(err)]) => {
                                Type::result(self.ty_in(ok, env)?, self.ty_in(err, env)?)
                            }
                            _ => {
                                return Err(invalid(
                                    span,
                                    format!("unknown type or invalid arguments for {name}"),
                                ));
                            }
                        }
                    } else {
                        return Err(invalid(span, format!("unknown type {}", end.name)));
                    }
                }
            }
            _ => return Err(unsupported(span, "type expression")),
        })
    }

    fn resolve_type_args(
        &mut self,
        args: &[TypeArgument],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Vec<Type>> {
        let mut resolved = Vec::with_capacity(args.len());
        for arg in args {
            match arg {
                TypeArgument::Type(ty) => resolved.push(self.ty_in(ty, env)?),
                _ => return Err(invalid(span, "expected a type argument")),
            }
        }
        Ok(resolved)
    }

    pub(super) fn check_nominal_struct_instantiation(
        &self,
        id: StructId,
        args: &[Type],
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        if !self.validate_bounds {
            return Ok(());
        }
        let s = &self.checked.structs[id.0];
        for (i, gp) in s.generics.params.iter().enumerate() {
            for bound in &gp.bounds {
                let sub = bound.substitute_and_normalize(&self.checked, &env.generics, args);
                if !args[i].implements_trait(&self.checked, &env.generics, &sub) {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            args[i].display_in(&self.checked, &env.generics),
                            sub.display_in(&self.checked, &env.generics)
                        ),
                    ));
                }
            }
        }
        self.check_view_storage(&Type::Struct(id, args.to_vec()), env, span)
    }

    pub(super) fn check_nominal_enum_instantiation(
        &self,
        id: EnumId,
        args: &[Type],
        env: &TypeEnv,
        span: Span,
    ) -> Result<()> {
        if !self.validate_bounds {
            return Ok(());
        }
        let e = &self.checked.enums[id.0];
        for (i, gp) in e.generics.params.iter().enumerate() {
            for bound in &gp.bounds {
                let sub = bound.substitute_and_normalize(&self.checked, &env.generics, args);
                if !args[i].implements_trait(&self.checked, &env.generics, &sub) {
                    return Err(invalid(
                        span,
                        format!(
                            "type {} does not implement {}",
                            args[i].display_in(&self.checked, &env.generics),
                            sub.display_in(&self.checked, &env.generics)
                        ),
                    ));
                }
            }
        }
        self.check_view_storage(&Type::Enum(id, args.to_vec()), env, span)
    }

    /// Validate the visible type after substitution, including nominal types
    /// introduced by an inferred result. Abstract leaves do not, by themselves,
    /// make a generic nominal declaration invalid.
    pub(super) fn check_view_storage(&self, ty: &Type, env: &TypeEnv, span: Span) -> Result<()> {
        let program = &self.checked;
        let mut pending = vec![(ty.clone(), 0)];
        let mut seen = BTreeSet::new();
        while let Some((ty, depth)) = pending.pop() {
            let ty = ty.normalize(program, &env.generics);
            if !seen.insert(ty.clone()) {
                continue;
            }
            if depth > 128 {
                return Err(Diagnostic::new(
                    "V1011",
                    DiagClass::ImplementationLimit,
                    "nominal storage type depth exceeds 128",
                )
                .at(span));
            }
            let (children, restriction): (Vec<Type>, _) = match ty {
                Type::Sync(kind, elem) => {
                    self.check_sync_item(kind, &elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::Table(_, row) => {
                    if self.validate_bounds {
                        self.check_table_row(&row, &env.generics, span)?;
                    }
                    (vec![*row], None)
                }
                Type::Box(elem) => {
                    if matches!(*elem, Type::Dyn(_)) {
                        continue;
                    }
                    self.check_region_item("Box", &elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::ArenaVal(ref elem) | Type::List(ref elem) => {
                    self.check_region_item(
                        if matches!(ty, Type::List(_)) {
                            "List"
                        } else {
                            "Arena"
                        },
                        elem,
                        env,
                        span,
                    )?;
                    (vec![(**elem).clone()], None)
                }
                Type::Pool(PoolKind::Pool, elem) => {
                    self.check_pool_item(&elem, env, span)?;
                    (vec![*elem], None)
                }
                Type::Map { key, value } => {
                    if self.validate_bounds {
                        self.check_map_arguments(&key, &value, &env.generics, span)?;
                    }
                    (vec![*key, *value], None)
                }
                Type::Struct(id, args) => {
                    let s = &program.structs[id.0];
                    (
                        s.fields.iter().map(|f| f.ty.substitute(&args)).collect(),
                        (!s.is_view).then_some("an owning struct cannot store a dependent view"),
                    )
                }
                Type::Enum(id, args) => (
                    super::types::enum_payload_types(&program.enums[id.0], &args),
                    Some("an enum cannot store a dependent view"),
                ),
                Type::Array { elem, .. }
                | Type::Option(elem)
                | Type::Span(elem)
                | Type::MutSpan(elem) => (vec![*elem], None),
                Type::Result { ok, err } => (vec![*ok, *err], None),
                Type::Tuple(items) => (items, None),
                _ => continue,
            };
            if let Some(message) = restriction
                && children
                    .iter()
                    .any(|ty| ty.is_view_in(program, &env.generics))
            {
                return Err(Diagnostic::invalid("V1006", message).at(span));
            }
            pending.extend(children.into_iter().map(|ty| (ty, depth + 1)));
        }
        Ok(())
    }

    fn resolve_assoc_proj(
        &self,
        base: Type,
        assoc: &str,
        env: &TypeEnv,
        span: Span,
    ) -> Result<Type> {
        // If inside a trait impl and base == self_ty, resolve directly from the impl's bindings.
        if let Some((_, bindings)) = &env.impl_trait
            && env.self_ty.as_ref() == Some(&base)
            && let Some((_, ty)) = bindings.iter().find(|(n, _)| n == assoc)
        {
            return Ok(ty.clone());
        }
        let bounds = collect_bound_traits(&self.checked, &env.generics, &base);
        let mut candidates = Vec::new();
        for b in bounds {
            if self.checked.traits[b.trait_id.0]
                .assoc_types
                .iter()
                .any(|a| a.name == assoc)
            {
                candidates.push(b);
            }
        }
        match candidates.as_slice() {
            [trait_ref] => Ok(Type::AssocProj {
                base: Box::new(base),
                trait_ref: trait_ref.clone(),
                assoc: assoc.into(),
            }
            .normalize(&self.checked, &env.generics)),
            [] => Err(invalid(
                span,
                format!(
                    "no bound on {} declares associated type {assoc}",
                    base.display_in(&self.checked, &env.generics)
                ),
            )),
            _ => Err(invalid(
                span,
                format!(
                    "ambiguous associated type {assoc} on {}; use type[T as Trait].{assoc}",
                    base.display_in(&self.checked, &env.generics)
                ),
            )),
        }
    }

    fn fields_in(&mut self, fields: &[ast::Field], env: &mut TypeEnv) -> Result<Vec<CheckedField>> {
        let mut names = BTreeSet::new();
        fields
            .iter()
            .map(|field| {
                if !names.insert(&field.name) {
                    return Err(invalid(field.span, "duplicate field"));
                }
                Ok(CheckedField {
                    name: field.name.clone(),
                    is_pub: field.public,
                    ty: self.ty_in(&field.ty, env)?,
                    span: field.span,
                })
            })
            .collect()
    }

    fn validate_nominal_layouts(&self) -> Result<()> {
        let program = &self.checked;
        for s in &program.structs {
            for field in &s.fields {
                if !s.is_view && field.ty.is_view_in(program, &s.generics) {
                    return Err(Diagnostic::invalid(
                        "V1006",
                        "an owning struct cannot store a dependent view",
                    )
                    .at(field.span));
                }
            }
        }
        for e in &program.enums {
            if e.is_builtin {
                continue;
            }
            for variant in &e.variants {
                for ty in payload_types(&variant.payload) {
                    if ty.is_view_in(program, &e.generics) {
                        return Err(Diagnostic::invalid(
                            "V1006",
                            "an enum cannot store a dependent view",
                        )
                        .at(e.span));
                    }
                }
            }
        }
        // Reject recursive by-value layouts with an iterative topological pass.
        let mut edges = BTreeMap::new();
        let mut collect = |owner, span, fields: Vec<&Type>| {
            let mut fields = fields;
            let mut dependencies = BTreeSet::new();
            while let Some(ty) = fields.pop() {
                match ty {
                    Type::Struct(id, args) => {
                        dependencies.insert(DeclarationKey::Struct(*id));
                        fields.extend(args);
                    }
                    Type::Enum(id, args) => {
                        dependencies.insert(DeclarationKey::Enum(*id));
                        fields.extend(args);
                    }
                    Type::Array { elem, .. } | Type::Option(elem) | Type::Table(_, elem) => {
                        fields.push(elem);
                    }
                    Type::Tuple(items) => fields.extend(items),
                    Type::Result { ok, err } => fields.extend([ok.as_ref(), err.as_ref()]),
                    Type::Map { key, value } => fields.extend([key.as_ref(), value.as_ref()]),
                    _ => {}
                }
            }
            edges.insert(owner, (span, dependencies));
        };
        for (index, s) in program.structs.iter().enumerate() {
            collect(
                DeclarationKey::Struct(StructId(index)),
                s.span,
                s.fields.iter().map(|f| &f.ty).collect(),
            );
        }
        for (index, e) in program.enums.iter().enumerate() {
            collect(
                DeclarationKey::Enum(EnumId(index)),
                e.span,
                e.variants
                    .iter()
                    .flat_map(|v| payload_types(&v.payload))
                    .collect(),
            );
        }
        while !edges.is_empty() {
            let ready: BTreeSet<_> = edges
                .iter()
                .filter_map(|(id, (_, deps))| deps.is_empty().then_some(*id))
                .collect();
            if ready.is_empty() {
                return Err(invalid(
                    edges.values().next().unwrap().0,
                    "recursive by-value data layout",
                ));
            }
            edges.retain(|id, (_, deps)| {
                deps.retain(|dep| !ready.contains(dep));
                !ready.contains(id)
            });
        }
        Ok(())
    }

    fn validate_explicit_copy(&self) -> Result<()> {
        let program = &self.checked;
        for imp in program
            .impls
            .iter()
            .filter(|imp| imp.trait_ref.trait_id == program.builtins.copy_trait)
        {
            let (args, fields): (&[Type], Vec<&Type>) = match &imp.target_ty {
                Type::Struct(id, args) => (
                    args,
                    program.structs[id.0].fields.iter().map(|f| &f.ty).collect(),
                ),
                Type::Enum(id, args) => (
                    args,
                    program.enums[id.0]
                        .variants
                        .iter()
                        .flat_map(|v| payload_types(&v.payload))
                        .collect(),
                ),
                _ => unreachable!("the Copy orphan rule requires a local nominal type"),
            };
            if fields.into_iter().any(|ty| {
                !ty.substitute_and_normalize(program, &imp.generics, args)
                    .is_copy_in(program, &imp.generics)
            }) {
                return Err(invalid(
                    imp.span,
                    "implementing Copy requires Copy components",
                ));
            }
        }
        Ok(())
    }

    fn validate_derives(&self) -> Result<()> {
        let program = &self.checked;
        let b = program.builtins;
        let check_derive = |generics: &GenericParams,
                            types: &[&Type],
                            trait_id: TraitId,
                            msg: &str,
                            span: Span|
         -> Result<()> {
            // Conditional derives: assume each type param satisfies `trait_id` when validating
            // the declaration itself; concrete instantiations verify the actual type args.
            let mut assumed = generics.clone();
            let tr = TraitRef {
                trait_id,
                args: Vec::new(),
            };
            for gp in &mut assumed.params {
                if !gp.bounds.contains(&tr) {
                    gp.bounds.push(tr.clone());
                }
            }
            for ty in types {
                if !ty.implements_trait(program, &assumed, &tr) {
                    return Err(invalid(span, msg));
                }
            }
            Ok(())
        };

        for (sid, s) in program.structs.iter().enumerate() {
            if s.is_order && !s.is_equal {
                return Err(invalid(s.span, "deriving Order requires Equal"));
            }
            let fields: Vec<&Type> = s.fields.iter().map(|f| &f.ty).collect();
            if s.is_copy {
                check_derive(
                    &s.generics,
                    &fields,
                    b.copy_trait,
                    "deriving Copy requires Copy components",
                    s.span,
                )?;
            }
            if s.is_clone {
                check_derive(
                    &s.generics,
                    &fields,
                    b.clone_trait,
                    "deriving Clone requires Clone components",
                    s.span,
                )?;
            }
            if s.is_equal {
                check_derive(
                    &s.generics,
                    &fields,
                    b.equal_trait,
                    "deriving Equal requires Equal components",
                    s.span,
                )?;
            }
            if s.is_hash {
                check_derive(
                    &s.generics,
                    &fields,
                    b.hash_trait,
                    "deriving Hash requires Hash and Equal components",
                    s.span,
                )?;
                self.check_hash_supertrait(
                    Declaration::Struct(StructId(sid)),
                    &s.generics,
                    s.span,
                )?;
            }
            if s.is_order {
                check_derive(
                    &s.generics,
                    &fields,
                    b.order_trait,
                    "deriving Order requires Order components",
                    s.span,
                )?;
            }
            if s.is_debug {
                check_derive(
                    &s.generics,
                    &fields,
                    b.debug_trait,
                    "deriving Debug requires Debug components",
                    s.span,
                )?;
            }
        }
        for (eid, e) in program.enums.iter().enumerate() {
            if e.is_builtin {
                continue;
            }
            if e.is_order && !e.is_equal {
                return Err(invalid(e.span, "deriving Order requires Equal"));
            }
            let fields: Vec<&Type> = e
                .variants
                .iter()
                .flat_map(|v| payload_types(&v.payload))
                .collect();
            if e.is_copy {
                check_derive(
                    &e.generics,
                    &fields,
                    b.copy_trait,
                    "deriving Copy requires Copy components",
                    e.span,
                )?;
            }
            if e.is_clone {
                check_derive(
                    &e.generics,
                    &fields,
                    b.clone_trait,
                    "deriving Clone requires Clone components",
                    e.span,
                )?;
            }
            if e.is_equal {
                check_derive(
                    &e.generics,
                    &fields,
                    b.equal_trait,
                    "deriving Equal requires Equal components",
                    e.span,
                )?;
            }
            if e.is_hash {
                check_derive(
                    &e.generics,
                    &fields,
                    b.hash_trait,
                    "deriving Hash requires Hash and Equal components",
                    e.span,
                )?;
                self.check_hash_supertrait(Declaration::Enum(EnumId(eid)), &e.generics, e.span)?;
            }
            if e.is_order {
                check_derive(
                    &e.generics,
                    &fields,
                    b.order_trait,
                    "deriving Order requires Order components",
                    e.span,
                )?;
            }
            if e.is_debug {
                check_derive(
                    &e.generics,
                    &fields,
                    b.debug_trait,
                    "deriving Debug requires Debug components",
                    e.span,
                )?;
            }
        }
        Ok(())
    }

    fn validate_impl_supertraits_and_assocs(&self) -> Result<()> {
        let program = &self.checked;
        for imp in &program.impls {
            let tr = &program.traits[imp.trait_ref.trait_id.0];
            let mut sub = vec![imp.target_ty.clone()];
            sub.extend(imp.trait_ref.args.iter().cloned());
            for sup in &tr.supertraits {
                let req = sup.substitute_and_normalize(program, &imp.generics, &sub);
                if !imp.target_ty.implements_trait(program, &imp.generics, &req) {
                    return Err(invalid(
                        imp.span,
                        format!(
                            "impl of {} for {} requires supertrait {}",
                            tr.name,
                            imp.target_ty.display_in(program, &imp.generics),
                            req.display_in(program, &imp.generics)
                        ),
                    ));
                }
            }
            for assoc_def in &tr.assoc_types {
                if let Some((_, bound_ty)) = imp
                    .assoc_bindings
                    .iter()
                    .find(|(n, _)| *n == assoc_def.name)
                {
                    for b in &assoc_def.bounds {
                        let req = b.substitute_and_normalize(program, &imp.generics, &sub);
                        if !bound_ty.implements_trait(program, &imp.generics, &req) {
                            return Err(invalid(
                                imp.span,
                                format!(
                                    "associated type {} = {} does not satisfy bound {}",
                                    assoc_def.name,
                                    bound_ty.display_in(program, &imp.generics),
                                    req.display_in(program, &imp.generics)
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn require_debug(&self, ty: Option<&Type>, span: Span) -> Result<()> {
        if ty.is_some_and(|ty| !ty.is_debug(&self.checked)) {
            return Err(invalid(
                span,
                "a fallible main or test requires a Debug error type",
            ));
        }
        Ok(())
    }

    pub(super) fn result_in(
        &mut self,
        written: Option<&ast::Type>,
        env: &mut TypeEnv,
    ) -> Result<(Type, Option<Type>)> {
        match written {
            Some(ast::Type {
                kind: TypeKind::Result(ok, err),
                ..
            }) => Ok((self.ty_in(ok, env)?, Some(self.ty_in(err, env)?))),
            Some(ty) => Ok((self.ty_in(ty, env)?, None)),
            None => Ok((Type::Void, None)),
        }
    }

    fn check_opaque_cycles(&self) -> Result<()> {
        fn visit_type(ty: &Type, program: &CheckedProgram, state: &mut [u8]) -> Result<()> {
            if let Type::Opaque(id, _) = ty {
                visit(*id, program, state)?;
            }
            let mut result = Ok(());
            ty.map_children(|child| {
                if result.is_ok() {
                    result = visit_type(child, program, state);
                }
                Type::Void
            });
            result
        }
        fn visit(id: OpaqueId, program: &CheckedProgram, state: &mut [u8]) -> Result<()> {
            let opaque = &program.opaques[id.0];
            match state[id.0] {
                2 => return Ok(()),
                1 => {
                    return Err(invalid(
                        opaque.span,
                        "recursive opaque result has no concrete representation",
                    ));
                }
                _ => {}
            }
            state[id.0] = 1;
            visit_type(
                opaque.hidden.as_ref().expect("inferred opaque result"),
                program,
                state,
            )?;
            state[id.0] = 2;
            Ok(())
        }
        let mut state = vec![0; self.checked.opaques.len()];
        for index in 0..state.len() {
            visit(OpaqueId(index), &self.checked, &mut state)?;
        }
        Ok(())
    }

    fn opaque_result(
        &mut self,
        ty: &ast::Type,
        env: &mut TypeEnv,
        dependent: bool,
    ) -> Result<Type> {
        let TypeKind::Bound {
            mode: "opaque",
            bounds,
        } = &ty.kind
        else {
            return self.ty_in(ty, env);
        };
        let (callable, bounds) = if let [bound] = bounds.as_slice()
            && matches!(bound.kind, TypeKind::Callable { .. })
        {
            let signature = self.callable_signature(bound, env)?;
            if !signature.owned {
                return Err(invalid(
                    bound.span,
                    "an opaque callable result requires `own`",
                ));
            }
            (Some(signature), Vec::new())
        } else {
            (
                None,
                bounds
                    .iter()
                    .map(|b| self.resolve_trait_ref(b, env))
                    .collect::<Result<_>>()?,
            )
        };
        let id = OpaqueId(self.checked.opaques.len());
        self.checked.opaques.push(CheckedOpaque {
            bounds,
            callable,
            dependent,
            hidden: None,
            span: ty.span,
        });
        Ok(Type::Opaque(
            id,
            (0..env.generics.params.len()).map(Type::Param).collect(),
        ))
    }

    fn reserve_function(
        &mut self,
        decl: &ast::Decl,
        inherent_on: Option<Type>,
        impl_trait: Option<ImplId>,
        impl_generic_count: usize,
    ) -> FnId {
        let id = FnId(self.checked.functions.len());
        self.checked.functions.push(CheckedFunction {
            name: decl.name().unwrap().into(),
            accessor: None,
            inherent_on,
            impl_trait,
            impl_generic_count,
            is_pub: decl.public,
            is_builtin: false,
            generics: GenericParams::default(),
            params: Vec::new(),
            return_ty: Type::Void,
            result_header_err: None,
            from_params: Vec::new(),
            locals: Vec::new(),
            body: empty_block(decl.span),
            boundary: ffi::boundary(decl),
            may_suspend: false,
            once_captures: Vec::new(),
            span: decl.span,
        });
        id
    }

    fn header(&mut self, pending: &PendingFn<'_>) -> Result<()> {
        let DeclKind::Function(f) = &pending.decl.kind else {
            unreachable!()
        };
        let is_accessor = f.flavor == ast::FunctionFlavor::Accessor;
        if !is_accessor
            && !matches!(
                f.flavor,
                ast::FunctionFlavor::Normal
                    | ast::FunctionFlavor::Unsafe
                    | ast::FunctionFlavor::ExternC
            )
        {
            return Err(unsupported(pending.decl.span, "function flavor"));
        }
        if is_accessor {
            if pending.self_ty.is_none() || pending.impl_trait.is_some() {
                return Err(invalid(
                    pending.decl.span,
                    "an accessor must be an inherent method",
                ));
            }
            let Some(receiver) = f
                .parameters
                .first()
                .filter(|p| p.name == "self" && p.ty.is_none())
            else {
                return Err(invalid(
                    pending.decl.span,
                    "an accessor requires a self receiver",
                ));
            };
            if receiver
                .accesses
                .iter()
                .any(|a| a.intent == ast::Intent::Take)
            {
                return Err(invalid(
                    receiver.span,
                    "an accessor must borrow its receiver",
                ));
            }
            if !f.from.is_empty() || f.requires.is_some() {
                return Err(unsupported(
                    pending.decl.span,
                    "accessor from or requires clauses",
                ));
            }
        }
        if f.flavor == ast::FunctionFlavor::ExternC {
            ffi::validate_header(f, pending.self_ty.is_some(), pending.decl.span)?;
        }
        let mut env =
            TypeEnv::from_generics(pending.impl_generics.clone(), pending.self_ty.clone());
        if let Some((impl_id, trait_id, _)) = pending.impl_trait {
            env.impl_trait = Some((
                trait_id,
                self.checked.impls[impl_id.0].assoc_bindings.clone(),
            ));
        }
        let impl_base = env.generics.params.len();
        // If the binders are omitted, introduce their declaration names before resolving any
        // explicit where predicates or parameter types in this implementation.
        if f.generics.is_empty()
            && let Some((_, trait_id, method_idx)) = pending.impl_trait
        {
            for param in &self.checked.traits[trait_id.0].methods[method_idx]
                .generics
                .params
            {
                if env
                    .generics
                    .params
                    .iter()
                    .any(|other| other.name == param.name)
                {
                    return Err(invalid(
                        pending.decl.span,
                        format!(
                            "inherited method parameter {} conflicts with an impl parameter",
                            param.name,
                        ),
                    ));
                }
                env.generics.params.push(GenericParam {
                    name: param.name.clone(),
                    bounds: Vec::new(),
                    implicit: param.implicit,
                });
            }
        }
        let mut method_own =
            self.append_generics(&mut env, &f.generics, &f.predicates, pending.decl.span)?;
        if f.generics.is_empty() {
            method_own.params = env.generics.params[impl_base..].to_vec();
            method_own
                .predicates
                .retain(|(ty, _)| !matches!(ty, Type::Param(index) if *index >= impl_base));
        }

        // For trait impl methods, compute the expected substituted trait method signature.
        let expected_trait_sig = if let Some((impl_id, trait_id, method_idx)) = pending.impl_trait {
            let imp = &self.checked.impls[impl_id.0];
            let tr = &self.checked.traits[trait_id.0];
            let tm = &tr.methods[method_idx];
            if method_own.params.len() != tm.generics.params.len() {
                return Err(invalid(
                    pending.decl.span,
                    format!(
                        "impl method {} expects {} generic parameters, found {}",
                        f.name,
                        tm.generics.params.len(),
                        method_own.params.len()
                    ),
                ));
            }
            let mut sub =
                Vec::with_capacity(1 + imp.trait_ref.args.len() + method_own.params.len());
            sub.push(imp.target_ty.clone());
            sub.extend(imp.trait_ref.args.iter().cloned());
            for i in 0..method_own.params.len() {
                sub.push(Type::Param(impl_base + i));
            }
            let expected_bounds = tm
                .generics
                .params
                .iter()
                .map(|param| {
                    param
                        .bounds
                        .iter()
                        .map(|bound| {
                            bound.substitute_and_normalize(&self.checked, &env.generics, &sub)
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>();
            let expected_predicates = tm
                .generics
                .predicates
                .iter()
                .map(|(ty, bounds)| {
                    (
                        ty.substitute_and_normalize(&self.checked, &env.generics, &sub),
                        bounds
                            .iter()
                            .map(|bound| {
                                bound.substitute_and_normalize(&self.checked, &env.generics, &sub)
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>();
            let bounds_agree = |a: &[TraitRef], b: &[TraitRef]| {
                a.iter()
                    .map(|bound| bound.normalize(&self.checked, &env.generics))
                    .collect::<BTreeSet<_>>()
                    == b.iter().cloned().collect()
            };
            let predicate_set = |predicates: &[(Type, Vec<TraitRef>)]| {
                predicates
                    .iter()
                    .flat_map(|(ty, bounds)| {
                        bounds.iter().map(|bound| {
                            (
                                ty.normalize(&self.checked, &env.generics),
                                bound.normalize(&self.checked, &env.generics),
                            )
                        })
                    })
                    .collect::<BTreeSet<_>>()
            };
            if method_own
                .params
                .iter()
                .zip(&expected_bounds)
                .any(|(actual, expected)| {
                    !actual.bounds.is_empty() && !bounds_agree(&actual.bounds, expected)
                })
                || (!method_own.predicates.is_empty()
                    && predicate_set(&method_own.predicates) != predicate_set(&expected_predicates))
            {
                return Err(invalid(
                    pending.decl.span,
                    format!(
                        "impl method {} generic bounds do not match trait requirement",
                        f.name,
                    ),
                ));
            }
            for (param, bounds) in env.generics.params[impl_base..]
                .iter_mut()
                .zip(expected_bounds)
            {
                param.bounds = bounds;
            }
            for (ty, bounds) in expected_predicates {
                if let Type::Param(index) = ty {
                    env.generics.params[index].bounds.extend(bounds);
                } else {
                    env.generics.predicates.push((ty, bounds));
                }
            }
            let expected_params: Vec<CheckedParam> = tm
                .params
                .iter()
                .map(|p| CheckedParam {
                    local: p.local,
                    name: p.name.clone(),
                    intent: p.intent,
                    regions: Vec::new(),
                    ty: p
                        .ty
                        .substitute_and_normalize(&self.checked, &env.generics, &sub),
                    span: p.span,
                })
                .collect();
            let expected_ret =
                tm.return_ty
                    .substitute_and_normalize(&self.checked, &env.generics, &sub);
            let expected_err = tm
                .result_header_err
                .as_ref()
                .map(|e| e.substitute_and_normalize(&self.checked, &env.generics, &sub))
                .filter(|e| *e != Type::Never);
            Some((
                expected_params,
                expected_ret,
                expected_err,
                tm.from_params.clone(),
            ))
        } else {
            None
        };

        let (params, ret, err, from) = self.resolve_fn_signature(
            f,
            pending.decl.span,
            &mut env,
            pending.self_ty.clone(),
            expected_trait_sig.as_ref(),
            !is_accessor,
        )?;

        if pending
            .impl_trait
            .is_some_and(|(_, id, _)| id == self.checked.builtins.drop_trait)
            && (ret != Type::Void || err.is_some())
        {
            return Err(invalid(
                pending.decl.span,
                "Drop.drop must be non-fallible and non-suspending",
            ));
        }
        let (accessor, ret) = if is_accessor {
            let intent = match f.result_intent {
                Some(ast::Intent::Read) => ProjectionIntent::Read,
                Some(ast::Intent::Mut) if params[0].intent == ParamIntent::Mut => {
                    ProjectionIntent::Mut
                }
                Some(ast::Intent::Mut) => {
                    return Err(invalid(
                        params[0].span,
                        "mutable yield requires a mut receiver footprint",
                    ));
                }
                _ => {
                    return Err(invalid(
                        pending.decl.span,
                        "accessor result requires read or mut intent",
                    ));
                }
            };
            if matches!(ret, Type::Void | Type::Never) {
                return Err(invalid(
                    pending.decl.span,
                    "accessor result must describe a place type",
                ));
            }
            if err.is_some()
                || ret.is_view_in(&self.checked, &env.generics)
                || params[0].ty.is_view_in(&self.checked, &env.generics)
            {
                return Err(unsupported(
                    pending.decl.span,
                    "fallible accessors or accessors with view-bearing receivers or yielded types",
                ));
            }
            (Some(CheckedAccessor { intent, ty: ret }), Type::Void)
        } else {
            (None, ret)
        };
        let id = pending.id.0;
        let checked = &mut self.checked.functions[id];
        checked.accessor = accessor;
        checked.generics = env.generics;
        checked.params = params;
        checked.return_ty = ret;
        checked.result_header_err = err;
        checked.from_params = from;
        if checked.boundary.abi() == CallableAbi::C {
            let signature = ffi::function_signature(checked);
            ffi::validate_signature(&self.checked, &signature, pending.decl.span)?;
        }
        Ok(())
    }

    fn resolve_fn_signature(
        &mut self,
        f: &ast::Function,
        decl_span: Span,
        env: &mut TypeEnv,
        receiver: Option<Type>,
        expected_trait: Option<&FnSignature>,
        allow_opaque_result: bool,
    ) -> Result<FnSignature> {
        if let Some((expected_params, _, _, _)) = expected_trait
            && f.parameters.len() != expected_params.len()
        {
            return Err(invalid(
                decl_span,
                format!(
                    "impl method {} expects {} parameters, found {}",
                    f.name,
                    expected_params.len(),
                    f.parameters.len()
                ),
            ));
        }

        let mut names = BTreeMap::new();
        env.allow_some = expected_trait.is_none();
        let mut params = Vec::with_capacity(f.parameters.len());
        for (index, p) in f.parameters.iter().enumerate() {
            if names.insert(p.name.as_str(), index).is_some() {
                return Err(invalid(p.span, "duplicate parameter"));
            }
            if p.default.is_some() {
                return Err(unsupported(p.span, "parameter defaults"));
            }
            let regions = regions::receiver(
                &self.checked,
                p,
                receiver.as_ref(),
                expected_trait.is_some(),
            )?;
            let trait_param = expected_trait.map(|(ep, _, _, _)| &ep[index]);
            let intent = if !regions.is_empty() {
                if regions
                    .iter()
                    .any(|grant| grant.intent == ProjectionIntent::Mut)
                {
                    ParamIntent::Mut
                } else {
                    ParamIntent::Read
                }
            } else if let Some(a) = p.accesses.first() {
                match a.intent {
                    ast::Intent::Read => ParamIntent::Read,
                    ast::Intent::Mut => ParamIntent::Mut,
                    ast::Intent::Take => ParamIntent::Take,
                }
            } else if let Some(tp) = trait_param
                && p.ty.is_none()
                && p.name != "self"
            {
                tp.intent
            } else {
                ParamIntent::Read
            };
            let mut intent = intent;
            let ty = if let Some(ty) = &p.ty {
                if matches!(
                    ty.kind,
                    TypeKind::Callable {
                        mode: None | Some("mut" | "once" | "own" | "own mut" | "own once"),
                        ..
                    }
                ) {
                    if !p.accesses.is_empty() {
                        return Err(invalid(
                            p.span,
                            "declare callback invocation mode on its type, not the parameter binding",
                        ));
                    }
                    let signature = self.callable_signature(ty, env)?;
                    if signature.owned {
                        return Err(unsupported(ty.span, "owned callable parameter interfaces"));
                    }
                    if signature.mode == CallableMode::Once {
                        intent = ParamIntent::Take;
                    }
                    Type::Callable(Box::new(signature))
                } else if let TypeKind::Bound {
                    mode: "dyn",
                    bounds,
                } = &ty.kind
                {
                    self.dyn_type(bounds, env, ty.span)?
                } else {
                    self.ty_in(ty, env)?
                }
            } else if p.name == "self" {
                receiver
                    .clone()
                    .ok_or_else(|| invalid(p.span, "self is only available in methods"))?
            } else if let Some(tp) = trait_param {
                tp.ty.clone()
            } else {
                return Err(invalid(p.span, "parameter type required"));
            };
            if matches!(ty, Type::Dyn(_)) && intent == ParamIntent::Take {
                return Err(invalid(p.span, "a bare dyn parameter cannot use take"));
            }
            if let Some(tp) = trait_param {
                if intent != tp.intent {
                    return Err(invalid(
                        p.span,
                        format!(
                            "impl method parameter {} intent does not match trait requirement",
                            p.name
                        ),
                    ));
                }
                let norm_ty = ty.normalize(&self.checked, &env.generics);
                let norm_tp = tp.ty.normalize(&self.checked, &env.generics);
                if norm_ty != norm_tp {
                    return Err(invalid(
                        p.span,
                        format!(
                            "impl method parameter {} has type {}, expected {}",
                            p.name,
                            norm_ty.display_in(&self.checked, &env.generics),
                            norm_tp.display_in(&self.checked, &env.generics)
                        ),
                    ));
                }
            }
            params.push(CheckedParam {
                local: LocalId(index),
                name: p.name.clone(),
                intent,
                regions,
                ty,
                span: p.span,
            });
        }
        env.allow_some = false;

        let (ret, err) = if let Some((_, exp_ret, exp_err, _)) = expected_trait {
            if f.result.is_none() {
                (exp_ret.clone(), exp_err.clone())
            } else {
                let (r, e) = self.result_in(f.result.as_ref(), env)?;
                let nr = r.normalize(&self.checked, &env.generics);
                let ne = e
                    .as_ref()
                    .map(|ty| ty.normalize(&self.checked, &env.generics));
                let er = exp_ret.normalize(&self.checked, &env.generics);
                let ee = exp_err
                    .as_ref()
                    .map(|ty| ty.normalize(&self.checked, &env.generics));
                if nr != er || ne != ee {
                    return Err(invalid(
                        decl_span,
                        format!(
                            "impl method {} return type does not match trait requirement",
                            f.name
                        ),
                    ));
                }
                (r, e)
            }
        } else if allow_opaque_result && let Some(written) = &f.result {
            let dependent = !f.from.is_empty();
            match &written.kind {
                TypeKind::Result(ok, err) => (
                    self.opaque_result(ok, env, dependent)?,
                    Some(self.ty_in(err, env)?),
                ),
                _ => (self.opaque_result(written, env, dependent)?, None),
            }
        } else {
            self.result_in(f.result.as_ref(), env)?
        };

        let carries = ret.may_carry_view(&self.checked, &env.generics)
            || err
                .as_ref()
                .is_some_and(|ty| ty.may_carry_view(&self.checked, &env.generics));
        let mut from = Vec::new();
        let eligible = |p: &CheckedParam| {
            p.intent != ParamIntent::Take || p.ty.may_carry_view(&self.checked, &env.generics)
        };
        for name in &f.from {
            let index = *names
                .get(name.as_str())
                .ok_or_else(|| invalid(decl_span, format!("unknown from parameter {name}")))?;
            if !carries || !eligible(&params[index]) || from.contains(&index) {
                return Err(invalid(
                    decl_span,
                    format!("invalid from dependency on {name}"),
                ));
            }
            from.push(index);
        }
        if let Some((_, _, _, exp_from)) = expected_trait {
            if f.from.is_empty() {
                from = exp_from.clone();
            } else if from != *exp_from {
                return Err(invalid(
                    decl_span,
                    format!(
                        "impl method {} `from` dependencies do not match trait requirement",
                        f.name
                    ),
                ));
            }
        } else {
            if carries
                && from.is_empty()
                && params
                    .first()
                    .is_some_and(|p| p.name == "self" && eligible(p))
            {
                from.push(0);
            }
            if carries && from.is_empty() {
                let mut inputs = params.iter().enumerate().filter(|(_, p)| eligible(p));
                if let Some((index, _)) = inputs.next()
                    && inputs.next().is_none()
                {
                    from.push(index);
                }
            }
        }
        Ok((params, ret, err, from))
    }

    fn constant(&mut self, id: DeclId) -> Result<(Type, Constant)> {
        if let Some(value) = self.constants.get(&id) {
            return Ok(value.clone());
        }
        let decl = self.hir.declaration(id);
        let DeclKind::Const { ty, value, .. } = &decl.kind else {
            return Err(invalid(decl.span, "expected a constant declaration"));
        };
        if !self.active_consts.insert(id) {
            return Err(invalid(decl.span, "cyclic constant definition"));
        }
        if self.active_consts.len() > 128 {
            return Err(Diagnostic::new(
                "V1011",
                DiagClass::ImplementationLimit,
                "constant dependency depth exceeds 128",
            )
            .at(decl.span));
        }
        let mut env = TypeEnv::default();
        let ty = ty.as_ref().map(|ty| self.ty_in(ty, &mut env)).transpose()?;
        let evaluated = self.eval(value, ty.as_ref())?;
        self.active_consts.remove(&id);
        self.constants.insert(id, evaluated.clone());
        Ok(evaluated)
    }

    pub(super) fn length(&mut self, expr: &ast::Expr) -> Result<u64> {
        let (_, value) = self.eval(expr, None)?;
        as_length(value, expr.span)
    }

    fn eval(&mut self, expr: &ast::Expr, expected: Option<&Type>) -> Result<(Type, Constant)> {
        let span = expr.span;
        let (ty, value) = match &expr.kind {
            ExprKind::Literal(lit) => literal(lit, expected, false, span)?,
            ExprKind::Group(inner) => return self.eval(inner, expected),
            ExprKind::Name(_) | ExprKind::Field(..) => {
                let Some(Binding::Declaration(id)) =
                    self.lookup(span, path(expr).iter().copied())?
                else {
                    return Err(invalid(span, "unknown constant"));
                };
                self.constant(id)?
            }
            ExprKind::Unary("-", inner) if matches!(inner.kind, ExprKind::Literal(_)) => {
                let ExprKind::Literal(lit) = &inner.kind else {
                    unreachable!()
                };
                literal(lit, expected, true, span)?
            }
            ExprKind::Unary(op, inner) => {
                let (ty, value) = self.eval(inner, expected)?;
                let value = match (*op, value) {
                    ("-", Constant::Integer(n)) => n.checked_neg().map(Constant::Integer),
                    ("-", Constant::Float(n)) => Some(Constant::Float(-n)),
                    ("~", Constant::Integer(n)) => Some(Constant::Integer(bit_not(n, &ty))),
                    ("not", Constant::Bool(b)) => Some(Constant::Bool(!b)),
                    _ => None,
                }
                .ok_or_else(|| invalid(span, "invalid constant unary operation"))?;
                (ty, value)
            }
            ExprKind::Binary(op, left, right) => {
                let op = binary_op(op, span)?;
                let (ty, left) = self.eval(left, expected.filter(|_| !comparison(op)))?;
                if matches!(
                    (op, &left),
                    (BinaryOp::And, Constant::Bool(false)) | (BinaryOp::Or, Constant::Bool(true))
                ) {
                    self.eval(right, Some(&ty))?;
                    return Ok((ty, left));
                }
                let (_, right) = self.eval(right, Some(&ty))?;
                if matches!(op, BinaryOp::Shl | BinaryOp::Shr)
                    && let (Some((min, max)), Constant::Integer(shift)) =
                        (ty.integer_bounds(), &right)
                    && !(0..i128::from((max - min + 1).ilog2())).contains(shift)
                {
                    return Err(invalid(span, "constant shift count is out of range"));
                }
                let value = const_binary(op, &left, &right)
                    .ok_or_else(|| invalid(span, "invalid or overflowing constant operation"))?;
                let value = match value {
                    Constant::Float(n) if ty == Type::F32 => Constant::Float(f64::from(n as f32)),
                    value => value,
                };
                (if comparison(op) { Type::Bool } else { ty }, value)
            }
            ExprKind::Call(callee, args) => {
                let ExprKind::Field(base, name) = &callee.kind else {
                    return Err(unsupported(span, "constant call"));
                };
                let [arg] = args.as_slice() else {
                    return Err(invalid(span, "constant conversion requires one argument"));
                };
                let ExprKind::Name(target) = &base.kind else {
                    return Err(unsupported(span, "constant call"));
                };
                let Some(target_ty) = scalar(target) else {
                    return Err(unsupported(span, "constant call"));
                };
                if name != "from"
                    || arg.name.is_some()
                    || self.lookup(span, [target.as_str()].into_iter())?.is_some()
                {
                    return Err(unsupported(span, "constant call"));
                }
                let (_, value) = self.eval(&arg.value, None)?;
                let Constant::Integer(n) = value else {
                    return Err(invalid(span, "constant conversion requires integer types"));
                };
                check_integer(&target_ty, n, span)?;
                (target_ty, value)
            }
            _ => return Err(unsupported(span, "constant expression")),
        };
        expect(&self.checked, span, &ty, expected)?;
        if let Constant::Integer(value) = value {
            check_integer(&ty, value, span)?;
        }
        Ok((ty, value))
    }

    /// Collect all traits currently in scope for dot-method resolution in `file`.
    /// Note (Ch 1): A module alias alone brings none of its traits into scope.
    pub(super) fn traits_in_scope(&self, file: FileId) -> Vec<TraitId> {
        let mut traits = Vec::new();
        let mut push = |id: TraitId| {
            if !traits.contains(&id) {
                traits.push(id);
            }
        };
        let b = self.checked.builtins;
        // Prelude traits
        for id in [
            b.copy_trait,
            b.clone_trait,
            b.equal_trait,
            b.hash_trait,
            b.order_trait,
            b.debug_trait,
            b.display_trait,
            b.text_sink_trait,
            b.drop_trait,
        ] {
            push(id);
        }
        let hir_file = &self.hir.files[&file];
        let module = &self.hir.modules[&hir_file.module];
        // Declarations in current module
        for &decl_id in module.declarations.values() {
            if let Some(Declaration::Trait(id)) = self.declarations.get(&decl_id) {
                push(*id);
            }
        }
        // Explicit imports in file and exports in module (NOT module aliases!)
        for binding in hir_file.imports.values().chain(module.exports.values()) {
            match binding {
                Binding::Declaration(id) => {
                    if let Some(Declaration::Trait(tid)) = self.declarations.get(id) {
                        push(*tid);
                    }
                }
                Binding::Standard(path) => {
                    if let Some(Declaration::Trait(tid)) = self.resolve_standard(path) {
                        push(tid);
                    }
                }
                Binding::Module(_) => {}
            }
        }
        // Wildcard imports (transitively through wildcard-imported modules)
        let mut pending: Vec<&Binding> =
            hir_file.wildcards.iter().chain(&module.wildcards).collect();
        let mut visited = BTreeSet::new();
        while let Some(binding) = pending.pop() {
            match binding {
                Binding::Module(path) if visited.insert(path) => {
                    let target = &self.hir.modules[path];
                    for exp in target.exports.values() {
                        match exp {
                            Binding::Declaration(id) => {
                                if let Some(Declaration::Trait(tid)) = self.declarations.get(id) {
                                    push(*tid);
                                }
                            }
                            Binding::Standard(std_path) => {
                                if let Some(Declaration::Trait(tid)) =
                                    self.resolve_standard(std_path)
                                {
                                    push(tid);
                                }
                            }
                            Binding::Module(_) => {}
                        }
                    }
                    pending.extend(&target.wildcards);
                }
                Binding::Standard(path) if path.as_slice() == ["io"] => {
                    push(b.write_trait);
                    push(b.output_trait);
                    push(b.progress_write_trait);
                }
                _ => {}
            }
        }
        traits
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DeclarationKey {
    Struct(StructId),
    Enum(EnumId),
}

pub(super) fn payload_types(payload: &VariantPayload) -> Vec<&Type> {
    match payload {
        VariantPayload::Unit => Vec::new(),
        VariantPayload::Tuple(types) => types.iter().collect(),
        VariantPayload::Record(fields) => fields.iter().map(|field| &field.ty).collect(),
    }
}

pub(super) fn scalar(name: &str) -> Option<Type> {
    Some(match name {
        "bool" => Type::Bool,
        "int" => Type::Int,
        "uint" => Type::UInt,
        "i8" => Type::I8,
        "i16" => Type::I16,
        "i32" => Type::I32,
        "i64" => Type::I64,
        "u8" => Type::U8,
        "u16" => Type::U16,
        "u32" => Type::U32,
        "u64" => Type::U64,
        "f32" => Type::F32,
        "f64" => Type::F64,
        "Str" => Type::Str,
        "NumericError" => Type::NumericError,
        "SliceError" => Type::SliceError,
        _ => return None,
    })
}

pub(super) fn path(expr: &ast::Expr) -> Vec<&str> {
    match &expr.kind {
        ExprKind::Name(name) => vec![name],
        ExprKind::Field(base, name) => {
            let mut path = path(base);
            if !path.is_empty() {
                path.push(name);
            }
            path
        }
        _ => Vec::new(),
    }
}

fn as_length(value: Constant, span: Span) -> Result<u64> {
    if let Constant::Integer(n) = value
        && (0..=isize::MAX as i128).contains(&n)
    {
        return Ok(n as u64);
    }
    Err(invalid(
        span,
        "array length must be a nonnegative integer constant within int range",
    ))
}

pub(super) fn expect(
    program: &CheckedProgram,
    span: Span,
    actual: &Type,
    expected: Option<&Type>,
) -> Result<()> {
    expect_in(program, &GenericParams::default(), span, actual, expected)
}

pub(super) fn param_intent(intent: Option<ast::Intent>) -> ParamIntent {
    match intent {
        Some(ast::Intent::Mut) => ParamIntent::Mut,
        Some(ast::Intent::Take) => ParamIntent::Take,
        None | Some(ast::Intent::Read) => ParamIntent::Read,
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

pub(super) fn is_number(ty: &Type) -> bool {
    ty.integer_bounds().is_some() || matches!(ty, Type::F32 | Type::F64)
}

fn check_integer(ty: &Type, n: i128, span: Span) -> Result<()> {
    if ty
        .integer_bounds()
        .is_some_and(|(min, max)| (min..=max).contains(&n))
    {
        Ok(())
    } else {
        Err(invalid(span, "integer value is out of range for its type"))
    }
}

pub(super) fn literal(
    lit: &Literal,
    expected: Option<&Type>,
    negative: bool,
    span: Span,
) -> Result<(Type, Constant)> {
    let sign = if negative { -1 } else { 1 };
    let suffix_type =
        |name: &str| scalar(name).ok_or_else(|| invalid(span, "unknown numeric suffix"));
    Ok(match lit {
        Literal::Integer {
            digits,
            radix,
            suffix,
        } => {
            let ty = suffix
                .as_deref()
                .map(suffix_type)
                .transpose()?
                .or_else(|| expected.filter(|ty| ty.integer_bounds().is_some()).cloned())
                .unwrap_or(Type::Int);
            let n = i128::from_str_radix(digits, *radix)
                .map_err(|_| invalid(span, "integer literal is out of range"))?
                * sign;
            check_integer(&ty, n, span)?;
            (ty, Constant::Integer(n))
        }
        Literal::Float { digits, suffix } => {
            let ty = suffix
                .as_deref()
                .map(suffix_type)
                .transpose()?
                .or_else(|| {
                    expected
                        .filter(|ty| matches!(ty, Type::F32 | Type::F64))
                        .cloned()
                })
                .unwrap_or(Type::F64);
            let n = digits
                .parse::<f64>()
                .map_err(|_| invalid(span, "invalid float literal"))?
                * sign as f64;
            let n = if ty == Type::F32 {
                f64::from(n as f32)
            } else {
                n
            };
            if !n.is_finite() || !matches!(ty, Type::F32 | Type::F64) {
                return Err(invalid(span, "float literal is out of range for its type"));
            }
            (ty, Constant::Float(n))
        }
        _ if negative => return Err(invalid(span, "expected a numeric operand")),
        Literal::Byte(byte) => (Type::U8, Constant::Integer(i128::from(*byte))),
        Literal::Bool(value) => (Type::Bool, Constant::Bool(*value)),
        Literal::Text(value) => (Type::Str, Constant::Str(value.clone())),
        Literal::Bytes(bytes) => (
            Type::Span(Box::new(Type::U8)),
            Constant::Bytes(bytes.clone()),
        ),
    })
}

pub(super) fn binary_op(op: &str, span: Span) -> Result<BinaryOp> {
    use BinaryOp::*;
    Ok(match op {
        "+" => Add,
        "-" => Sub,
        "*" => Mul,
        "/" => Div,
        "%" => Rem,
        "<<" => Shl,
        ">>" => Shr,
        "&" => BitAnd,
        "|" => BitOr,
        "^" => BitXor,
        "==" => Eq,
        "!=" => Ne,
        "<" => Lt,
        "<=" => Le,
        ">" => Gt,
        ">=" => Ge,
        "and" => And,
        "or" => Or,
        _ => return Err(unsupported(span, "operator")),
    })
}

pub(super) fn comparison(op: BinaryOp) -> bool {
    matches!(
        op,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge
    )
}

fn bit_not(n: i128, ty: &Type) -> i128 {
    let Some((0, max)) = ty.integer_bounds() else {
        return !n;
    };
    max ^ n
}

fn const_binary(op: BinaryOp, left: &Constant, right: &Constant) -> Option<Constant> {
    use BinaryOp::*;
    use Constant::*;
    if let (Integer(a), Integer(b)) = (left, right) {
        return Some(match op {
            Add => Integer(a.checked_add(*b)?),
            Sub => Integer(a.checked_sub(*b)?),
            Mul => Integer(a.checked_mul(*b)?),
            Div => Integer(a.checked_div(*b)?),
            Rem => Integer(a.checked_rem(*b)?),
            Shl => {
                let shift = u32::try_from(*b).ok()?;
                Integer(a.checked_shl(shift).filter(|n| n >> shift == *a)?)
            }
            Shr => Integer(a.checked_shr(u32::try_from(*b).ok()?)?),
            BitAnd => Integer(a & b),
            BitOr => Integer(a | b),
            BitXor => Integer(a ^ b),
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return None,
        });
    }
    if let (Float(a), Float(b)) = (left, right) {
        return Some(match op {
            Add => Float(a + b),
            Sub => Float(a - b),
            Mul => Float(a * b),
            Div => Float(a / b),
            Eq => Bool(a == b),
            Ne => Bool(a != b),
            Lt => Bool(a < b),
            Le => Bool(a <= b),
            Gt => Bool(a > b),
            Ge => Bool(a >= b),
            _ => return None,
        });
    }
    match (op, left, right) {
        (Eq, a, b) => Some(Bool(a == b)),
        (Ne, a, b) => Some(Bool(a != b)),
        (And, Bool(a), Bool(b)) => Some(Bool(*a && *b)),
        (Or, Bool(a), Bool(b)) => Some(Bool(*a || *b)),
        _ => None,
    }
}
