#[cfg(test)]
mod families_tests;

use super::FunctionChecker;
use crate::{
    check::call_header::CallHeader,
    ir::{
        Passing, Place, PlaceRoot, Ty,
        borrowing::Borrowing,
        loans::{Access, Site, Target},
        origins::Origin,
    },
    source::{Diagnostic, Result},
};

enum Selection {
    Storage,
    Referent,
}

impl FunctionChecker<'_> {
    pub(super) fn function_effects(
        &mut self,
        header: &CallHeader<'_>,
        values: &[super::inputs::Operand<'_>],
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        // Preparation covers every alternative before choosing one invocation
        // address. Independent arguments need their own value correlation.
        let mut selected = None;
        for (index, (parameter, value)) in header.signature.params.iter().zip(values).enumerate() {
            let storage = (parameter.passing == Passing::Exclusive)
                .then(|| value.place.and_then(|place| self.address_choices(place)))
                .flatten();
            let choice = if let Some(choices) = storage {
                Some((Selection::Storage, choices))
            } else if matches!(parameter.passing, Passing::Take | Passing::Exclusive)
                && matches!(parameter.ty, Ty::Reference { .. })
                && matches!(
                    value.ty,
                    Ty::Reference {
                        access: Access::Exclusive,
                        ..
                    }
                )
            {
                let referent = Place {
                    root: PlaceRoot::Through {
                        loans: value.borrowing.roots().to_vec(),
                        positions: value.borrowing.positions_at(&[]).cloned().collect(),
                        access: Access::Exclusive,
                        holder: None,
                    },
                    fields: vec![],
                };
                self.address_choices(&referent)
                    .map(|choices| (Selection::Referent, choices))
            } else {
                None
            };
            if let Some((kind, choices)) = choice {
                if selected.is_some() {
                    return self.function_effects_once(header, values, site);
                }
                selected = Some((index, kind, choices));
            }
        }
        let Some((index, kind, choices)) = selected else {
            return self.function_effects_once(header, values, site);
        };
        self.selected_address_effects(choices, site.span(), |checker, place| {
            let mut operands = values.to_vec();
            let borrowing = match kind {
                Selection::Storage => {
                    // Reload only this owner's contents, preserving ancestor DATA.
                    operands[index].place = Some(place);
                    checker.contents(place, operands[index].ty, operands[index].span)
                }
                Selection::Referent => {
                    let PlaceRoot::Through {
                        loans, positions, ..
                    } = &place.root
                    else {
                        unreachable!("selected reference value")
                    };
                    let mut borrowing = Borrowing::default();
                    borrowing.presence = operands[index].borrowing.presence.clone();
                    borrowing.insert(vec![], loans.iter().copied());
                    borrowing.locate(&[], positions.iter().cloned());
                    // The descriptor's original caller slot stays unchanged.
                    // Descendant discovery follows this captured referent even
                    // if the invocation replaces that descriptor slot.
                    borrowing
                }
            };
            operands[index].borrowing = &borrowing;
            checker.function_effects_once(header, &operands, site)
        })
    }

    fn function_effects_once(
        &mut self,
        header: &CallHeader<'_>,
        values: &[super::inputs::Operand<'_>],
        site: &crate::ir::capabilities::CallSite,
    ) -> Result<crate::ir::borrowing::Borrowing> {
        let span = site.span();
        let id = header.function;
        let signature = header.signature;
        assert_eq!(
            values.len(),
            signature.params.len(),
            "checked call arguments"
        );
        let mut inputs = vec![];
        for (parameter_id, (parameter, value)) in signature.params.iter().zip(values).enumerate() {
            inputs.extend(self.input_descriptors(
                parameter_id,
                parameter.passing,
                &parameter.ty,
                *value,
            ));
        }

        use super::capabilities::{Outgoing, Value};
        use crate::check::authority::proof::{Fact, Proof};
        use crate::ir::capabilities::{Port, Position};
        struct Store {
            destination: crate::ir::Place,
            source: crate::ir::incoming::Incoming,
            path: Vec<crate::ir::borrowing::Component>,
            access: Access,
            origin: Origin,
            candidates: super::inputs::Candidates,
        }
        let mut family_writes = vec![];
        let mut family_result = Borrowing::default();
        for input in &inputs {
            if input.writable && input.family_graph.is_some() {
                let storage = input.storage.as_ref().ok_or_else(|| {
                    Diagnostic::new(
                        span,
                        "T010",
                        "whole-family slot has no exact caller destination",
                    )
                })?;
                let targets = self.physical(&storage.destination);
                if targets.len() != 1
                    || targets.iter().any(|target| {
                        target
                            .fields
                            .iter()
                            .chain(&storage.component)
                            .any(|part| *part == crate::ir::borrowing::Component::Element)
                    })
                {
                    return Err(Diagnostic::new(
                        span,
                        "T010",
                        "family slot transport needs one exact whole occurrence",
                    ));
                }
                let graph = self.family_transport(
                    &inputs,
                    &input.ty,
                    id,
                    Port::Slot(input.source.clone()),
                    span,
                )?;
                family_writes.push((
                    storage.destination.clone(),
                    storage.component.clone(),
                    graph,
                ));
            }
        }
        let mut stored = vec![];
        for input in &inputs {
            if !input.writable || input.family_graph.is_some() {
                continue;
            }
            let Some(storage) = &input.storage else {
                continue;
            };
            let (origin, access) = input.ty.borrow().expect("caller-slot descriptor");
            let referent_destination = input.source.storage().map(|(source, _)| source);
            let candidates = self.candidate_parents(
                &inputs,
                &signature.bounds,
                &input.ty,
                site,
                stored.len(),
                referent_destination.as_ref(),
            );
            stored.push(Store {
                destination: storage.destination.clone(),
                source: input.source.clone(),
                path: storage.component.clone(),
                access,
                origin: header.origin(origin),
                candidates,
            });
        }
        let mut output = vec![];
        for (path, leaf) in self.program.borrow_leaves(&signature.result) {
            if let crate::ir::borrowing::Leaf::Family(parameter) = leaf {
                let graph = self.family_transport(
                    &inputs,
                    &Ty::Parameter(parameter),
                    id,
                    Port::Result(path.clone()),
                    span,
                )?;
                family_result.replace(&path, &graph);
                continue;
            }
            let leaf = leaf.ty();
            let candidates = self.candidate_parents(
                &inputs,
                &signature.bounds,
                &leaf,
                site,
                stored.len() + output.len(),
                None,
            );
            output.push((
                path,
                leaf.borrow().expect("result descriptor").1,
                header.origin(leaf.borrow().expect("result descriptor").0),
                candidates,
            ));
        }
        if stored.iter().any(|store| {
            let temporary = self
                .loans
                .temporary(self.retained_loans(store.candidates.roots.iter().copied()));
            // Cleanup may rewrite its own dying storage while full-expression
            // suppliers still exist. Slots reached outside that owner survive
            // the hook and must keep the ordinary temporary-escape rejection.
            let dying_storage =
                if let crate::ir::capabilities::CallSite::Cleanup { owner, .. } = site {
                    let root = match owner {
                        crate::ir::cleanup::Owner::Local(local) => PlaceRoot::Local(*local),
                        crate::ir::cleanup::Owner::Temporary(span) => PlaceRoot::Temporary(*span),
                    };
                    let destinations = self.loans.resolve(&store.destination);
                    !destinations.is_empty() && destinations.iter().all(|place| place.root == root)
                } else {
                    false
                };
            temporary && !dying_storage
        }) {
            return Err(Diagnostic::new(
                span,
                "B003",
                "writable storage cannot retain a temporary owner; bind the owner first",
            ));
        }
        for store in &stored {
            self.check_storage_retention(
                &store.destination,
                store.candidates.roots.iter().copied(),
                span,
            )?;
        }

        // All before-call candidates and relationships are computed before any
        // current slot changes. Fresh sibling permissions never attach to an
        // older value merely because its issuance site is reused.
        let mut outgoing = vec![];
        let mut writes = vec![];
        for store in stored {
            let constant = store.access == Access::Shared && store.origin == Origin::Static;
            let written_data = store.candidates.data(constant).called(
                &Proof::fact(Fact::Data(id, Port::Slot(store.source.clone()))),
                &Proof::fact(Fact::DataWhenPresent(id, Port::Slot(store.source.clone()))),
                &store.candidates.when_present(),
            );
            let candidate_derivation = store.candidates.derived();
            let genuine_constant = constant && store.candidates.supply.is_none();
            let target = store
                .candidates
                .roots
                .is_empty()
                .then_some(if genuine_constant {
                    Target::Static
                } else {
                    Target::Lifetime(store.origin)
                });
            let port = Port::Slot(store.source.clone());
            let root = self.loans.issue_output(
                Site::Stored(site.clone(), store.source.clone()),
                store.access,
                target,
                store.candidates.roots,
                (id, port.clone()),
            );
            let targets = self.physical(&store.destination);
            let weak = targets.len() != 1
                || targets.iter().any(|target| {
                    target
                        .fields
                        .contains(&crate::ir::borrowing::Component::Element)
                });
            let exact = targets.len() == 1
                && targets.iter().all(|target| {
                    target
                        .fields
                        .iter()
                        .chain(&store.path)
                        .all(|part| !matches!(part, crate::ir::borrowing::Component::Element))
                });
            for target in targets {
                let mut prefix = target.fields.clone();
                prefix.extend_from_slice(&store.path);
                let position = Self::storage_position(&target.root, prefix);
                let port = exact.then_some(port.clone());
                let inactive = self.position_inactive(&position);
                let mut sources = store.candidates.positions.clone();
                let mut places = store.candidates.places.clone();
                let mut supply = written_data.clone();
                if weak {
                    let previous = if inactive {
                        super::capabilities::Supply::absent()
                    } else {
                        self.capabilities
                            .values
                            .get(&position)
                            .map_or_else(super::capabilities::Supply::lifetime, |value| {
                                value.supply.clone()
                            })
                    };
                    supply = super::capabilities::Supply::alternatives([&supply, &previous]);
                }
                if !inactive && self.capabilities.values.contains_key(&position) {
                    sources.insert(position.clone());
                    places.extend(self.capabilities.value(&position).places.iter().cloned());
                }
                let mut derived = port
                    .as_ref()
                    .map_or_else(Proof::no, |port| {
                        Proof::fact(Fact::Derived(id, port.clone()))
                    })
                    .and(&candidate_derivation);
                if !inactive && let Some(previous) = self.capabilities.values.get(&position) {
                    derived = derived.and(&previous.derived);
                }
                outgoing.push(Outgoing {
                    position: position.clone(),
                    port,
                    value: Value {
                        supply,
                        access: store.access,
                        places,
                        derived,
                    },
                    sources,
                });
                let mut borrowing = crate::ir::borrowing::Borrowing::default();
                borrowing.insert(vec![], [root]);
                borrowing.locate(&[], [position]);
                writes.push((
                    target,
                    store.path.clone(),
                    borrowing,
                    store.access == Access::Shared,
                ));
            }
        }
        let mut result = family_result;
        for (index, (path, access, origin, candidates)) in output.into_iter().enumerate() {
            let port = Port::Result(path.clone());
            let constant = access == Access::Shared && origin == Origin::Static;
            let supply = candidates.data(constant).called(
                &Proof::fact(Fact::Data(id, Port::Result(path.clone()))),
                &Proof::fact(Fact::DataWhenPresent(id, Port::Result(path.clone()))),
                &candidates.when_present(),
            );
            let candidate_derivation = candidates.derived();
            let genuine_constant = constant && candidates.supply.is_none();
            let root = self.loans.issue_output(
                Site::Output(site.clone(), index),
                access,
                candidates.roots.is_empty().then_some(if genuine_constant {
                    Target::Static
                } else {
                    Target::Lifetime(origin)
                }),
                candidates.roots,
                (id, port.clone()),
            );
            let position = Position::Expression(span, path.clone());
            let derived = Proof::fact(Fact::Derived(id, port.clone())).and(&candidate_derivation);
            outgoing.push(Outgoing {
                position: position.clone(),
                port: Some(port),
                value: Value {
                    supply,
                    access,
                    places: candidates.places,
                    derived,
                },
                sources: candidates.positions,
            });
            result.insert(path.clone(), [root]);
            result.locate(&path, [position]);
        }
        // A mutable interface may replace any reachable owned sum, including
        // borrow-free nodes with no descriptor-slot write. Keep before-call
        // candidates frozen, then invalidate the entire destination shape.
        for (parameter, value) in signature.params.iter().zip(values) {
            if parameter.passing == Passing::Exclusive
                && let Some(place) = value.place
            {
                self.unknown_presence(place, value.ty);
            }
        }
        for input in &inputs {
            if input.passing != Passing::Shared
                && let Ty::Reference {
                    access: Access::Exclusive,
                    referent,
                    ..
                } = &input.ty
                && !input.roots.is_empty()
            {
                let place = crate::ir::Place {
                    root: crate::ir::PlaceRoot::Through {
                        loans: input.roots.clone(),
                        positions: input.positions.iter().cloned().collect(),
                        access: Access::Exclusive,
                        holder: None,
                    },
                    fields: vec![],
                };
                self.unknown_presence(&place, referent);
            }
        }
        self.capabilities.invoke(id, outgoing);
        for (target, path, graph) in family_writes {
            self.store_contents(&target, &path, &graph, false, span)?;
        }
        for (target, path, borrowing, weak) in writes {
            self.store_contents(&target, &path, &borrowing, weak, span)?;
        }
        Ok(result)
    }

    fn family_transport(
        &mut self,
        inputs: &[super::inputs::Input],
        ty: &Ty,
        function: usize,
        port: crate::ir::capabilities::Port,
        span: crate::source::Span,
    ) -> Result<Borrowing> {
        use crate::check::authority::{
            Access as Requirement,
            proof::{Fact, Proof},
        };
        use crate::ir::borrowing::{Exposure, Transport};
        let proposed = self.family_routes.get(&function).and_then(|routes| {
            let sources = routes
                .iter()
                .filter(|(outgoing, _, _)| *outgoing == port)
                .fold(
                    std::collections::BTreeMap::new(),
                    |mut sources, (_, source, exposure)| {
                        sources
                            .entry(source.clone())
                            .and_modify(|previous: &mut Exposure| {
                                *previous = (*previous).min(*exposure)
                            })
                            .or_insert(*exposure);
                        sources
                    },
                );
            (sources.len() == 1).then(|| sources.into_iter().next().expect("one checked source"))
        });
        if self.family_routes.contains_key(&function) && proposed.is_none() {
            return Err(Diagnostic::new(
                span,
                "T010",
                "whole-family output has no single declaration-checked route",
            ));
        }
        // Within an unresolved recursive component, only an unambiguous route
        // can be proposed. The Family proof gate still prevents cycle bootstrap.
        let mut candidates = inputs.iter().filter(|input| {
            input.ty == *ty
                && input.family_graph.is_some()
                && proposed
                    .as_ref()
                    .is_none_or(|(source, _)| input.source == *source)
        });
        let input = candidates.next().ok_or_else(|| {
            Diagnostic::new(
                span,
                "T010",
                "whole-family output needs an exact incoming graph source",
            )
        })?;
        if candidates.next().is_some()
            || !port.finite()
            || matches!(&port, crate::ir::capabilities::Port::Result(path) if path.iter().any(|part| matches!(part, crate::ir::borrowing::Component::Variant(_))))
            || input.source.route.iter().any(|step| {
                matches!(
                    step,
                    crate::ir::incoming::Step::Component(
                        crate::ir::borrowing::Component::Element
                            | crate::ir::borrowing::Component::Variant(_)
                    )
                )
            })
        {
            return Err(Diagnostic::new(
                span,
                "T010",
                "alternative or repeated family call lineage is not yet supported",
            ));
        }
        let transport = Transport {
            function,
            port,
            source: input.source.clone(),
            exposure: proposed.map_or_else(
                || {
                    if input.passing == Passing::Shared {
                        Exposure::Readonly
                    } else {
                        Exposure::Full
                    }
                },
                |(_, exposure)| exposure,
            ),
        };
        self.proofs.accesses.push(Requirement {
            kind: crate::check::authority::Requirement::Family,
            permission: Proof::fact(Fact::Family(transport.clone())),
            span,
        });
        // Substitute the captured graph, not a fresh output capability. This
        // retains concrete parent/child loans, suspension and external edges.
        let mut graph = input.family_graph.as_ref().expect("family input").clone();
        graph.called(transport.clone());
        if transport.exposure == Exposure::Readonly {
            graph = self.readonly_graph(&graph, span, &input.source);
        }
        Ok(self.freeze_family_output(&graph, span, &transport.port))
    }
}
