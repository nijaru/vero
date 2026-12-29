use super::*;
use crate::backend::llvm::layout::{TargetLayout, indirect_input, variant_fields, variant_tag};
use crate::checked::representation::Bytes;
use serde::Serialize;
use std::fmt::Write;

#[derive(Serialize)]
struct Layout {
    name: String,
    size: u64,
    align: u64,
    repr_c: bool,
    abi: Abi,
    #[serde(flatten)]
    shape: Shape,
}

#[derive(Serialize)]
struct Abi {
    llvm_type: String,
    read: &'static str,
    take: &'static str,
    r#mut: &'static str,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Shape {
    Struct {
        fields: Vec<Field>,
    },
    Enum {
        tag_offset: u64,
        tag_size: u64,
        payload_offset: u64,
        variants: Vec<Variant>,
    },
}

#[derive(Serialize)]
struct Variant {
    name: String,
    discriminant: u32,
    fields: Vec<Field>,
}

#[derive(Serialize)]
struct Field {
    index: usize,
    name: Option<String>,
    r#type: String,
    offset: u64,
    size: u64,
    align: u64,
}

pub(super) fn render(
    program: &CheckedProgram,
    module: &CheckedModule,
    selection: Selection<'_>,
    json: bool,
) -> Result<String> {
    let mut roots = Vec::new();
    let mut selected = std::collections::BTreeSet::new();
    for (name, decl) in declarations(program, module) {
        let (ty, generics) = match decl {
            Declaration::Struct(id) if module.files.contains(&program.structs[id.0].span.file) => {
                (Type::Struct(id, vec![]), &program.structs[id.0].generics)
            }
            Declaration::Enum(id) if module.files.contains(&program.enums[id.0].span.file) => {
                (Type::Enum(id, vec![]), &program.enums[id.0].generics)
            }
            _ => continue,
        };
        if generics.params.is_empty() {
            roots.push(ty.clone());
        }
        if matches!(selection, Selection::Module)
            || matches!(selection, Selection::Declaration(n) if n == name)
        {
            selected.insert(ty);
        }
    }
    if selected.is_empty() && !matches!(selection, Selection::Module) {
        return Err(Diagnostic::invalid(
            "V1020",
            "--layout requires a struct or enum declaration in this module",
        ));
    }
    let (concrete, instances) = crate::util::time_phase("lower::specialize", || {
        crate::lower::layout_instances(program, &roots)
    })?;
    let target = TargetLayout::for_host();
    let mut types = Vec::new();
    for (source, ty) in instances {
        let definition = match source {
            Type::Struct(id, _) => Type::Struct(id, vec![]),
            Type::Enum(id, _) => Type::Enum(id, vec![]),
            _ => unreachable!(),
        };
        if selected.contains(&definition) {
            types.push(describe(target, program, &source, &concrete, &ty)?);
        }
    }
    if types.is_empty()
        && let Selection::Declaration(name) = selection
    {
        return Err(Diagnostic::invalid(
            "V1020",
            format!("{name}: uninstantiated generics have no concrete target layout"),
        ));
    }
    types.sort_by(|a, b| a.name.cmp(&b.name));
    if json {
        return Ok(json!({
            "schema_version":1, "compiler_revision":env!("VERO_COMPILER_FINGERPRINT"), "mode":"layout",
            "target":{"triple":crate::pkg::Target::host().triple,"pointer_width":target.ptr_bytes*8}, "types":types
        }).to_string());
    }
    let mut text = String::new();
    for t in types {
        let kind = match t.shape {
            Shape::Struct { .. } => "struct",
            Shape::Enum { .. } => "enum",
        };
        writeln!(
            text,
            "{kind} {}: size={} align={} repr_c={} ABI={} (read {}, take {}, mut {})",
            t.name, t.size, t.align, t.repr_c, t.abi.llvm_type, t.abi.read, t.abi.take, t.abi.r#mut
        )
        .unwrap();
        match t.shape {
            Shape::Struct { fields } => print_fields(&mut text, fields, "  "),
            Shape::Enum {
                tag_offset,
                tag_size,
                payload_offset,
                variants,
            } => {
                writeln!(
                    text,
                    "  tag_offset={tag_offset} tag_size={tag_size} payload_offset={payload_offset}"
                )
                .unwrap();
                for v in variants {
                    writeln!(text, "  {} = {}", v.name, v.discriminant).unwrap();
                    print_fields(&mut text, v.fields, "    ");
                }
            }
        }
    }
    Ok(text.trim_end().into())
}

