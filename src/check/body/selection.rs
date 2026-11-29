use super::FunctionChecker;
use crate::{
    ir::{
        Place, PlaceRoot,
        borrowing::{Borrowing, Component},
        incoming::Step,
    },
    source::{Result, Span},
};

pub(super) struct AddressChoices {
    source: Place,
    destinations: std::collections::BTreeSet<Place>,
}

impl AddressChoices {
    pub(super) fn retain_targets(&mut self, mut keep: impl FnMut(&Place) -> bool) -> bool {
        self.destinations.retain(|base| {
            let mut target = base.clone();
            target.fields.extend_from_slice(&self.source.fields);
            keep(&target)
        });
        !self.destinations.is_empty()
    }
}

impl FunctionChecker<'_> {
    pub(super) fn address_choices(&self, place: &Place) -> Option<AddressChoices> {
        let PlaceRoot::Through { positions, .. } = &place.root else {
            return None;
        };
        // One current descriptor role owns the choice. Multiple loaded roles
        // need supplier-to-address correlation, not footprint-set equality.
        if place.selected_target().is_some() || positions.len() != 1 || !self.exact_address(place) {
            return None;
        }
        // Partition the captured current value, never its global issuance roots.
        // Keep base addresses: the source projection is applied inside each world.
        let value = self.capabilities.value(&positions[0]);
        if value.opaque != super::capabilities::Opaque::None {
            return None;
        }
        let destinations = value.places.clone();
        if destinations.iter().any(|target| {
            target.fields.iter().chain(&place.fields).any(|part| *part == Component::Element)
                || matches!(&target.root, PlaceRoot::Incoming(incoming) if incoming.route.iter().any(|step| matches!(step, Step::Component(Component::Element))))
        }) {
            return None;
        }
        (destinations.len() > 1).then(|| AddressChoices {
            source: place.clone(),
            destinations,
        })
    }

    pub(super) fn selected_address_effects(
        &mut self,
        choices: AddressChoices,
        span: Span,
        mut effects: impl FnMut(&mut Self, &Place) -> Result<Borrowing>,
    ) -> Result<Borrowing> {
        let before = self.snapshot();
        let mut paths = Vec::with_capacity(choices.destinations.len());
        let mut values = Vec::with_capacity(choices.destinations.len());
        let PlaceRoot::Through {
            positions,
            access,
            holder,
            storage,
            loans,
            ..
        } = &choices.source.root
        else {
            unreachable!("selected reference destination")
        };
        for destination in choices.destinations {
            self.restore(before.clone());
            if !self
                .capabilities
                .restrict_address(&positions[0], &destination)
            {
                continue;
            }
            let selected = Place {
                root: PlaceRoot::Through {
                    storage: storage.clone(),
                    loans: loans.clone(),
                    positions: positions
                        .iter()
                        .map(|source| self.capabilities.select_address(span, source, &destination))
                        .collect(),
                    access: *access,
                    holder: holder.clone(),
                },
                fields: choices.source.fields.clone(),
            };
            // Correlate the whole operation, not independently selected writes.
            values.push(effects(self, &selected)?);
            let PlaceRoot::Through { positions, .. } = &selected.root else {
                unreachable!("selected reference destination")
            };
            for position in positions {
                self.capabilities.finish_selection(position);
            }
            paths.push(self.snapshot());
        }
        if paths.is_empty() {
            self.restore(before);
            return Err(crate::source::Diagnostic::new(
                span,
                "B002",
                "no feasible captured address",
            ));
        }
        let values = values.iter().map(Some).collect::<Vec<_>>();
        Ok(self.join(&before, &paths, span, &values, None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ast,
        check::{Names, aliases::Aliases, body::Prepared},
        ir::{
            capabilities::Position,
            incoming::Incoming,
            loans::{Access, Site, Target},
        },
    };
    use std::collections::BTreeSet;

    #[test]
    fn current_addresses_and_frozen_retention_ignore_unrelated_issuance_growth() {
        let source = "fn f(left:mut i64,right:mut i64)->i64{0}\nfn main()->i64{0}";
        let program = crate::check_source(source).unwrap();
        let syntax = crate::parser::parse(source, 0).unwrap();
        let ast::Decl::Function(syntax) = &syntax.declarations[0] else {
            unreachable!()
        };
        let names = Names {
            inputs: &[],
            module_owners: &[],
            local_members: &[],
            symbols: vec![],
            methods: Default::default(),
            traits: Default::default(),
            aliases: Aliases::new(vec![]),
        };
        let prepared = Prepared::resolve(&program, &names, 0, 0, syntax).unwrap();
        let mut warnings = Vec::new();
        let suppliers = crate::check::families::Suppliers::new(&program);
        let mut checker = FunctionChecker::new(&suppliers, &mut warnings, 0, prepared);
        let span = Span {
            source: 0,
            start: 0,
            end: 1,
        };
        let targets = (0..2)
            .map(|parameter| Place {
                root: PlaceRoot::Incoming(Incoming::new(parameter, vec![])),
                fields: vec![],
            })
            .collect::<BTreeSet<_>>();
        let mut loan = None;
        for target in &targets {
            loan = Some(checker.loans.issue(
                Site::Borrow(span),
                Access::Exclusive,
                Some(Target::Storage(target.clone())),
                [],
            ));
        }
        let loan = loan.unwrap();
        let position = Position::Expression(span, vec![]);
        let mut captured = checker.capabilities.supplied_value(
            &(0..2)
                .map(|parameter| Position::Local(parameter, vec![]))
                .collect(),
        );
        captured.loans = [loan].into();
        checker.capabilities.seed(position.clone(), captured);
        // The same static site also describes a different dynamic occurrence.
        // Neither its storage nor its coarse extent belongs to this value.
        checker.loans.issue(
            Site::Borrow(span),
            Access::Exclusive,
            Some(Target::Enclosing(Place {
                root: PlaceRoot::Local(999),
                fields: vec![],
            })),
            [],
        );
        let place = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: vec![loan],
                positions: vec![position.clone()],
                access: Access::Exclusive,
                holder: None,
            },
            fields: vec![],
        };
        checker.available(&place, span).unwrap();
        assert!(checker.exact_address(&place));
        assert_eq!(checker.retained_places([position]), targets);
        let choices = checker
            .address_choices(&place)
            .expect("one captured choice despite one multi-target root");
        let mut visited = BTreeSet::new();
        checker
            .selected_address_effects(choices, span, |checker, selected| {
                let target = selected
                    .selected_target()
                    .expect("captured canonical address");
                visited.insert(target.clone());
                assert_eq!(checker.physical(selected), [target].into());
                assert!(
                    checker.address_choices(selected).is_none(),
                    "selection must not manufacture another address world"
                );
                assert_eq!(
                    checker.retained_places(match &selected.root {
                        PlaceRoot::Through { positions, .. } => positions.iter().cloned(),
                        _ => unreachable!(),
                    }),
                    targets,
                    "selection does not retarget frozen validity"
                );
                Ok(Borrowing::default())
            })
            .unwrap();
        assert_eq!(visited, targets);
    }
}
