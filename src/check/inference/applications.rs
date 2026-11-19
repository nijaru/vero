//! Committed application equality and read-only supplier eligibility share one
//! structural comparison. A query's tentative origin links never escape.
use super::{Bounds, Inference, Origin, Ty};
use crate::ir::parameters::Argument;
use std::collections::BTreeMap;

impl Inference {
    /// A fixed callback can constrain origins in a call's nominal arguments.
    /// Do not let a pointer's invocation binder escape, or treat a failed
    /// adaptation as evidence for origin links.
    pub fn bind_fixed_pointer_origins(
        &mut self,
        program: &crate::ir::CheckedProgram,
        actual: &Ty,
        expected: &Ty,
        bounds: &Bounds,
    ) {
        let (Ty::FunctionPointer(actual), Ty::FunctionPointer(expected)) =
            (self.ty(actual), self.ty(expected))
        else {
            return;
        };
        if actual.origin_count != 0
            || expected.origin_count != 0
            || actual.params.len() != expected.params.len()
            || !program.inhabited(&actual.result)
            || self.pointer_adapts(program, &actual, &expected)
        {
            return;
        }
        let before = self.origin_checkpoint();
        let enclosing = self.function.map(|id| &program.signatures[id]);
        let matched = actual
            .params
            .iter()
            .zip(&expected.params)
            .chain([(&actual.result, &expected.result)])
            .all(|(actual, expected)| {
                compare(program, actual, expected, false, enclosing, &mut |a, b| {
                    if matches!(a, Origin::Bound { .. }) || matches!(b, Origin::Bound { .. }) {
                        return a == b;
                    }
                    self.equate(a, b, bounds)
                })
            });
        let Ty::FunctionPointer(actual) = self.ty(&Ty::FunctionPointer(actual)) else {
            unreachable!("origin substitution preserves pointer shape");
        };
        let Ty::FunctionPointer(expected) = self.ty(&Ty::FunctionPointer(expected)) else {
            unreachable!("origin substitution preserves pointer shape");
        };
        if !matched || !self.pointer_adapts(program, &actual, &expected) {
            self.restore_origins(before);
        }
    }

    pub fn applications(
        &mut self,
        program: &crate::ir::CheckedProgram,
        actual: &Ty,
        expected: &Ty,
        invariant: bool,
        bounds: &Bounds,
    ) -> bool {
        compare(
            program,
            &self.ty(actual),
            &self.ty(expected),
            invariant,
            self.function.map(|function| &program.signatures[function]),
            &mut |a, b| self.equate(a, b, bounds),
        )
    }

    pub fn potential_applications(
        &self,
        program: &crate::ir::CheckedProgram,
        actual: &Ty,
        expected: &Ty,
        invariant: bool,
        bounds: &Bounds,
    ) -> bool {
        let mut links = BTreeMap::new();
        compare(
            program,
            &self.ty(actual),
            &self.ty(expected),
            invariant,
            self.function.map(|function| &program.signatures[function]),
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
    program: &crate::ir::CheckedProgram,
    actual: &Ty,
    expected: &Ty,
    invariant: bool,
    enclosing: Option<&crate::ir::Signature>,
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
        ) => {
            x == y
                && (!invariant || equal(*a, *b))
                && compare(program, t, u, true, enclosing, equal)
        }
        (Ty::FunctionPointer(a), Ty::FunctionPointer(c)) => {
            crate::check::callable::adapts(program, a, c, enclosing)
                && (!invariant || crate::check::callable::adapts(program, c, a, enclosing))
        }
        (Ty::List(a), Ty::List(b)) | (Ty::Slice(a), Ty::Slice(b)) => {
            compare(program, a, b, true, enclosing, equal)
        }
        (Ty::Tuple(a), Ty::Tuple(b)) => {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(a, b)| compare(program, a, b, invariant, enclosing, equal))
        }
        (Ty::Result(a, b), Ty::Result(c, d)) => {
            compare(program, a, c, true, enclosing, equal)
                && compare(program, b, d, true, enclosing, equal)
        }
        (Ty::Record(a, x), Ty::Record(b, y)) | (Ty::Enum(a, x), Ty::Enum(b, y)) => {
            a == b
                && x.len() == y.len()
                && x.iter().zip(y).all(|(x, y)| match (x, y) {
                    (Argument::Origin(x), Argument::Origin(y)) => equal(*x, *y),
                    (Argument::Type(x), Argument::Type(y)) => {
                        compare(program, x, y, true, enclosing, equal)
                    }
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
        let program = crate::check_source("fn main()->I64{0}").unwrap();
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
            &program,
            &actual,
            &nominal(rigid(0), rigid(1)),
            true,
            &bounds
        ));
        for index in [0, 1] {
            assert!(inference.potential_applications(
                &program,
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
                &program,
                &nominal(rigid(0), rigid(0)),
                &nominal(rigid(1), rigid(1)),
                true,
                &bounds
            ),
            "requested outlives obligations cannot establish invariant application equality"
        );
    }
}
