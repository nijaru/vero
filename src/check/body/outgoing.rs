use super::FunctionChecker;
use crate::ir::{
    self, Expr,
    borrowing::{Borrowing, Component},
};
use std::collections::BTreeMap;

impl FunctionChecker<'_> {
    pub(super) fn observe_return(&mut self, value: &Expr) -> crate::source::Result<()> {
        if self.program.inhabited(&value.ty) {
            self.consume_temporary(value);
            self.cleanup_edge(0, value.span, &value.borrowing, &Default::default(), (0, 0))?;
        }
        Ok(())
    }

    pub(super) fn observe_outgoing(
        &mut self,
        value: Option<&Borrowing>,
        span: crate::source::Span,
    ) -> crate::source::Result<()> {
        use ir::capabilities::Port;
        if let Some(value) = value {
            self.require_result_envelope(value, span)?;
            // Result authority cannot waive a continuing borrowed-slot guard.
            // Include the returned owner itself so peer components also retain
            // one another's storage obligations.
            let held = self.held_positions();
            for (path, leaf) in self
                .program
                .borrow_leaves(&self.program.signatures[self.function].result)
            {
                if leaf
                    .ty()
                    .borrow()
                    .is_some_and(|(_, access)| access == ir::loans::Access::Exclusive)
                    && self.descriptor_guard_conflict(
                        &value.positions_at(&path).cloned().collect(),
                        &held,
                    )
                {
                    return Err(crate::source::Diagnostic::new(
                        span,
                        "B002",
                        "returned capabilities must be jointly usable alongside continuing caller storage",
                    ));
                }
            }
        }
        let mut frame = BTreeMap::new();
        let mut families = vec![];
        let mut exclusive = std::collections::BTreeSet::new();
        let mut shared_minima = std::collections::BTreeSet::new();
        let mut present = std::collections::BTreeSet::new();
        let mut absent = std::collections::BTreeSet::new();
        if let Some(value) = value {
            // Every declared port is an obligation, including sparse payloads
            // with no role. Only this current value's shape can discharge one.
            for (path, leaf) in self
                .program
                .borrow_leaves(&self.program.signatures[self.function].result)
            {
                let port = Port::Result(path.clone());
                if matches!(leaf, ir::borrowing::Leaf::Family(_)) {
                    families.push((port, value.family(&path).cloned()));
                    continue;
                }
                let leaf = leaf.ty();
                if self.requires_shared_data(&port, &leaf) {
                    shared_minima.insert(port.clone());
                }
                if leaf.borrow().expect("declared result descriptor").1
                    == ir::loans::Access::Exclusive
                {
                    exclusive.insert(port.clone());
                }
                if value.presence.contains_always(&path) {
                    present.insert(port.clone());
                }
                if !value.presence.may_contain(&path) {
                    absent.insert(port.clone());
                }
                frame.insert(port, value.positions_at(&path).cloned().collect());
            }
        }
        // Observe the original caller destinations, not the referents of a
        // parameter's current pointer. Taking or rebinding that pointer cannot
        // erase obligations in the storage supplied on entry.
        for (source, leaf) in self.program.writable_slots(self.function) {
            if matches!(leaf, ir::Ty::Parameter(_)) {
                let family = if let Some((address, path)) = source.storage() {
                    self.seed_incoming(&address);
                    self.incoming_contents[&address].family(&path).cloned()
                } else {
                    let path = source
                        .route
                        .iter()
                        .map(|step| {
                            let ir::incoming::Step::Component(component) = step else {
                                unreachable!("family slot")
                            };
                            component.clone()
                        })
                        .collect::<Vec<_>>();
                    self.states[&source.parameter]
                        .borrowing
                        .family(&path)
                        .cloned()
                };
                families.push((Port::Slot(source), family));
                continue;
            }
            let port = Port::Slot(source.clone());
            if self.requires_shared_data(&port, &leaf) {
                shared_minima.insert(port);
            }
            if leaf.borrow().expect("declared caller descriptor").1 == ir::loans::Access::Exclusive
            {
                exclusive.insert(Port::Slot(source.clone()));
            }
            let positions = if let Some((address, path)) = source.storage() {
                self.seed_incoming(&address);
                if self.incoming_contents[&address]
                    .presence
                    .contains_always(&path)
                {
                    present.insert(Port::Slot(source.clone()));
                }
                if !self.incoming_contents[&address].presence.may_contain(&path) {
                    absent.insert(Port::Slot(source.clone()));
                }
                self.incoming_contents[&address]
                    .positions_at(&path)
                    .cloned()
                    .collect()
            } else {
                let state = &self.states[&source.parameter];
                assert!(
                    state.alive && state.initialization.is_initialized(),
                    "continuing caller slot"
                );
                let path = source
                    .route
                    .iter()
                    .map(|step| {
                        let ir::incoming::Step::Component(component) = step else {
                            unreachable!("implicit slot")
                        };
                        component.clone()
                    })
                    .collect::<Vec<_>>();
                if state.borrowing.presence.contains_always(&path) {
                    present.insert(Port::Slot(source.clone()));
                }
                if !state.borrowing.presence.may_contain(&path) {
                    absent.insert(Port::Slot(source.clone()));
                }
                state.borrowing.positions_at(&path).cloned().collect()
            };
            frame.insert(Port::Slot(source), positions);
        }
        let mut outcome = freeze(&self.capabilities, frame, &present, &absent, &exclusive);
        // Finite exclusive ports promise conditional DATA and qualified
        // lineage through the interface, even across recursive calls. Check
        // every cleaned exit; the call's frozen suppliers still have to
        // establish actual DATA, rather than a signature inventing a source.
        for (port, derived) in &outcome.derived {
            for (kind, permission) in [
                (
                    crate::check::authority::Requirement::Data,
                    outcome.data_when_present[port].clone(),
                ),
                (
                    crate::check::authority::Requirement::Derived,
                    derived.clone(),
                ),
            ] {
                self.proofs.accesses.push(crate::check::authority::Access {
                    kind,
                    permission,
                    span,
                });
            }
        }
        // Rooted finite Shared ports promise validity, not Ex lineage or Q.
        // Source-less factories and repeated roles retain grounded publication.
        for port in shared_minima {
            self.proofs.accesses.push(crate::check::authority::Access {
                kind: crate::check::authority::Requirement::SharedData,
                permission: outcome.data_when_present[&port].clone(),
                span,
            });
        }
        // A returned owner promises usable finite descriptors, including against
        // caller slots left live by this exit. Check that promise rather than
        // publishing a private, possibly weaker permission matrix to callers.
        for ((held, exercised), permission) in &outcome.permissions {
            if held.finite() && matches!(exercised, Port::Result(_)) {
                self.proofs.accesses.push(crate::check::authority::Access {
                    kind: crate::check::authority::Requirement::Result,
                    permission: permission.clone(),
                    span,
                });
            }
        }
        for (port, family) in families {
            use crate::check::authority::{
                Access, Requirement,
                proof::{Fact, Proof},
            };
            let mut valid = Proof::no();
            if let Some(family) = family {
                let ty = crate::ir::Ty::Parameter(family.parameter);
                let suppliers = crate::check::families::suppliers(self.program, self.function, &ty);
                let copy = self.program.signatures[self.function]
                    .type_requirements
                    .contains(&crate::ir::parameters::TypeRequirement::Copy(ty));
                // In the bounded whole-value subset, ready input graphs remain
                // ready under affine relocation/exchange. Unknown projection,
                // destruction and callable operations are not admitted here.
                if !family.alternatives.is_empty()
                    && (family.exposure == crate::ir::borrowing::Exposure::Full || copy)
                    && family
                        .alternatives
                        .iter()
                        .all(|alternative| suppliers.contains(&alternative.source))
                {
                    valid = family
                        .alternatives
                        .iter()
                        .fold(Proof::yes(), |proof, alternative| {
                            alternative.calls.iter().fold(proof, |proof, call| {
                                proof.and(&Proof::fact(Fact::Family(call.clone())))
                            })
                        });
                    outcome
                        .families
                        .insert((port, crate::ir::borrowing::Exposure::Full), valid.clone());
                }
            }
            self.proofs.accesses.push(Access {
                kind: Requirement::Family,
                permission: valid,
                span,
            });
        }
        self.proofs.outgoing.push(outcome);
        Ok(())
    }

    pub(super) fn observe_error(
        &mut self,
        value: &Expr,
        span: crate::source::Span,
    ) -> crate::source::Result<()> {
        let previous = self.snapshot();
        // The selected error payload relocates; neither it nor the inactive
        // success payload remains owned by the operand Result on this edge.
        self.consume_temporary(value);
        let mut error = Borrowing::default();
        let projected = value.borrowing.project(Component::Variant(1));
        error
            .presence
            .embed(Component::Variant(1), &projected.presence);
        error.presence.select(&[], 1);
        for (path, roots) in projected.components() {
            let mut result_path = vec![Component::Variant(1)];
            result_path.extend_from_slice(path);
            error.insert(result_path.clone(), roots.iter().copied());
            error.locate(&result_path, projected.positions_at(path).cloned());
        }
        let result = self.cleanup_edge(0, span, &error, &Default::default(), (0, 0));
        self.restore(previous);
        result.map(|_| ())
    }
}

