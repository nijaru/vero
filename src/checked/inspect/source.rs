//! Source locations are recorded by resolution, not inferred by an editor.
use super::*;
use crate::diag::FileId;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub(crate) struct SourceIndex {
    pub declarations: Vec<Declaration>,
    pub references: Vec<SourceReference>,
    pub from_variants: BTreeMap<(EnumId, usize), Span>,
    pub inherent_impls: Vec<(Span, String)>,
    pub runtime_bodies: Vec<Span>,
}

#[derive(Clone, Debug)]
pub(crate) struct SourceReference {
    pub span: Span,
    pub spelling: Option<String>,
    pub target: SourceTarget,
}

#[derive(Clone, Debug)]
pub(crate) enum SourceTarget {
    Declaration(Declaration),
    TraitMethod(TraitId, usize),
    EnumVariant(EnumId, usize),
    StructField(StructId, usize),
    Region(RegionId),
    FromVariant(EnumId, usize),
    Local(Span, String),
    Module(PathBuf),
}

impl SourceTarget {
    pub fn call(call: &CallTarget) -> Option<Self> {
        match *call {
            CallTarget::Function(id, _) => Some(Self::Declaration(Declaration::Function(id))),
            CallTarget::Builtin(BuiltinOp::Math(op)) => {
                Some(Self::Declaration(Declaration::Math(op)))
            }
            CallTarget::TraitMethod {
                trait_id,
                method_index,
                ..
            }
            | CallTarget::DynMethod {
                trait_id,
                method_index,
                ..
            } => Some(Self::TraitMethod(trait_id, method_index)),
            _ => None,
        }
    }

    pub fn site<'a>(&'a self, program: &'a CheckedProgram) -> Option<(&'a str, Span)> {
        match self {
            Self::Declaration(decl) => declaration_site(program, *decl),
            Self::TraitMethod(id, i) => {
                let method = &program.traits[id.0].methods[*i];
                Some((&method.name, method.span))
            }
            Self::EnumVariant(id, index) => {
                let item = &program.enums[id.0];
                if item.is_builtin {
                    return None;
                }
                let variant = &item.variants[*index];
                let span = if variant.span.file != FileId(u32::MAX) {
                    variant.span
                } else {
                    item.span
                };
                Some((&variant.name, span))
            }
            Self::StructField(id, index) => {
                let item = &program.structs[id.0];
                let field = &item.fields[*index];
                if field.span.file == FileId(u32::MAX) {
                    return None;
                }
                Some((&field.name, field.span))
            }
            Self::Region(RegionId(owner, index)) => {
                let region = &program.structs[owner.0].regions[*index];
                if region.span.file == FileId(u32::MAX) {
                    return None;
                }
                Some((&region.name, region.span))
            }
            Self::FromVariant(id, index) => {
                let span = *program.source_index.from_variants.get(&(*id, *index))?;
                Some((&program.enums[id.0].variants[*index].name, span))
            }
            Self::Local(span, name) => Some((name, *span)),
            Self::Module(path) => program
                .modules
                .iter()
                .find(|m| &m.path == path)
                .and_then(|m| m.files.first())
                .map(|&file| {
                    (
                        "",
                        Span {
                            file,
                            start: 0,
                            end: 0,
                        },
                    )
                }),
        }
    }

    pub fn details(&self, program: &CheckedProgram, at: FileId) -> Option<Value> {
        let module = |file| program.modules.iter().find(|m| m.files.contains(&file));
        match self {
            Self::Declaration(decl) => {
                let (name, span) = self.site(program)?;
                Some(declaration(
                    program,
                    module(span.file).or_else(|| module(at))?,
                    name,
                    *decl,
                    false,
                ))
            }
            Self::TraitMethod(id, index) => {
                let tr = &program.traits[id.0];
                let entry = declaration(
                    program,
                    module(tr.span.file).or_else(|| module(at))?,
                    &tr.name,
                    Declaration::Trait(*id),
                    false,
                );
                Some(entry["methods"][index].clone())
            }
            Self::EnumVariant(id, index) => {
                let item = &program.enums[id.0];
                let variant = &item.variants[*index];
                let sig = match &variant.payload {
                    VariantPayload::Unit => format!("{}.{}", item.name, variant.name),
                    VariantPayload::Tuple(types) => {
                        let args = types
                            .iter()
                            .map(|ty| ty.display_in(program, &item.generics))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("{}.{}({args})", item.name, variant.name)
                    }
                    VariantPayload::Record(fields) => {
                        let args = fields
                            .iter()
                            .map(|f| {
                                format!("{}: {}", f.name, f.ty.display_in(program, &item.generics))
                            })
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("{}.{} {{ {args} }}", item.name, variant.name)
                    }
                };
                Some(json!({"signature": sig}))
            }
            Self::StructField(id, index) => {
                let item = &program.structs[id.0];
                let field = &item.fields[*index];
                Some(json!({
                    "signature": format!(
                        "{}.{}: {}",
                        item.name,
                        field.name,
                        field.ty.display_in(program, &item.generics)
                    )
                }))
            }
            Self::Region(RegionId(owner, index)) => {
                let item = &program.structs[owner.0];
                let region = &item.regions[*index];
                let fields = region
                    .fields
                    .iter()
                    .map(|&i| item.fields[i].name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                Some(json!({
                    "signature": format!("region {}.{} {{ {fields} }}", item.name, region.name)
                }))
            }
            Self::FromVariant(id, index) => {
                let item = &program.enums[id.0];
                let variant = &item.variants[*index];
                let VariantPayload::Tuple(types) = &variant.payload else {
                    unreachable!("validated @from variant")
                };
                Some(
                    json!({"signature": format!("@from {}.{}({})", item.name, variant.name,
                    types[0].display_in(program, &item.generics))}),
                )
            }
            Self::Module(path) => {
                let module = program.modules.iter().find(|m| &m.path == path)?;
                Some(json!({"signature": format!("module {}", module.module_id)}))
            }
            Self::Local(span, name) => {
                let local = |locals: &[CheckedLocal], generics: &GenericParams| {
                    locals.iter().find(|local| &local.span == span && &local.name == name).map(|local| {
                        json!({"signature": format!("{name}: {}", local.ty.display_in(program, generics))})
                    })
                };
                program
                    .functions
                    .iter()
                    .filter(|f| f.span.file == span.file)
                    .find_map(|f| local(&f.locals, &f.generics))
                    .or_else(|| {
                        program
                            .tests
                            .iter()
                            .filter(|t| t.span.file == span.file)
                            .find_map(|t| local(&t.locals, &GenericParams::default()))
                    })
            }
        }
    }
}

