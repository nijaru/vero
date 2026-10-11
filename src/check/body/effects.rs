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
        let mut stored = vec![];
        for (parameter_id, (parameter, value)) in signature.params.iter().zip(values).enumerate() {
            if parameter.passing != Passing::Exclusive {
                continue;
            }
            let Some(destination) = value.place else {
                continue;
            };
            for (path, leaf) in self.program.borrow_components(&parameter.ty) {
                let access = leaf.borrow().expect("caller-slot descriptor").1;
                let candidates = self.candidate_parents(
                    &inputs,
                    &signature.bounds,
                    &leaf,
                    site,
                    stored.len(),
                    None,
                );
                stored.push(Store {
                    destination: destination.clone(),
                    source: crate::ir::incoming::Incoming::new(parameter_id, path.clone()),
                    path,
                    access,
                    origin: header.origin(leaf.borrow().expect("caller-slot descriptor").0),
                    candidates,
                });
            }
        }
        for input in &inputs {
            let Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } = &input.ty
            else {
                continue;
            };
            if input.passing == Passing::Shared || input.roots.is_empty() {
                continue;
            }
            let destination = crate::ir::Place {
                root: crate::ir::PlaceRoot::Through {
                    loans: input.roots.clone(),
                    positions: input.positions.iter().cloned().collect(),
                    access: Access::Exclusive,
                    holder: None,
                },
                fields: vec![],
            };
            for (path, leaf) in self.program.borrow_components(referent) {
                let candidates = self.candidate_parents(
                    &inputs,
                    &signature.bounds,
                    &leaf,
                    site,
                    stored.len(),
                    Some(&input.source),
                );
                stored.push(Store {
                    destination: destination.clone(),
                    source: input.source.contents(&path),
                    path,
                    access: leaf.borrow().expect("referent descriptor").1,
                    origin: header.origin(leaf.borrow().expect("referent descriptor").0),
                    candidates,
                });
            }
        }
        let mut output = vec![];
        for (path, leaf) in self.program.borrow_components(&signature.result) {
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
            self.loans
                .temporary(self.retained_loans(store.candidates.roots.iter().copied()))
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
        let mut result = crate::ir::borrowing::Borrowing::default();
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
        for (target, path, borrowing, weak) in writes {
            self.store_contents(&target, &path, &borrowing, weak, span)?;
        }
        Ok(result)
    }
}
