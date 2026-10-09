pub(super) mod proof;

use crate::ir::{
    Function,
    capabilities::{Capabilities, Port},
};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Access {
    pub permission: proof::Proof,
    pub span: Span,
}

#[derive(Default)]
pub(super) struct Outcome {
    pub derived: BTreeMap<Port, proof::Proof>,
    pub permissions: BTreeMap<(Port, Port), proof::Proof>,
}

#[derive(Default)]
pub(super) struct Proofs {
    // Each observation freezes the result and continuing caller slots together
    // at one exit. Success-path effects cannot discharge an earlier `?` edge.
    pub outgoing: Vec<Outcome>,
    pub accesses: Vec<Access>,
}

pub(super) struct Draft {
    pub function: Function,
    pub proofs: Proofs,
}

impl Draft {
    fn accesses_valid(&self, published: &[Capabilities]) -> bool {
        self.proofs
            .accesses
            .iter()
            .all(|access| access.permission.evaluate(published))
    }

    fn guarantees(&self, published: &[Capabilities]) -> Capabilities {
        let ports = self
            .proofs
            .outgoing
            .iter()
            .flat_map(|frame| frame.derived.keys().cloned())
            .collect::<BTreeSet<_>>();
        let mut facts = Capabilities::default();
        for port in &ports {
            if self
                .proofs
                .outgoing
                .iter()
                .filter_map(|frame| frame.derived.get(port))
                .all(|proof| proof.evaluate(published))
            {
                facts.derived.insert(port.clone());
            }
            for other in &ports {
                if port == other {
                    continue;
                }
                let mut observed = false;
                let valid = self.proofs.outgoing.iter().all(|frame| {
                    if !(frame.derived.contains_key(port) && frame.derived.contains_key(other)) {
                        return true;
                    }
                    observed = true;
                    frame.permissions[&(port.clone(), other.clone())].evaluate(published)
                });
                if observed && valid {
                    facts.permissions.insert((port.clone(), other.clone()));
                }
            }
        }
        facts
    }
}

pub(super) fn publish(mut drafts: Vec<Draft>) -> Result<Vec<Function>> {
    let mut published = (0..drafts.len())
        .map(|_| Capabilities::default())
        .collect::<Vec<_>>();
    loop {
        let mut changed = false;
        for (id, draft) in drafts.iter().enumerate() {
            // Only previously checked guarantees may establish a promise.
            // Recursive calls cannot assume their own outgoing relationships.
            if !draft.accesses_valid(&published) {
                continue;
            }
            let facts = draft.guarantees(&published);
            let current = &mut published[id];
            let before = current.derived.len() + current.permissions.len();
            current.derived.extend(facts.derived);
            current.permissions.extend(facts.permissions);
            changed |= before != current.derived.len() + current.permissions.len();
        }
        if !changed {
            break;
        }
    }
    for draft in &drafts {
        for access in &draft.proofs.accesses {
            if !access.permission.evaluate(&published) {
                return Err(Diagnostic::new(
                    access.span,
                    "B002",
                    "live loan prevents conflicting storage access; outgoing authority is unverified",
                ));
            }
        }
    }
    for (draft, facts) in drafts.iter_mut().zip(published) {
        draft.function.capabilities = facts;
    }
    Ok(drafts.into_iter().map(|draft| draft.function).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::incoming::Incoming;

    #[test]
    fn outgoing_permissions_include_error_returns_and_unit_fallthrough() {
        let program = crate::check_source(
            r#"
fn step(first:Bool)->Result[I64,IoError]{
    if first {Err(IoError.Open)}else{Ok(0)}
}
fn propagated['a](mut saved:ByteView['a],mut parent:&'a mut Bytes,first:Bool)->Result[I64,IoError]{
    saved=parent.view()
    step(first)?
    saved=b"fixed"
    Ok(0)
}
fn returned['a](mut saved:ByteView['a],mut parent:&'a mut Bytes,first:Bool)->Result[I64,IoError]{
    saved=parent.view()
    if first {return Err(IoError.Open)}
    saved=b"fixed"
    Ok(0)
}
fn cleared['a](mut saved:ByteView['a],mut parent:&'a mut Bytes,first:Bool)->Result[I64,IoError]{
    saved=parent.view()
    saved=b"fixed"
    step(first)?
    Ok(0)
}
fn fallthrough['a](mut saved:ByteView['a],mut parent:&'a mut Bytes)->Unit{
    saved=parent.view()
}
fn main()->I64{0}
"#,
        )
        .unwrap();
        let saved = Port::Slot(Incoming::new(0, vec![]));
        let parent = Port::Slot(Incoming::new(1, vec![]));
        for name in ["propagated", "returned", "cleared", "fallthrough"] {
            let id = program
                .signatures
                .iter()
                .position(|signature| signature.name == name)
                .expect("fixture function");
            let facts = &program.functions[id].capabilities;
            assert!(facts.derived.contains(&parent));
            assert!(facts.permissions.contains(&(parent.clone(), saved.clone())));
            assert_eq!(
                facts.permissions.contains(&(saved.clone(), parent.clone())),
                name == "cleared",
                "{name}"
            );
        }
    }
}
