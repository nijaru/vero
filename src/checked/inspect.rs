//! Presentation of the interface and operation facts from the checked program.

use super::*;
use super::{regions, transfer};
use crate::diag::{Diagnostic, Result, SourceMap};
use serde_json::{Value, json};
use std::path::Path;

mod layout;
mod representation;
mod source;
pub(crate) use source::*;

#[derive(Clone, Copy, Debug)]
pub enum Selection<'a> {
    Module,
    Declaration(&'a str),
    Position {
        file: &'a Path,
        line: usize,
        col: usize,
    },
}

#[derive(Clone, Copy, Debug, serde::Serialize)]
pub enum Format {
    Mir { json: bool, opt: Option<u8> },
    Llvm { json: bool, opt: Option<u8> },
    Layout { json: bool },
    Human,
    Json,
    Api,
    Public,
}

pub fn render(
    program: &CheckedProgram,
    module: &Path,
    sources: &SourceMap,
    selection: Selection<'_>,
    format: Format,
) -> Result<String> {
    let module = program
        .modules
        .iter()
        .find(|m| m.path == module)
        .ok_or_else(|| Diagnostic::invalid("V1020", "checked module is absent"))?;
    match format {
        Format::Mir { json, opt } => {
            return representation::render(program, module, selection, json, opt);
        }
        Format::Llvm { json, opt } => {
            let id = match selection {
                Selection::Module => None,
                _ => representation::functions(program, module, selection)?
                    .into_keys()
                    .next(),
            };
            return crate::backend::inspect_llvm(program, sources, id, opt, json);
        }
        Format::Layout { json } => return layout::render(program, module, selection, json),
        _ => {}
    }
    if let Selection::Position { file, line, col } = selection {
        if matches!(format, Format::Api) {
            return Err(Diagnostic::invalid(
                "V1020",
                "--api describes the public interface; use --json with --at",
            ));
        }
        let expr = module
            .files
            .iter()
            .find(|&&id| sources.get(id).path == file)
            .and_then(|&id| {
                let offset = sources.get(id).byte_offset(line, col)?;
                expression_at(program, id, offset as u32)
            })
            .ok_or_else(|| {
                Diagnostic::invalid("V1020", "no checked expression at that position")
            })?;
        return Ok(match operation(program, expr, sources, format) {
            Value::String(human) => human,
            value => value.to_string(),
        });
    }

    let api = matches!(format, Format::Api);
    let public = api || matches!(format, Format::Public);
    let human = matches!(format, Format::Human | Format::Public);
    let names = Names {
        program,
        qualify: (public || human).then_some(module),
        public,
        human,
    };
    let mut entries = if public {
        module.exports.clone()
    } else {
        declarations(program, module)
    };
    let is_net = |ty: &Type| matches!(ty, Type::Struct(id, _) if program.builtins.net.is_some_and(|net| net.contains(*id)));
    if public {
        for (i, f) in program.functions.iter().enumerate() {
            if f.is_pub
                && let Some(owner) = &f.inherent_on
                && (!f.is_builtin || is_net(owner))
            {
                for (name, decl) in &module.exports {
                    if matches!((owner, decl), (Type::Struct(a, _), Declaration::Struct(b)) if a == b)
                        || matches!((owner, decl), (Type::Enum(a, _), Declaration::Enum(b)) if a == b)
                    {
                        entries
                            .push((format!("{name}.{}", f.name), Declaration::Function(FnId(i))));
                    }
                }
            }
        }
    }
    if let Selection::Declaration(name) = selection {
        entries.retain(|(entry, _)| entry == name);
    }
    if public {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, decl)| {
            let mut entry = declaration(names, name, *decl);
            if let Declaration::Function(id) = *decl {
                names.add_effects(&mut entry, id, "", &program.functions[id.0].params);
            }
            if api
                && let Some((name, span)) = source::declaration_site(program, *decl)
                && let Some(owner) = module_for_file(program, span.file)
            {
                entry["origin"] = json!([owner.package_id, owner.module_id, name]);
            }
            entry
        })
        .collect();
    let mut impls: Vec<_> = program
        .impls
        .iter()
        .filter_map(|imp| {
            if !matches!(selection, Selection::Module) || (public && !impl_is_public(program, imp))
            {
                return None;
            }
            if module.files.contains(&imp.span.file) {
                return Some(render_impl(names, imp, None));
            }
            // Builtin socket impls belong to the public surface of a net type
            // re-export, not to the re-exporting source file's declarations.
            if public
                && is_net(&imp.target_ty)
                && let Type::Struct(id, _) = imp.target_ty
            {
                return module.exports.iter().find_map(|(name, decl)| {
                    matches!(decl, Declaration::Struct(exported) if *exported == id)
                        .then(|| render_impl(names, imp, Some(name)))
                });
            }
            None
        })
        .collect();
    if public {
        impls.sort_by_cached_key(Value::to_string);
    }
    let tests: Vec<_> = program
        .tests
        .iter()
        .filter(|test| {
            !public
                && module.files.contains(&test.span.file)
                && match selection {
                    Selection::Module => true,
                    Selection::Declaration(name) => name == test.name,
                    Selection::Position { .. } => false,
                }
        })
        .map(|test| {
            let signature = format!(
                "test {} -> void{}",
                json!(test.name),
                test.err_ty.as_ref().map_or(String::new(), |ty| format!(
                    " ! {}",
                    ty.display_name(program)
                ))
            );
            json!({ "kind": "test", "name": test.name, "id": test.id_json, "signature": signature })
        })
        .collect();
    if let Selection::Declaration(name) = selection
        && entries.is_empty()
        && tests.is_empty()
    {
        return Err(Diagnostic::invalid(
            "V1020",
            format!("no checked declaration named {name}"),
        ));
    }
    if human {
        return Ok(entries
            .iter()
            .chain(&impls)
            .chain(&tests)
            .map(|entry| {
                let mut text = entry["signature"]
                    .as_str()
                    .or_else(|| entry["name"].as_str())
                    .unwrap()
                    .to_owned();
                let methods = if entry["kind"] == "impl" {
                    &entry["method_effects"]
                } else {
                    &entry["methods"]
                };
                if let Some(methods) = methods.as_array()
                    && (entry["kind"] == "trait"
                        || methods.iter().any(|m| m["signature"].is_string()))
                {
                    text.push_str(" {");
                    for method in methods {
                        if let Some(signature) = method["signature"].as_str() {
                            text.push_str("\n    ");
                            text.push_str(signature);
                            if entry["kind"] == "trait" {
                                show_suspension(&mut text, method);
                            }
                        }
                    }
                    text.push_str("\n}");
                }
                show_suspension(&mut text, entry);
                if entry["view"] == true {
                    show_loan_carriers(&mut text, &entry["loan_carriers"]);
                }
                show_transfer_markers(
                    &mut text,
                    transfer::Facts {
                        transfer: entry["transfer"] == true,
                        zeroable: entry["zeroable"] == true,
                    },
                );
                if let Some(variants) = entry["variants"].as_array() {
                    text.push_str(" {");
                    for variant in variants {
                        text.push_str("\n    ");
                        text.push_str(variant.as_str().unwrap());
                        text.push(',');
                    }
                    text.push_str("\n}");
                }
                text
            })
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut artifact = json!({
        "schema_version": 1, "package_id": module.package_id, "module_id": module.module_id,
        "declarations": entries,
    });
    if !impls.is_empty() {
        artifact["impls"] = json!(impls);
    }
    if !module.module_exports.is_empty() && matches!(selection, Selection::Module) {
        artifact["module_exports"] = json!(module.module_exports);
    }
    if !api {
        artifact["tests"] = json!(tests);
    }
    // The cached answer, dependency digest and CLI use the same bytes.
    Ok(if api {
        format!("{artifact:#}")
    } else {
        artifact.to_string()
    })
}

fn impl_is_public(program: &CheckedProgram, imp: &CheckedImpl) -> bool {
    let trait_pub = program.traits[imp.trait_ref.trait_id.0].is_pub;
    let target_pub = match &imp.target_ty {
        Type::Struct(id, _) => program.structs[id.0].is_pub,
        Type::Enum(id, _) => program.enums[id.0].is_pub,
        _ => true,
    };
    trait_pub && target_pub
}

fn additional_capabilities(f64: bool) -> &'static [&'static str] {
    if f64 { &["f64"] } else { &[] }
}

