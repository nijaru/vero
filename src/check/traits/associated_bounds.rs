//! An associated member can require a nominal trait witness with equations
//! equal to sibling members. Validate the complete witness set, not declaration
//! order or a selected implementation method body.
use super::{Traits, apply_associated_equation};
use crate::{
    ast::{AssociatedBound, TypeExprKind},
    check::{Names, Symbol, aliases, parameters},
    ir::{
        CheckedProgram, Ty,
        origins::Owner,
        parameters::{Parameters, Substitution, TypeParameter, TypeRequirement},
    },
    source::{Diagnostic, Result},
};
use std::collections::BTreeMap;

pub(in crate::check) struct Bound {
    pub trait_id: usize,
    // Index into the required trait's members -> index into the enclosing trait's members.
    pub equalities: BTreeMap<usize, usize>,
}

impl Traits {
    pub(in crate::check) fn projected_requirements(
        &self,
        owner: Owner,
        parameters: &Parameters,
    ) -> Vec<TypeRequirement> {
        parameters
            .associated
            .iter()
            .filter_map(|slot| {
                let trait_id = self.associated_bound(slot)?.trait_id;
                Some(TypeRequirement::Trait {
                    ty: Ty::Parameter(TypeParameter {
                        owner,
                        index: slot.index,
                    }),
                    trait_id,
                })
            })
            .collect()
    }

    pub(super) fn associated_bound(
        &self,
        slot: &crate::ir::parameters::AssociatedSlot,
    ) -> Option<&Bound> {
        let declaration = &self.declarations[slot.trait_id];
        let member = declaration
            .associated
            .iter()
            .position(|name| name == &slot.member)?;
        declaration.associated_bounds.get(&member)
    }

    pub(super) fn resolve_associated_bound(
        &self,
        names: &Names<'_>,
        enclosing: usize,
        source: &AssociatedBound,
    ) -> Result<Bound> {
        let enclosing = &self.declarations[enclosing];
        let Symbol::Trait(trait_id) =
            names.symbol(enclosing.module, &source.trait_path, source.span)?
        else {
            return Err(Diagnostic::new(
                source.span,
                "T001",
                "associated bound must name a trait",
            ));
        };
        let required = &self.declarations[trait_id];
        if enclosing.public && !required.public {
            return Err(Diagnostic::new(
                source.span,
                "N003",
                "public associated bound names a private trait",
            ));
        }
        let mut equalities = BTreeMap::new();
        for (name, expected, site) in &source.equalities {
            let member = required
                .associated
                .iter()
                .position(|member| member == name)
                .ok_or_else(|| {
                    Diagnostic::new(
                        *site,
                        "N002",
                        format!("unknown associated type {name} in bound"),
                    )
                })?;
            let sibling = match &expected.kind {
                TypeExprKind::Named { path, args: None }
                    if path.len() == 2 && path[0] == "Self" =>
                {
                    &path[1]
                }
                _ => {
                    return Err(Diagnostic::new(
                        expected.span,
                        "T010",
                        "only Self member projections are supported in associated equalities",
                    ));
                }
            };
            let sibling = enclosing
                .associated
                .iter()
                .position(|member| member == sibling)
                .ok_or_else(|| {
                    Diagnostic::new(
                        expected.span,
                        "N002",
                        format!("unknown associated type {sibling}"),
                    )
                })?;
            if equalities.insert(member, sibling).is_some() {
                return Err(Diagnostic::new(
                    *site,
                    "N001",
                    "duplicate associated equality in bound",
                ));
            }
        }
        Ok(Bound {
            trait_id,
            equalities,
        })
    }

    pub(super) fn check_associated_bounds(&self, program: &CheckedProgram) -> Result<()> {
        for witnesses in program.traits.by_head.values() {
            for (&trait_id, witness) in witnesses {
                let declaration = &self.declarations[trait_id];
                if declaration.associated_bounds.is_empty() {
                    continue;
                }
                let header = &program.implementations[witness.implementation];
                let equations = header.associated_types.as_ref().expect("checked equations");
                let mut budget = aliases::MAX_EXPANDED_NODES;
                for (&member, bound) in &declaration.associated_bounds {
                    let subject_name = &declaration.associated[member];
                    let subject = &equations[subject_name];
                    let missing = || {
                        Diagnostic::new(
                            witness.span,
                            "T001",
                            format!(
                                "associated type {subject_name} does not implement {}",
                                program.traits.names[bound.trait_id]
                            ),
                        )
                    };
                    if !parameters::trait_holds(
                        program,
                        subject,
                        bound.trait_id,
                        &header.type_requirements,
                    ) {
                        return Err(missing());
                    }
                    if bound.equalities.is_empty() {
                        continue;
                    }
                    let id = program
                        .traits
                        .implementation_for_head(subject, bound.trait_id)
                        .ok_or_else(missing)?;
                    let supplying = &program.implementations[id];
                    let substitution = Substitution::trait_implementation(id, supplying, subject);
                    for (&member, &sibling) in &bound.equalities {
                        let member_name = &self.declarations[bound.trait_id].associated[member];
                        let sibling_name = &declaration.associated[sibling];
                        let actual = apply_associated_equation(
                            &substitution,
                            supplying,
                            member_name,
                            &mut budget,
                            witness.span,
                        )?;
                        let expected = &equations[sibling_name];
                        if &actual != expected {
                            let origin_mismatch = actual.physical() == expected.physical();
                            return Err(Diagnostic::new(
                                witness.span,
                                if origin_mismatch { "B003" } else { "T001" },
                                format!(
                                    "associated type {subject_name}.{member_name} does not match Self.{sibling_name}"
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
