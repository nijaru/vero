//! Named receiver regions, independent of native layout and calling convention.

use super::*;
use crate::diag::{Diagnostic, Result};
use crate::syntax::ast;
use std::collections::BTreeSet;

pub(super) fn may_carry_view(
    program: &CheckedProgram,
    generics: &GenericParams,
    receiver: &Type,
    region: RegionId,
) -> bool {
    definition(program, region).fields.iter().any(|&field| {
        receiver
            .project_field(program, generics, field)
            .may_carry_view(program, generics)
    })
}

pub(super) fn declarations(
    regions: &[ast::Region],
    fields: &[CheckedField],
) -> Result<Vec<CheckedRegion>> {
    let mut names = BTreeSet::new();
    let mut membership = vec![None; fields.len()];
    regions
        .iter()
        .map(|region| {
            let name = &region.name;
            let error = |message| Diagnostic::invalid("V1003", message).at(region.span);
            if !names.insert(name) {
                return Err(error(format!("duplicate region {name}")));
            }
            let mut members = Vec::new();
            for field in &region.fields {
                let index = fields
                    .iter()
                    .position(|f| &f.name == field)
                    .ok_or_else(|| error(format!("unknown field {field} in region {name}")))?;
                if let Some(prior) = membership[index].replace(name) {
                    return Err(error(if prior == name {
                        format!("duplicate field {field} in region {name}")
                    } else {
                        format!("field {field} overlaps regions {prior} and {name}")
                    }));
                }
                members.push(index);
            }
            Ok(CheckedRegion {
                name: name.clone(),
                fields: members,
                span: region.span,
            })
        })
        .collect()
}

pub(super) fn receiver(
    program: &CheckedProgram,
    param: &ast::Parameter,
    receiver: Option<&Type>,
    trait_impl: bool,
) -> Result<Vec<RegionGrant>> {
    let error = |message: &str| Diagnostic::invalid("V1003", message).at(param.span);
    if param
        .accesses
        .iter()
        .all(|access| access.regions.is_empty())
    {
        if param.accesses.len() > 1 {
            return Err(error("a whole parameter accepts only one access intent"));
        }
        return Ok(Vec::new());
    }
    if param.name != "self" || param.ty.is_some() || trait_impl {
        return Err(error(
            "regional footprints require an inherent self receiver",
        ));
    }
    let Some(Type::Struct(id, _)) = receiver else {
        return Err(error("regional footprints require a struct self receiver"));
    };
    let mut seen = BTreeSet::new();
    let mut grants = Vec::new();
    for access in &param.accesses {
        let intent = match access.intent {
            ast::Intent::Read => ProjectionIntent::Read,
            ast::Intent::Mut => ProjectionIntent::Mut,
            ast::Intent::Take => return Err(error("take self cannot have a regional footprint")),
        };
        if access.regions.is_empty() {
            return Err(error("cannot mix whole and regional receiver access"));
        }
        for name in &access.regions {
            let index = program.structs[id.0]
                .regions
                .iter()
                .position(|r| &r.name == name)
                .ok_or_else(|| error(&format!("unknown receiver region {name}")))?;
            if !seen.insert(index) {
                return Err(error(&format!("duplicate receiver region {name}")));
            }
            grants.push(RegionGrant {
                region: RegionId(*id, index),
                intent,
                writeback_from: Vec::new(),
            });
        }
    }
    Ok(grants)
}

pub(super) fn definition(
    program: &CheckedProgram,
    RegionId(owner, index): RegionId,
) -> &CheckedRegion {
    &program.structs[owner.0].regions[index]
}

