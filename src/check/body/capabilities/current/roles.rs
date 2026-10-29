//! Current-storage provenance is an observation under the same choices as DATA.
//! Its marginal cache is navigation only; identity queries use the joint cases.
use super::{Arena, Current, FactId, Value};
use crate::ir::capabilities::Position;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub(super) struct Projection {
    sources: BTreeSet<Position>,
    complete: bool,
}

impl Current {
    pub(super) fn refresh_roles(
        &self,
        arena: &Arena,
        domains: &BTreeMap<Position, BTreeSet<FactId>>,
    ) -> BTreeMap<Position, Projection> {
        domains
            .iter()
            .filter_map(|(position, ids)| {
                let mut sources = BTreeSet::new();
                let mut complete = true;
                let mut observed = false;
                for &id in ids {
                    let case = arena.descriptor(id);
                    if case.retired || case.value.supply.is_absent() {
                        continue;
                    }
                    if let Some(roles) = &case.roles {
                        observed = true;
                        sources.extend(roles.iter().cloned());
                    } else {
                        complete = false;
                    }
                }
                observed.then(|| (position.clone(), Projection { sources, complete }))
            })
            .collect()
    }

    pub fn role_sources(&self, position: &Position) -> Option<&BTreeSet<Position>> {
        self.role_projection
            .get(position)
            .map(|projection| &projection.sources)
    }

    pub fn roles(&self, position: &Position) -> Option<&BTreeSet<Position>> {
        self.role_projection
            .get(position)
            .filter(|projection| projection.complete)
            .map(|projection| &projection.sources)
    }

    pub fn set_roles(&mut self, position: &Position, roles: BTreeSet<Position>) {
        assert!(
            !roles.is_empty(),
            "a current observation has canonical suppliers"
        );
        self.transform_case(position, |case| case.roles = Some(roles.clone()));
    }

    pub fn clear_roles(&mut self, position: &Position) {
        self.transform_case(position, |case| case.roles = None);
    }

    pub fn observe_roles(&mut self, destination: &Position, sources: &[Position]) {
        let inputs = std::iter::once(destination.clone())
            .chain(sources.iter().cloned())
            .collect::<Vec<_>>();
        self.image(destination.clone(), &inputs, |cases| {
            let mut result = cases[0].clone();
            let roles = sources
                .iter()
                .zip(&cases[1..])
                .filter(|(_, case)| !case.value.supply.is_absent())
                .flat_map(|(source, case)| {
                    case.roles
                        .clone()
                        .unwrap_or_else(|| [source.clone()].into())
                })
                .collect::<BTreeSet<_>>();
            result.roles = (!roles.is_empty()).then_some(roles);
            result
        });
    }

    pub fn invalidate_roles(&mut self, changed: &BTreeSet<Position>) {
        let observations = self
            .role_projection
            .iter()
            .filter(|(_, projection)| !projection.sources.is_disjoint(changed))
            .map(|(position, _)| position.clone())
            .collect::<Vec<_>>();
        for position in observations {
            self.transform_case(&position, |case| {
                if case
                    .roles
                    .as_ref()
                    .is_some_and(|roles| !roles.is_disjoint(changed))
                {
                    case.roles = None;
                }
            });
        }
    }

    pub fn invalidate_roles_when(
        &mut self,
        changed: &Position,
        selector: &Position,
        selected: &dyn Fn(&Value) -> bool,
    ) {
        let observations = self
            .role_projection
            .iter()
            .filter(|(_, projection)| projection.sources.contains(changed))
            .map(|(position, _)| position.clone())
            .collect::<Vec<_>>();
        for position in observations {
            self.image(position.clone(), &[position, selector.clone()], |cases| {
                let mut result = cases[0].clone();
                if selected(&cases[1].value)
                    && result
                        .roles
                        .as_ref()
                        .is_some_and(|roles| roles.contains(changed))
                {
                    result.roles = None;
                }
                result
            });
        }
    }

    pub fn narrow_roles(&mut self, position: &Position, selected: &Position) {
        if self.role_projection.contains_key(position) {
            self.transform_case(position, |case| {
                if case
                    .roles
                    .as_ref()
                    .is_some_and(|roles| roles.contains(selected))
                {
                    case.roles = Some([selected.clone()].into());
                }
            });
        }
    }
}
