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
                    Target::Incoming(parameter) => self.program.signatures[self.function].params
                        [*parameter]
                        .ty
                        .borrow()
                        .is_some_and(|(origin, _)| {
                            self.program.signatures[self.function]
                                .bounds
                                .outlives(origin, required)
                        }),
                    Target::Storage(place) => {
                        self.loans
                            .resolve(place)
                            .iter()
                            .all(|place| match place.root {
                                PlaceRoot::Incoming(parameter) => {
                                    self.program.signatures[self.function].params[parameter]
                                        .ty
                                        .borrow()
                                        .is_some_and(|(origin, _)| {
                                            self.program.signatures[self.function]
                                                .bounds
                                                .outlives(origin, required)
                                        })
                                }
                                PlaceRoot::Local(_) => false,
                                PlaceRoot::Through { .. } => unreachable!("resolved provenance"),
                            })
                    }
                })
    }

    pub(super) fn compatible(&self, expression: &Expr, expected: &Ty) -> bool {
        if expression.ty == Ty::Never {
            return true;
        }
        if expression.ty == *expected {
            return expected.borrow().is_none_or(|(origin, _)| {
                matches!(origin, Origin::Inferred { .. })
                    || self.valid_origin(expression.borrowing.roots(), origin)
            });
        }
        let same = match (&expression.ty, expected) {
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
            _ => false,
        };
        same && expected.borrow().is_some_and(|(origin, _)| {
            matches!(origin, Origin::Inferred { .. })
                || self.valid_origin(expression.borrowing.roots(), origin)
        })
    }

    pub(super) fn coerce(&self, value: Expr, expected: &Ty) -> Result<Expr> {
        self.expect(&value, expected)?;
        if value.ty == *expected || value.ty == Ty::Never {
            return Ok(value);
        }
        let place = value.place.clone();
        let mut coerced = self.acquisition(value, ExprKind::Coerce);
        coerced.ty = expected.clone();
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
                loans: value.borrowing.roots().to_vec(),
                access,
                holder,
            },
            fields: vec![],
        };
        self.conflict(&place, access == Access::Exclusive, value.span)
    }
}
