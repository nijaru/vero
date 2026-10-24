use super::FunctionChecker;
use crate::{
    ir::{
        Place, PlaceRoot,
        borrowing::{Borrowing, Component},
        incoming::Step,
        loans::LoanId,
    },
    source::{Result, Span},
};
use std::collections::BTreeMap;

pub(super) struct AddressChoices {
    source: Place,
    destinations: BTreeMap<Place, Vec<LoanId>>,
}

impl FunctionChecker<'_> {
    pub(super) fn address_choices(&self, place: &Place) -> Option<AddressChoices> {
        let PlaceRoot::Through {
            loans, positions, ..
        } = &place.root
        else {
            return None;
        };
        // One current descriptor role owns the choice. Multiple loaded roles
        // need supplier-to-address correlation, not footprint-set equality.
        if place.selected_target().is_some()
            || positions.len() != 1
            || !self.loans.exact_address(place)
            || self.physical(place) != self.loans.resolve(place).into_iter().collect()
        {
            return None;
        }
        let mut destinations = BTreeMap::<_, Vec<_>>::new();
        for &loan in loans {
            // A reborrow may put several canonical addresses in one loan.
            // Partition the current captured value, never its global retention.
            // Already-selected views above must not re-expand those old roots.
            let targets = self.loans.places([loan]);
            if targets.is_empty() {
                return None;
            }
            for target in targets {
                if target
                    .fields
                    .iter()
                    .chain(&place.fields)
                    .any(|part| *part == Component::Element)
                    || matches!(&target.root, PlaceRoot::Incoming(incoming) if incoming.route.iter().any(|step| matches!(step, Step::Component(Component::Element))))
                {
                    return None;
                }
                destinations.entry(target).or_default().push(loan);
            }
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
            ..
        } = &choices.source.root
        else {
            unreachable!("selected reference destination")
        };
        for (destination, loans) in choices.destinations {
            self.restore(before.clone());
            let selected = Place {
                root: PlaceRoot::Through {
                    storage: storage.clone(),
                    loans,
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
    fn selected_multi_target_loans_do_not_reexpand_or_narrow_retention() {
        let source = "fn f(left:&mut I64,right:&mut I64)->I64{0}\nfn main()->I64{0}";
        let program = crate::check_source(source).unwrap();
        let syntax = crate::parser::parse(source, 0).unwrap();
        let ast::Decl::Function(syntax) = &syntax.declarations[0] else {
            unreachable!()
        };
        let names = Names {
            inputs: &[],
            symbols: vec![],
            methods: Default::default(),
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
        checker.capabilities.seed(
            position.clone(),
            super::super::capabilities::Value {
                opaque: Default::default(),
                loans: Default::default(),
                guards: Default::default(),
                supply: super::super::capabilities::Supply::real(),
                access: Access::Exclusive,
                places: targets.clone(),
                derived: crate::check::authority::proof::Proof::yes(),
            },
        );
        let place = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: vec![loan],
                positions: vec![position],
                access: Access::Exclusive,
                holder: None,
            },
            fields: vec![],
        };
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
                assert_eq!(checker.loans.resolve(selected), vec![target]);
                assert!(
                    checker.address_choices(selected).is_none(),
                    "selection must not manufacture another address world"
                );
                assert_eq!(
                    checker
                        .loans
                        .places([loan])
                        .into_iter()
                        .collect::<BTreeSet<_>>(),
                    targets,
                    "retention remains conservative"
                );
                Ok(Borrowing::default())
            })
            .unwrap();
        assert_eq!(visited, targets);
    }
}
