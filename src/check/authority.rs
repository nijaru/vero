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
    Family,
}

pub(super) struct Access {
    pub kind: Requirement,
    pub permission: proof::Proof,
    pub span: Span,
}

pub(super) type FamilyRoute = (
    Port,
    crate::ir::incoming::Incoming,
    crate::ir::borrowing::Exposure,
);
pub(super) type FamilyRoutes = BTreeSet<FamilyRoute>;

#[derive(Default)]
pub(super) struct Outcome {
    pub families: BTreeMap<FamilyRoute, proof::Proof>,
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
    // A routing proposal selects an already checked graph, not a guarantee.
    // Callers still require its Family fact; publication validates every proof
    // dependency before any checked program can reach lowering.
    pub fn family_routes(&self) -> FamilyRoutes {
        let candidates = self
            .proofs
            .outgoing
            .iter()
            .flat_map(|frame| frame.families.keys().cloned())
            .flat_map(|(port, source, exposure)| {
                [
                    (port.clone(), source.clone(), exposure),
                    (port, source, crate::ir::borrowing::Exposure::Readonly),
                ]
            });
        candidates
            .filter(|family| {
                self.proofs.outgoing.iter().all(|frame| {
                    frame.families.contains_key(family)
                        || (family.2 == crate::ir::borrowing::Exposure::Readonly
                            && frame.families.contains_key(&(
                                family.0.clone(),
                                family.1.clone(),
                                crate::ir::borrowing::Exposure::Full,
                            )))
                })
            })
            .collect()
    }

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
        for family in self.family_routes() {
            if self.proofs.outgoing.iter().all(|frame| {
                frame
                    .families
                    .get(&family)
                    .or_else(|| {
                        (family.2 == crate::ir::borrowing::Exposure::Readonly)
                            .then(|| {
                                frame.families.get(&(
                                    family.0.clone(),
                                    family.1.clone(),
                                    crate::ir::borrowing::Exposure::Full,
                                ))
                            })
                            .flatten()
                    })
                    .is_some_and(|proof| proof.evaluate(published))
            }) {
                facts.families.insert(family);
            }
        }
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
            let before = current.families.len()
                + current.data.len()
                + current.data_when_present.len()
                + current.derived.len()
                + current.permissions.len();
            current.families.extend(facts.families);
            current.data.extend(facts.data);
            current.data_when_present.extend(facts.data_when_present);
            current.derived.extend(facts.derived);
            current.permissions.extend(facts.permissions);
            changed |= before
                != current.families.len()
                    + current.data.len()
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
                    if matches!(access.kind, Requirement::Family) {
                        "T010"
                    } else {
                        "B002"
                    },
                    match access.kind {
                        Requirement::Family => {
                            "whole-family transport or outgoing lineage is not established on every exit"
                        }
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
    fn family_transport_publication_requires_exact_all_exit_graphs() {
        use crate::ir::borrowing::{Exposure, Transport};
        use proof::{Fact, Proof};
        let port = Port::Result(vec![]);
        let source = Incoming::new(0, vec![]);
        let key = (port.clone(), source.clone(), Exposure::Full);
        let base = || Outcome {
            families: BTreeMap::from([(key.clone(), Proof::yes())]),
            ..Outcome::default()
        };
        let gate = Transport {
            function: 1,
            port: port.clone(),
            source: source.clone(),
            exposure: Exposure::Full,
        };
        let required = Proof::fact(Fact::Family(gate));
        let mut functions = crate::check_source("fn f(value:I64)->I64{value}\nfn main()->I64{0}")
            .unwrap()
            .functions;
        let caller = Draft {
            function: functions.remove(0),
            proofs: Proofs {
                outgoing: vec![Outcome {
                    families: BTreeMap::from([(key.clone(), required.clone())]),
                    ..Outcome::default()
                }],
                accesses: vec![Access {
                    kind: Requirement::Family,
                    permission: required,
                    span: Span {
                        source: 0,
                        start: 0,
                        end: 1,
                    },
                }],
            },
        };
        let callee = Draft {
            function: functions.remove(0),
            proofs: Proofs {
                outgoing: vec![base(), base()],
                accesses: vec![],
            },
        };
        let result = publish(vec![caller, callee]).unwrap();
        assert!(
            result
                .iter()
                .all(|function| function.capabilities.families.contains(&key))
        );
        assert!(
            result
                .iter()
                .all(|function| function.capabilities.derived.is_empty()
                    && function.capabilities.permissions.is_empty()),
            "whole graph identity is not independent peer authority"
        );
        let readonly = (port.clone(), source.clone(), Exposure::Readonly);
        for other in [
            readonly.clone(),
            (port, Incoming::new(1, vec![]), Exposure::Full),
        ] {
            let mut function = crate::check_source("fn main()->I64{0}").unwrap().functions;
            let draft = Draft {
                function: function.remove(0),
                proofs: Proofs {
                    outgoing: vec![
                        base(),
                        Outcome {
                            families: BTreeMap::from([(other, Proof::yes())]),
                            ..Outcome::default()
                        },
                    ],
                    accesses: vec![],
                },
            };
            let facts = draft.guarantees(&[]);
            assert!(
                !facts.families.contains(&key),
                "disagreeing exits cannot promise Full identity"
            );
            assert_eq!(
                facts.families.contains(&readonly),
                draft.proofs.outgoing[1].families.contains_key(&readonly),
                "only matching graph identities may meet at Readonly"
            );
        }
        let transport = |exposure| {
            Proof::fact(Fact::Family(Transport {
                function: 0,
                port: readonly.0.clone(),
                source: readonly.1.clone(),
                exposure,
            }))
        };
        let mut published = [Capabilities::default()];
        published[0].families.insert(readonly.clone());
        assert!(transport(Exposure::Readonly).evaluate(&published));
        assert!(!transport(Exposure::Full).evaluate(&published));
    }

    #[test]
    fn shared_element_data_covers_every_member_without_presence_or_peer_authority() {
        use crate::ir::borrowing::Component::{Element, Variant};
        let program = crate::check_source(r#"
#[copy]
enum Choice['a]{Empty,A(&'a I64),B(&'a I64)}
fn empty['a](anchor:&'a I64)->List[&'a I64]{list()}
fn forward['a](input:List[&'a I64])->List[&'a I64]{move input}
fn empty_forward['a](anchor:&'a I64)->List[&'a I64]{forward(empty(anchor))}
fn append['a](target:&mut List[&'a I64],value:&'a I64)->Unit{target.push(value)}
fn install['a](value:&'a I64)->List[&'a I64]{var target:List[&'a I64]=list();append(&mut target,value);target}
fn append_ref['a,'slot](target:&'slot mut List[&'a I64],value:&'a I64)->Unit
where 'a:'slot{target.push(value)}
fn install_ref['a](value:&'a I64)->List[&'a I64]{var target:List[&'a I64]=list();append_ref(&mut target,value);target}
fn make['a](a:&'a I64,b:&'a I64)->List[Choice['a]]{
    var values:List[Choice['a]]=list()
    values.push(Choice.A(a));values.push(Choice.Empty);values.push(Choice.B(b))
    values
}
fn pass['a](values:List[Choice['a]])->List[Choice['a]]{move values}
fn round['a](a:&'a I64,b:&'a I64)->List[Choice['a]]{pass(make(a,b))}
fn main()->I64{0}
"#).unwrap();
        for (name, paths) in [
            ("empty", vec![vec![Element]]),
            ("forward", vec![vec![Element]]),
            ("empty_forward", vec![vec![Element]]),
            ("install", vec![vec![Element]]),
            ("install_ref", vec![vec![Element]]),
            (
                "make",
                vec![vec![Element, Variant(1)], vec![Element, Variant(2)]],
            ),
            (
                "pass",
                vec![vec![Element, Variant(1)], vec![Element, Variant(2)]],
            ),
            (
                "round",
                vec![vec![Element, Variant(1)], vec![Element, Variant(2)]],
            ),
        ] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            let facts = &program.functions[id].capabilities;
            facts.check_schema(&program, id);
            for path in paths {
                let port = Port::Result(path);
                assert!(facts.data_when_present.contains(&port), "{name}: {port:?}");
                assert!(
                    !facts.data.contains(&port),
                    "a repeated role does not prove physical presence"
                );
            }
            assert!(
                facts.derived.is_empty(),
                "Shared validity grants no exclusive lineage"
            );
            assert!(
                facts.permissions.is_empty(),
                "validity grants no distinct-instance entitlement"
            );
        }
        for (name, port) in [
            (
                "append",
                Port::Slot(Incoming::new(0, vec![]).contents(&[Element])),
            ),
            (
                "append_ref",
                Port::Slot(Incoming::new(0, vec![]).contents(&[Element])),
            ),
        ] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            let facts = &program.functions[id].capabilities;
            facts.check_schema(&program, id);
            assert!(
                facts.data_when_present.contains(&port),
                "{name}: original caller slot"
            );
            assert!(!facts.data.contains(&port));
        }
    }

    #[test]
    fn all_member_absence_qualifies_shared_data_but_not_ghost_loaded_shape() {
        use crate::ir::borrowing::Component::{Element, Variant};
        // Ghost producers are checker-only: no nonreturning program is executed.
        let program = crate::check_source(
            r#"
#[copy]
enum Choice['a]{Empty,A(&'a I64),B(&'a I64)}
struct Rows['a]{values:List[Choice['a]]}
fn none['a](anchor:&'a I64)->List[Choice['a]]{
    var values:List[Choice['a]]=list();values.push(Choice.Empty);values
}
fn only_b['a](anchor:&'a I64)->List[Choice['a]]{
    var values:List[Choice['a]]=list();values.push(Choice.B(anchor));values
}
fn ghost['a](anchor:&'a I64)->Choice['a]{ghost(anchor)}
fn poison['a](anchor:&'a I64)->List[Choice['a]]{
    var values:List[Choice['a]]=list();values.push(Choice.Empty);values.push(ghost(anchor));values
}
fn ghost_rows['a,'slot](rows:&'slot Rows['a])->&'slot Rows['a]
where 'a:'slot{ghost_rows(rows)}
fn read_ghost['a,'slot](anchor:&'a I64,slot:&'slot I64)->Choice['a]
where 'a:'slot{
    var values:List[Choice['a]]=list();values.push(Choice.B(anchor))
    let rows=Rows{values:move values}
    let selected=ghost_rows(&rows)
    selected.values.at(0)
}
fn independent['a,'slot](anchor:&'a I64,slot:&'slot I64)->Choice['a]
where 'a:'slot{
    var values:List[Choice['a]]=list();values.push(Choice.B(anchor))
    let rows=Rows{values:move values}
    let selected=ghost_rows(&rows)
    let ignored=selected.values.at(0)
    rows.values.at(0)
}
fn main()->I64{0}
"#,
        )
        .unwrap();
        for (name, repeated, proved) in [
            ("none", true, true),
            ("only_b", true, true),
            ("poison", true, false),
            ("read_ghost", false, false),
            ("independent", false, true),
        ] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            let facts = &program.functions[id].capabilities;
            facts.check_schema(&program, id);
            for tag in [1, 2] {
                let path = if repeated {
                    vec![Element, Variant(tag)]
                } else {
                    vec![Variant(tag)]
                };
                let port = Port::Result(path);
                assert_eq!(
                    facts.data_when_present.contains(&port),
                    proved,
                    "{name}: {port:?}"
                );
                if repeated {
                    assert!(!facts.data.contains(&port), "absence is not physical DATA");
                }
            }
            assert!(facts.derived.is_empty());
            if name == "independent" {
                assert!(
                    facts.data.contains(&Port::Result(vec![Variant(2)])),
                    "every member is B, so a returned copied member has a present B descriptor"
                );
                assert!(!facts.data.contains(&Port::Result(vec![Variant(1)])));
            }
            if repeated {
                assert!(
                    facts.permissions.is_empty(),
                    "all-member absence grants no distinct-instance permission"
                );
            }
        }
    }

    #[test]
    fn repeated_data_neither_bootstraps_nor_hides_missing_eligible_suppliers() {
        use crate::ir::borrowing::Component::{Element, Variant};
        // These hypothetical recursive producers are checker-only.
        let program = crate::check_source(r#"
#[copy]
enum Choice['a]{Empty,A(&'a I64),B(&'a I64)}
fn ghost['a](anchor:&'a I64)->Choice['a]{ghost(anchor)}
fn unknown['a](anchor:&'a I64)->List[&'a I64]{unknown(anchor)}
fn never['a](anchor:&'a I64)->List[&'a I64]{loop{}}
fn empty['a](anchor:&'a I64)->List[&'a I64]{list()}
fn select['a](left:List[&'a I64],right:List[&'a I64],flag:Bool)->List[&'a I64]{if flag{left}else{right}}
fn mixed['a](anchor:&'a I64)->List[&'a I64]{select(empty(anchor),unknown(anchor),true)}
fn clear['a](target:&mut List[&'a I64])->Unit{*target=list()}
fn cleared_unknown['a](anchor:&'a I64)->List[&'a I64]{var target=unknown(anchor);clear(&mut target);target}
fn poisoned['a](anchor:&'a I64)->List[Choice['a]]{
    var values:List[Choice['a]]=list()
    values.push(Choice.A(anchor));values.push(ghost(anchor))
    values
}
fn main()->I64{0}
"#).unwrap();
        for name in ["unknown", "never", "mixed", "cleared_unknown"] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            assert!(
                !program.functions[id]
                    .capabilities
                    .data_when_present
                    .contains(&Port::Result(vec![Element])),
                "{name}"
            );
        }
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "poisoned")
            .unwrap();
        for tag in [1, 2] {
            assert!(
                !program.functions[id]
                    .capabilities
                    .data_when_present
                    .contains(&Port::Result(vec![Element, Variant(tag)]))
            );
        }
    }

    #[test]
    fn retained_addresses_do_not_discharge_loaded_ancestor_data() {
        use crate::ir::borrowing::Component::{Element, Variant};
        // Anchored ghosts are checker-only: retained address candidates are not
        // initialized pointer evidence, and must not poison independent storage.
        let program = crate::check_source(r#"
struct Row['a]{values:List[&'a I64]}
#[copy]
enum Opt['a]{None,Some(&'a I64)}
fn ghost['a](v:&'a List[&'a I64])->&'a List[&'a I64]{ghost(v)}
fn ghost_row['a](v:&'a Row['a])->&'a Row['a]{ghost_row(v)}
fn ghost_opt['a,'slot](v:&'slot Opt['a])->&'slot Opt['a] where 'a:'slot{ghost_opt(v)}
fn ghost_value['a](a:&'a I64)->Opt['a]{ghost_value(a)}
fn copy_after_match['a](a:&'a I64)->Opt['a]{
    let value=ghost_value(a)
    match ghost_opt(&value){Opt.None=>{value},Opt.Some(_)=>{Opt.None}}
}
fn collect['a](v:&'a List[&'a I64])->List[&'a I64]{var out:List[&'a I64]=list();out.push(ghost(v).at(0));out}
fn field['a](v:&'a Row['a])->List[&'a I64]{var out:List[&'a I64]=list();out.push(ghost_row(v).values.at(0));out}
fn independent['a](v:&'a List[&'a I64])->List[&'a I64]{let ignored=ghost(v).at(0);var out:List[&'a I64]=list();out.push(v.at(0));out}
fn copied_empty['a](anchor:&'a I64)->Opt['a]{let value:Opt['a]=Opt.None;*ghost_opt(&value)}
fn direct_empty['a](anchor:&'a I64)->Opt['a]{let value:Opt['a]=Opt.None;*(&value)}
struct Edit['a]{value:&'a mut I64}
fn id['a,'slot](p:&'slot mut Edit['a])->&'slot mut Edit['a] where 'a:'slot{move p}
fn current['a,'slot](p:&'slot mut Edit['a])->I64 where 'a:'slot{
    let chosen=id(move p)
    *chosen.value=*chosen.value+1
    *chosen.value
}
fn main()->I64{0}
"#).unwrap();
        for name in ["collect", "field"] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            assert!(
                !program.functions[id]
                    .capabilities
                    .data_when_present
                    .contains(&Port::Result(vec![Element])),
                "{name}"
            );
        }
        for (name, path, expected) in [
            ("independent", vec![Element], true),
            ("copied_empty", vec![Variant(1)], false),
            ("copy_after_match", vec![Variant(1)], false),
            ("direct_empty", vec![Variant(1)], true),
        ] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            assert_eq!(
                program.functions[id]
                    .capabilities
                    .data_when_present
                    .contains(&Port::Result(path)),
                expected,
                "{name}"
            );
        }
        let error = crate::check_source(
            r#"
struct Edit['a]{value:&'a mut I64}
fn ghost['a,'slot](p:&'slot Edit['a])->&'slot Edit['a] where 'a:'slot{ghost(p)}
fn read['a,'slot](p:&'slot Edit['a])->I64 where 'a:'slot{*ghost(p).value}
fn main()->I64{0}
"#,
        )
        .err()
        .expect("readonly loading cannot launder an exclusive field's DATA");
        assert_eq!(error.code, "B002");
    }

    #[test]
    fn unconditional_data_requires_every_exit_and_current_payload_presence() {
        let program=crate::check_source(r#"
fn same['a](p:&'a mut I64)->&'a mut I64{move p}
fn forwarded['a](p:&'a mut I64)->&'a mut I64{same(move p)}
fn choose['a](p:&'a mut I64,q:&'a mut I64,flag:Bool)->&'a mut I64{if flag{move p}else{move q}}
fn optional['a](p:&'a I64,flag:Bool)->Result[&'a I64,IoError]{if flag{Ok(p)}else{Err(IoError.Read)}}
fn certain['a](p:&'a I64)->Result[&'a I64,IoError]{Ok(p)}
fn opaque['a](p:&'a I64)->Result[&'a I64,IoError]{certain(p)}
fn frozen['a](old:&mut &'a I64,replacement:&'a I64)->&'a I64{let result=*old;*old=move replacement;result}
fn early['a](p:&'a I64,flag:Bool)->Result[&'a I64,IoError]{if flag{return Err(IoError.Read)};Ok(p)}
fn propagated['a](p:&'a I64,flag:Bool)->Result[&'a I64,IoError]{optional(p,flag)?;Ok(p)}
fn cycle['a](p:&'a mut I64)->&'a mut I64{cycle(move p)}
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
        assert!(data("frozen").contains(&Port::Slot(Incoming::new(0, vec![]).contents(&[]))));
    }

    #[test]
    fn verified_absence_does_not_manufacture_static_provenance() {
        let program = crate::check_source(
            r#"
#[copy]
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
        let program = crate::check_source(
            r#"
enum Hold['a]{Empty,Full(&'a mut I64)}
fn unwrap['a](v:Hold['a])->&'a mut I64{match move v{Hold.Empty=>{loop{}},Hold.Full(p)=>{move p}}}
fn phantom()->&'static mut I64{let empty:Hold['static]=Hold.Empty;unwrap(move empty)}
fn main()->I64{0}
"#,
        )
        .unwrap();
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
#[copy]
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
fn clear['a](v:&mut Opt['a])->Unit{*v=Opt.None}
fn rebind['r,'a](var p:&'r mut Opt['a],next:&'r mut Opt['a],result:&'a I64)->&'a I64 where 'a:'r{*p=Opt.None;p=move next;result}
fn ghost()->&'static I64{ghost()}
fn broken(v:&mut Opt['static])->Unit{*v=Opt.Some(ghost())}
fn invalidated()->Opt['static]{var v:Opt['static]=Opt.None;broken(&mut v);v}
fn loop_value()->Opt['static]{loop_value()}
fn loop_forward()->Opt['static]{loop_value()}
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
        let slot = Port::Slot(
            Incoming::new(0, vec![]).contents(&[crate::ir::borrowing::Component::Variant(1)]),
        );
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
fn cyclic['a](p:&'a mut I64)->&'a mut I64{cyclic(move p)}
fn mixed(p:&'static mut I64,flag:Bool)->&'static mut I64{if flag{ghost()}else{move p}}
fn combine(p:&'static mut I64,side:Side)->&'static mut I64{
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
fn propagated['a](saved:&mut ByteView['a],parent:&'a mut &mut Bytes,first:Bool)->Result[I64,IoError]{
    *saved=parent.view()
    step(first)?
    *saved=b"fixed"
    Ok(0)
}
fn returned['a](saved:&mut ByteView['a],parent:&'a mut &mut Bytes,first:Bool)->Result[I64,IoError]{
    *saved=parent.view()
    if first {return Err(IoError.Open)}
    *saved=b"fixed"
    Ok(0)
}
fn cleared['a](saved:&mut ByteView['a],parent:&'a mut &mut Bytes,first:Bool)->Result[I64,IoError]{
    *saved=parent.view()
    *saved=b"fixed"
    step(first)?
    Ok(0)
}
fn fallthrough['a](saved:&mut ByteView['a],parent:&'a mut &mut Bytes)->Unit{
    *saved=parent.view()
}
fn main()->I64{0}
"#,
        )
        .unwrap();
        let saved = Port::Slot(Incoming::new(0, vec![]).contents(&[]));
        let parent = Port::Slot(Incoming::new(1, vec![]).contents(&[]));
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
