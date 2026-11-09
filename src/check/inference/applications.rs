//! Committed application equality and read-only supplier eligibility share one
//! structural comparison. A query's tentative origin links never escape.
use super::{Bounds, Inference, Origin, Ty};
use crate::ir::parameters::Argument;
use std::collections::BTreeMap;

impl Inference {
    pub fn applications(
        &mut self,
        actual: &Ty,
        expected: &Ty,
        invariant: bool,
        bounds: &Bounds,
    ) -> bool {
        compare(
            &self.ty(actual),
            &self.ty(expected),
            invariant,
            &mut |a, b| self.equate(a, b, bounds),
        )
    }

    pub fn potential_applications(
        &self,
        actual: &Ty,
        expected: &Ty,
        invariant: bool,
        bounds: &Bounds,
    ) -> bool {
        let mut links = BTreeMap::new();
        compare(
            &self.ty(actual),
            &self.ty(expected),
            invariant,
            &mut |a, b| {
                let a = self.probe_origin(a, &links);
                let b = self.probe_origin(b, &links);
                if a == b {
                    return true;
                }
                let (from, to) = match (a, b) {
                    (Origin::Inferred { .. }, Origin::Inferred { .. }) => (a.max(b), a.min(b)),
                    (Origin::Inferred { .. }, _) => (a, b),
                    (_, Origin::Inferred { .. }) => (b, a),
                    _ => return self.compatible(a, b, bounds),
                };
                // One query still requires consistent equalities across repeated
                // invariant arguments. Independent wildcard tests would accept
                // Item[a,a] against Item[rigid1,rigid2] without such consistency.
                links.insert(from, to);
                true
            },
        )
    }

    fn probe_origin(&self, origin: Origin, links: &BTreeMap<Origin, Origin>) -> Origin {
        let mut origin = self.resolve(origin);
        while let Some(&next) = links.get(&origin) {
            origin = self.resolve(next);
        }
        origin
    }
}

fn compare(
    actual: &Ty,
    expected: &Ty,
    invariant: bool,
    equal: &mut impl FnMut(Origin, Origin) -> bool,
) -> bool {
    match (actual, expected) {
        (
            Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
            Ty::Integer(_) | Ty::Float(_) | Ty::NumericVariable(_),
        ) => actual == expected,
        (Ty::ByteView(a), Ty::ByteView(b)) | (Ty::TextView(a), Ty::TextView(b)) => {
            !invariant || equal(*a, *b)
        }
        (
            Ty::Reference {
                origin: a,
                access: x,
                referent: t,
            },
            Ty::Reference {
                origin: b,
                access: y,
                referent: u,
            },
        ) => x == y && (!invariant || equal(*a, *b)) && compare(t, u, true, equal),
        (Ty::FunctionPointer(a), Ty::FunctionPointer(c)) => {
            a.origin_count == c.origin_count
                && a.bounds == c.bounds
                && a.type_requirements == c.type_requirements
                && a.params.len() == c.params.len()
                && a.params
                    .iter()
                    .zip(&c.params)
                    .all(|(a, c)| compare(a, c, true, equal))
                && compare(&a.result, &c.result, true, equal)
        }
        (Ty::List(a), Ty::List(b)) => compare(a, b, true, equal),
        (Ty::Result(a, b), Ty::Result(c, d)) => {
            compare(a, c, true, equal) && compare(b, d, true, equal)
        }
        (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
            a == b
                && x.len() == y.len()
                && x.iter().zip(y).all(|(x, y)| match (x, y) {
                    (Argument::Origin(x), Argument::Origin(y)) => equal(*x, *y),
                    (Argument::Type(x), Argument::Type(y)) => compare(x, y, true, equal),
                    _ => false,
                })
        }
        _ => actual == expected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ir::origins::Owner, source::Span};

    #[test]
    fn potential_equalities_are_consistent_but_never_become_assumptions() {
        let flexible = Origin::inferred(
            0,
            Span {
                source: 0,
                start: 0,
                end: 1,
            },
            0,
        );
        let rigid = |index| Origin::Parameter {
            owner: Owner::Function(0),
            index,
        };
        let nominal = |a, b| Ty::Record(0, vec![Argument::Origin(a), Argument::Origin(b)]);
        let mut inference = Inference::default();
        inference.supply(
            flexible,
            &crate::check::validity::Validity::target(crate::ir::loans::Target::Static),
            true,
        );
        inference.require(rigid(0), rigid(1));
        let before = inference.revision();
        let actual = nominal(flexible, flexible);
        let bounds = Bounds::default();
        assert!(!inference.potential_applications(
            &actual,
            &nominal(rigid(0), rigid(1)),
            true,
            &bounds
        ));
        for index in [0, 1] {
            assert!(inference.potential_applications(
                &actual,
                &nominal(rigid(index), rigid(index)),
                true,
                &bounds
            ));
        }
        assert_eq!(inference.ty(&actual), actual);
        assert_eq!(inference.revision(), before);
        assert!(
            !inference.potential_applications(
                &nominal(rigid(0), rigid(0)),
                &nominal(rigid(1), rigid(1)),
                true,
                &bounds
            ),
            "requested outlives obligations cannot establish invariant application equality"
        );
    }
}