fn print_fields(text: &mut String, fields: Vec<Field>, indent: &str) {
    for f in fields {
        let name = f.name.unwrap_or_else(|| f.index.to_string());
        writeln!(
            text,
            "{indent}{name}: {} offset={} size={} align={}",
            f.r#type, f.offset, f.size, f.align
        )
        .unwrap();
    }
}

fn describe(
    target: TargetLayout,
    program: &CheckedProgram,
    source: &Type,
    native: &CheckedProgram,
    ty: &Type,
) -> Result<Layout> {
    let layout = target.layout_of(native, ty);
    let passing = |intent| {
        if indirect_input(intent, ty) {
            "indirect"
        } else if layout.ty.has_abi_slot() {
            "direct"
        } else {
            "omitted"
        }
    };
    let abi = Abi {
        llvm_type: layout.ty.to_string(),
        read: passing(ParamIntent::Read),
        take: passing(ParamIntent::Take),
        r#mut: passing(ParamIntent::Mut),
    };
    let overflow = || Diagnostic::invalid("V1020", "target layout exceeds address space");
    // Source types retain erased arguments (including pointer pointees).
    // Only specialized types may be used to compute physical storage.
    let fields = |start,
                  checked: Vec<&Type>,
                  storage: Vec<&Type>,
                  names: &[CheckedField],
                  args: &[Type]|
     -> Result<Vec<Field>> {
        let mut bytes = Bytes::new(start, 1);
        let mut result = Vec::new();
        for (index, (field, stored)) in checked.into_iter().zip(storage).enumerate() {
            let l = target.layout_of(native, stored);
            let field_bytes = Bytes::new(l.size, l.align);
            let offset = bytes.field_offset(field_bytes).ok_or_else(overflow)?;
            bytes = bytes.append(field_bytes).ok_or_else(overflow)?;
            let field = field.substitute_and_normalize(program, &GenericParams::default(), args);
            result.push(Field {
                index,
                name: names.get(index).map(|f| f.name.clone()),
                r#type: nominal_display(program, &GenericParams::default(), &field),
                offset,
                size: l.size,
                align: l.align,
            });
        }
        Ok(result)
    };
    let (repr_c, shape) = match (source, ty) {
        (Type::Struct(def, args), Type::Struct(id, _)) => {
            let s = &native.structs[id.0];
            let checked = program.structs[def.0]
                .fields
                .iter()
                .map(|f| &f.ty)
                .collect();
            let storage = s.fields.iter().map(|f| &f.ty).collect();
            (
                s.repr_c,
                Shape::Struct {
                    fields: fields(0, checked, storage, &s.fields, args)?,
                },
            )
        }
        (Type::Enum(def, args), Type::Enum(id, _)) => {
            let payload_offset = Bytes::TAG
                .field_offset(Bytes::new(0, layout.align))
                .ok_or_else(overflow)?;
            let mut variants = Vec::new();
            for (i, v) in native.enums[id.0].variants.iter().enumerate() {
                let variant = VariantId::Enum(*id, i);
                let names = match &v.payload {
                    VariantPayload::Record(f) => f.as_slice(),
                    _ => &[],
                };
                let checked = variant_fields(program, source, VariantId::Enum(*def, i));
                let storage = variant_fields(native, ty, variant);
                variants.push(Variant {
                    name: v.name.clone(),
                    discriminant: variant_tag(variant),
                    fields: fields(payload_offset, checked, storage, names, args)?,
                });
            }
            (
                false,
                Shape::Enum {
                    tag_offset: 0,
                    tag_size: Bytes::TAG.size,
                    payload_offset,
                    variants,
                },
            )
        }
        _ => unreachable!("nominal layout instance"),
    };
    Ok(Layout {
        name: nominal_display(program, &GenericParams::default(), source),
        size: layout.size,
        align: layout.align,
        repr_c,
        abi,
        shape,
    })
}
