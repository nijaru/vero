//! An associated member can require a trait witness with equations
//! equal to sibling members. Validate the complete witness set, not declaration
//! order or a selected implementation method body.
use super::Traits;
use crate::{
    ast::{AssociatedBound, TypeExprKind},
    check::{Names, Symbol, aliases},
    ir::{
        CheckedProgram, Ty,
        origins::Owner,
        parameters::{Parameters, TypeParameter, TypeRequirement},
        traits::ProjectionError,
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
    pub(super) fn close_associated_layout(&mut self) {
        // A checked sibling equality transports the layout guarantee from
        // its required trait; a bare associated bound does not constrain Self.
        let mut edges = BTreeMap::<_, Vec<_>>::new();
        let mut pending = Vec::new();
        for (trait_id, declaration) in self.declarations.iter().enumerate() {
            pending.extend(
                declaration
                    .sized_members
                    .iter()
                    .map(|member| (trait_id, member.clone())),
            );
            for bound in declaration.associated_bounds.values() {
                for (&source, &sibling) in &bound.equalities {
                    edges
                        .entry((
                            bound.trait_id,
                            self.declarations[bound.trait_id].associated[source].clone(),
                        ))
                        .or_default()
                        .push((trait_id, declaration.associated[sibling].clone()));
                }
            }
        }
        while let Some(source) = pending.pop() {
            for (trait_id, member) in edges.remove(&source).into_iter().flatten() {
                if self.declarations[trait_id]
                    .sized_members
                    .insert(member.clone())
                {
                    pending.push((trait_id, member));
                }
            }
        }
    }

    // Give body typing a rigid namespace without extending any public
    // argument vector. The registry records possible direct equations;
    // native selection forces only identities used by the checked body.
    pub(in crate::check) fn register_body_projections(
        &self,
        program: &mut CheckedProgram,
        definitions: &[crate::check::FunctionDefinition<'_>],
    ) -> Result<()> {
        use crate::ir::{
            parameters::AssociatedSlot,
            traits::{BodyProjection, BodyProjections},
        };
        let mut remaining = aliases::MAX_EXPANDED_NODES;
        for (function, signature) in program.signatures.iter().enumerate() {
            let lexical = program
                .traits
                .lexical_projections
                .get(&function)
                .into_iter()
                .flatten();
            let fixed = signature
                .parameters
                .associated
                .iter()
                .chain(lexical.clone());
            let mut known = fixed
                .clone()
                .map(|slot| {
                    (
                        (slot.subject, slot.trait_id, slot.member.as_str()),
                        slot.index,
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let parent_slots = fixed
                .map(|slot| (slot.index, slot))
                .collect::<BTreeMap<_, _>>();
            let mut projections = BodyProjections::default();
            for slot in lexical {
                projections
                    .equalities
                    .entry((slot.subject, slot.trait_id))
                    .or_default()
                    .insert(slot.member.clone(), slot.index);
            }
            let mut equalities = Vec::new();
            for requirement in &signature.type_requirements {
                let TypeRequirement::Trait {
                    ty: Ty::Parameter(subject),
                    trait_id,
                } = requirement
                else {
                    continue;
                };
                if subject.owner != Owner::Function(function) {
                    continue;
                }
                let definition = &self.declarations[*trait_id];
                let parent = parent_slots.get(&subject.index).and_then(|parent| {
                    let bound = self.associated_bound(parent)?;
                    (bound.trait_id == *trait_id).then_some((*parent, bound))
                });
                for (item, member) in definition.associated.iter().enumerate() {
                    let key = (subject.index, *trait_id, member.as_str());
                    if known.contains_key(&key) {
                        continue;
                    }
                    remaining = remaining
                        .checked_sub(1)
                        .ok_or_else(|| aliases::size_limit(definitions[function].syntax.span))?;
                    if let Some((parent, bound)) = parent
                        && let Some(&sibling) = bound.equalities.get(&item)
                    {
                        equalities.push((
                            key,
                            (
                                parent.subject,
                                parent.trait_id,
                                self.declarations[parent.trait_id].associated[sibling].as_str(),
                            ),
                        ));
                        continue;
                    }
                    let index = signature.parameters.types.len() + projections.slots.len();
                    known.insert(key, index);
                    projections.slots.push(BodyProjection {
                        slot: AssociatedSlot {
                            index,
                            subject: subject.index,
                            trait_id: *trait_id,
                            member: member.clone(),
                        },
                        sized: definition.sized_members.contains(member),
                        bound: definition
                            .associated_bounds
                            .get(&item)
                            .map(|bound| bound.trait_id),
                    });
                }
            }
            for ((subject, trait_id, member), sibling) in equalities {
                let index = known[&sibling];
                projections
                    .equalities
                    .entry((subject, trait_id))
                    .or_default()
                    .insert(member.into(), index);
            }
            if !projections.slots.is_empty() || !projections.equalities.is_empty() {
                program
                    .traits
                    .body_projections
                    .insert(function, projections);
            }
        }
        Ok(())
    }

    pub(in crate::check) fn projected_requirements(
        &self,
        owner: Owner,
        parameters: &Parameters,
    ) -> Vec<TypeRequirement> {
        let mut requirements = Vec::new();
        for slot in &parameters.associated {
            let ty = Ty::Parameter(TypeParameter {
                owner,
                index: slot.index,
            });
            let declaration = &self.declarations[slot.trait_id];
            if declaration.sized_members.contains(&slot.member) {
                requirements.push(TypeRequirement::Sized(ty.clone()));
            }
            if let Some(bound) = self.associated_bound(slot) {
                requirements.push(TypeRequirement::Trait {
                    ty,
                    trait_id: bound.trait_id,
                });
            }
        }
        requirements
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
        for witnesses in program
            .traits
            .by_head
            .values()
            .chain(std::iter::once(&program.traits.blanket))
        {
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
                    if !program
                        .traits
                        .holds(subject, bound.trait_id, &header.type_requirements)
                    {
                        return Err(missing());
                    }
                    for (&member, &sibling) in &bound.equalities {
                        let member_name = &self.declarations[bound.trait_id].associated[member];
                        let sibling_name = &declaration.associated[sibling];
                        let actual = program.project_associated(subject, bound.trait_id, member_name,
                            &header.type_requirements, &mut budget)
                            .map_err(|error| match error {
                                ProjectionError::Size => aliases::size_limit(witness.span),
                                ProjectionError::MissingWitness => missing(),
                                ProjectionError::Unnamed => Diagnostic::new(witness.span, "T001", format!(
                                    "cannot establish equality between associated type {subject_name}.{member_name} and Self.{sibling_name}"
                                )),
                            })?;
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
