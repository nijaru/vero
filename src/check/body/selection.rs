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
        if positions.len() != 1
            || !self.loans.exact_address(place)
            || self.physical(place) != self.loans.resolve(place).into_iter().collect()
        {
            return None;
        }
        let mut destinations = BTreeMap::<_, Vec<_>>::new();
        for &loan in loans {
            // A loan site may summarize iterations or opaque results. Partition
            // only already-singleton roots, never globally restrict a loan.
            let targets = self.loans.places([loan]);
            let [target] = targets.as_slice() else {
                return None;
            };
            if target
                .fields
                .iter()
                .chain(&place.fields)
                .any(|part| *part == Component::Element)
                || matches!(&target.root, PlaceRoot::Incoming(incoming) if incoming.route.iter().any(|step| matches!(step, Step::Component(Component::Element))))
            {
                return None;
            }
            destinations.entry(target.clone()).or_default().push(loan);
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
            ..
        } = &choices.source.root
        else {
            unreachable!("selected reference destination")
        };
        for (destination, loans) in choices.destinations {
            self.restore(before.clone());
            let selected = Place {
                root: PlaceRoot::Through {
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
        Ok(self.join(&before, &paths, span, &values))
    }
}