fn method_flavor(additions: Option<AdditionalCapabilities>) -> &'static str {
    match additions {
        Some(caps) if caps.f64 => "portable[f64] fn",
        Some(_) => "portable fn",
        None => "fn",
    }
}

fn render_impl(names: Names<'_>, imp: &CheckedImpl, exported_name: Option<&str>) -> Value {
    let program = names.program;
    let gen_str = format_generics(&names, &imp.generics, 0);
    let tr = names.bound(&imp.generics, &imp.trait_ref);
    let target = exported_name.map_or_else(
        || {
            if names.qualify.is_some() {
                names.ty(&imp.generics, &imp.target_ty)
            } else {
                nominal_display(program, &imp.generics, &imp.target_ty)
            }
        },
        str::to_owned,
    );
    let assocs: Vec<_> = imp
        .assoc_bindings
        .iter()
        .map(|(n, ty)| json!({"name": n, "type": names.ty(&imp.generics, ty)}))
        .collect();
    let methods: Vec<_> = imp.methods.iter().map(|(n, _)| json!(n)).collect();
    let method_effects: Vec<_> = program.traits[imp.trait_ref.trait_id.0]
        .methods
        .iter()
        .filter_map(|method| {
            let id = imp
                .methods
                .iter()
                .find_map(|(n, id)| (n == &method.name).then_some(*id));
            let inherited = id.is_none();
            let id = id.or(method.default_body)?;
            let f = &program.functions[id.0];
            let additions = program.portable_functions.contains(&id).then_some(program.gpu.additions(id));
            let mut effects = json!({"name": method.name, "may_suspend": f.may_suspend,
                "portable": additions.is_some(), "additional_capabilities": additional_capabilities(additions.is_some_and(|c| c.f64))});
            names.add_effects(&mut effects, id, "", &method.params);
            // Inherited methods already appear on the trait. Show an override
            // when it publishes a more specific result or a lending contract.
            if !inherited && (additions != method.portable || f.from_sources != method.from_sources || !f.lending.0.is_empty()) {
                let g = &f.generics;
                let generics = format_generics(&names, g, imp.generics.params.len());
                let params = method_params(&names, g, &f.params, &f.lending);
                let err = f.result_header_err.as_ref();
                let result =
                    result_signature(&names, g, &f.return_ty, err, &f.params, &f.from_sources)
                        + &f.lending.display(None, &f.params);
                let flavor = method_flavor(additions);
                effects["signature"] = json!(format!(
                    "{flavor} {}{generics}({params}) -> {result}",
                    method.name
                ));
                effects["from_sources"] = json!(result_sources_json(
                    &names,
                    g,
                    &f.return_ty,
                    err,
                    &f.params,
                    &f.from_sources
                ));
            }
            if !f.lending.0.is_empty() {
                effects["parameters"] = json!(f.params.iter().map(|p| &p.name).collect::<Vec<_>>());
                effects["lending"] = json!(f.lending.0.keys().map(|&input| json!({
                    "parameter": input, "contract": f.lending.display(input, &f.params).trim()
                })).collect::<Vec<_>>());
            }
            Some(effects)
        })
        .collect();
    json!({
        "kind": "impl",
        "signature": format!("impl{gen_str} {tr} for {target}"),
        "trait": tr,
        "target": target,
        "predicates": format_predicates(&names, &imp.generics),
        "assoc_types": assocs,
        "methods": methods,
        "method_effects": method_effects,
    })
}

fn format_generics(names: &Names<'_>, generics: &GenericParams, skip: usize) -> String {
    let explicit: Vec<String> = generics
        .params
        .iter()
        .skip(skip)
        .filter(|p| !p.implicit)
        .map(|p| {
            let mut binder = if let Some(ty) = &p.const_ty {
                format!("const {}: {}", p.name, names.ty(generics, ty))
            } else if p.bounds.is_empty() {
                p.name.clone()
            } else {
                let bounds = p
                    .bounds
                    .iter()
                    .map(|b| names.bound(generics, b))
                    .collect::<Vec<_>>()
                    .join(" + ");
                format!("{}: {bounds}", p.name)
            };
            if let Some(default) = &p.default {
                binder.push_str(" = ");
                binder.push_str(&names.ty(generics, default));
            }
            binder
        })
        .collect();
    if explicit.is_empty() {
        String::new()
    } else {
        format!("[{}]", explicit.join(", "))
    }
}

fn where_clause(predicates: &[String]) -> String {
    if predicates.is_empty() {
        String::new()
    } else {
        format!(" where {}", predicates.join(", "))
    }
}

fn format_predicates(names: &Names<'_>, generics: &GenericParams) -> Vec<String> {
    generics
        .predicates
        .iter()
        .map(|(ty, bounds)| {
            let bounds = bounds
                .iter()
                .map(|bound| names.bound(generics, bound))
                .collect::<Vec<_>>()
                .join(" + ");
            format!("{}: {bounds}", names.ty(generics, ty))
        })
        .collect()
}

