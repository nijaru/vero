//! Bounded layout/cleanup type discovery over checked templates. Charge work
//! before substitution or cloning, and deduplicate before queueing children.
use super::{TYPE_COUNT, TYPE_NODES, budget, check_term};
use crate::ir::{CheckedProgram, Ty, origins::Owner, parameters::Substitution};
use std::collections::BTreeSet;

// Count term nodes visited, including duplicate edges, not just distinct types.
// This also bounds the total owned terms waiting in the discovery queue.
const TYPE_WORK: usize = TYPE_COUNT * 16;

#[derive(Default)]
pub(super) struct Discovery {
    pub types: BTreeSet<Ty>,
    pending: Vec<Ty>,
    work: usize,
}

impl Discovery {
    pub fn expand(
        &mut self,
        program: &CheckedProgram,
        roots: BTreeSet<Ty>,
        mut select: impl FnMut(&Ty) -> Result<(), String>,
    ) -> Result<(), String> {
        for ty in roots {
            self.root(ty)?;
        }
        while let Some(ty) = self.pending.pop() {
            select(&ty)?;
            match &ty {
                Ty::Record(id, arguments) => {
                    let record = &program.records[*id];
                    let substitution =
                        Substitution::new(Owner::Record(*id), &record.parameters, arguments);
                    for field in &record.fields {
                        self.substitute(&field.ty, &substitution)?;
                    }
                }
                Ty::Enum(id, arguments) => {
                    let enumeration = &program.enums[*id];
                    let substitution =
                        Substitution::new(Owner::Enum(*id), &enumeration.parameters, arguments);
                    for (_, payload) in &enumeration.variants {
                        if let Some(payload) = payload {
                            self.substitute(payload, &substitution)?;
                        }
                    }
                }
                Ty::BuiltinEnum(kind) => {
                    for variant in kind.variants() {
                        if let Some(payload) = variant.payload() {
                            self.root(payload)?;
                        }
                    }
                }
                Ty::Tuple(_)
                | Ty::List(_)
                | Ty::Slice(_)
                | Ty::Reference { .. }
                | Ty::Result(_, _) => {
                    for child in ty.terms() {
                        self.child(child)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn charge(&mut self, nodes: usize) -> Result<(), String> {
        if nodes > TYPE_WORK - self.work {
            return Err(budget());
        }
        self.work += nodes;
        Ok(())
    }

    fn insert(&mut self, ty: Ty) -> Result<(), String> {
        if self.types.contains(&ty) {
            return Ok(());
        }
        if self.types.len() >= TYPE_COUNT {
            return Err(budget());
        }
        self.types.insert(ty.clone());
        self.pending.push(ty);
        Ok(())
    }

    fn root(&mut self, ty: Ty) -> Result<(), String> {
        self.charge(check_term(&ty)?)?;
        self.insert(ty)
    }

    fn child(&mut self, ty: &Ty) -> Result<(), String> {
        self.charge(check_term(ty)?)?;
        self.insert(ty.clone())
    }

    fn substitute(&mut self, ty: &Ty, substitution: &Substitution<'_>) -> Result<(), String> {
        // A small nominal application can multiply a large argument across
        // many template slots. Never construct that substituted tree first.
        let nodes = substitution.node_count(ty, TYPE_NODES).ok_or_else(budget)?;
        self.charge(nodes)?;
        let ty = substitution.ty(ty);
        check_term(&ty)?;
        self.insert(ty.physical())
    }
}

pub(super) fn expand_types(
    program: &CheckedProgram,
    roots: BTreeSet<Ty>,
) -> Result<BTreeSet<Ty>, String> {
    let mut discovery = Discovery::default();
    discovery.expand(program, roots, |_| Ok(()))?;
    Ok(discovery.types)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::{
        IntegerType,
        parameters::{Argument, Parameter, Parameters, TypeParameter},
    };

    #[test]
    fn nominal_preflight_rejects_amplification_before_charging_or_queueing() {
        let owner = Owner::Record(0);
        let parameter = Ty::Parameter(TypeParameter { owner, index: 0 });
        let template = Ty::Record(1, vec![Argument::Type(parameter); 64]);
        let mut argument = Ty::Integer(IntegerType::I64);
        for _ in 0..10 {
            argument = Ty::Result(Box::new(argument.clone()), Box::new(argument));
        }
        let arguments = [Argument::Type(argument)];
        let parameters = Parameters {
            types: vec!["T".into()],
            origins: vec![],
            order: vec![Parameter::Type(0)],
            ..Default::default()
        };
        let substitution = Substitution::new(owner, &parameters, &arguments);
        let mut discovery = Discovery::default();
        assert!(
            discovery
                .substitute(&template, &substitution)
                .unwrap_err()
                .contains("resource budget")
        );
        assert_eq!(discovery.work, 0);
        assert!(discovery.types.is_empty());
        assert!(discovery.pending.is_empty());
    }

    #[test]
    fn duplicate_edges_are_charged_without_growing_the_queue() {
        let mut discovery = Discovery::default();
        for _ in 0..TYPE_WORK {
            discovery.child(&Ty::Unit).unwrap();
        }
        assert_eq!(discovery.pending.len(), 1);
        assert!(discovery.child(&Ty::Unit).is_err());
        assert_eq!(discovery.pending.len(), 1);
    }
}
