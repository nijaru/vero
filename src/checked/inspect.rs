//! Presentation of the interface and operation facts from the checked program.

use super::*;
use crate::diag::{Diagnostic, Result, SourceMap};
use serde_json::{Value, json};
use std::path::Path;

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
                program
                    .inspected_exprs
                    .iter()
                    .filter(|e| {
                        e.span.file == id
                            && (e.span.start as usize..e.span.end as usize).contains(&offset)
                    })
                    .min_by_key(|e| (e.span.end - e.span.start, e.call.is_none()))
            })
            .ok_or_else(|| {
                Diagnostic::invalid("V1020", "no checked expression at that position")
            })?;
        return Ok(operation(program, expr, sources, format));
    }

    let api = matches!(format, Format::Api);
    let mut entries = if api {
        module.exports.clone()
    } else {
        declarations(program, module)
    };
    if api {
        for (i, f) in program.functions.iter().enumerate() {
            if f.is_pub
                && let Some(owner) = &f.inherent_on
            {
                for (name, decl) in &module.exports {
                    if matches!((owner, decl), (Type::Struct(a), Declaration::Struct(b)) if a == b)
                        || matches!((owner, decl), (Type::Enum(a), Declaration::Enum(b)) if a == b)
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
    let entries: Vec<_> = entries
        .iter()
        .map(|(name, decl)| declaration(program, module, name, *decl, api))
        .collect();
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
            .chain(&tests)
            .map(|entry| entry["signature"].as_str().unwrap())
            .collect::<Vec<_>>()
            .join("\n"));
    }
    let mut artifact = json!({
        "schema_version": 1, "package_id": module.package_id, "module_id": module.module_id,
        "declarations": entries,
    });
    if !api {
        artifact["tests"] = json!(tests);
    }
    Ok(artifact.to_string())
}

fn declarations(program: &CheckedProgram, module: &CheckedModule) -> Vec<(String, Declaration)> {
    let mut entries = module.exports.clone();
    let mut add = |span: Span, name: &str, decl| {
        if module.files.contains(&span.file) && !entries.iter().any(|(entry, _)| entry == name) {
            entries.push((name.into(), decl));
        }
    };
    for (i, item) in program.structs.iter().enumerate() {
        add(item.span, &item.name, Declaration::Struct(StructId(i)));
    }
    for (i, item) in program.enums.iter().enumerate() {
        add(item.span, &item.name, Declaration::Enum(EnumId(i)));
    }
    for (i, item) in program.consts.iter().enumerate() {
        add(item.span, &item.name, Declaration::Const(ConstId(i)));
    }
    for (i, item) in program.functions.iter().enumerate() {
        let name = item.inherent_on.as_ref().map_or_else(
            || item.name.clone(),
            |ty| format!("{}.{}", ty.display_name(program), item.name),
        );
        add(item.span, &name, Declaration::Function(FnId(i)));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries
}

fn declaration(
    program: &CheckedProgram,
    module: &CheckedModule,
    name: &str,
    decl: Declaration,
    api: bool,
) -> Value {
    let display = |ty: &Type| {
        ty.display_with(program, &|ty| {
            if !api {
                return None;
            }
            let exported = module.exports.iter().find(|(_, decl)| match (ty, decl) {
                (Type::Struct(id), Declaration::Struct(exported)) => id == exported,
                (Type::Enum(id), Declaration::Enum(exported)) => id == exported,
                _ => false,
            });
            if let Some((name, _)) = exported {
                return Some(name.clone());
            }
            match ty {
                Type::Struct(id) if !program.structs[id.0].is_pub => Some("opaque".into()),
                Type::Enum(id) if !program.enums[id.0].is_pub => Some("opaque".into()),
                _ => None,
            }
        })
    };
    let fields = |fields: &[CheckedField]| -> Vec<Value> {
        fields
            .iter()
            .filter(|f| !api || f.is_pub)
            .map(|f| json!({"name": f.name, "type": display(&f.ty), "public": f.is_pub}))
            .collect()
    };
    let prefix = |is_pub| if is_pub || api { "pub " } else { "" };
    match decl {
        Declaration::Function(id) => {
            let function = &program.functions[id.0];
            let from: Vec<_> = function
                .from_params
                .iter()
                .map(|&index| &function.params[index].name)
                .collect();
            let params = function
                .params
                .iter()
                .map(|p| {
                    let intent = match p.intent {
                        ParamIntent::Read => "",
                        ParamIntent::Mut => "mut ",
                        ParamIntent::Take => "take ",
                    };
                    format!("{intent}{}: {}", p.name, display(&p.ty))
                })
                .collect::<Vec<_>>()
                .join(", ");
            let err = function.result_header_err.as_ref().map(display);
            let mut result = display(&function.return_ty);
            if let Some(err) = &err {
                result.push_str(&format!(" ! {err}"));
            }
            match from.as_slice() {
                [] => {}
                [param] => result.push_str(&format!(" from {param}")),
                _ => result.push_str(&format!(
                    " from ({})",
                    from.iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
            json!({
                "kind": "function", "name": name, "public": function.is_pub || api,
                "signature": format!("{}fn {name}({params}) -> {result}", prefix(function.is_pub)),
                "params": function.params.iter().map(|p| json!({"name": p.name, "intent": p.intent, "type": display(&p.ty)})).collect::<Vec<_>>(),
                "return_type": display(&function.return_ty), "result_header_error": err,
                "from": from, "from_params": function.from_params, "may_suspend": function.may_suspend,
                "inherent_on": function.inherent_on.as_ref().map(display)
            })
        }
        Declaration::Struct(id) => {
            let item = &program.structs[id.0];
            let view = if item.is_view { "view " } else { "" };
            json!({"kind": "struct", "name": name, "public": item.is_pub || api,
                "signature": format!("{}{view}struct {name}", prefix(item.is_pub)),
                "view": item.is_view, "copy": item.is_copy, "debug": item.is_debug, "fields": fields(&item.fields)})
        }
        Declaration::Enum(id) => {
            let item = &program.enums[id.0];
            let cases: Vec<_> = item.variants.iter().map(|variant| {
                let payload = match &variant.payload {
                    VariantPayload::Unit => json!({"kind": "unit"}),
                    VariantPayload::Tuple(types) => json!({"kind": "tuple", "types": types.iter().map(display).collect::<Vec<_>>()}),
                    VariantPayload::Record(parts) => json!({"kind": "record", "fields": fields(parts)}),
                };
                json!({"name": variant.name, "payload": payload})
            }).collect();
            json!({"kind": "enum", "name": name, "public": item.is_pub || api,
                "signature": format!("{}enum {name}", prefix(item.is_pub)),
                "copy": item.is_copy, "debug": item.is_debug, "variants": cases})
        }
        Declaration::Const(id) => {
            let item = &program.consts[id.0];
            let value = match &item.value {
                Constant::Integer(n) => json!(n),
                Constant::Float(n) if n.is_finite() => json!(n),
                Constant::Float(n) => json!(n.to_string()),
                Constant::Bool(b) => json!(b),
                Constant::Str(s) => json!(s),
                Constant::Bytes(bytes) => json!(bytes),
            };
            json!({"kind": "const", "name": name, "public": item.is_pub || api,
                "signature": format!("{}const {name}: {}", prefix(item.is_pub), display(&item.ty)), "type": display(&item.ty), "value": value})
        }
    }
}

fn operation(
    program: &CheckedProgram,
    expr: &InspectedExpr,
    sources: &SourceMap,
    format: Format,
) -> String {
    let ty = expr.ty.display_name(program);
    let source = sources.get(expr.span.file);
    let (line, col) = source.position(expr.span.start);
    let enclosing = program.functions.iter().find(|f| {
        f.span.file == expr.span.file
            && f.span.start <= expr.span.start
            && f.span.end >= expr.span.end
    });
    let call = match &expr.call {
        Some(CallTarget::Function(id)) => Some(program.functions[id.0].name.clone()),
        Some(CallTarget::Builtin(op)) => Some(format!("{op:?}")),
        None => None,
    };
    let origins: Vec<_> = expr
        .origins
        .iter()
        .map(|origin| match origin {
            Origin::Param(index) => enclosing.map_or_else(
                || format!("parameter {index}"),
                |f| f.params[*index].name.clone(),
            ),
            Origin::Local(id) => enclosing.map_or_else(
                || format!("local {}", id.0),
                |f| f.locals[id.0].name.clone(),
            ),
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
        return text;
    }
    json!({
        "schema_version": 1, "type": ty, "origins": expr.origins, "from": origins,
        "span": {"file": source.path, "line": line, "col": col, "byte_start": expr.span.start, "byte_end": expr.span.end},
        "acquisition": expr.acquisition, "call": call, "arguments": expr.arguments, "loans": expr.loans
    }).to_string()
}