fn declarations(program: &CheckedProgram, module: &CheckedModule) -> Vec<(String, Declaration)> {
    let mut entries = module.exports.clone();
    let mut add = |span: Span, name: &str, decl| {
        if module.files.contains(&span.file) && !entries.iter().any(|(entry, _)| entry == name) {
            entries.push((name.into(), decl));
        }
    };
    for (&id, item) in &program.aliases {
        add(item.span, &item.name, Declaration::Alias(id));
    }
    for (i, item) in program.structs.iter().enumerate() {
        add(item.span, &item.name, Declaration::Struct(StructId(i)));
    }
    for (i, item) in program.enums.iter().enumerate() {
        if !item.is_builtin {
            add(item.span, &item.name, Declaration::Enum(EnumId(i)));
        }
    }
    for (i, item) in program.traits.iter().enumerate() {
        if !item.is_builtin {
            add(item.span, &item.name, Declaration::Trait(TraitId(i)));
        }
    }
    for (i, item) in program.consts.iter().enumerate() {
        add(item.span, &item.name, Declaration::Const(ConstId(i)));
    }
    for (id, name) in module_function_names(program, module) {
        add(
            program.functions[id.0].span,
            &name,
            Declaration::Function(id),
        );
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

pub(crate) fn function_name(program: &CheckedProgram, id: FnId) -> String {
    function_name_with(program, id, 0)
}

pub(crate) fn module_function_names(
    program: &CheckedProgram,
    module: &CheckedModule,
) -> std::collections::BTreeMap<FnId, String> {
    let mut counts: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut ids = Vec::new();
    for (i, item) in program.functions.iter().enumerate() {
        if item.is_builtin || !module.files.contains(&item.span.file) {
            continue;
        }
        let id = FnId(i);
        let base = function_name(program, id);
        *counts.entry(base).or_default() += 1;
        ids.push(id);
    }
    let mut qualified_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for &id in &ids {
        let base = function_name(program, id);
        if counts[&base] > 1 {
            *qualified_counts
                .entry(function_name_with(program, id, 1))
                .or_default() += 1;
        }
    }
    let mut result = std::collections::BTreeMap::new();
    for id in ids {
        let base = function_name(program, id);
        let name = if counts[&base] > 1 {
            let mod_qualified = function_name_with(program, id, 1);
            if qualified_counts[&mod_qualified] > 1 {
                function_name_with(program, id, 2)
            } else {
                mod_qualified
            }
        } else {
            base
        };
        result.insert(id, name);
    }
    result
}

// Use the shortest checked identity that distinguishes homonyms, including
// equal module paths in different packages. Recurse through generic arguments.
pub(super) fn nominal_display(
    program: &CheckedProgram,
    generics: &GenericParams,
    ty: &Type,
) -> String {
    ty.display_with_generics(
        program,
        generics,
        false,
        &|ty| {
            let (name, span, args) = match ty {
                Type::Struct(id, args) => {
                    let item = &program.structs[id.0];
                    (&item.name, item.span, args)
                }
                Type::Enum(id, args) => {
                    let item = &program.enums[id.0];
                    (&item.name, item.span, args)
                }
                _ => return None,
            };
            let owner = module_for_file(program, span.file)?;
            let mut others = program
                .structs
                .iter()
                .map(|s| (&s.name, s.span))
                .chain(program.enums.iter().map(|e| (&e.name, e.span)))
                .filter(|(n, s)| *n == name && s.file != span.file)
                .filter_map(|(_, s)| module_for_file(program, s.file))
                .peekable();
            others.peek()?;
            // The root module is already a dot. Keep it explicit so its
            // selector differs from the ambiguous unqualified spelling.
            let module = match owner.module_id.as_str() {
                "." => "",
                path => path,
            };
            let mut label = if others.any(|m| m.module_id == owner.module_id) {
                format!("{}::{module}.{name}", owner.package_id.display())
            } else {
                format!("{module}.{name}")
            };
            if !args.is_empty() {
                let args = args
                    .iter()
                    .map(|a| nominal_display(program, generics, a))
                    .collect::<Vec<_>>()
                    .join(", ");
                label.push_str(&format!("[{args}]"));
            }
            Some(label)
        },
        &|id| program.traits[id.0].name.clone(),
    )
}

fn function_name_with(program: &CheckedProgram, id: FnId, qualify_trait: u8) -> String {
    let item = &program.functions[id.0];
    let display = |ty: &Type| {
        if qualify_trait == 0 {
            ty.display_in(program, &item.generics)
        } else {
            nominal_display(program, &item.generics, ty)
        }
    };
    let trait_label = |tr: &CheckedTrait, args: &[Type]| -> String {
        let level = if qualify_trait != 0
            && program
                .traits
                .iter()
                .any(|other| other.name == tr.name && other.span.file != tr.span.file)
        {
            qualify_trait
        } else {
            0
        };
        let base = match level {
            0 => tr.name.clone(),
            1 => module_for_file(program, tr.span.file).map_or_else(
                || tr.name.clone(),
                |owner| format!("{}.{}", owner.module_id, tr.name),
            ),
            _ => module_for_file(program, tr.span.file).map_or_else(
                || tr.name.clone(),
                |owner| {
                    format!(
                        "{}::{}.{}",
                        owner.package_id.display(),
                        owner.module_id,
                        tr.name
                    )
                },
            ),
        };
        if args.is_empty() {
            base
        } else {
            let rendered = args.iter().map(display).collect::<Vec<_>>().join(", ");
            format!("{base}[{rendered}]")
        }
    };
    let name = match program.function_owner(id) {
        FunctionOwner::Free => return item.name.clone(),
        FunctionOwner::Default(tr) => trait_label(tr, &[]),
        FunctionOwner::Implementation(imp) => {
            let tr = &program.traits[imp.trait_ref.trait_id.0];
            format!(
                "{} for {}",
                trait_label(tr, &imp.trait_ref.args),
                display(&imp.target_ty)
            )
        }
        FunctionOwner::Inherent(ty) => match ty {
            Type::Struct(id, _) => program.structs[id.0].name.clone(),
            Type::Enum(id, _) => program.enums[id.0].name.clone(),
            _ => ty.display_in(program, &item.generics),
        },
    };
    format!("{name}.{}", item.name)
}

fn module_for_file(program: &CheckedProgram, file: FileId) -> Option<&CheckedModule> {
    program.modules.iter().find(|m| m.files.contains(&file))
}

// Identically spelled public types from different modules must not collapse
// to the same API. The qualified form contains no session-local IDs or spans.
#[derive(Clone, Copy)]
struct Names<'a> {
    program: &'a CheckedProgram,
    qualify: Option<&'a CheckedModule>,
    public: bool,
    human: bool,
}

impl<'a> Names<'a> {
    fn local(program: &'a CheckedProgram) -> Self {
        Self {
            program,
            qualify: None,
            public: false,
            human: false,
        }
    }

    fn qualified(&self, module: &CheckedModule, span: Span, name: &str) -> String {
        if let Some(owner) = module_for_file(self.program, span.file)
            && owner.path != module.path
        {
            if self.human {
                let route = owner
                    .stable_path
                    .strip_suffix("::.")
                    .unwrap_or(&owner.stable_path);
                format!("{route}::{name}")
            } else {
                format!("{}::{name}", json!([owner.package_id, owner.module_id]))
            }
        } else {
            name.into()
        }
    }

    fn add_effects(
        &self,
        entry: &mut Value,
        id: FnId,
        prefix: &str,
        public_params: &[CheckedParam],
    ) {
        let f = &self.program.functions[id.0];
        entry[format!("{prefix}may_park")] = json!(f.may_park);
        entry[format!("{prefix}may_block")] = json!(f.may_block);
        let Some(effects) = self.program.conditional_effects.get(&id) else {
            return;
        };
        let mut requirements = Vec::new();
        for &(index, ref requirement) in &effects.requirements {
            let parameter = match requirement {
                EffectRequirement::Callback => &public_params[index].name,
                _ => {
                    let generic = &f.generics.params[index];
                    // `some Trait` introduces an unnamed type parameter.
                    if generic.implicit
                        && let Some(p) = f.params.iter().find(|p| p.ty.contains_param(index))
                    {
                        &p.name
                    } else {
                        &generic.name
                    }
                }
            };
            requirements.push(match requirement {
                EffectRequirement::Callback => json!({"kind": "callback", "parameter": parameter}),
                EffectRequirement::Drop => json!({"kind": "drop", "parameter": parameter}),
                EffectRequirement::Method(tr, method) => json!({
                    "kind": "method", "parameter": parameter, "trait": self.bound(&f.generics, tr),
                    "method": self.program.traits[tr.trait_id.0].methods[*method].name,
                }),
            });
        }
        // Neither the order of calls in a private body nor local trait IDs
        // should determine the order of the published requirements.
        requirements.sort_by(|a, b| {
            let keys = ["parameter", "kind", "trait", "method"];
            keys.map(|key| a[key].as_str())
                .cmp(&keys.map(|key| b[key].as_str()))
        });
        entry[format!("{prefix}conditional_effects")] = json!({
            "parks": effects.parks, "blocks": effects.blocks, "requirements": requirements,
        });
    }

    fn trait_name(&self, id: TraitId) -> String {
        let tr = &self.program.traits[id.0];
        match self.qualify {
            Some(module) if tr.is_pub || !self.public => self.qualified(module, tr.span, &tr.name),
            Some(_) if !tr.is_builtin => "opaque".into(),
            _ => tr.name.clone(),
        }
    }

    fn ty(&self, generics: &GenericParams, ty: &Type) -> String {
        ty.display_with_generics(
            self.program,
            generics,
            self.public,
            &|ty| {
                let module = self.qualify?;
                let (name, public, span, args) = match ty {
                    Type::Struct(id, args) => {
                        let item = &self.program.structs[id.0];
                        (&item.name, item.is_pub, item.span, args)
                    }
                    Type::Enum(id, args) => {
                        let item = &self.program.enums[id.0];
                        (&item.name, item.is_pub, item.span, args)
                    }
                    _ => return None,
                };
                if self.public && !public {
                    return Some("opaque".into());
                }
                let mut name = self.qualified(module, span, name);
                if !args.is_empty() {
                    let args = args
                        .iter()
                        .map(|arg| self.ty(generics, arg))
                        .collect::<Vec<_>>()
                        .join(", ");
                    name.push_str(&format!("[{args}]"));
                }
                Some(name)
            },
            &|id| self.trait_name(id),
        )
    }

    fn variant_signature(&self, g: &GenericParams, variant: &CheckedVariant) -> String {
        let name = &variant.name;
        match &variant.payload {
            VariantPayload::Unit => name.clone(),
            VariantPayload::Tuple(types) => {
                let args = types
                    .iter()
                    .map(|ty| self.ty(g, ty))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{name}({args})")
            }
            VariantPayload::Record(fields) => {
                let args = fields
                    .iter()
                    .filter(|f| !self.public || f.is_pub)
                    .map(|f| format!("{}: {}", f.name, self.ty(g, &f.ty)))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{name} {{ {args} }}")
            }
        }
    }

    fn bound(&self, generics: &GenericParams, bound: &TraitRef) -> String {
        bound.display_with(&|id| self.trait_name(id), &|ty| self.ty(generics, ty))
    }
}

fn method_params(
    names: &Names<'_>,
    g: &GenericParams,
    params: &[CheckedParam],
    lending: &LendingContract,
) -> String {
    params
        .iter()
        .map(|p| {
            let intent = match p.intent {
                ParamIntent::Read | ParamIntent::RangeRead => "",
                ParamIntent::Mut | ParamIntent::RangeMut => "mut ",
                ParamIntent::Take => "take ",
            };
            let ty = p.intent.parameter_type(&p.ty, |ty| names.ty(g, ty));
            let mut text = format!("{intent}{}: {ty}", p.name);
            let writebacks: Vec<_> = p.writeback_from.iter().map(|s| s.display(params)).collect();
            match writebacks.as_slice() {
                [] => {}
                [name] => text.push_str(&format!(" <= {name}")),
                names => text.push_str(&format!(" <= ({})", names.join(", "))),
            }
            text.push_str(&lending.display(Some(p.local.0), params));
            text
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn result_signature(
    names: &Names<'_>,
    g: &GenericParams,
    ret: &Type,
    err: Option<&Type>,
    params: &[CheckedParam],
    sources: &[DependencySource],
) -> String {
    types::ResultDisplay {
        program: names.program,
        generics: g,
        public: names.public,
        sources,
        needs_bound: &|ty| !params.is_empty() && ty.admits_dependencies(names.program, g),
        name: &|ty| names.ty(g, ty),
        label: &|s| s.display(params),
    }
    .display(ret, err)
}

fn result_sources_json(
    names: &Names<'_>,
    g: &GenericParams,
    ret: &Type,
    err: Option<&Type>,
    params: &[CheckedParam],
    sources: &[DependencySource],
) -> Vec<Value> {
    use LoanProjection::{Field, Variant};
    let wrapped = err.map(|e| Type::result(ret.clone(), e.clone()));
    let root = wrapped.as_ref().unwrap_or(ret);
    sources.iter().map(|s| {
        let mut component = s.component.clone();
        if names.public {
            for (i, step) in s.component.iter().enumerate() {
                let Field(index) = step else { continue };
                if i > 0 && matches!(s.component[i - 1], Variant(_)) { continue; }
                let parent = check::result_component(names.program, g, root, &s.component[..i]);
                if let Type::Struct(id, _) = parent {
                    let def = &names.program.structs[id.0];
                    if !def.is_pub || !def.fields[*index].is_pub {
                        component.truncate(i);
                        break;
                    }
                    component[i] = Field(def.fields[..*index].iter().filter(|f| f.is_pub).count());
                }
            }
        }
        json!({"param": s.param, "inherited": s.kind.inherited(), "shape": s.kind == SourceKind::Shape, "selector": s.selector, "component": component, "text": s.display(params)})
    }).collect()
}

fn declaration(names: Names<'_>, name: &str, decl: Declaration) -> Value {
    let program = names.program;
    let api = names.public;
    let display_with = |generics: &GenericParams, ty: &Type| names.ty(generics, ty);
    let fields = |generics: &GenericParams, fields: &[CheckedField]| -> Vec<Value> {
        fields
            .iter()
            .filter(|f| !api || f.is_pub)
            .map(|f| {
                json!({"name": f.name, "type": display_with(generics, &f.ty), "public": f.is_pub})
            })
            .collect()
    };
    let loan_carriers = |g: &GenericParams, ty: &Type| {
        let (direct, indices) = ownership::loan_carriers(program, g, ty);
        let parameters: Vec<_> = indices.iter().map(|&i| &g.params[i].name).collect();
        json!({"direct": direct, "parameters": parameters})
    };
    let prefix = |is_pub| if is_pub || api { "pub " } else { "" };
    match decl {
        Declaration::Report => {
            let signature = "pub fn report[E: Diagnostic](problem: E, context: Str = \"\")";
            json!({"kind": "function", "name": name, "public": true, "may_suspend": false, "may_park": false, "may_block": false, "signature": signature})
        }
        Declaration::Math(op) => {
            let empty = GenericParams::default();
            let overloads: Vec<_> = [
                Type::F32,
                Type::F64,
                Type::Int,
                Type::UInt,
                Type::I8,
                Type::I16,
                Type::I32,
                Type::I64,
                Type::U8,
                Type::U16,
                Type::U32,
                Type::U64,
            ]
            .into_iter()
            .filter(|ty| op.supports(ty))
            .map(|ty| {
                let operand = display_with(&empty, &ty);
                let result = display_with(&empty, &op.result(ty));
                let params = op
                    .parameters()
                    .iter()
                    .map(|p| format!("{p}: {operand}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("pub fn {name}({params}) -> {result}")
            })
            .collect();
            json!({"kind": "function", "name": name, "public": true, "may_suspend": false, "may_park": false, "may_block": false,
                "signature": overloads.join("\n"), "overloads": overloads})
        }
        Declaration::Index | Declaration::Simd | Declaration::Mask => {
            let generics = if matches!(decl, Declaration::Simd) {
                "[T: SimdLane, const N: int]"
            } else {
                "[const N: int]"
            };
            json!({"kind": "type", "name": name, "public": true, "copy": true,
                "signature": format!("pub type {name}{generics}")})
        }
        Declaration::RawPtr(_)
        | Declaration::Mut
        | Declaration::CVoid
        | Declaration::CInteger(_) => {
            json!({"kind": "type", "name": name, "public": true, "signature": format!("pub type {name}")})
        }
        Declaration::Text(kind) => {
            let ty = kind.ty();
            json!({"kind": "struct", "name": name, "public": true, "copy": ty.is_copy(program), "debug": ty.is_debug(program)})
        }
        Declaration::File => json!({"kind": "struct", "name": name, "public": true,
            "signature": format!("pub struct {name}"), "view": false, "copy": false, "fields": []}),
        Declaration::Table(kind) => {
            json!({"kind": "struct", "name": name, "public": true,
                "signature": format!("pub struct {name}[T]"),
                "view": kind != TableKind::Owned, "copy": kind == TableKind::Shared, "fields": []})
        }
        Declaration::Arena
        | Declaration::ArenaVal
        | Declaration::List
        | Declaration::Deque
        | Declaration::Box => {
            let generic = if matches!(decl, Declaration::Arena) {
                ""
            } else {
                "[T]"
            };
            let view = matches!(decl, Declaration::ArenaVal);
            json!({"kind": "struct", "name": name, "public": true,
                "signature": format!("pub struct {name}{generic}"),
                "view": view, "copy": false, "fields": []})
        }
        Declaration::Scope | Declaration::TaskHandle => json!({
            "kind": "struct", "name": name, "public": true, "view": true,
            "generics": if matches!(decl, Declaration::TaskHandle) { vec!["R"] } else { vec![] }
        }),
        Declaration::Sync(_) => json!({"kind": "struct", "name": name, "public": true,
            "signature": format!("pub struct {name}[T]"), "view": false, "copy": false, "fields": []}),
        Declaration::Pool(kind) => {
            let view = kind == PoolKind::PoolView;
            let ty = Type::pool(kind, Type::Param(0));
            let qualifier = if view { "view " } else { "" };
            json!({"kind": "struct", "name": name, "public": true,
                "signature": format!("pub {qualifier}struct {name}[T]"),
                "view": view, "copy": ty.is_copy(program), "debug": ty.is_debug(program), "fields": []})
        }
        Declaration::Map => {
            let constructor = program
                .functions
                .iter()
                .find(|f| f.name == "new" && matches!(f.inherent_on, Some(Type::Map { .. })))
                .expect("registered Map constructor");
            let generics = format_generics(&names, &constructor.generics, 0);
            json!({"kind": "struct", "name": name, "public": true,
                "signature": format!("pub struct {name}{generics}"),
                "view": false, "copy": false, "fields": []})
        }
        Declaration::Function(id) => {
            let function = &program.functions[id.0];
            let g = &function.generics;
            let gen_str = format_generics(&names, g, 0);
            let from: Vec<String> = function
                .from_sources
                .iter()
                .map(|source| source.display(&function.params))
                .collect();
            let param_default = |p: &CheckedParam| {
                program
                    .parameter_defaults
                    .get(&id)
                    .and_then(|defaults| defaults.get(p.local.0))
                    .and_then(Option::as_ref)
                    .map(|default| match default {
                        ParameterDefault::Scalar(term) => term.display(program, g),
                        ParameterDefault::Absent => "None".into(),
                        ParameterDefault::Callback(shape) => {
                            let name = &program.functions[shape.function.0].name;
                            if name.starts_with("closure@") {
                                "<closure>".into()
                            } else {
                                name.clone()
                            }
                        }
                        ParameterDefault::Present(term) => {
                            format!("Some({})", term.display(program, g))
                        }
                    })
            };
            let writeback_names = |p: &CheckedParam| {
                p.writeback_from
                    .iter()
                    .map(|source| source.display(&function.params))
                    .collect::<Vec<_>>()
            };
            let format_param = |p: &CheckedParam| {
                let intent = match (&p.ty, p.intent) {
                    (Type::Callable(_), _) | (_, ParamIntent::Read | ParamIntent::RangeRead) => "",
                    (_, ParamIntent::Mut | ParamIntent::RangeMut) => "mut ",
                    (_, ParamIntent::Take) => "take ",
                };
                let mut signature = if p.regions.is_empty() {
                    format!(
                        "{intent}{}: {}",
                        p.name,
                        p.intent.parameter_type(&p.ty, |ty| display_with(g, ty))
                    )
                } else {
                    regions::receiver_text(program, p)
                };
                match writeback_names(p).as_slice() {
                    [] => {}
                    [name] => signature.push_str(&format!(" <= {name}")),
                    names => signature.push_str(&format!(" <= ({})", names.join(", "))),
                }
                signature.push_str(&function.lending.display(Some(p.local.0), &function.params));
                if let Some(default) = param_default(p) {
                    signature.push_str(&format!(" = {default}"));
                }
                signature
            };
            let param_json = |p: &CheckedParam| {
                let mut entry = json!({"name": p.name, "intent": p.intent, "type": p.intent.parameter_type(&p.ty, |ty| display_with(g, ty))});
                if let Some(default) = param_default(p) {
                    entry["default"] = json!(default);
                }
                if !p.writeback_from.is_empty() {
                    entry["writeback_from"] = json!(writeback_names(p));
                }
                entry
            };
            let err = function
                .result_header_err
                .as_ref()
                .map(|ty| display_with(g, ty));
            let result = result_signature(
                &names,
                g,
                &function.return_ty,
                function.result_header_err.as_ref(),
                &function.params,
                &function.from_sources,
            );
            let result = result + &function.lending.display(None, &function.params);
            let receiver = function.params.first().filter(|p| p.name == "self");
            let receiver_json = receiver.map(|p| {
                let mut value = regions::receiver_json(program, p);
                if !p.writeback_from.is_empty() {
                    value["writeback_from"] = json!(writeback_names(p));
                }
                value
            });
            if let Some(accessor) = &function.accessor {
                let intent = match accessor.intent {
                    ProjectionIntent::Read => "read",
                    ProjectionIntent::Mut => "mut",
                };
                let yielded = display_with(g, &accessor.ty);
                let failure = err.as_ref().map_or_else(String::new, |e| format!(" ! {e}"));
                let extra = &function.params[1..];
                let mut params = vec![regions::receiver_text(program, receiver.unwrap())];
                params.extend(extra.iter().map(format_param));
                let params = params.join(", ");
                let predicates = format_predicates(&names, g);
                let where_clause = where_clause(&predicates);
                return json!({
                    "kind": "accessor", "name": name, "public": function.is_pub || api,
                    "signature": format!("{}accessor {}{name}{gen_str}({params}) -> {intent} {yielded}{failure}{where_clause}", prefix(function.is_pub), if accessor.always { "always " } else { "" }),
                    "receiver": receiver_json,
                    "params": extra.iter().map(param_json).collect::<Vec<_>>(),
                    "inherent_on": function.inherent_on.as_ref().map(|ty| display_with(g, ty)),
                    "may_suspend": function.may_suspend,
                    "result_header_error": err,
                    "yield": { "intent": intent, "type": yielded, "always": accessor.always },
                });
            }
            let params = function
                .params
                .iter()
                .map(format_param)
                .collect::<Vec<_>>()
                .join(", ");
            let facts = transfer::facts(program, g, &function.call_type());
            let is_const = program.const_functions.contains(&id);
            let bound = program.action_bounds.get(&id);
            let pure = matches!(bound, Some(ActionBound::Pure));
            let via = match bound {
                Some(ActionBound::Via(i)) => Some(&function.params[*i].name),
                _ => None,
            };
            let action_clause = via.map_or_else(String::new, |name| format!(" via {name}"));
            let portable = program.portable_functions.contains(&id);
            let kernel = program.gpu.kernels.get(&id);
            let adds_f64 = program.gpu.additions(id).f64;
            let flavor = if kernel.is_some() {
                if adds_f64 {
                    "kernel[gpu, f64] fn"
                } else {
                    "kernel[gpu] fn"
                }
            } else if is_const {
                "const fn"
            } else if pure && portable {
                if adds_f64 {
                    "pure portable[f64] fn"
                } else {
                    "pure portable fn"
                }
            } else if pure {
                "pure fn"
            } else if portable {
                if adds_f64 {
                    "portable[f64] fn"
                } else {
                    "portable fn"
                }
            } else {
                function.boundary.abi().prefix()
            };
            let predicates = format_predicates(&names, g);
            let where_clause = where_clause(&predicates);
            let mut interface = json!({
                "kind": "function", "name": name, "public": function.is_pub || api, "const": is_const, "portable": portable, "additional_capabilities": additional_capabilities(adds_f64), "pure": pure, "via": via,
                "signature": format!("{}{flavor} {name}{gen_str}({params}) -> {result}{where_clause}{action_clause}", prefix(function.is_pub)),
                "predicates": predicates,
                "unsafe": function.boundary != FunctionBoundary::Safe,
                "abi": if function.boundary.abi() == CallableAbi::C { "C" } else { "native" },
                "params": function.params.iter().map(param_json).collect::<Vec<_>>(),
                "receiver": receiver_json,
                "return_type": display_with(g, &function.return_ty), "result_header_error": err,
                "return_markers": {"storable": function.call_type().is_storable(program, g), "transfer": facts.transfer, "zeroable": facts.zeroable},
                "from": from, "from_params": function.from_sources.iter().map(|s| s.param).collect::<Vec<_>>(), "from_sources": result_sources_json(&names, g, &function.return_ty, function.result_header_err.as_ref(), &function.params, &function.from_sources), "may_suspend": function.may_suspend,
                "inherent_on": function.inherent_on.as_ref().map(|ty| display_with(g, ty))
            });
            if let Some(k) = kernel {
                let shape = k.shape.each_ref().map(|dim| match dim.as_const_integer() {
                    Some(n) => json!(i64::try_from(n).expect("checked GPU shape")),
                    None => json!(display_with(g, dim)),
                });
                let binders: Vec<_> = g.params.iter().map(|p| json!({
                    "name": p.name,
                    "bounds": p.bounds.iter().map(|b| b.display_in(program, g)).collect::<Vec<_>>(),
                    "const_type": p.const_ty.as_ref().map(|ty| display_with(g, ty)),
                    "default": p.default.as_ref().map(|ty| display_with(g, ty)),
                })).collect();
                interface["kernel"] = json!({
                    "target": "gpu", "shape": shape, "requires": k.requires,
                    "binders": binders,
                });
            } else if program.gpu.device_functions.contains(&id) {
                interface["device_only"] = json!(true);
            }
            interface
        }
        Declaration::Alias(id) => {
            let item = &program.aliases[&id];
            let params = format_generics(&names, &item.generics, 0);
            let target = display_with(&item.generics, &item.target);
            json!({"kind": "type", "name": name, "public": item.is_pub || api,
                "signature": format!("{}type {name}{params} = {target}", prefix(item.is_pub)),
                "target": target, "predicates": format_predicates(&names, &item.generics)})
        }
        Declaration::Struct(id) => {
            let item = &program.structs[id.0];
            let view = if item.is_view { "view " } else { "" };
            let gen_str = format_generics(&names, &item.generics, 0);
            let ty = Type::Struct(
                id,
                item.generics
                    .params
                    .iter()
                    .enumerate()
                    .map(|(i, p)| p.argument(i))
                    .collect(),
            );
            let facts = transfer::facts(program, &item.generics, &ty);
            let predicates = format_predicates(&names, &item.generics);
            json!({"kind": "struct", "name": name, "public": item.is_pub || api,
                "signature": format!("{}{}{view}struct {name}{gen_str}{}", if item.repr_c { "@repr(C) " } else { "" }, prefix(item.is_pub), where_clause(&predicates)),
                "repr_c": item.repr_c,
                "predicates": predicates,
                "storable": ty.is_storable(program, &item.generics),
                "loan_carriers": loan_carriers(&item.generics, &ty),
                "view": item.is_view, "copy": item.is_copy, "debug": item.is_debug,
                "clone": item.is_clone, "equal": item.is_equal, "hash": item.is_hash, "order": item.is_order,
                "send": ty.implements_trait(program, &item.generics, &TraitRef { trait_id: program.builtins.send_trait, args: vec![] }),
                "share": ty.implements_trait(program, &item.generics, &TraitRef { trait_id: program.builtins.share_trait, args: vec![] }),
                "transfer": facts.transfer, "zeroable": facts.zeroable,
                "derive_zeroable": program.zeroable_structs.contains(&id),
                "regions": item.regions.iter().map(|r| &r.name).collect::<Vec<_>>(),
                "region_fields": item.regions.iter().map(|r| (&r.name, r.fields.iter().filter_map(|&i| {
                    let field = &item.fields[i];
                    (!api || field.is_pub).then_some(&field.name)
                }).collect::<Vec<_>>())).collect::<std::collections::BTreeMap<_, _>>(),
                "fields": fields(&item.generics, &item.fields)})
        }
        Declaration::Enum(id) => {
            let item = &program.enums[id.0];
            let g = &item.generics;
            let gen_str = format_generics(&names, g, 0);
            let ty = Type::Enum(
                id,
                g.params
                    .iter()
                    .enumerate()
                    .map(|(i, p)| p.argument(i))
                    .collect(),
            );
            let facts = transfer::facts(program, g, &ty);
            let cases: Vec<_> = item
                .variants
                .iter()
                .map(|variant| {
                    if names.human {
                        return json!(names.variant_signature(g, variant));
                    }
                    let payload = match &variant.payload {
                        VariantPayload::Unit => json!({"kind": "unit"}),
                        VariantPayload::Tuple(types) => json!({"kind": "tuple", "types": types.iter().map(|ty| display_with(g, ty)).collect::<Vec<_>>()}),
                        VariantPayload::Record(parts) => json!({"kind": "record", "fields": fields(g, parts)}),
                    };
                    json!({"name": variant.name, "payload": payload})
                })
                .collect();
            let view = if item.is_view { "view " } else { "" };
            let predicates = format_predicates(&names, g);
            json!({"kind": "enum", "name": name, "public": item.is_pub || api,
                "view": item.is_view,
                "loan_carriers": loan_carriers(g, &ty),
                "signature": format!("{}{view}enum {name}{gen_str}{}", prefix(item.is_pub), where_clause(&predicates)),
                "predicates": predicates,
                "storable": ty.is_storable(program, g),
                "copy": item.is_copy, "debug": item.is_debug, "variants": cases,
                "clone": item.is_clone, "equal": item.is_equal, "hash": item.is_hash, "order": item.is_order,
                "send": ty.implements_trait(program, g, &TraitRef { trait_id: program.builtins.send_trait, args: vec![] }),
                "share": ty.implements_trait(program, g, &TraitRef { trait_id: program.builtins.share_trait, args: vec![] }),
                "transfer": facts.transfer, "zeroable": facts.zeroable,
                "derive_zeroable": program.zeroable_enums.contains(&id)})
        }
        Declaration::Trait(id) => {
            let item = &program.traits[id.0];
            let gen_str = format_generics(&names, &item.generics, 0);
            let mut scope = GenericParams::default();
            scope.params.push(GenericParam {
                callable: None,
                name: "Self".into(),
                bounds: Vec::new(),
                implicit: false,
                const_ty: None,
                default: None,
            });
            scope.params.extend(item.generics.params.iter().cloned());
            let supers: Vec<String> = item
                .supertraits
                .iter()
                .map(|s| names.bound(&scope, s))
                .collect();
            let sup_str = if supers.is_empty() {
                String::new()
            } else {
                format!(": {}", supers.join(" + "))
            };
            let assoc_types: Vec<Value> = item
                .assoc_types
                .iter()
                .map(|a| json!({"name": a.name, "bounds": a.bounds.iter().map(|bound| names.bound(&scope, bound)).collect::<Vec<_>>()}))
                .collect();
            let methods: Vec<Value> = item
                .methods
                .iter()
                .map(|m| {
                    let mut mscope = scope.clone();
                    mscope.params.extend(m.generics.params.iter().cloned());
                    let params = method_params(&names, &mscope, &m.params, &m.lending);
                    let generics = format_generics(&names, &mscope, scope.params.len());
                    let result = result_signature(&names, &mscope, &m.return_ty, m.result_header_err.as_ref(), &m.params, &m.from_sources) + &m.lending.display(None,&m.params);
                    let flavor = method_flavor(m.portable);
                    let mut method = json!({
                        "name": m.name,
                        "signature": format!("{flavor} {}{generics}({params}) -> {result}", m.name),
                        "portable": m.portable.is_some(),
                        "additional_capabilities": additional_capabilities(m.portable.is_some_and(|c| c.f64)),
                        "has_default": m.default_body.is_some(),
                        "may_suspend": m.portable.is_none(),
                        "default_may_suspend": m.default_body.map(|id| program.functions[id.0].may_suspend),
                        "generics": generics,
                        "predicates": format_predicates(&names, &GenericParams { params: mscope.params.clone(), predicates: m.generics.predicates.clone(), ..Default::default() }),
                        "params": m.params.iter().map(|p| json!({"name": p.name, "intent": p.intent, "type": p.intent.parameter_type(&p.ty, |ty| display_with(&mscope, ty))})).collect::<Vec<_>>(),
                        "from": m.from_sources.iter().map(|s| s.display(&m.params)).collect::<Vec<_>>(),
                        "from_params": m.from_sources.iter().map(|s| s.param).collect::<Vec<_>>(),
                        "from_sources": result_sources_json(&names, &mscope, &m.return_ty, m.result_header_err.as_ref(), &m.params, &m.from_sources),
                        "return_type": display_with(&mscope, &m.return_ty),
                        "result_header_error": m.result_header_err.as_ref().map(|e| display_with(&mscope, e)),
                    });
                    if let Some(id) = m.default_body {
                        names.add_effects(&mut method, id, "default_", &m.params);
                    }
                    let writebacks: serde_json::Map<_, _> = m.params.iter()
                        .filter(|p| !p.writeback_from.is_empty())
                        .map(|p| (p.name.clone(), json!(p.writeback_from.iter().map(|s| s.display(&m.params)).collect::<Vec<_>>())))
                        .collect();
                    if !writebacks.is_empty() {
                        method["writeback_from"] = Value::Object(writebacks);
                    }
                    method
                })
                .collect();
            json!({
                "kind": "trait", "name": name, "public": item.is_pub || api,
                "signature": format!("{}trait {name}{gen_str}{sup_str}", prefix(item.is_pub)),
                "supertraits": supers,
                "assoc_types": assoc_types,
                "methods": methods,
            })
        }
        Declaration::Const(id) => {
            let item = &program.consts[id.0];
            let empty = GenericParams::default();
            let value = match &item.value {
                Constant::Integer(n) => json!(n),
                Constant::Float(n) if n.is_finite() => json!(n),
                Constant::Float(n) => json!(n.to_string()),
                Constant::Bool(b) => json!(b),
                Constant::Str(s) => json!(s),
                Constant::Bytes(bytes) => json!(bytes),
            };
            json!({"kind": "const", "name": name, "public": item.is_pub || api,
                "signature": format!("{}const {name}: {}", prefix(item.is_pub), display_with(&empty, &item.ty)), "type": display_with(&empty, &item.ty), "value": value})
        }
    }
}

fn show_conditional_effects(text: &mut String, effects: &Value, label: &str) {
    let Some(requirements) = effects["requirements"].as_array() else {
        return;
    };
    let mut parts = Vec::new();
    for effect in ["parks", "blocks"] {
        if effects[effect] == true {
            parts.push(format!("base {effect}"));
        }
    }
    for requirement in requirements {
        let param = requirement["parameter"].as_str().unwrap();
        let kind = requirement["kind"].as_str().unwrap();
        parts.push(if kind == "method" {
            let tr = requirement["trait"].as_str().unwrap();
            let method = requirement["method"].as_str().unwrap();
            format!("{param}.{tr}.{method}")
        } else {
            format!("{kind} {param}")
        });
    }
    text.push_str(&format!(" [{label}: {}]", parts.join(", ")));
}

fn show_base_effects(text: &mut String, entry: &Value, prefix: &str, label: &str) {
    if !entry[format!("{prefix}conditional_effects")].is_null() {
        return;
    }
    for effect in ["park", "block"] {
        if entry[format!("{prefix}may_{effect}")] == true {
            text.push_str(&format!(" [{label}{effect}s]"));
        }
    }
}

fn show_suspension(text: &mut String, entry: &Value) {
    if entry["may_suspend"] == true {
        text.push_str(" [may suspend]");
    }
    if entry["default_may_suspend"] == true {
        text.push_str(" [default may suspend]");
    }
    show_base_effects(text, entry, "", "");
    show_base_effects(text, entry, "default_", "default ");
    show_conditional_effects(text, &entry["conditional_effects"], "conditional");
    show_conditional_effects(
        text,
        &entry["default_conditional_effects"],
        "default conditional",
    );
    if let Some(methods) = entry["method_effects"].as_array() {
        let names = methods
            .iter()
            .filter(|m| m["may_suspend"] == true)
            .filter_map(|m| m["name"].as_str())
            .collect::<Vec<_>>();
        if !names.is_empty() {
            text.push_str(&format!(" [may suspend: {}]", names.join(", ")));
        }
        for method in methods {
            let name = method["name"].as_str().unwrap();
            show_base_effects(text, method, "", &format!("{name} "));
            show_conditional_effects(
                text,
                &method["conditional_effects"],
                &format!("{name} conditional"),
            );
        }
    }
}

fn show_loan_carriers(text: &mut String, carriers: &Value) {
    let mut loans = Vec::new();
    if carriers["direct"] == true {
        loans.push("direct".to_owned());
    }
    for param in carriers["parameters"].as_array().unwrap() {
        loans.push(format!("via {}", param.as_str().unwrap()));
    }
    if loans.is_empty() {
        loans.push("none".to_owned());
    }
    text.push_str(&format!(" [loans: {}]", loans.join(", ")));
}

fn show_transfer_markers(text: &mut String, facts: transfer::Facts) {
    if facts.zeroable {
        text.push_str(" [Transfer + Zeroable]");
    } else if facts.transfer {
        text.push_str(" [Transfer]");
    }
}

pub(crate) fn operation(
    program: &CheckedProgram,
    expr: &InspectedExpr,
    sources: &SourceMap,
    format: Format,
) -> Value {
    let source = sources.get(expr.span.file);
    let (line, col) = source.position(expr.span.start);
    let enclosing = program
        .functions
        .iter()
        .filter(|f| {
            !f.is_builtin
                && f.span.file == expr.span.file
                && f.span.start <= expr.span.start
                && f.span.end >= expr.span.end
        })
        .min_by_key(|f| f.span.end - f.span.start);
    let empty = GenericParams::default();
    let generics = enclosing.map_or(&empty, |f| &f.generics);
    let ty = expr.ty.display_in(program, generics);
    let facts = transfer::facts(program, generics, &expr.ty);
    let call = match &expr.call {
        Some(CallTarget::Function(id, _)) => Some(program.functions[id.0].name.clone()),
        Some(CallTarget::TraitMethod {
            trait_id,
            method_index,
            ..
        }) => {
            let tr = &program.traits[trait_id.0];
            Some(format!("{}.{}", tr.name, tr.methods[*method_index].name))
        }
        Some(CallTarget::DynMethod {
            trait_id,
            method_index,
            ..
        }) => Some(format!(
            "dyn {}.{}",
            program.traits[trait_id.0].name, program.traits[trait_id.0].methods[*method_index].name
        )),
        Some(CallTarget::Erase(_)) => Some("dyn coercion".into()),
        Some(CallTarget::Builtin(op)) => Some(format!("{op:?}")),
        Some(CallTarget::Callable { .. }) => Some("callable invocation".into()),
        None => None,
    };
    let origins: Vec<_> = expr
        .origins
        .iter()
        .map(|origin| match origin {
            Origin::Param(index) => enclosing
                .and_then(|f| f.params.get(*index))
                .map_or_else(|| format!("parameter {index}"), |p| p.name.clone()),
            Origin::Local(id) => enclosing
                .and_then(|f| f.locals.get(id.0))
                .map_or_else(|| format!("local {}", id.0), |l| l.name.clone()),
            Origin::Static => "static".into(),
        })
        .collect();
    if matches!(format, Format::Human) {
        let mut text = format!("{}:{line}:{col} {ty}", source.path.display());
        if !origins.is_empty() {
            text.push_str(&format!(" from {}", origins.join(", ")));
        }
        if let Some(call) = call {
            text.push_str(&format!(" call {call}"));
        }
        if let Some(acquisition) = expr.acquisition {
            text.push_str(&format!(" ({acquisition:?})"));
        }
        for capture in &expr.captures {
            text.push_str(&format!(
                " capture {} ({:?}, {:?})",
                capture.name, capture.intent, capture.formation
            ));
        }
        show_transfer_markers(&mut text, facts);
        return Value::String(text);
    }
    let type_arguments: Vec<_> = match &expr.call {
        Some(CallTarget::Function(_, args)) => args
            .iter()
            .map(|t| t.display_in(program, generics))
            .collect(),
        _ => Vec::new(),
    };
    json!({
        "schema_version": 1, "type": ty, "origins": expr.origins, "from": origins,
        "storable": expr.ty.is_storable(program, generics),
        "transfer": facts.transfer, "zeroable": facts.zeroable,
        "span": {"file": source.path, "line": line, "col": col, "byte_start": expr.span.start, "byte_end": expr.span.end},
        "acquisition": expr.acquisition, "call": call, "arguments": expr.arguments, "type_arguments": type_arguments, "loans": expr.loans, "captures": expr.captures
    })
}