pub(super) fn receiver_json(program: &CheckedProgram, param: &CheckedParam) -> serde_json::Value {
    use serde_json::json;
    let mut receiver = json!({"intent": param.intent, "footprint": "whole"});
    if !param.regions.is_empty() {
        receiver["footprint"] = json!("regional");
        receiver["regions"] = json!(
            param
                .regions
                .iter()
                .map(|grant| {
                    let mut entry = json!({
                        "name": definition(program, grant.region).name,
                        "intent": grant.intent,
                    });
                    if !grant.writeback_from.is_empty() {
                        entry["writeback_from"] = json!(
                            grant
                                .writeback_from
                                .iter()
                                .map(|s| &s.label)
                                .collect::<Vec<_>>()
                        );
                    }
                    entry
                })
                .collect::<Vec<_>>()
        );
    }
    receiver
}

pub(super) fn receiver_text(program: &CheckedProgram, param: &CheckedParam) -> String {
    if param.regions.is_empty() {
        return match param.intent {
            ParamIntent::Read | ParamIntent::RangeRead => "read self",
            ParamIntent::Mut | ParamIntent::RangeMut => "mut self",
            ParamIntent::Take => "take self",
        }
        .into();
    }
    let mut parts: Vec<_> = param
        .regions
        .iter()
        .map(|grant| {
            let intent = match grant.intent {
                ProjectionIntent::Read => "read",
                ProjectionIntent::Mut => "mut",
            };
            let name = &definition(program, grant.region).name;
            match grant.writeback_from.as_slice() {
                [] => format!("{intent}({name})"),
                [s] => format!("{intent}({name} <= {})", s.label),
                sources => {
                    let terms = sources.iter().map(|s| s.label.as_str()).collect::<Vec<_>>();
                    format!("{intent}({name} <= ({}))", terms.join(", "))
                }
            }
        })
        .collect();
    parts.push("self".into());
    parts.join(" ")
}

pub(super) fn check_access(
    program: &CheckedProgram,
    param: &CheckedParam,
    path: &[LoanProjection],
    acquisition: Acquisition,
    whole_receiver: bool,
    span: Span,
) -> Result<()> {
    use LoanProjection as Part;
    let Type::Struct(id, _) = param.ty else {
        unreachable!("checked regional receiver")
    };
    let item = &program.structs[id.0];
    let exclusive = matches!(
        acquisition,
        Acquisition::Mut | Acquisition::MutSpan | Acquisition::Move
    );
    let allowed = |region| {
        param.regions.iter().any(|grant| {
            grant.region == region && (!exclusive || grant.intent == ProjectionIntent::Mut)
        })
    };
    let error = |message: String, region: Option<RegionId>| {
        let mut diagnostic = Diagnostic::invalid("V1003", message).at(span);
        diagnostic
            .related
            .push((param.span, "regional receiver declared here".into()));
        if let Some(region) = region {
            let definition = definition(program, region);
            diagnostic.related.push((
                definition.span,
                format!("region '{}' declared here", definition.name),
            ));
        }
        Err(diagnostic)
    };
    let region = match path.first() {
        Some(Part::Field(field)) => {
            let Some(index) = item
                .regions
                .iter()
                .position(|region| region.fields.contains(field))
            else {
                return error(
                    format!(
                        "field {} is outside the named regions of self",
                        item.fields[*field].name
                    ),
                    None,
                );
            };
            RegionId(id, index)
        }
        Some(Part::Region(region)) => *region,
        _ => {
            if whole_receiver
                && matches!(acquisition, Acquisition::Read | Acquisition::Mut)
                && (0..item.regions.len()).all(|index| allowed(RegionId(id, index)))
                && (0..item.fields.len()).all(|field| {
                    param
                        .regions
                        .iter()
                        .any(|grant| definition(program, grant.region).fields.contains(&field))
                })
            {
                return Ok(());
            }
            return error(
                "whole self access is not permitted by this regional receiver footprint".into(),
                None,
            );
        }
    };
    if !allowed(region) {
        let intent = if exclusive { "mut" } else { "read" };
        return error(
            format!(
                "regional receiver access requires {intent}({})",
                definition(program, region).name
            ),
            Some(region),
        );
    }
    Ok(())
}