fn freeze(
    capabilities: &super::capabilities::Frame,
    ports: BTreeMap<ir::capabilities::Port, std::collections::BTreeSet<ir::capabilities::Position>>,
    present: &std::collections::BTreeSet<ir::capabilities::Port>,
    absent: &std::collections::BTreeSet<ir::capabilities::Port>,
    exclusive: &std::collections::BTreeSet<ir::capabilities::Port>,
) -> crate::check::authority::Outcome {
    use crate::check::authority::{Outcome, proof::Proof};
    let mut outcome = Outcome::default();
    for (port, positions) in &ports {
        let supply = super::capabilities::Supply::alternatives(
            positions
                .iter()
                .map(|position| &capabilities.value(position).supply),
        );
        let data = if present.contains(port) {
            // Verified presence discharges the guard of this current role,
            // not the inactive alternatives of its earlier enclosing value.
            supply.when_present().clone()
        } else {
            Proof::no()
        };
        outcome.data.insert(port.clone(), data);
        // Shared repeated roles need validity for ALL coexistent instances.
        // Conjunction serves both alternative suppliers and repeated members;
        // unlike D/Q, this grants no per-instance exclusive relationship.
        if port.finite() || !exclusive.contains(port) {
            let conditional = if absent.contains(port) {
                Proof::yes()
            } else {
                supply.when_present().clone()
            };
            outcome.data_when_present.insert(port.clone(), conditional);
        }
    }
    for (port, positions) in &ports {
        if port.finite() && exclusive.contains(port) {
            let derived = if absent.contains(port) {
                Proof::yes()
            } else if positions.is_empty() {
                Proof::no()
            } else {
                positions.iter().fold(Proof::yes(), |proof, position| {
                    proof.and(&capabilities.value(position).derived)
                })
            };
            outcome.derived.insert(port.clone(), derived);
        }
        for (other, exercised) in &ports {
            if port == other {
                continue;
            }
            if !port.finite() || !other.finite() {
                continue;
            }
            let mut permission =
                if absent.contains(port) || absent.contains(other) || port.incompatible(other) {
                    Proof::yes()
                } else if positions.is_empty() || exercised.is_empty() {
                    Proof::no()
                } else {
                    let mut proof = Proof::yes();
                    for held in positions {
                        for accessed in exercised {
                            proof = proof.and(&capabilities.permission(held, accessed));
                        }
                    }
                    proof
                };
            // Compatible shared reads need no exclusive relationship; their
            // descriptor validity remains a separate DATA obligation.
            if !exclusive.contains(other) {
                permission = Proof::yes();
            }
            outcome
                .permissions
                .insert((port.clone(), other.clone()), permission);
        }
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        check::{
            authority::proof::Proof,
            body::capabilities::{Frame, Outgoing, Supply, Value},
        },
        ir::{
            Place, PlaceRoot,
            capabilities::{Port, Position},
            incoming::Incoming,
            loans::Access,
        },
    };
    use std::collections::BTreeSet;

    #[test]
    fn noncontinuing_operands_do_not_publish_hypothetical_exits() {
        for (body, result, input, publishes) in [
            ("loop{break move p}", "&'a mut I64", "value", true),
            ("loop{break {return move p}}", "&'a mut I64", "value", true),
            (
                "loop{if stop(){break move p}else{break move p}}",
                "&'a mut I64",
                "value",
                false,
            ),
            (
                "loop{target(stop(),{break move p})}",
                "&'a mut I64",
                "value",
                false,
            ),
            ("while {continue}{}", "Unit", "slot", false),
            ("while {break}{}", "Unit", "slot", true),
            (
                "target({return move p},stop())",
                "&'a mut I64",
                "value",
                true,
            ),
            (
                "target(stop(),{return move p})",
                "&'a mut I64",
                "value",
                false,
            ),
            ("stop()+{return move p}", "&'a mut I64", "value", false),
            (
                "Pair{a:stop(),b:{return move p}}",
                "&'a mut I64",
                "value",
                false,
            ),
            (
                "read_file(stop(),{return move p})",
                "&'a mut I64",
                "value",
                false,
            ),
            (
                "if stop(){return move p}else{return move p}",
                "&'a mut I64",
                "value",
                false,
            ),
            ("while stop(){return move p}", "&'a mut I64", "value", false),
            (
                "if stop(){let r:Result[Unit,&'slot I64]=Err(&**p);r?;}else{()}",
                "Result[Unit,&'slot I64]",
                "slot",
                false,
            ),
            ("if {return move p}{}", "&'a mut I64", "value", true),
            ("while {return move p}{}", "&'a mut I64", "value", true),
            (
                "if {let r:Result[Never,&'slot I64]=Err(&**p);r?}{}",
                "Result[Unit,&'slot I64]",
                "slot",
                true,
            ),
        ] {
            // Error payloads here are Shared (Ex beneath Result is guarded).
            // A continuing Ex caller slot still provides an observable port.
            let header = if input == "slot" {
                "fn ghost['a,'slot](p:&'slot mut &'a mut I64)"
            } else {
                "fn ghost['a](p:&'a mut I64)"
            };
            let source = format!(
                "struct Pair{{a:I64,b:I64}}\nfn stop()->Never{{stop()}}\n{header}->{result}{{{body}}}\nfn target(a:I64,b:I64)->I64{{a+b}}\nfn main()->I64{{0}}"
            );
            let syntax = crate::parser::parse(&source, 0).unwrap();
            let program = crate::check::check(&[crate::check::Input {
                name: "main".into(),
                syntax,
                imports: BTreeMap::new(),
                standard: None,
            }])
            .unwrap();
            let expected = if publishes {
                BTreeSet::from([if input == "slot" {
                    Port::Slot(Incoming::new(0, vec![]).contents(&[]))
                } else {
                    Port::Result(vec![])
                }])
            } else {
                BTreeSet::new()
            };
            assert_eq!(
                program.functions[1].capabilities.derived, expected,
                "{source}"
            );
        }
    }

    #[test]
    fn referenced_slot_observations_survive_taken_pointer_rebinding() {
        let syntax = crate::parser::parse(
            r#"
            struct Row['data] { v: ByteView['data] }
            fn rebind['row,'data](var old: &'row mut Row['data],
                replacement: &'row mut Row['data]) -> &'row mut ByteView['data]
            where 'data:'row {
                old = move replacement
                &mut old.v
            }
            fn main()->I64 {0}
        "#,
            0,
        )
        .unwrap();
        let program = crate::check::check(&[crate::check::Input {
            name: "main".into(),
            syntax,
            imports: BTreeMap::new(),
            standard: None,
        }])
        .unwrap();
        let result = Port::Result(vec![]);
        let capabilities = &program.functions[0].capabilities;
        assert!(capabilities.derived.contains(&result));
        capabilities.check_schema(&program, 0);
    }

    #[test]
    fn complete_payload_schema_qualifies_absence_without_reversing_suspension() {
        let parent = Position::Local(0, vec![]);
        let child = Position::Local(1, vec![]);
        let mut frame = Frame::default();
        let places = BTreeSet::from([Place {
            root: PlaceRoot::Local(10),
            fields: vec![],
        }]);
        frame.seed(
            parent.clone(),
            Value {
                loans: Default::default(),
                guards: Default::default(),
                supply: Supply::real(),
                access: Access::Exclusive,
                places: places.clone(),
                derived: Proof::yes(),
            },
        );
        frame.borrow(
            child.clone(),
            BTreeSet::new(),
            BTreeSet::new(),
            Access::Exclusive,
            places,
            &BTreeSet::from([parent.clone()]),
        );
        let p = Port::Slot(Incoming::new(0, vec![]));
        let ok = Port::Result(vec![Component::Variant(0)]);
        let err = Port::Result(vec![Component::Variant(1)]);
        let ports = BTreeMap::from([
            (p.clone(), BTreeSet::from([parent])),
            (ok.clone(), BTreeSet::from([child])),
            (err.clone(), BTreeSet::new()),
        ]);
        let outcome = freeze(
            &frame,
            ports,
            &BTreeSet::from([p.clone(), ok.clone()]),
            &BTreeSet::from([err.clone()]),
            &BTreeSet::from([p.clone(), ok.clone(), err.clone()]),
        );
        assert_eq!(outcome.derived[&err], Proof::yes());
        assert_eq!(outcome.data[&err], Proof::no());
        assert_eq!(outcome.data_when_present[&err], Proof::yes());
        assert_eq!(outcome.permissions[&(p.clone(), ok.clone())], Proof::yes());
        assert_eq!(outcome.permissions[&(ok.clone(), p.clone())], Proof::no());
        for pair in [
            (ok.clone(), err.clone()),
            (err.clone(), ok.clone()),
            (err.clone(), p),
        ] {
            assert_eq!(outcome.permissions[&pair], Proof::yes());
        }
        assert_eq!(outcome.permissions.len(), 6);
    }

    #[test]
    fn lifetime_only_values_remain_complete_unproved_authority_obligations() {
        let parent = Position::Local(0, vec![]);
        let result = Position::Local(1, vec![]);
        let slot = Port::Slot(Incoming::new(0, vec![]));
        let returned = Port::Result(vec![]);
        let ports = BTreeMap::from([
            (slot.clone(), BTreeSet::from([parent.clone()])),
            (returned.clone(), BTreeSet::from([result.clone()])),
        ]);
        let mut absent = Frame::default();
        absent.seed(
            parent.clone(),
            Value {
                loans: Default::default(),
                guards: Default::default(),
                supply: Supply::real(),
                access: Access::Exclusive,
                places: BTreeSet::from([Place {
                    root: PlaceRoot::Local(10),
                    fields: vec![],
                }]),
                derived: Proof::yes(),
            },
        );
        absent.seed(
            result.clone(),
            Value {
                loans: Default::default(),
                guards: Default::default(),
                supply: Supply::lifetime(),
                access: Access::Shared,
                places: BTreeSet::new(),
                derived: Proof::no(),
            },
        );
        let present = ports.keys().cloned().collect();
        let outcome = freeze(
            &absent,
            ports.clone(),
            &present,
            &BTreeSet::new(),
            &BTreeSet::from([slot.clone()]),
        );
        assert!(!outcome.derived.contains_key(&returned));
        assert_eq!(outcome.data[&returned], Proof::no());
        assert_eq!(
            outcome.permissions[&(returned.clone(), slot.clone())],
            Proof::no()
        );
        let mut supplied = absent.clone();
        // Actual static data has an empty physical region too.
        supplied.seed(
            result.clone(),
            Value {
                loans: Default::default(),
                guards: Default::default(),
                supply: Supply::real(),
                access: Access::Shared,
                places: BTreeSet::new(),
                derived: Proof::no(),
            },
        );
        let joined = Frame::join(&[absent, supplied], |_, _| false);
        assert!(joined.value(&result).supply.possible);
        assert_eq!(joined.value(&result).supply.guarantee(), &Proof::no());
        let outcome = freeze(
            &joined,
            ports,
            &present,
            &BTreeSet::new(),
            &BTreeSet::from([slot.clone()]),
        );
        assert_eq!(outcome.data[&returned], Proof::no());
        assert_eq!(outcome.data[&slot], Proof::yes());
        assert_eq!(
            outcome.permissions[&(returned.clone(), slot.clone())],
            Proof::no()
        );
        let mut ghost = Frame::default();
        ghost.invoke(vec![Outgoing {
            position: result.clone(),
            transport: Proof::fact(crate::check::authority::proof::Fact::Derived(
                0,
                returned.clone(),
            )),
            preserved: BTreeSet::new(),
            role: Some(returned.clone().into()),
            sources: BTreeSet::new(),
            value: Value {
                loans: Default::default(),
                guards: Default::default(),
                supply: Supply::lifetime(),
                access: Access::Exclusive,
                places: BTreeSet::new(),
                derived: Proof::yes(),
            },
        }]);
        assert_eq!(ghost.value(&result).derived, Proof::no());
        let outcome = freeze(
            &ghost,
            BTreeMap::from([(returned.clone(), BTreeSet::from([result]))]),
            &present,
            &BTreeSet::new(),
            &BTreeSet::from([returned.clone()]),
        );
        assert_eq!(outcome.derived[&returned], Proof::no());
        assert!(outcome.permissions.is_empty());
    }
}
