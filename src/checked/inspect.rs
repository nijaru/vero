//! Presentation of the interface and operation facts from the checked program.

use super::*;
use super::{regions, transfer};
use crate::diag::{Diagnostic, Result, SourceMap};
use serde_json::{Value, json};
use std::path::Path;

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

#[derive(Clone, Copy, Debug)]
pub enum Format {
    Human,
    Json,
    Api,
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
    let mut entries = if api {
        module.exports.clone()
    } else {
        declarations(program, module)
    };
    let is_net = |ty: &Type| matches!(ty, Type::Struct(id, _) if program.builtins.net.is_some_and(|net| net.contains(*id)));
    if api {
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
    if api {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
    }
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, decl)| {
            let mut entry = declaration(program, module, name, *decl, api);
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
            if !matches!(selection, Selection::Module) || (api && !impl_is_public(program, imp)) {
                return None;
            }
            if module.files.contains(&imp.span.file) {
                return Some(render_impl(program, imp, None, api.then_some(module)));
            }
            // Builtin socket impls belong to the public surface of a net type
            // re-export, not to the re-exporting source file's declarations.
            if api
                && is_net(&imp.target_ty)
                && let Type::Struct(id, _) = imp.target_ty
            {
                return module.exports.iter().find_map(|(name, decl)| {
                    matches!(decl, Declaration::Struct(exported) if *exported == id)
                        .then(|| render_impl(program, imp, Some(name), Some(module)))
                });
            }
            None
        })
        .collect();
    if api {
        impls.sort_by_cached_key(Value::to_string);
    }
    let tests: Vec<_> = program
        .tests
        .iter()
        .filter(|test| {
            !api && module.files.contains(&test.span.file)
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
    if matches!(format, Format::Human) {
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
                show_transfer_markers(
                    &mut text,
                    transfer::Facts {
                        transfer: entry["transfer"] == true,
                        zeroable: entry["zeroable"] == true,
                    },
                );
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
    Ok(artifact.to_string())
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

fn render_impl(
    program: &CheckedProgram,
    imp: &CheckedImpl,
    exported_name: Option<&str>,
    api: Option<&CheckedModule>,
) -> Value {
    let names = Names { program, api };
    let gen_str = format_generics(&names, &imp.generics, 0);
    let tr = names.bound(&imp.generics, &imp.trait_ref);
    let target =
        exported_name.map_or_else(|| names.ty(&imp.generics, &imp.target_ty), str::to_owned);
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
                .find_map(|(n, id)| (n == &method.name).then_some(*id))
                .or(method.default_body)?;
            Some(
                json!({"name": method.name, "may_suspend": program.functions[id.0].may_suspend,
                "portable": program.portable_functions.contains(&id)}),
            )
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
    for (i, item) in program.functions.iter().enumerate() {
        if item.is_builtin || item.impl_trait.is_some() {
            continue;
        }
        let name = item.inherent_on.as_ref().map_or_else(
            || item.name.clone(),
            |ty| {
                let owner_name = match ty {
                    Type::Struct(id, _) => program.structs[id.0].name.clone(),
                    Type::Enum(id, _) => program.enums[id.0].name.clone(),
                    _ => ty.display_in(program, &item.generics),
                };
                format!("{owner_name}.{}", item.name)
            },
        );
        add(item.span, &name, Declaration::Function(FnId(i)));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn module_for_file(program: &CheckedProgram, file: FileId) -> Option<&CheckedModule> {
    program.modules.iter().find(|m| m.files.contains(&file))
}

// Identically spelled public types from different modules must not collapse
// to the same API. The qualified form contains no session-local IDs or spans.
struct Names<'a> {
    program: &'a CheckedProgram,
    api: Option<&'a CheckedModule>,
}

impl Names<'_> {
    fn qualified(&self, module: &CheckedModule, span: Span, name: &str) -> String {
        if let Some(owner) = module_for_file(self.program, span.file)
            && owner.path != module.path
        {
            format!("{}::{name}", json!([owner.package_id, owner.module_id]))
        } else {
            name.into()
        }
    }

    fn trait_name(&self, id: TraitId) -> String {
        let tr = &self.program.traits[id.0];
        match self.api {
            Some(module) if tr.is_pub => self.qualified(module, tr.span, &tr.name),
            Some(_) if !tr.is_builtin => "opaque".into(),
            _ => tr.name.clone(),
        }
    }

    fn ty(&self, generics: &GenericParams, ty: &Type) -> String {
        ty.display_with_generics(
            self.program,
            generics,
            &|ty| {
                let module = self.api?;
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
                if !public {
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

    fn bound(&self, generics: &GenericParams, bound: &TraitRef) -> String {
        bound.display_with(&|id| self.trait_name(id), &|ty| self.ty(generics, ty))
    }
}

fn result_signature(
    names: &Names<'_>,
    g: &GenericParams,
    ret: &Type,
    err: Option<&Type>,
    params: &[CheckedParam],
    sources: &[DependencySource],
) -> String {
    use LoanProjection::{Field, Variant};
    fn render(
        names: &Names<'_>,
        g: &GenericParams,
        ty: &Type,
        params: &[CheckedParam],
        sources: &[DependencySource],
        path: &[LoanProjection],
        implicit: bool,
    ) -> String {
        let mut below = false;
        let mut terms = Vec::new();
        for source in sources {
            if source.component == path {
                terms.push(source.display(params));
            } else if source.component.starts_with(path) {
                below = true;
            }
        }
        let child = |ty: &Type, suffix: &[LoanProjection]| {
            let mut next = path.to_vec();
            next.extend_from_slice(suffix);
            let text = render(names, g, ty, params, sources, &next, false);
            if implicit && sources.iter().any(|s| s.component == next) {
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
            _ => names.ty(g, ty),
        };
        match terms.as_slice() {
            [] => {}
            [name] => result.push_str(&format!(" from {name}")),
            _ => result.push_str(&format!(" from ({})", terms.join(", "))),
        }
        result
    }
    match err {
        None => render(names, g, ret, params, sources, &[], false),
        Some(err) => render(
            names,
            g,
            &Type::result(ret.clone(), err.clone()),
            params,
            sources,
            &[],
            true,
        ),
    }
}

fn declaration(
    program: &CheckedProgram,
    module: &CheckedModule,
    name: &str,
    decl: Declaration,
    api: bool,
) -> Value {
    let names = Names {
        program,
        api: api.then_some(module),
    };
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
    let prefix = |is_pub| if is_pub || api { "pub " } else { "" };
    match decl {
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
            json!({"kind": "function", "name": name, "public": true, "may_suspend": false,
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
        | Declaration::RawSpan(_)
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
                    .map(|default| default.display(program, g))
            };
            let writeback_names = |p: &CheckedParam| {
                p.writeback_from
                    .iter()
                    .map(|source| source.display(&function.params))
                    .collect::<Vec<_>>()
            };
            let format_param = |p: &CheckedParam| {
                let intent = match (&p.ty, p.intent) {
                    (Type::Callable(_), _) | (_, ParamIntent::Read) => "",
                    (_, ParamIntent::Mut) => "mut ",
                    (_, ParamIntent::Take) => "take ",
                };
                let mut signature = if p.regions.is_empty() {
                    format!("{intent}{}: {}", p.name, display_with(g, &p.ty))
                } else {
                    regions::receiver_text(program, p)
                };
                match writeback_names(p).as_slice() {
                    [] => {}
                    [name] => signature.push_str(&format!(" <= {name}")),
                    names => signature.push_str(&format!(" <= ({})", names.join(", "))),
                }
                if let Some(default) = param_default(p) {
                    signature.push_str(&format!(" = {default}"));
                }
                signature
            };
            let param_json = |p: &CheckedParam| {
                let mut entry =
                    json!({"name": p.name, "intent": p.intent, "type": display_with(g, &p.ty)});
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
                let extra = &function.params[1..];
                let mut params = vec![regions::receiver_text(program, receiver.unwrap())];
                params.extend(extra.iter().map(format_param));
                let params = params.join(", ");
                let predicates = format_predicates(&names, g);
                let where_clause = if predicates.is_empty() {
                    String::new()
                } else {
                    format!(" where {}", predicates.join(", "))
                };
                return json!({
                    "kind": "accessor", "name": name, "public": function.is_pub || api,
                    "signature": format!("{}accessor {name}{gen_str}({params}) -> {intent} {yielded}{where_clause}", prefix(function.is_pub)),
                    "receiver": receiver_json,
                    "params": extra.iter().map(param_json).collect::<Vec<_>>(),
                    "inherent_on": function.inherent_on.as_ref().map(|ty| display_with(g, ty)),
                    "may_suspend": function.may_suspend,
                    "yield": { "intent": intent, "type": yielded },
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
            let portable = program.portable_functions.contains(&id);
            let kernel = program.gpu.kernels.get(&id);
            let flavor = if kernel.is_some() {
                "kernel[gpu] fn"
            } else if is_const {
                "const fn"
            } else if portable {
                "portable fn"
            } else {
                function.boundary.abi().prefix()
            };
            let predicates = format_predicates(&names, g);
            let where_clause = if predicates.is_empty() {
                String::new()
            } else {
                format!(" where {}", predicates.join(", "))
            };
            let mut interface = json!({
                "kind": "function", "name": name, "public": function.is_pub || api, "const": is_const, "portable": portable,
                "signature": format!("{}{flavor} {name}{gen_str}({params}) -> {result}{where_clause}", prefix(function.is_pub)),
                "predicates": predicates,
                "unsafe": function.boundary != FunctionBoundary::Safe,
                "abi": if function.boundary.abi() == CallableAbi::C { "C" } else { "native" },
                "params": function.params.iter().map(param_json).collect::<Vec<_>>(),
                "receiver": receiver_json,
                "return_type": display_with(g, &function.return_ty), "result_header_error": err,
                "return_markers": {"storable": function.call_type().is_storable(program, g), "transfer": facts.transfer, "zeroable": facts.zeroable},
                "from": from, "from_params": function.from_sources.iter().map(|s| s.param).collect::<Vec<_>>(), "from_sources": function.from_sources.iter().map(|s| json!({"param": s.param, "inherited": s.inherited, "selector": s.selector, "component": s.component, "text": s.display(&function.params)})).collect::<Vec<_>>(), "may_suspend": function.may_suspend,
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
            json!({"kind": "struct", "name": name, "public": item.is_pub || api,
                "signature": format!("{}{}{view}struct {name}{gen_str}", if item.repr_c { "@repr(C) " } else { "" }, prefix(item.is_pub)),
                "repr_c": item.repr_c,
                "predicates": format_predicates(&names, &item.generics),
                "storable": ty.is_storable(program, &item.generics),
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
                    let payload = match &variant.payload {
                        VariantPayload::Unit => json!({"kind": "unit"}),
                        VariantPayload::Tuple(types) => json!({"kind": "tuple", "types": types.iter().map(|ty| display_with(g, ty)).collect::<Vec<_>>()}),
                        VariantPayload::Record(parts) => json!({"kind": "record", "fields": fields(g, parts)}),
                    };
                    let mut case = json!({"name": variant.name, "payload": payload});
                    if variant.from {
                        case["attributes"] = json!(["from"]);
                    }
                    case
                })
                .collect();
            let view = if item.is_view { "view " } else { "" };
            json!({"kind": "enum", "name": name, "public": item.is_pub || api,
                "view": item.is_view,
                "signature": format!("{}{view}enum {name}{gen_str}", prefix(item.is_pub)),
                "predicates": format_predicates(&names, g),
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
                    let params = m.params.iter().map(|p| {
                        let intent = match p.intent { ParamIntent::Read => "", ParamIntent::Mut => "mut ", ParamIntent::Take => "take " };
                        let mut text = format!("{intent}{}: {}", p.name, display_with(&mscope, &p.ty));
                        let writebacks: Vec<String> = p.writeback_from.iter().map(|s| s.display(&m.params)).collect();
                        match writebacks.as_slice() {
                            [] => {},
                            [name] => text.push_str(&format!(" <= {name}")),
                            names => text.push_str(&format!(" <= ({})", names.join(", "))),
                        }
                        text
                    }).collect::<Vec<_>>().join(", ");
                    let generics = format_generics(&names, &mscope, scope.params.len());
                    let result = result_signature(&names, &mscope, &m.return_ty, m.result_header_err.as_ref(), &m.params, &m.from_sources);
                    let flavor = if m.portable { "portable fn" } else { "fn" };
                    let mut method = json!({
                        "name": m.name,
                        "signature": format!("{flavor} {}{generics}({params}) -> {result}", m.name),
                        "portable": m.portable,
                        "has_default": m.default_body.is_some(),
                        "may_suspend": !m.portable,
                        "default_may_suspend": m.default_body.map(|id| program.functions[id.0].may_suspend),
                        "generics": generics,
                        "predicates": format_predicates(&names, &GenericParams { params: mscope.params.clone(), predicates: m.generics.predicates.clone() }),
                        "params": m.params.iter().map(|p| json!({"name": p.name, "intent": p.intent, "type": display_with(&mscope, &p.ty)})).collect::<Vec<_>>(),
                        "from": m.from_sources.iter().map(|s| s.display(&m.params)).collect::<Vec<_>>(),
                        "from_params": m.from_sources.iter().map(|s| s.param).collect::<Vec<_>>(),
                        "from_sources": m.from_sources.iter().map(|s| json!({"param": s.param, "inherited": s.inherited, "selector": s.selector, "component": s.component, "text": s.display(&m.params)})).collect::<Vec<_>>(),
                        "return_type": display_with(&mscope, &m.return_ty),
                        "result_header_error": m.result_header_err.as_ref().map(|e| display_with(&mscope, e)),
                    });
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
