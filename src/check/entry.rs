//! Checked hosted entry contracts and static, nonallocating report labels.
use super::Input;
use crate::{
    ir::{CheckedProgram, Entry, EntryError, EntryOutput, EntrySuccess, IntegerType, Ty},
    source::{Diagnostic, Result, Span},
};

pub(super) fn check(
    program: &CheckedProgram,
    inputs: &[Input],
    function: usize,
    span: Span,
) -> Result<Entry> {
    let signature = &program.signatures[function];
    if !signature.parameters.types.is_empty() {
        return Err(Diagnostic::new(
            span,
            "T001",
            "main cannot have type parameters",
        ));
    }
    let success = |ty: &Ty| match ty {
        Ty::Unit => Some(EntrySuccess::Unit),
        Ty::Integer(IntegerType::I64) => Some(EntrySuccess::Integer),
        _ => None,
    };
    let output = match &signature.result {
        Ty::Result(ok, error) if success(ok).is_some() => {
            if matches!(
                error.as_ref(),
                Ty::Reference { .. } | Ty::ByteView(_) | Ty::TextView(_)
            ) {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "hosted entry error must be a non-reference, non-slice value",
                ));
            }
            if super::types::embedded_origins(error)
                .iter()
                .any(|origin| *origin != crate::ir::origins::Origin::Static)
            {
                return Err(Diagnostic::new(
                    span,
                    "T001",
                    "hosted entry error must be a closed type",
                ));
            }
            if program.borrow_components(error).iter().any(|(_, leaf)| {
                leaf.borrow().expect("borrow component").0 != crate::ir::origins::Origin::Static
            }) {
                return Err(Diagnostic::new(
                    span,
                    "B003",
                    "hosted entry error cannot contain non-static borrows",
                ));
            }
            let variants = match error.as_ref() {
                Ty::Enum(id, _) => Some(
                    program.enums[*id]
                        .variants
                        .iter()
                        .map(|(name, _)| name.clone())
                        .collect(),
                ),
                Ty::BuiltinEnum(kind) => Some(
                    kind.variants()
                        .iter()
                        .map(|variant| variant.name().to_owned())
                        .collect(),
                ),
                Ty::Result(..) => Some(vec!["Ok".into(), "Err".into()]),
                _ => None,
            };
            EntryOutput::Result {
                success: success(ok).expect("matched hosted success type"),
                error: EntryError {
                    name: name(program, inputs, error),
                    variants,
                },
            }
        }
        ty if success(ty).is_some() => {
            EntryOutput::Success(success(ty).expect("matched hosted success type"))
        }
        _ => return Err(signature_error(span)),
    };
    if !signature.params.is_empty() {
        return Err(signature_error(span));
    }
    Ok(Entry { function, output })
}

fn signature_error(span: Span) -> Diagnostic {
    Diagnostic::new(
        span,
        "T001",
        "main must take no parameters and return void, I64, Result[void, E], or Result[I64, E]",
    )
}

fn name(program: &CheckedProgram, inputs: &[Input], ty: &Ty) -> String {
    match ty {
        Ty::Record(id, _) => {
            let record = &program.records[*id];
            format!("{}.{}", inputs[record.module].name, record.name)
        }
        Ty::Enum(id, _) => {
            let enumeration = &program.enums[*id];
            format!("{}.{}", inputs[enumeration.module].name, enumeration.name)
        }
        Ty::Tuple(items) => format!(
            "({}{})",
            items
                .iter()
                .map(|item| name(program, inputs, item))
                .collect::<Vec<_>>()
                .join(", "),
            if items.len() == 1 { "," } else { "" },
        ),
        Ty::List(item) => format!("List[{}]", name(program, inputs, item)),
        Ty::Slice(item) => format!("Slice[{}]", name(program, inputs, item)),
        Ty::Result(ok, error) => format!(
            "Result[{}, {}]",
            name(program, inputs, ok),
            name(program, inputs, error)
        ),
        Ty::Reference {
            origin,
            access,
            referent,
        } => format!(
            "{}[{}] {}",
            if *access == crate::ir::loans::Access::Exclusive {
                "mut"
            } else {
                "ref"
            },
            program.origin_name(*origin).trim_start_matches('\''),
            name(program, inputs, referent)
        ),
        other => program.type_name(other),
    }
}
