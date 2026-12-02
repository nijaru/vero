//! Close private equations demanded by one already-checked template.
use super::{TYPE_NODES, budget, check_term};
use crate::ir::{
    CheckedProgram, Ty,
    origins::Owner,
    parameters::{TypeParameter, substitution_node_count},
    traits::{MAX_WITNESS_NODES, ProjectionError},
};
use std::collections::BTreeMap;

pub(super) struct Types {
    owner: Owner,
    public: Vec<Ty>,
    private: BTreeMap<usize, Ty>,
}

impl Types {
    pub fn new(declaration: usize, public: Vec<Ty>) -> Self {
        Self {
            owner: Owner::Function(declaration),
            public,
            private: BTreeMap::new(),
        }
    }

    pub fn require<'t>(
        &mut self,
        program: &CheckedProgram,
        roots: impl Iterator<Item = &'t Ty>,
    ) -> Result<(), String> {
        let mut projection_budget = MAX_WITNESS_NODES;
        for root in roots {
            let mut pending = vec![root];
            while let Some(ty) = pending.pop() {
                if let Ty::Parameter(parameter) = ty
                    && parameter.owner == self.owner
                    && parameter.index >= self.public.len()
                    && !self.private.contains_key(&parameter.index)
                {
                    let projection = program
                        .traits
                        .body_projection(*parameter)
                        .expect("checked private projection");
                    let slot = &projection.slot;
                    let subject = &self.public[slot.subject];
                    let ty = program
                        .project_associated(
                            subject,
                            slot.trait_id,
                            &slot.member,
                            &[],
                            &mut projection_budget,
                        )
                        .map_err(|error| match error {
                            ProjectionError::Size => budget(),
                            _ => "missing checked body projection in a native instance".into(),
                        })?;
                    check_term(&ty)?;
                    self.private.insert(parameter.index, ty.physical());
                }
                pending.extend(ty.terms());
            }
        }
        Ok(())
    }

    pub fn into_public(self) -> Vec<Ty> {
        self.public
    }

    pub fn argument(&self, index: usize) -> &Ty {
        self.public
            .get(index)
            .or_else(|| self.private.get(&index))
            .expect("demanded checked type argument")
    }

    fn substitute(&self, parameter: TypeParameter) -> &Ty {
        assert_eq!(
            parameter.owner, self.owner,
            "function-scoped checked type binder"
        );
        self.argument(parameter.index)
    }

    pub fn rewrite(&self, ty: &Ty) -> Ty {
        let ty = ty.substitute_parameters(&|origin| origin, &|parameter| {
            self.substitute(parameter).clone()
        });
        assert!(!ty.is_open(), "closed checked instance type");
        ty
    }

    pub fn close(&self, ty: &Ty) -> Result<Ty, String> {
        substitution_node_count(ty, TYPE_NODES, |parameter| Some(self.substitute(parameter)))
            .ok_or_else(budget)?;
        let ty = self.rewrite(ty);
        check_term(&ty)?;
        Ok(ty.physical())
    }
}
