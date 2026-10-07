use super::FunctionChecker;
use crate::ir::{
    Expr, ExprKind, Passing, Place, PlaceRoot, Ty,
    loans::{Access, LoanId, Target},
    origins::Origin,
};
use crate::source::{Diagnostic, Result, Span};

impl FunctionChecker<'_> {
    pub(super) fn valid_origin(&self, roots: &[LoanId], required: Origin) -> bool {
        !roots.is_empty()
            && self
                .loans
                .targets(roots.iter().copied())
                .iter()
                .all(|target| match target {
                    Target::Static => true,
                    Target::Temporary => false,
                    Target::Incoming {
                        parameter,
                        component,
                    } => self.incoming_origin(*parameter, component, required),
                    Target::Storage(place) => {
                        self.loans
                            .resolve(place)
                            .iter()
                            .all(|place| match place.root {
                                PlaceRoot::Incoming {
                                    ref component,
                                    parameter,
                                } => self.incoming_origin(parameter, component, required),
                                PlaceRoot::Local(_) => false,
                                PlaceRoot::Through { .. } => unreachable!("resolved provenance"),
                            })
                    }
                })
    }

    fn incoming_origin(
        &self,
        parameter: usize,
        component: &[crate::ir::borrowing::Component],
        required: Origin,
    ) -> bool {
        self.program.signatures[self.function].params[parameter]
            .ty
            .borrow_components()
            .into_iter()
            .find(|(path, _)| path == component)
            .is_some_and(|(_, leaf)| {
                self.program.signatures[self.function]
                    .bounds
                    .outlives(leaf.borrow().expect("borrow component").0, required)
            })
    }

    pub(super) fn compatible(&self, expression: &Expr, expected: &Ty) -> bool {
        if expression.ty != Ty::Never
            && expected.borrow().is_some()
            && expression.borrowing.is_empty()
        {
            return false;
        }
        self.compatible_contents(&expression.ty, &expression.borrowing, expected, false)
    }

    pub(super) fn compatible_contents(
        &self,
        actual: &Ty,
        borrowing: &crate::ir::borrowing::Borrowing,
        expected: &Ty,
        invariant: bool,
    ) -> bool {
        if *actual == Ty::Never {
            return true;
        }
        if let (Ty::List(a), Ty::List(b)) = (actual, expected) {
            return self.compatible_contents(
                a,
                &borrowing.project(crate::ir::borrowing::Component::Element),
                b,
                true,
            );
        }
        if let (Ty::Result(a, b), Ty::Result(c, d)) = (actual, expected) {
            return self.compatible_contents(
                a,
                &borrowing.project(crate::ir::borrowing::Component::Variant(0)),
                c,
                true,
            ) && self.compatible_contents(
                b,
                &borrowing.project(crate::ir::borrowing::Component::Variant(1)),
                d,
                true,
            );
        }
        let shape = match (actual, expected) {
            (Ty::View(_), Ty::View(_)) => true,
            (
                Ty::Reference {
                    access: a,
                    referent: t,
                    ..
                },
                Ty::Reference {
                    access: b,
                    referent: u,
                    ..
                },
            ) => a == b && t == u,
            _ => return actual == expected,
        };
        shape
            && expected.borrow().is_some_and(|(required, _)| {
                let supplied = actual.borrow().expect("matching borrow shape").0;
                (!invariant
                    || supplied == required
                    || matches!(supplied, Origin::Inferred { .. })
                    || matches!(required, Origin::Inferred { .. }))
                    && (matches!(required, Origin::Inferred { .. })
                        || borrowing.is_empty()
                        || self.valid_origin(borrowing.roots(), required))
            })
    }

    pub(super) fn coerce(&self, value: Expr, expected: &Ty) -> Result<Expr> {
        self.expect(&value, expected)?;
        // A contextual inference variable does not erase an already rigid
        // argument inside an invariant application. Fresh constructors may
        // infer their payloads; existing wrappers retain their checked types.
        let resolved = if matches!(value.ty, Ty::List(_) | Ty::Result(..)) {
            resolve_application(&value.ty, expected)
        } else {
            expected.clone()
        };
        if value.ty == resolved || value.ty == Ty::Never {
            return Ok(value);
        }
        let place = value.place.clone();
        let mut coerced = self.acquisition(value, ExprKind::Coerce);
        coerced.ty = resolved;
        coerced.place = place;
        Ok(coerced)
    }

    pub(super) fn dereference(&mut self, value: Expr, span: Span, reading: bool) -> Result<Expr> {
        let Ty::Reference {
            access, referent, ..
        } = &value.ty
        else {
            return Err(Diagnostic::new(
                span,
                "T001",
                "dereference requires a reference",
            ));
        };
        let holder = value.place.as_ref().and_then(Place::holder);
        let access = if *access == Access::Exclusive
            && holder
                .as_ref()
                .is_some_and(|holder| self.locals[holder.local].parameter == Some(Passing::Shared))
        {
            Access::Shared
        } else {
            *access
        };
        let place = Place {
            root: PlaceRoot::Through {
                loans: value.borrowing.roots().to_vec(),
                access,
                holder,
            },
            fields: vec![],
        };
        self.available(&place, span)?;
        if reading {
            self.conflict(&place, false, span)?;
        }
        let ty = *referent.clone();
        let mut reference = self.expression(ty, ExprKind::Deref(Box::new(value)), span);
        reference.place = Some(place);
        Ok(reference)
    }

    pub(super) fn exercise(&self, value: &Expr, access: Access) -> Result<()> {
        let holder = value.place.as_ref().and_then(Place::holder);
        if access == Access::Exclusive
            && holder
                .as_ref()
                .is_some_and(|holder| self.locals[holder.local].parameter == Some(Passing::Shared))
        {
            return Err(Diagnostic::new(
                value.span,
                "B004",
                "shared descriptor access cannot exercise exclusive referent authority",
            ));
        }
        let place = Place {
            root: PlaceRoot::Through {
                loans: value.borrowing.loans().collect(),
                access,
                holder,
            },
            fields: vec![],
        };
        self.conflict(&place, access == Access::Exclusive, value.span)
    }
}

fn resolve_application(actual: &Ty, expected: &Ty) -> Ty {
    match (actual, expected) {
        (Ty::List(a), Ty::List(b)) => Ty::List(Box::new(resolve_application(a, b))),
        (Ty::Result(a, b), Ty::Result(c, d)) => Ty::Result(
            Box::new(resolve_application(a, c)),
            Box::new(resolve_application(b, d)),
        ),
        _ if actual
            .borrow()
            .is_some_and(|(origin, _)| !matches!(origin, Origin::Inferred { .. }))
            && expected
                .borrow()
                .is_some_and(|(origin, _)| matches!(origin, Origin::Inferred { .. })) =>
        {
            actual.clone()
        }
        _ => expected.clone(),
    }
}
