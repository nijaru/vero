//! Normalize a checked associated slot with the same trait registry used for
//! method dispatch. A projection in a template never chooses its subject.
use super::TraitWitness;
use crate::ir::{
    CheckedProgram, Ty,
    origins::{Origin, Owner},
    parameters::{Substitution, TypeParameter, TypeRequirement},
};

// Recursive associated equations can now follow nested reference heads.
// Keep the native/checker call stack bounded independently of output size.
const MAX_PROJECTION_DEPTH: usize = 64;

pub(crate) enum ProjectionError {
    MissingWitness,
    Unnamed,
    Size,
}

impl CheckedProgram {
    pub(crate) fn project_associated(
        &self,
        subject: &Ty,
        trait_id: usize,
        member: &str,
        assumptions: &[TypeRequirement],
        budget: &mut usize,
    ) -> Result<Ty, ProjectionError> {
        self.project_associated_at(
            subject,
            trait_id,
            member,
            assumptions,
            budget,
            MAX_PROJECTION_DEPTH,
        )
    }

    fn project_associated_at(
        &self,
        subject: &Ty,
        trait_id: usize,
        member: &str,
        assumptions: &[TypeRequirement],
        budget: &mut usize,
        depth: usize,
    ) -> Result<Ty, ProjectionError> {
        if let Ty::Parameter(subject) = subject
            && let Some(slot) = self
                .parameters(subject.owner)
                .associated
                .iter()
                .find(|slot| {
                    slot.subject == subject.index
                        && slot.trait_id == trait_id
                        && slot.member == member
                })
        {
            // A checked generic signature already chose a rigid slot for
            // this equation. A second route to membership must not change
            // its representation halfway through forwarding the value.
            *budget = budget.checked_sub(1).ok_or(ProjectionError::Size)?;
            return Ok(Ty::Parameter(TypeParameter {
                owner: subject.owner,
                index: slot.index,
            }));
        }
        if let Ty::Parameter(parameter) = subject
            && let Owner::Function(function) = parameter.owner
            && let Some(index) = self
                .traits
                .body_projections
                .get(&function)
                .and_then(|projections| projections.resolve(parameter.index, trait_id, member))
        {
            *budget = budget.checked_sub(1).ok_or(ProjectionError::Size)?;
            return Ok(Ty::Parameter(TypeParameter {
                owner: parameter.owner,
                index,
            }));
        }
        if let Some(witness) = self.traits.proved_witness(subject, trait_id, assumptions) {
            let next = depth.checked_sub(1).ok_or(ProjectionError::Size)?;
            let (types, origins) =
                self.witness_arguments_at(witness, subject, assumptions, budget, next)?;
            let id = witness.implementation;
            let header = &self.implementations[id];
            let equation = &header.associated_types.as_ref().expect("checked equations")[member];
            let substitution = Substitution::for_owner(Owner::Implementation(id), &types, &origins);
            *budget -= substitution
                .node_count(equation, *budget)
                .ok_or(ProjectionError::Size)?;
            return Ok(substitution.ty(equation));
        }
        Err(
            if matches!(subject, Ty::Parameter(_))
                && self.traits.holds(subject, trait_id, assumptions)
            {
                ProjectionError::Unnamed
            } else {
                ProjectionError::MissingWitness
            },
        )
    }

    pub(super) fn witness_arguments(
        &self,
        witness: &TraitWitness,
        subject: &Ty,
        assumptions: &[TypeRequirement],
        budget: &mut usize,
    ) -> Result<(Vec<Ty>, Vec<Origin>), ProjectionError> {
        self.witness_arguments_at(witness, subject, assumptions, budget, MAX_PROJECTION_DEPTH)
    }

    fn witness_arguments_at(
        &self,
        witness: &TraitWitness,
        subject: &Ty,
        assumptions: &[TypeRequirement],
        budget: &mut usize,
        depth: usize,
    ) -> Result<(Vec<Ty>, Vec<Origin>), ProjectionError> {
        let id = witness.implementation;
        let header = &self.implementations[id];
        let (mut types, origins) =
            Substitution::trait_implementation(id, header, subject).into_arguments();
        for slot in &header.parameters.associated {
            let projected = self.project_associated_at(
                &types[slot.subject],
                slot.trait_id,
                &slot.member,
                assumptions,
                budget,
                depth,
            )?;
            debug_assert_eq!(slot.index, types.len());
            types.push(projected);
        }
        Ok((types, origins))
    }
}
