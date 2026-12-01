pub(super) mod proof;

use crate::ir::{
    Function,
    capabilities::{Capabilities, Port},
};
use crate::source::{Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

pub(super) enum Requirement {
    Authority,
    Result,
    Data,
    SharedData,
    Derived,
    Family,
}

pub(super) struct Access {
    pub kind: Requirement,
    pub permission: proof::Proof,
    pub span: Span,
}

pub(super) type FamilyPort = (Port, crate::ir::borrowing::Exposure);

#[derive(Default)]
pub(super) struct Outcome {
    pub families: BTreeMap<FamilyPort, proof::Proof>,
    pub data: BTreeMap<Port, proof::Proof>,
    pub data_when_present: BTreeMap<Port, proof::Proof>,
    // Public normal-return obligations, checked independently of the
    // least-fixed-point facts below; never exported as established evidence.
    pub validity: BTreeMap<Port, proof::Proof>,
    pub lineage: BTreeMap<Port, proof::Proof>,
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
        let families = self
            .proofs
            .outgoing
            .iter()
            .flat_map(|frame| frame.families.keys().cloned())
            .flat_map(|(port, exposure)| {
                [
                    (port.clone(), exposure),
                    (port, crate::ir::borrowing::Exposure::Readonly),
                ]
            })
            .collect::<BTreeSet<_>>();
        for family in families {
            if self.proofs.outgoing.iter().all(|frame| {
                frame
                    .families
                    .get(&family)
                    .or_else(|| {
                        (family.1 == crate::ir::borrowing::Exposure::Readonly)
                            .then(|| {
                                frame
                                    .families
                                    .get(&(family.0.clone(), crate::ir::borrowing::Exposure::Full))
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
        facts
    }
}

pub(super) fn publish(
    mut drafts: Vec<Draft>,
    continuing_families: &[Option<crate::ir::incoming::Incoming>],
) -> Result<Vec<Function>> {
    assert_eq!(drafts.len(), continuing_families.len());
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
                + current.derived.len();
            current.families.extend(facts.families);
            current.data.extend(facts.data);
            current.data_when_present.extend(facts.data_when_present);
            current.derived.extend(facts.derived);
            changed |= before
                != current.families.len()
                    + current.data.len()
                    + current.data_when_present.len()
                    + current.derived.len();
        }
        if !changed {
            break;
        }
    }
    // On every normal exit the body's continuing slot must satisfy the
    // same conditional whole-family requirement it is allowed to use after
    // a call. Justification is by induction on returning invocations, not
    // by starting the publication fixed point with these slot facts.
    let valid_continuing_family = |contract: &crate::ir::borrowing::FamilyContract| {
        let Port::Slot(source) = &contract.port else {
            return false;
        };
        continuing_families[contract.function].as_ref() == Some(source)
    };
    for (draft, continuing) in drafts.iter().zip(continuing_families) {
        for access in &draft.proofs.accesses {
            if !access
                .permission
                .validate(&published, valid_continuing_family)
            {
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
                        Requirement::Result => {
                            "returned capabilities must be jointly usable alongside continuing caller storage"
                        }
                        Requirement::Data => {
                            "exclusive descriptor DATA is not established on every alternative"
                        }
                        Requirement::SharedData => {
                            "shared descriptor DATA is not established on every alternative"
                        }
                        Requirement::Derived => {
                            "exclusive descriptor lineage is not established on every alternative"
                        }
                    },
                ));
            }
        }
        if let Some(source) = continuing {
            use crate::ir::borrowing::Exposure;
            let key = (Port::Slot(source.clone()), Exposure::Full);
            // Typed absence supplies a witness too. Missing observation of an
            // exit is not evidence that its continuing family is valid.
            if !draft.proofs.outgoing.iter().all(|frame| {
                frame.families.get(&key).is_some_and(|permission| {
                    permission.validate(&published, valid_continuing_family)
                })
            }) {
                return Err(Diagnostic::new(
                    draft.function.body.span,
                    "T010",
                    "continuing population lacks a checked whole-family witness at a normal exit",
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
    fn family_publication_requires_grounded_all_exit_port_promises() {
        use crate::ir::borrowing::{Exposure, FamilyContract};
        use proof::{Fact, Proof};
        let port = Port::Result(vec![]);
        let key = (port.clone(), Exposure::Full);
        let base = || Outcome {
            families: BTreeMap::from([(key.clone(), Proof::yes())]),
            ..Outcome::default()
        };
        let gate = FamilyContract {
            function: 1,
            port: port.clone(),
            exposure: Exposure::Full,
        };
        let required = Proof::fact(Fact::Family(gate));
        let mut functions = crate::check_source("fn f(value:i64)->i64{value}\nfn main()->i64{0}")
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
        let result = publish(vec![caller, callee], &[None, None]).unwrap();
        assert!(
            result
                .iter()
                .all(|function| function.capabilities.families.contains(&key))
        );
        assert!(
            result
                .iter()
                .all(|function| function.capabilities.derived.is_empty()),
            "family promises do not invent descriptor DATA/Derived facts"
        );
        let readonly = (port.clone(), Exposure::Readonly);
        for other in [
            readonly.clone(),
            (
                Port::Result(vec![crate::ir::borrowing::Component::Field(1)]),
                Exposure::Full,
            ),
        ] {
            let mut function = crate::check_source("fn main()->i64{0}").unwrap().functions;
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
                "every exit must establish the same Full port promise"
            );
            assert_eq!(
                facts.families.contains(&readonly),
                draft.proofs.outgoing[1].families.contains_key(&readonly),
                "only the same port may meet at Readonly"
            );
        }
        let transport = |exposure| {
            Proof::fact(Fact::Family(FamilyContract {
                function: 0,
                port: readonly.0.clone(),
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
@derive(Copy)
enum Choice[origin a]{Empty,A(ref[a] i64),B(ref[a] i64)}
fn empty[origin a](anchor:ref[a] i64)->List[ref[a] i64]{List[_].new()}
fn forward[origin a](input:List[ref[a] i64])->List[ref[a] i64]{move input}
fn empty_forward[origin a](anchor:ref[a] i64)->List[ref[a] i64]{forward(empty(anchor))}
fn append[origin a](target:mut List[ref[a] i64],value:ref[a] i64)->void{target.try_push(value).unwrap()}
fn install[origin a](value:ref[a] i64)->List[ref[a] i64]{var target:List[ref[a] i64]=List[_].new();append(mut target,value);target}
fn append_ref[origin a,origin slot](target:mut[slot] List[ref[a] i64],value:ref[a] i64)->void
where origin a:slot{target.try_push(value).unwrap()}
fn install_ref[origin a](value:ref[a] i64)->List[ref[a] i64]{var target:List[ref[a] i64]=List[_].new();append_ref(mut target,value);target}
fn make[origin a](a:ref[a] i64,b:ref[a] i64)->List[Choice[origin a]]{
    var values:List[Choice[origin a]]=List[_].new()
    values.try_push(Choice.A(a)).unwrap();values.try_push(Choice.Empty).unwrap();values.try_push(Choice.B(b)).unwrap()
    values
}
fn pass[origin a](values:List[Choice[origin a]])->List[Choice[origin a]]{move values}
fn round[origin a](a:ref[a] i64,b:ref[a] i64)->List[Choice[origin a]]{pass(make(a,b))}
fn main()->i64{0}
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
    fn all_member_absence_distinguishes_weak_repeated_data_from_rooted_relays() {
        use crate::ir::borrowing::Component::{Element, Variant};
        // Ghost producers are checker-only: no nonreturning program is executed.
        let program = crate::check_source(
            r#"
@derive(Copy)
enum Choice[origin a]{Empty,A(ref[a] i64),B(ref[a] i64)}
struct Rows[origin a]{values:List[Choice[origin a]]}
fn none[origin a](anchor:ref[a] i64)->List[Choice[origin a]]{
    var values:List[Choice[origin a]]=List[_].new();values.try_push(Choice.Empty).unwrap();values
}
fn only_b[origin a](anchor:ref[a] i64)->List[Choice[origin a]]{
    var values:List[Choice[origin a]]=List[_].new();values.try_push(Choice.B(anchor)).unwrap();values
}
fn unknown[origin a](anchor:ref[a] i64)->List[Choice[origin a]]{unknown(anchor)}
fn poison[origin a](anchor:ref[a] i64)->List[Choice[origin a]]{
    var values:List[Choice[origin a]]=List[_].new();values.try_push(Choice.Empty).unwrap();values.try_push(unknown(anchor)[0]).unwrap();values
}
fn relay_rows[origin a,origin slot](rows:ref[slot] Rows[origin a])->ref[slot] Rows[origin a]
where origin a:slot{relay_rows(rows)}
fn read_relay[origin a,origin slot](anchor:ref[a] i64,slot:ref[slot] i64)->Choice[origin a]
where origin a:slot{
    var values:List[Choice[origin a]]=List[_].new();values.try_push(Choice.B(anchor)).unwrap()
    let rows=Rows{values:move values}
    let selected=relay_rows(ref rows)
    selected.values[0]
}
fn independent[origin a,origin slot](anchor:ref[a] i64,slot:ref[slot] i64)->Choice[origin a]
where origin a:slot{
    var values:List[Choice[origin a]]=List[_].new();values.try_push(Choice.B(anchor)).unwrap()
    let rows=Rows{values:move values}
    let selected=relay_rows(ref rows)
    let ignored=selected.values[0]
    rows.values[0]
}
fn main()->i64{0}
"#,
        )
        .unwrap();
        for (name, repeated, proved) in [
            ("none", true, true),
            ("only_b", true, true),
            ("poison", true, false),
            ("read_relay", false, true),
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
        }
    }

    #[test]
    fn repeated_data_neither_bootstraps_nor_hides_missing_eligible_suppliers() {
        use crate::ir::borrowing::Component::{Element, Variant};
        // These hypothetical recursive producers are checker-only.
        let program = crate::check_source(r#"
@derive(Copy)
enum Choice[origin a]{Empty,A(ref[a] i64),B(ref[a] i64)}
fn unknown_choice[origin a](anchor:ref[a] i64)->List[Choice[origin a]]{unknown_choice(anchor)}
fn unknown[origin a](anchor:ref[a] i64)->List[ref[a] i64]{unknown(anchor)}
fn diverge[origin a](anchor:ref[a] i64)->List[ref[a] i64]{loop{}}
fn empty[origin a](anchor:ref[a] i64)->List[ref[a] i64]{List[_].new()}
fn select[origin a](left:List[ref[a] i64],right:List[ref[a] i64],flag:bool)->List[ref[a] i64]{if flag{left}else{right}}
fn mixed[origin a](anchor:ref[a] i64)->List[ref[a] i64]{select(empty(anchor),unknown(anchor),true)}
fn clear[origin a](target:mut List[ref[a] i64])->void{deref target=List[_].new()}
fn cleared_unknown[origin a](anchor:ref[a] i64)->List[ref[a] i64]{var target=unknown(anchor);clear(mut target);target}
fn poisoned[origin a](anchor:ref[a] i64)->List[Choice[origin a]]{
    var values:List[Choice[origin a]]=List[_].new()
    values.try_push(Choice.A(anchor)).unwrap();values.try_push(unknown_choice(anchor)[0]).unwrap()
    values
}
fn main()->i64{0}
"#).unwrap();
        for name in ["unknown", "diverge", "mixed", "cleared_unknown"] {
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
    fn rooted_shared_relays_preserve_data_without_waiving_weak_ancestors() {
        use crate::ir::borrowing::Component::{Element, Variant};
        // Rooted recursive relays preserve the input contract on returning
        // executions; source-less weak ancestors remain a separate obligation.
        let program = crate::check_source(r#"
struct Row[origin a]{values:List[ref[a] i64]}
@derive(Copy)
enum Opt[origin a]{None,Some(ref[a] i64)}
fn ghost[origin a](v:ref[a] List[ref[a] i64])->ref[a] List[ref[a] i64]{ghost(v)}
fn ghost_row[origin a](v:ref[a] Row[origin a])->ref[a] Row[origin a]{ghost_row(v)}
fn ghost_opt[origin a,origin slot](v:ref[slot] Opt[origin a])->ref[slot] Opt[origin a] where origin a:slot{ghost_opt(v)}
fn ghost_value[origin a](a:ref[a] i64)->Opt[origin a]{ghost_value(a)}
fn copy_after_match[origin a](a:ref[a] i64)->Opt[origin a]{
    let value=ghost_value(a)
    match ghost_opt(ref value){Opt.None=>{value},Opt.Some(_)=>{Opt.None}}
}
fn collect[origin a](v:ref[a] List[ref[a] i64])->List[ref[a] i64]{var out:List[ref[a] i64]=List[_].new();out.try_push(ghost(v)[0]).unwrap();out}
fn field[origin a](v:ref[a] Row[origin a])->List[ref[a] i64]{var out:List[ref[a] i64]=List[_].new();out.try_push(ghost_row(v).values[0]).unwrap();out}
fn independent[origin a](v:ref[a] List[ref[a] i64])->List[ref[a] i64]{let ignored=ghost(v)[0];var out:List[ref[a] i64]=List[_].new();out.try_push(v[0]).unwrap();out}
fn copied_empty[origin a](anchor:ref[a] i64)->Opt[origin a]{let value:Opt[origin a]=Opt.None;deref ghost_opt(ref value)}
fn direct_empty[origin a](anchor:ref[a] i64)->Opt[origin a]{let value:Opt[origin a]=Opt.None;deref (ref value)}
struct Edit[origin a]{value:mut[a] i64}
fn id[origin a,origin slot](p:mut[slot] Edit[origin a])->mut[slot] Edit[origin a] where origin a:slot{move p}
fn current[origin a,origin slot](p:mut[slot] Edit[origin a])->i64 where origin a:slot{
    let chosen=id(move p)
    deref chosen.value=deref chosen.value+1
    deref chosen.value
}
fn main()->i64{0}
"#).unwrap();
        for name in ["collect", "field"] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            assert!(
                program.functions[id]
                    .capabilities
                    .data_when_present
                    .contains(&Port::Result(vec![Element])),
                "{name}"
            );
        }
        for (name, path, expected) in [
            ("independent", vec![Element], true),
            ("copied_empty", vec![Variant(1)], true),
            ("copy_after_match", vec![Variant(1)], true),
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
struct Edit[origin a]{value:mut[a] i64}
fn ghost()->ref[static] Edit[origin static]{ghost()}
fn read[origin a,origin slot](p:ref[slot] Edit[origin a])->i64 where origin a:slot{deref ghost().value}
fn main()->i64{0}
"#,
        )
        .err()
        .expect("readonly loading cannot launder an exclusive field's DATA");
        assert_eq!(error.code, "B002", "{}", error.message);
    }

    #[test]
    fn unconditional_data_requires_every_exit_and_current_payload_presence() {
        let program=crate::check_source(r#"
fn same[origin a](p:mut[a] i64)->mut[a] i64{move p}
fn forwarded[origin a](p:mut[a] i64)->mut[a] i64{same(move p)}
fn choose[origin a](p:mut[a] i64,q:mut[a] i64,flag:bool)->mut[a] i64{if flag{move p}else{move q}}
fn optional[origin a](p:ref[a] i64,flag:bool)->Result[ref[a] i64,IoError]{if flag{Ok(p)}else{Err(IoError.Read)}}
fn certain[origin a](p:ref[a] i64)->Result[ref[a] i64,IoError]{Ok(p)}
fn opaque[origin a](p:ref[a] i64)->Result[ref[a] i64,IoError]{certain(p)}
fn frozen[origin a](old:mut ref[a] i64,replacement:ref[a] i64)->ref[a] i64{let result=deref old;deref old=move replacement;result}
fn early[origin a](p:ref[a] i64,flag:bool)->Result[ref[a] i64,IoError]{if flag{return Err(IoError.Read)};Ok(p)}
fn propagated[origin a](p:ref[a] i64,flag:bool)->Result[ref[a] i64,IoError]{optional(p,flag)?;Ok(p)}
fn cycle[origin a](p:mut[a] i64)->mut[a] i64{cycle(move p)}
fn main()->i64{0}
"#).unwrap();
        let data = |name: &str| {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            &program.functions[id].capabilities.data
        };
        // A rooted recursive contract preserves validity if it returns; this
        // does not prove termination or introduce a new physical supplier.
        for name in ["same", "forwarded", "choose", "frozen", "cycle"] {
            assert!(data(name).contains(&Port::Result(vec![])), "{name}");
        }
        let payload = Port::Result(vec![crate::ir::borrowing::Component::Variant(0)]);
        assert!(data("certain").contains(&payload));
        for name in ["optional", "early", "propagated", "opaque"] {
            assert!(data(name).is_empty(), "{name}");
        }
        assert!(data("frozen").contains(&Port::Slot(Incoming::new(0, vec![]).contents(&[]))));
    }

    #[test]
    fn verified_absence_does_not_manufacture_static_provenance() {
        let program = crate::check_source(
            r#"
@derive(Copy)
enum Opt[origin a]{None,Some(ref[a] i64)}
fn unwrap[origin a](v:Opt[origin a])->ref[a] i64{match v{Opt.None=>{loop{}},Opt.Some(p)=>{p}}}
fn choose[origin a](unused:ref[a] i64,v:Opt[origin a])->ref[a] i64{unwrap(v)}
fn absent[origin a](unused:ref[a] i64)->ref[a] i64{let empty:Opt[origin a]=Opt.None;choose(unused,empty)}
fn nested[origin a](unused:ref[a] i64,v:Opt[origin a])->ref[a] i64{match v{Opt.None=>{loop{}},Opt.Some(p)=>{p}}}
enum Wrapper[origin a]{None,Some(ref[a] Opt[origin a])}
fn select[origin a](unused:ref[a] i64,wrapped:Wrapper[origin a])->ref[a] i64{unused}
fn deep[origin a](unused:ref[a] i64)->ref[a] i64{let empty:Wrapper[origin a]=Wrapper.None;select(unused,empty)}
fn static_select(v:Opt[origin static])->ref[static] i64{unwrap(v)}
fn static_absent()->ref[static] i64{let empty:Opt[origin static]=Opt.None;static_select(empty)}
fn main()->i64{0}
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
            program.functions[id]
                .loans
                .targets(value.borrowing.roots().iter().copied())
                .iter()
                .all(|target| matches!(target, crate::ir::loans::Target::Lifetime(_)))
        );
    }

    #[test]
    fn exclusive_conditional_certificates_do_not_manufacture_physical_data() {
        let program = crate::check_source(
            r#"
enum Hold[origin a]{Empty,Full(mut[a] i64)}
fn unwrap[origin a](v:Hold[origin a])->mut[a] i64{match v{Hold.Empty=>{loop{}},Hold.Full(p)=>{move p}}}
fn phantom()->mut[static] i64{let empty:Hold[origin static]=Hold.Empty;unwrap(move empty)}
fn main()->i64{0}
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
            function
                .loans
                .targets(function.body.tail.as_ref().unwrap().borrowing.loans())
                .iter()
                .all(|target| matches!(target, crate::ir::loans::Target::Lifetime(_)))
        );
    }

    #[test]
    fn finite_conditional_data_preserves_absence_without_publishing_authority() {
        let program=crate::check_source(r#"
@derive(Copy)
enum Opt[origin a]{None,Some(ref[a] i64)}
fn identity[origin a](v:Opt[origin a])->Opt[origin a]{v}
fn forward[origin a](v:Opt[origin a])->Opt[origin a]{identity(v)}
fn branch[origin a](p:ref[a] i64,flag:bool)->Opt[origin a]{if flag{Opt.Some(p)}else{Opt.None}}
fn stored[origin a](p:ref[a] i64,flag:bool)->Opt[origin a]{var v:Opt[origin a]=Opt.None;if flag{v=Opt.Some(p)};v}
fn empty[origin a]()->Opt[origin a]{Opt.None}
fn empty_forward[origin a]()->Opt[origin a]{let v:Opt[origin a]=Opt.None;identity(v)}
fn selected[origin a](v:Opt[origin a])->ref[a] i64{match forward(v){Opt.None=>{loop{}},Opt.Some(p)=>{p}}}
fn early[origin a](v:Opt[origin a],flag:bool)->Result[Opt[origin a],IoError]{if flag{return Err(IoError.Read)};Ok(forward(v))}
fn propagate[origin a](v:Opt[origin a],flag:bool)->Result[Opt[origin a],IoError]{early(v,flag)?;Ok(forward(v))}
fn clear[origin a](v:mut Opt[origin a])->void{deref v=Opt.None}
fn rebind[origin r,origin a](var p:mut[r] Opt[origin a],next:mut[r] Opt[origin a],result:ref[a] i64)->ref[a] i64 where origin a:r{deref p=Opt.None;p=move next;result}
fn ghost()->ref[static] i64{ghost()}
fn loop_value()->Opt[origin static]{loop_value()}
fn loop_forward()->Opt[origin static]{loop_value()}
fn main()->i64{0}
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
        for name in ["ghost", "loop_value", "loop_forward"] {
            assert!(facts(name).data_when_present.is_empty(), "{name}");
        }
    }

    #[test]
    fn conditional_slot_readiness_does_not_publish_unestablished_evidence() {
        let program = crate::check_source(
            "@derive(Copy) enum Opt[origin a]{None,Some(ref[a] i64)}\nfn ghost()->ref[static] i64{ghost()}\nfn install(v:mut Opt[origin static])->void{deref v=Opt.Some(ghost())}\nfn main()->i64{0}",
        )
        .unwrap();
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "install")
            .unwrap();
        let slot = Port::Slot(
            Incoming::new(0, vec![]).contents(&[crate::ir::borrowing::Component::Variant(1)]),
        );
        // The slot is ready IF install returns. That conditional contract
        // cannot bootstrap independently established publication from ghost.
        let facts = &program.functions[id].capabilities;
        assert!(!facts.data.contains(&slot));
        assert!(!facts.data_when_present.contains(&slot));
        assert!(!facts.derived.contains(&slot));
    }

    #[test]
    fn recursive_call_contracts_do_not_bootstrap_established_result_facts() {
        for result in [
            "ref[static] i64",
            "mut[static] i64",
            "(mut[static] i64,mut[static] i64)",
        ] {
            let program = crate::check_source(&format!(
                "fn ghost()->{result}{{ghost()}}\n\
                 fn left()->{result}{{right()}}\n\
                 fn right()->{result}{{left()}}\n\
                 fn make()->fnptr()->{result}{{factory}}\n\
                 fn factory()->{result}{{make()()}}\n\
                 fn wrap(f:fnptr()->{result})->{result}{{f()}}\n\
                 fn wrapped()->{result}{{wrap(wrapped)}}\n\
                 fn main()->i64{{0}}"
            ))
            .unwrap();
            // Check only: none of these source-less calls returns normally.
            // Conditional type contracts are not inductively established facts.
            for name in ["ghost", "left", "right", "factory", "wrap", "wrapped"] {
                let id = program
                    .signatures
                    .iter()
                    .position(|s| s.name == name)
                    .unwrap();
                let facts = &program.functions[id].capabilities;
                assert!(facts.data.is_empty(), "{name}: {result}");
                assert!(facts.data_when_present.is_empty(), "{name}: {result}");
                assert!(facts.derived.is_empty(), "{name}: {result}");
            }
        }
    }

    #[test]
    fn continuing_population_validation_does_not_publish_recursive_facts() {
        let program = crate::check_source(
            "fn direct[T](xs:mut List[T], n:int) { if n>0 { direct(xs,n-1) } }\n\
             fn left[T](xs:mut Slice[T], n:int) { if n>0 { right(xs,n-1) } }\n\
             fn right[T](xs:mut Slice[T], n:int) { if n>0 { left(xs,n-1) } }\n\
             fn grounded[T](xs:mut List[T]) {}\n\
             fn main()->i64{0}",
        )
        .unwrap();
        for (name, grounded) in [
            ("direct", false),
            ("left", false),
            ("right", false),
            ("grounded", true),
        ] {
            let id = program
                .signatures
                .iter()
                .position(|signature| signature.name == name)
                .unwrap();
            let facts = &program.functions[id].capabilities;
            assert_eq!(!facts.families.is_empty(), grounded, "{name}");
        }

        for src in [
            "fn cycle[T](xs:mut List[T], ys:mut List[T]) { cycle(xs,ys) }",
            "fn cycle[T](xs:mut List[T], other:T) { cycle(xs,other) }",
            "fn cycle[T](xs:mut List[T])->T { cycle(xs) }",
        ] {
            let error = crate::check_source(&format!("{src}\nfn main()->i64{{0}}"))
                .err()
                .expect("only an original buffer slot admits a continuing-family contract");
            assert_eq!(error.code, "T010", "{error:?}");
            assert!(
                error.message.contains("whole-family transport"),
                "{error:?}"
            );
        }
    }

    #[test]
    fn continuing_population_needs_a_witness_at_every_normal_exit() {
        use crate::ir::borrowing::{Component, Exposure, FamilyContract};
        use proof::{Fact, Proof};
        let source = Incoming::new(0, vec![]).contents(&[Component::Element]);
        let port = Port::Slot(source.clone());
        let key = (port.clone(), Exposure::Full);
        let premise = Proof::fact(Fact::Family(FamilyContract {
            function: 0,
            port,
            exposure: Exposure::Full,
        }));
        for second in [
            Some(key.clone()),
            Some((Port::Result(vec![Component::Element]), Exposure::Full)),
            None,
        ] {
            let draft = Draft {
                function: crate::check_source("fn main()->i64{0}")
                    .unwrap()
                    .functions
                    .remove(0),
                proofs: Proofs {
                    outgoing: vec![
                        Outcome {
                            families: BTreeMap::from([(key.clone(), premise.clone())]),
                            ..Outcome::default()
                        },
                        // `yes` is also the witness of verified typed absence.
                        Outcome {
                            families: second
                                .iter()
                                .cloned()
                                .map(|port| (port, Proof::yes()))
                                .collect(),
                            ..Outcome::default()
                        },
                    ],
                    ..Proofs::default()
                },
            };
            match publish(vec![draft], &[Some(source.clone())]) {
                Ok(functions) => {
                    assert_eq!(second.as_ref(), Some(&key));
                    assert!(functions[0].capabilities.families.is_empty());
                }
                Err(error) => {
                    assert_ne!(second.as_ref(), Some(&key));
                    assert_eq!(error.code, "T010", "{error:?}");
                    assert!(
                        error
                            .message
                            .contains("lacks a checked whole-family witness")
                    );
                }
            }
        }
    }

    #[test]
    fn split_partitions_joint_access_without_grounding_source_less_producers() {
        let view = "mut[static] Slice[int]";
        let pair = format!("({view},{view})");
        let program = crate::check_source(&format!(
            "fn ghost()->{view}{{ghost()}}\nfn make()->fnptr()->{view}{{factory}}\nfn factory()->{view}{{make()()}}\nfn direct()->{pair}{{ghost().split_at_mut(0)}}\nfn indirect()->{pair}{{factory().split_at_mut(0)}}\nfn wrap(f:fnptr()->{view})->{pair}{{f().split_at_mut(0)}}\nfn supplied[origin s,T](data:mut[s] Slice[T],mid:int)->(mut[s] Slice[T],mut[s] Slice[T]){{data.split_at_mut(mid)}}\nfn main()->i64{{0}}"
        )).unwrap();
        // Checker only: normal-return V/E can be vacuous, but partitioning
        // cannot manufacture an inductive data or lineage supplier.
        for name in ["ghost", "factory", "direct", "indirect", "wrap"] {
            let id = program
                .signatures
                .iter()
                .position(|s| s.name == name)
                .unwrap();
            let facts = &program.functions[id].capabilities;
            assert!(facts.data.is_empty(), "{name}");
            assert!(facts.data_when_present.is_empty(), "{name}");
            assert!(facts.derived.is_empty(), "{name}");
        }
        let id = program
            .signatures
            .iter()
            .position(|s| s.name == "supplied")
            .unwrap();
        let facts = &program.functions[id].capabilities;
        for index in 0..2 {
            let port = Port::Result(vec![crate::ir::borrowing::Component::Field(index)]);
            assert!(facts.data.contains(&port));
            assert!(facts.data_when_present.contains(&port));
            assert!(facts.derived.contains(&port));
        }
    }

    #[test]
    fn outgoing_lineage_includes_error_returns_and_unit_fallthrough() {
        let program = crate::check_source(
            r#"
fn step(first:bool)->Result[i64,IoError]{
    if first {Err(IoError.Open)}else{Ok(0)}
}
fn propagated[origin a](saved:mut ByteView[origin a],parent:mut[a] mut Bytes,first:bool)->Result[i64,IoError]{
    deref saved=parent.view()
    step(first)?
    deref saved=b"fixed"
    Ok(0)
}
fn returned[origin a](saved:mut ByteView[origin a],parent:mut[a] mut Bytes,first:bool)->Result[i64,IoError]{
    deref saved=parent.view()
    if first {return Err(IoError.Open)}
    deref saved=b"fixed"
    Ok(0)
}
fn cleared[origin a](saved:mut ByteView[origin a],parent:mut[a] mut Bytes,first:bool)->Result[i64,IoError]{
    deref saved=parent.view()
    deref saved=b"fixed"
    step(first)?
    Ok(0)
}
fn fallthrough[origin a](saved:mut ByteView[origin a],parent:mut[a] mut Bytes)->void{
    deref saved=parent.view()
}
fn main()->i64{0}
"#,
        )
        .unwrap();
        let parent = Port::Slot(Incoming::new(1, vec![]).contents(&[]));
        for name in ["propagated", "returned", "cleared", "fallthrough"] {
            let id = program
                .signatures
                .iter()
                .position(|signature| signature.name == name)
                .expect("fixture function");
            let facts = &program.functions[id].capabilities;
            assert!(facts.derived.contains(&parent));
        }
    }
}
