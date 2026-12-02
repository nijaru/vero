use super::FunctionChecker;
use crate::ir::{self, Expr, borrowing::Borrowing};
use std::collections::BTreeMap;

impl FunctionChecker<'_> {
    // A fixed-data port promises acquisition of its finite declared reference
    // frontier, not only access to its outer pointer. Keep current pointee views
    // so the caller's minimum remains scoped to this value, never canonical MAY
    // suppliers. Opening actual T for observation does not qualify hidden ports:
    // only the declaration's schema contributes positions to the minimum.
    pub(super) fn joint_frontier(
        &mut self,
        formal: &ir::Ty,
        actual: &ir::Ty,
        borrowing: &Borrowing,
        span: crate::source::Span,
    ) -> std::collections::BTreeSet<ir::capabilities::Position> {
        self.capture_referents(actual, borrowing, span, false);
        self.preparation_descriptors(
            ir::Passing::Exclusive,
            formal,
            super::inputs::Operand {
                ty: actual,
                borrowing,
                place: None,
                temporary: None,
                span,
            },
        )
        .into_iter()
        .filter(|input| input.family_graph.is_none())
        .flat_map(|input| input.positions)
        .collect()
    }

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
        let mut joint = BTreeMap::<ir::origins::Origin, Vec<_>>::new();
        let result_groups = self
            .program
            .joint_result_origins(&self.program.signatures[self.function]);
        if let Some(value) = value {
            // Every declared port is an obligation, including sparse payloads
            // with no role. Typed absence or checked vacancy can discharge one.
            for (path, leaf) in self
                .program
                .borrow_leaves(&self.program.signatures[self.function].result)
            {
                let port = Port::Result(path.clone());
                if let ir::borrowing::Leaf::Family(parameter) = leaf {
                    // The sealed step result is verified as a whole on every
                    // exit before publication. It does not promise an ordinary
                    // family supplier; callers must apply the joint step.
                    if self.step_relay().is_none() {
                        families.push((
                            port,
                            self.suppliers
                                .graph_ownership(self.function, parameter, value, &path),
                            !value.presence.may_contain(&path),
                        ));
                    }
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
                if value.contains_always(&path) {
                    present.insert(port.clone());
                }
                if !value.may_contain(&path) {
                    absent.insert(port.clone());
                }
                let positions = value
                    .positions_at(&path)
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>();
                if let Some(origins) = result_groups.get(&path) {
                    let frontier = self.joint_frontier(&leaf, &leaf, &value.subtree(&path), span);
                    for origin in origins {
                        joint.entry(*origin).or_default().push((
                            frontier.clone(),
                            !value.may_contain(&path) || value.vacancy(&path).is_some(),
                        ));
                    }
                }
                frame.insert(port, positions);
            }
        }
        // Observe the original caller destinations, not the referents of a
        // parameter's current pointer. Taking or rebinding that pointer cannot
        // erase obligations in the storage supplied on entry.
        for (source, leaf) in self
            .program
            .writable_slots(&self.program.signatures[self.function])
        {
            let (contents, path) = if let Some((address, path)) = source.storage() {
                self.seed_incoming(&address);
                (&self.incoming_contents[&address], path)
            } else {
                let state = &self.states[&source.parameter];
                assert!(
                    state.alive
                        && self
                            .capabilities
                            .initialization(source.parameter)
                            .is_initialized(),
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
                (&state.borrowing, path)
            };
            let port = Port::Slot(source);
            let missing = !contents.presence.may_contain(&path);
            if let ir::Ty::Parameter(parameter) = leaf {
                families.push((
                    port,
                    self.suppliers
                        .graph_ownership(self.function, parameter, contents, &path),
                    missing,
                ));
                continue;
            }
            let positions = contents
                .positions_at(&path)
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            let Port::Slot(source) = &port else {
                unreachable!()
            };
            let joint_origin = self
                .program
                .joint_storage_origin(&self.program.signatures[self.function], source);
            let joint_graph = joint_origin.map(|_| contents.subtree(&path));
            let vacant = missing || contents.vacancy(&path).is_some();
            if contents.contains_always(&path) {
                present.insert(port.clone());
            }
            if missing || contents.vacancy(&path).is_some() {
                absent.insert(port.clone());
            }
            if self.requires_shared_data(&port, &leaf) {
                shared_minima.insert(port.clone());
            }
            if leaf.borrow().expect("declared caller descriptor").1 == ir::loans::Access::Exclusive
            {
                exclusive.insert(port.clone());
            }
            frame.insert(port, positions);
            if let (Some(origin), Some(graph)) = (joint_origin, joint_graph) {
                let frontier = self.joint_frontier(&leaf, &leaf, &graph, span);
                joint.entry(origin).or_default().push((frontier, vacant));
            }
        }
        // Check each rigid storage-origin group's UNION, including eligible
        // owned long-result leaves, not each receiver alone. Acquisition covers
        // the declared finite pointee frontier as well as the root. Q and absence
        // of descriptor-storage conflicts are independent obligations, checked
        // after cleanup even when marginal supplier/guard sets overlap. Outside
        // holders are deliberately not part of this minimum.
        for frontiers in joint.values() {
            use crate::check::authority::{Access, Requirement, proof::Proof};
            let mut permission = Proof::yes();
            for (index, (positions, missing)) in frontiers.iter().enumerate() {
                if *missing {
                    continue;
                }
                if positions.iter().any(|held| {
                    positions.iter().any(|target| {
                        held != target && !self.capabilities.storage_permitted(held, target)
                    })
                }) {
                    return Err(crate::source::Diagnostic::new(
                        span,
                        "B002",
                        "joint frontier contains a protected descriptor slot",
                    ));
                }
                permission = permission.and(&if positions.is_empty() {
                    Proof::no()
                } else {
                    self.capabilities.combined_population(positions)
                });
                for (others, absent) in &frontiers[..index] {
                    if *absent {
                        continue;
                    }
                    for a in positions {
                        for b in others {
                            if !self.capabilities.storage_permitted(a, b)
                                || !self.capabilities.storage_permitted(b, a)
                            {
                                return Err(crate::source::Diagnostic::new(
                                    span,
                                    "B002",
                                    "joint caller-storage frontiers must preserve descriptor-storage compatibility",
                                ));
                            }
                            permission = permission
                                .and(&self.capabilities.permission(a, b))
                                .and(&self.capabilities.permission(b, a));
                        }
                    }
                }
            }
            self.proofs.accesses.push(Access {
                kind: Requirement::Authority,
                permission,
                span,
            });
        }
        let mut outcome = freeze(&self.capabilities, frame, &present, &absent, &exclusive);
        // Exclusive ports promise all-instance conditional DATA and qualified
        // lineage through the interface, even across recursive calls. Check
        // every cleaned exit. These normal-return obligations are distinct
        // from inductively established publication and physical loan targets.
        for port in outcome.derived.keys() {
            for (kind, permission) in [
                (
                    crate::check::authority::Requirement::Data,
                    outcome.validity[port].clone(),
                ),
                (
                    crate::check::authority::Requirement::Derived,
                    outcome.lineage[port].clone(),
                ),
            ] {
                self.proofs.accesses.push(crate::check::authority::Access {
                    kind,
                    permission,
                    span,
                });
            }
        }
        // Every finite Shared port promises conditional validity, not Ex
        // lineage or Q. Repeated roles retain their established-proof boundary.
        for port in shared_minima {
            self.proofs.accesses.push(crate::check::authority::Access {
                kind: crate::check::authority::Requirement::SharedData,
                permission: outcome.validity[&port].clone(),
                span,
            });
        }
        // A returned owner promises usable descriptors, including against
        // caller slots left live by this exit. Check that promise rather than
        // publishing a private, possibly weaker permission matrix to callers.
        for ((_, exercised), permission) in &outcome.permissions {
            if matches!(exercised, Port::Result(_)) {
                self.proofs.accesses.push(crate::check::authority::Access {
                    kind: crate::check::authority::Requirement::Result,
                    permission: permission.clone(),
                    span,
                });
            }
        }
        for (port, permission, missing) in families {
            use crate::check::authority::{Access, Requirement, proof::Proof};
            // Lineage is conditional on this occurrence existing. Current typed
            // absence is unconditional; vacancy still validates its contracts.
            // Missing metadata supplies neither proof.
            let valid = if missing { Proof::yes() } else { permission };
            if valid != Proof::no() {
                outcome
                    .families
                    .insert((port, ir::borrowing::Exposure::Full), valid.clone());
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

    pub(super) fn observe_propagation(
        &mut self,
        value: &Expr,
        tag: ir::Tag,
        span: crate::source::Span,
    ) -> crate::source::Result<()> {
        let previous = self.snapshot();
        if let Some(witness) = value.borrowing.discriminant(&[]) {
            self.capabilities.select_discriminant(witness, tag.number());
        }
        // Transfer the residual (if any); the operand no longer owns a
        // payload on this exit. Its surrounding auxiliaries still clean up.
        self.consume_temporary(value);
        let mut residual = Borrowing::default();
        residual.embed(tag.component(), &value.borrowing.project(tag.component()));
        residual.presence.select(&[], tag.number());
        let result = self.cleanup_edge(0, span, &residual, &Default::default(), (0, 0));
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
            supply.established_when_present().clone()
        } else {
            Proof::no()
        };
        outcome.data.insert(port.clone(), data);
        // Conjunction covers both alternative suppliers and every coexistent
        // member. Conditional validity invents neither presence nor peer Q.
        let conditional = if absent.contains(port) {
            Proof::yes()
        } else {
            supply.established_when_present().clone()
        };
        outcome.data_when_present.insert(port.clone(), conditional);
        outcome.validity.insert(
            port.clone(),
            if absent.contains(port) {
                Proof::yes()
            } else {
                supply.when_present().clone()
            },
        );
    }
    for (port, positions) in &ports {
        if exclusive.contains(port) {
            let derived = if absent.contains(port) {
                Proof::yes()
            } else if positions.is_empty() {
                Proof::no()
            } else {
                positions.iter().fold(Proof::yes(), |proof, position| {
                    proof.and(&capabilities.value(position).derived)
                })
            };
            // Readiness alone is not independently established lineage. Both
            // the entitled result and its conditional evidence must be proved.
            outcome.lineage.insert(port.clone(), derived.clone());
            outcome
                .derived
                .insert(port.clone(), derived.and(&outcome.data_when_present[port]));
        }
        for (other, exercised) in &ports {
            if port == other {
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
            body::capabilities::{Frame, Opaque, Outgoing, Supply, Value},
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
            ("loop{break move p}", "mut[a] i64", "value", true),
            ("loop{break {return move p}}", "mut[a] i64", "value", true),
            (
                "loop{if stop(){break move p}else{break move p}}",
                "mut[a] i64",
                "value",
                false,
            ),
            (
                "loop{target(stop(),{break move p})}",
                "mut[a] i64",
                "value",
                false,
            ),
            ("while {continue}{}", "void", "slot", false),
            ("while {break}{}", "void", "slot", true),
            (
                "target({return move p},stop())",
                "mut[a] i64",
                "value",
                true,
            ),
            (
                "target(stop(),{return move p})",
                "mut[a] i64",
                "value",
                false,
            ),
            ("stop()+{return move p}", "mut[a] i64", "value", false),
            (
                "Pair{a:stop(),b:{return move p}}",
                "mut[a] i64",
                "value",
                false,
            ),
            (
                "_read_file(stop(),{return move p})",
                "mut[a] i64",
                "value",
                false,
            ),
            (
                "if stop(){return move p}else{return move p}",
                "mut[a] i64",
                "value",
                false,
            ),
            ("while stop(){return move p}", "mut[a] i64", "value", false),
            (
                "if stop(){let r:Result[void,ref[slot] i64]=Err(ref deref deref p);r?;}else{()}",
                "Result[void,ref[slot] i64]",
                "slot",
                false,
            ),
            ("if {return move p}{}", "mut[a] i64", "value", true),
            ("while {return move p}{}", "mut[a] i64", "value", true),
            (
                "if {let r:Result[never,ref[slot] i64]=Err(ref deref deref p);r?}{}",
                "Result[void,ref[slot] i64]",
                "slot",
                true,
            ),
        ] {
            // Error payloads here are Shared (Ex beneath Result is guarded).
            // A continuing Ex caller slot still provides an observable port.
            let header = if input == "slot" {
                "fn ghost[origin a,origin slot](p:mut[slot] mut[a] i64)"
            } else {
                "fn ghost[origin a](p:mut[a] i64)"
            };
            let source = format!(
                "struct Pair{{a:i64,b:i64}}\nfn stop()->never{{stop()}}\n{header}->{result}{{{body}}}\nfn target(a:i64,b:i64)->i64{{a+b}}\nfn main()->i64{{0}}"
            );
            let syntax = crate::parser::parse(&source, 0).unwrap();
            let program = crate::check::check(&[crate::check::Input {
                name: "main".into(),
                syntax,
                imports: BTreeMap::new(),
                member_roots: Default::default(),
                standard: Some(crate::stdlib::Module::Io),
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
            struct Row[origin data] { v: ByteView[origin data] }
            fn rebind[origin row,origin data](var old: mut[row] Row[origin data],
                replacement: mut[row] Row[origin data]) -> mut[row] ByteView[origin data]
            where origin data:row {
                old = move replacement
                mut old.v
            }
            fn main()->i64 {0}
        "#,
            0,
        )
        .unwrap();
        let program = crate::check::check(&[crate::check::Input {
            name: "main".into(),
            syntax,
            imports: BTreeMap::new(),
            member_roots: Default::default(),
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
                address: crate::check::body::capabilities::Address::Exact,
                opaque: Default::default(),
                loans: Default::default(),
                validity: crate::check::validity::Validity::unknown(),
                supply: Supply::real(),
                access: Access::Exclusive,
                places: places.clone(),
                derived: Proof::yes(),
            },
        );
        frame.borrow(
            child.clone(),
            BTreeSet::new(),
            Access::Exclusive,
            &crate::check::body::capabilities::test_referent(parent.clone()),
        );
        let p = Port::Slot(Incoming::new(0, vec![]));
        let ok = Port::Result(vec![ir::Tag::Ok.component()]);
        let err = Port::Result(vec![ir::Tag::Err.component()]);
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
                address: crate::check::body::capabilities::Address::Exact,
                opaque: Default::default(),
                loans: Default::default(),
                validity: crate::check::validity::Validity::unknown(),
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
                address: crate::check::body::capabilities::Address::Exact,
                opaque: Opaque::Unknown,
                loans: Default::default(),
                validity: crate::check::validity::Validity::unknown(),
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
                address: crate::check::body::capabilities::Address::Exact,
                opaque: Default::default(),
                loans: Default::default(),
                validity: crate::check::validity::Validity::unknown(),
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
        ghost.invoke(
            &BTreeSet::new(),
            vec![Outgoing {
                position: result.clone(),
                transport: Proof::fact(crate::check::authority::proof::Fact::Derived(
                    0,
                    returned.clone(),
                )),
                preserved: BTreeSet::new(),
                role: Some(returned.clone().into()),
                sources: BTreeSet::new(),
                value: Value {
                    address: crate::check::body::capabilities::Address::Exact,
                    opaque: Default::default(),
                    loans: Default::default(),
                    validity: crate::check::validity::Validity::unknown(),
                    supply: Supply::lifetime(),
                    access: Access::Exclusive,
                    places: BTreeSet::new(),
                    derived: Proof::yes(),
                },
            }],
            vec![],
        );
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