pub(super) fn declaration_site(
    program: &CheckedProgram,
    decl: Declaration,
) -> Option<(&str, Span)> {
    let site: (&str, Span) = match decl {
        Declaration::Alias(id) => {
            let item = &program.aliases[&id];
            (&item.name, item.span)
        }
        Declaration::Struct(id) => {
            let item = &program.structs[id.0];
            (&item.name, item.span)
        }
        Declaration::Enum(id) => {
            let item = &program.enums[id.0];
            (&item.name, item.span)
        }
        Declaration::Trait(id) => {
            let item = &program.traits[id.0];
            (&item.name, item.span)
        }
        Declaration::Const(id) => {
            let item = &program.consts[id.0];
            (&item.name, item.span)
        }
        Declaration::Function(id) => {
            let item = &program.functions[id.0];
            (&item.name, item.span)
        }
        _ => return None,
    };
    Some(site)
}

pub(crate) struct Symbol {
    pub name: String,
    pub span: Span,
    pub kind: u8,
    pub target: Option<SourceTarget>,
}

pub(crate) fn symbols(program: &CheckedProgram, file: FileId) -> Vec<Symbol> {
    let mut items: Vec<_> = program
        .source_index
        .declarations
        .iter()
        .filter_map(|&decl| {
            let (name, span) = declaration_site(program, decl)?;
            let kind = match decl {
                Declaration::Function(_) => 12,
                Declaration::Alias(_) => 26,
                Declaration::Struct(_) => 23,
                Declaration::Enum(_) => 10,
                Declaration::Trait(_) => 11,
                Declaration::Const(_) => 14,
                _ => return None,
            };
            (span.file == file).then(|| Symbol {
                name: name.into(),
                span,
                kind,
                target: Some(SourceTarget::Declaration(decl)),
            })
        })
        .collect();
    items.extend(
        program
            .tests
            .iter()
            .filter(|t| t.span.file == file)
            .map(|t| Symbol {
                name: t.name.clone(),
                span: t.span,
                kind: 12,
                target: None,
            }),
    );
    items.extend(
        program
            .source_index
            .inherent_impls
            .iter()
            .filter(|(s, _)| s.file == file)
            .map(|(span, name)| Symbol {
                name: format!("impl {name}"),
                span: *span,
                kind: 3,
                target: None,
            }),
    );
    items.extend(
        program
            .impls
            .iter()
            .filter(|i| i.span.file == file)
            .map(|i| Symbol {
                name: render_impl(program, i, None, None)["signature"]
                    .as_str()
                    .unwrap()
                    .into(),
                span: i.span,
                kind: 3,
                target: None,
            }),
    );
    items.sort_by_key(|s| s.span.start);
    items
}

pub(crate) fn expression_at(
    program: &CheckedProgram,
    file: FileId,
    offset: u32,
) -> Option<&InspectedExpr> {
    program
        .inspected_exprs
        .iter()
        .filter(|e| e.span.file == file && (e.span.start..e.span.end).contains(&offset))
        .min_by_key(|e| (e.span.end - e.span.start, e.call.is_none()))
}
