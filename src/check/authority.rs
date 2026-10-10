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
    pub data_when_present: BTreeMap<Port, proof::Proof>,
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
        let conditional_ports = self
            .proofs
            .outgoing
            .iter()
            .flat_map(|frame| frame.data_when_present.keys().cloned())
            .collect::<BTreeSet<_>>();
        for port in conditional_ports {
            if self.proofs.outgoing.iter().all(|frame| {
                frame
                    .data_when_present
                    .get(&port)
                    .is_some_and(|proof| proof.evaluate(published))
            }) {
                facts.data_when_present.insert(port);
            }
        }
        for port in &ports {
            if self.proofs.outgoing.iter().all(|frame| {
                frame
                    .derived
                    .get(port)
                    .is_some_and(|proof| proof.evaluate(published))
            }) {
                facts.derived.insert(port.clone());
            }
        }
        let pairs = self
            .proofs
            .outgoing
            .iter()
            .flat_map(|frame| frame.permissions.keys().cloned())
            .collect::<BTreeSet<_>>();
        for pair in pairs {
            if self.proofs.outgoing.iter().all(|frame| {
                frame
                    .permissions
                    .get(&pair)
                    .is_some_and(|proof| proof.evaluate(published))
            }) {
                facts.permissions.insert(pair);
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
            let before = current.data.len()
                + current.data_when_present.len()
                + current.derived.len()
                + current.permissions.len();
            current.data.extend(facts.data);
            current.data_when_present.extend(facts.data_when_present);
            current.derived.extend(facts.derived);
            current.permissions.extend(facts.permissions);
            changed |= before
                != current.data.len()
                    + current.data_when_present.len()
                    + current.derived.len()
                    + current.permissions.len();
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
    fn verified_absence_does_not_manufacture_static_provenance() {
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
        // The checked callee plus conditionally well-formed inputs proves
        // DATA if these initialized root results return. That does not turn
        // absent suppliers into physical provenance or static storage.
        for name in ["choose", "absent", "deep", "static_select", "static_absent"] {
            assert!(data(name).contains(&Port::Result(vec![])), "{name}");
        }
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "static_absent")
            .unwrap();
        let value = program.functions[id].body.tail.as_ref().unwrap();
        assert!(
            !program.functions[id]
                .loans
                .has_data(value.borrowing.roots().iter().copied())
        );
    }

    #[test]
    fn exclusive_conditional_certificates_do_not_manufacture_physical_data() {
        let program=crate::check_source(r#"
enum Hold['a]{Empty,Full(&'a mut I64)}
fn unwrap['a](move v:Hold['a])->&'a mut I64{match move v{Hold.Empty=>{loop{}},Hold.Full(p)=>{move p}}}
fn phantom()->&'static mut I64{let empty:Hold['static]=Hold.Empty;unwrap(move empty)}
fn main()->I64{0}
"#).unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "phantom")
            .unwrap();
        let function = &program.functions[id];
        let root = Port::Result(vec![]);
        assert!(function.capabilities.data.contains(&root));
        assert!(function.capabilities.data_when_present.contains(&root));
        assert!(function.capabilities.derived.contains(&root));
        // The well-formed callee proves validity IF it returns. Empty inputs
        // still supply no actual pointer, owner, or static provenance.
        assert!(
            !function
                .loans
                .has_data(function.body.tail.as_ref().unwrap().borrowing.loans())
        );
    }

    #[test]
    fn finite_conditional_data_preserves_absence_without_publishing_authority() {
        let program=crate::check_source(r#"
enum Opt['a]{None,Some(&'a I64)}
fn identity['a](v:Opt['a])->Opt['a]{v}
fn forward['a](v:Opt['a])->Opt['a]{identity(v)}
fn branch['a](p:&'a I64,flag:Bool)->Opt['a]{if flag{Opt.Some(p)}else{Opt.None}}
fn stored['a](p:&'a I64,flag:Bool)->Opt['a]{var v:Opt['a]=Opt.None;if flag{v=Opt.Some(p)};v}
fn empty['a]()->Opt['a]{Opt.None}
fn empty_forward['a]()->Opt['a]{let v:Opt['a]=Opt.None;identity(v)}
fn selected['a](v:Opt['a])->&'a I64{match forward(v){Opt.None=>{loop{}},Opt.Some(p)=>{p}}}
fn early['a](v:Opt['a],flag:Bool)->Result[Opt['a],IoError]{if flag{return Err(IoError.Read)};Ok(forward(v))}
fn propagate['a](v:Opt['a],flag:Bool)->Result[Opt['a],IoError]{early(v,flag)?;Ok(forward(v))}
fn clear['a](mut v:Opt['a])->Unit{v=Opt.None}
fn rebind['r,'a](move mut p:&'r mut Opt['a],move next:&'r mut Opt['a],result:&'a I64)->&'a I64 where 'a:'r{*p=Opt.None;p=move next;result}
fn ghost()->&'static I64{ghost()}
fn broken(mut v:Opt['static])->Unit{v=Opt.Some(ghost())}
fn invalidated()->Opt['static]{var v:Opt['static]=Opt.None;broken(v);v}
fn loop_value()->Opt['static]{loop_value()}
fn loop_forward()->Opt['static]{loop_value()}
fn list_forward['a](move v:List[&'a I64])->List[&'a I64]{move v}
fn main()->I64{0}
"#).unwrap();
        let facts = |name: &str| {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            &program.functions[id].capabilities
        };
        let some = Port::Result(vec![crate::ir::borrowing::Component::Variant(1)]);
        for name in [
            "identity",
            "forward",
            "branch",
            "stored",
            "empty",
            "empty_forward",
        ] {
            assert!(facts(name).data_when_present.contains(&some), "{name}");
            assert!(!facts(name).data.contains(&some), "{name}");
            assert!(facts(name).derived.is_empty(), "{name}");
            assert!(facts(name).permissions.is_empty(), "{name}");
        }
        assert!(facts("selected").data.contains(&Port::Result(vec![])));
        let nested = Port::Result(vec![
            crate::ir::borrowing::Component::Variant(0),
            crate::ir::borrowing::Component::Variant(1),
        ]);
        for name in ["early", "propagate"] {
            assert!(facts(name).data_when_present.contains(&nested), "{name}");
            assert!(!facts(name).data.contains(&nested), "{name}");
        }
        let slot = Port::Slot(Incoming::new(
            0,
            vec![crate::ir::borrowing::Component::Variant(1)],
        ));
        assert!(facts("clear").data_when_present.contains(&slot));
        let original = Port::Slot(
            Incoming::new(0, vec![]).contents(&[crate::ir::borrowing::Component::Variant(1)]),
        );
        assert!(facts("rebind").data_when_present.contains(&original));
        assert!(!facts("rebind").data.contains(&original));
        for name in [
            "ghost",
            "broken",
            "invalidated",
            "loop_value",
            "loop_forward",
            "list_forward",
        ] {
            assert!(facts(name).data_when_present.is_empty(), "{name}");
        }
    }

    #[test]
    fn lifetime_first_join_does_not_erase_later_unverified_authority() {
        let program = crate::check_source(
            r#"
enum Side{Missing,Bad,Good}
fn ghost()->&'static mut I64{ghost()}
fn cyclic['a](move p:&'a mut I64)->&'a mut I64{cyclic(move p)}
fn mixed(move p:&'static mut I64,flag:Bool)->&'static mut I64{if flag{ghost()}else{move p}}
fn combine(move p:&'static mut I64,side:Side)->&'static mut I64{
    match side{Side.Missing=>{ghost()},Side.Bad=>{cyclic(move p)},Side.Good=>{move p}}
}
fn main()->I64{0}
"#,
        )
        .unwrap();
        for name in ["mixed", "combine"] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            let facts = &program.functions[id].capabilities;
            assert!(facts.derived.is_empty(), "{name}");
            assert!(facts.data_when_present.is_empty(), "{name}");
            assert!(facts.data.is_empty(), "{name}");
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
