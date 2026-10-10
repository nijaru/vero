pub(super) mod proof;

use crate::ir::{
    Function,
    capabilities::{Capabilities, Port},
};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

pub(super) enum Requirement {
    Authority,
    Data,
}

pub(super) struct Access {
    pub kind: Requirement,
    pub permission: proof::Proof,
    pub span: Span,
}

#[derive(Default)]
pub(super) struct Outcome {
    pub data: BTreeMap<Port, proof::Proof>,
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
        let data_ports = self
            .proofs
            .outgoing
            .iter()
            .flat_map(|frame| frame.data.keys().cloned())
            .collect::<BTreeSet<_>>();
        for port in data_ports {
            if self.proofs.outgoing.iter().all(|frame| {
                frame
                    .data
                    .get(&port)
                    .is_some_and(|proof| proof.evaluate(published))
            }) {
                facts.data.insert(port);
            }
        }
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
            let before = current.data.len() + current.derived.len() + current.permissions.len();
            current.data.extend(facts.data);
            current.derived.extend(facts.derived);
            current.permissions.extend(facts.permissions);
            changed |=
                before != current.data.len() + current.derived.len() + current.permissions.len();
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
                    match access.kind {
                        Requirement::Authority => {
                            "live loan prevents conflicting storage access; outgoing authority is unverified"
                        }
                        Requirement::Data => {
                            "exclusive descriptor DATA is not established on every alternative"
                        }
                    },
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
    fn unconditional_data_requires_every_exit_and_current_payload_presence() {
        let program=crate::check_source(r#"
fn same['a](move p:&'a mut I64)->&'a mut I64{move p}
fn forwarded['a](move p:&'a mut I64)->&'a mut I64{same(move p)}
fn choose['a](move p:&'a mut I64,move q:&'a mut I64,flag:Bool)->&'a mut I64{if flag{move p}else{move q}}
fn optional['a](p:&'a I64,flag:Bool)->Result[&'a I64,IoError]{if flag{Ok(p)}else{Err(IoError.Read)}}
fn certain['a](p:&'a I64)->Result[&'a I64,IoError]{Ok(p)}
fn opaque['a](p:&'a I64)->Result[&'a I64,IoError]{certain(p)}
fn frozen['a](mut old:&'a I64,move replacement:&'a I64)->&'a I64{let result=old;old=move replacement;result}
fn early['a](p:&'a I64,flag:Bool)->Result[&'a I64,IoError]{if flag{return Err(IoError.Read)};Ok(p)}
fn propagated['a](p:&'a I64,flag:Bool)->Result[&'a I64,IoError]{optional(p,flag)?;Ok(p)}
fn cycle['a](move p:&'a mut I64)->&'a mut I64{cycle(move p)}
fn main()->I64{0}
"#).unwrap();
        let data = |name: &str| {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            &program.functions[id].capabilities.data
        };
        for name in ["same", "forwarded", "choose", "frozen"] {
            assert!(data(name).contains(&Port::Result(vec![])), "{name}");
        }
        let payload = Port::Result(vec![crate::ir::borrowing::Component::Variant(0)]);
        assert!(data("certain").contains(&payload));
        for name in ["optional", "early", "propagated", "opaque", "cycle"] {
            assert!(data(name).is_empty(), "{name}");
        }
        assert!(data("frozen").contains(&Port::Slot(Incoming::new(0, vec![]))));
    }

    #[test]
    fn missing_suppliers_are_obligations_not_static_constants() {
        let program = crate::check_source(
            r#"
enum Opt['a]{None,Some(&'a I64)}
fn unwrap['a](v:Opt['a])->&'a I64{match v{Opt.None=>{loop{}},Opt.Some(p)=>{p}}}
fn choose['a](unused:&'a I64,v:Opt['a])->&'a I64{unwrap(v)}
fn absent['a](unused:&'a I64)->&'a I64{let empty:Opt['a]=Opt.None;choose(unused,empty)}
fn nested['a](unused:&'a I64,v:Opt['a])->&'a I64{match v{Opt.None=>{loop{}},Opt.Some(p)=>{p}}}
enum Wrapper['a]{None,Some(&'a Opt['a])}
fn select['a](unused:&'a I64,wrapped:Wrapper['a])->&'a I64{unused}
fn deep['a](unused:&'a I64)->&'a I64{let empty:Wrapper['a]=Wrapper.None;select(unused,empty)}
fn static_select(v:Opt['static])->&'static I64{unwrap(v)}
fn static_absent()->&'static I64{let empty:Opt['static]=Opt.None;static_select(empty)}
fn main()->I64{0}
"#,
        )
        .unwrap();
        let data = |name: &str| {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            &program.functions[id].capabilities.data
        };
        assert!(data("unwrap").contains(&Port::Result(vec![])));
        assert!(data("nested").contains(&Port::Result(vec![])));
        for name in ["choose", "absent", "deep", "static_select", "static_absent"] {
            assert!(data(name).is_empty(), "{name}");
        }
    }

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
