//! Resolve table calls and columns before ownership analysis. No row member
//! lookup or eligibility checks are needed after specialization.

use super::*;

impl Body<'_, '_> {
    pub(super) fn table_method(
        &mut self,
        base: &CheckedExpr,
        name: &str,
        explicit: Option<&[Type]>,
        args: &[ast::Argument],
        span: Span,
        exclusive: bool,
    ) -> Result<Option<(Type, C)>> {
        use TableKind::*;
        use TableOp::*;
        let Type::Table(kind, row) = self.normalize(&base.ty) else {
            return Ok(None);
        };
        // `Span` and `SplitAt` retain the same receiver dependency as their
        // sequence counterparts. An exclusive split refines it into two regions.
        let (op, ty, access, param) = match (kind, name) {
            (Owned, "span") if !exclusive => {
                (Span, Type::Table(Shared, row), Acquisition::Read, None)
            }
            (Owned, "span") => (SpanMut, Type::Table(Exclusive, row), Acquisition::Mut, None),
            (Owned, "swap_remove") => (
                SwapRemove,
                *row,
                Acquisition::Mut,
                Some(("index", ParamIntent::Read, Type::Int)),
            ),
            (_, "split_at") => {
                if exclusive && kind == Shared {
                    return Err(invalid(
                        span,
                        "cannot split a shared table span exclusively",
                    ));
                }
                let view = Type::Table(if exclusive { Exclusive } else { Shared }, row);
                let access = if !exclusive {
                    Acquisition::Read
                } else {
                    Acquisition::Mut
                };
                (
                    SplitAt,
                    Type::Tuple(vec![view.clone(), view]),
                    access,
                    Some(("mid", ParamIntent::Read, Type::Int)),
                )
            }
            _ => return Ok(None),
        };
        if explicit.is_some() {
            return Err(invalid(
                span,
                "table methods take no explicit type arguments",
            ));
        }
        if access == Acquisition::Mut {
            self.reborrow_receiver(base)?;
        }
        let mut values = vec![CheckedArgument {
            parameter: 0,
            acquisition: access,
            value: base.clone(),
        }];
        match (param, args) {
            (None, []) => {}
            (Some((name, intent, ty)), [arg]) => {
                if arg.name.as_deref().is_some_and(|n| n != name) {
                    return Err(invalid(
                        arg.value.span,
                        format!("expected parameter label {name}"),
                    ));
                }
                values.push(self.argument(&arg.value, 1, intent, Some(&ty))?);
            }
            _ => return Err(invalid(span, "incorrect table method arity")),
        }
        Ok(Some((
            ty,
            C::Call(CallTarget::Builtin(BuiltinOp::Table(op)), values),
        )))
    }

    pub(super) fn table_column(
        &mut self,
        base: CheckedExpr,
        name: &str,
        span: Span,
        expected: Option<&Type>,
        exclusive: bool,
    ) -> Result<CheckedExpr> {
        let Type::Table(kind, row) = &base.ty else {
            unreachable!()
        };
        let (field, ty) = self.field(row, name, span)?;
        let expected = expected.map(|ty| self.normalize(ty));
        let ty = if exclusive && *kind != TableKind::Shared {
            self.reborrow_receiver(&base)?;
            Type::MutSpan(Box::new(ty))
        } else {
            Type::Span(Box::new(ty))
        };
        self.project(
            base,
            Projection::Column(field, ty.clone()),
            ty,
            span,
            expected.as_ref(),
        )
    }

    pub(super) fn column_acquisition(expr: &CheckedExpr) -> Option<Acquisition> {
        let projection = match &expr.kind {
            C::Place(place) => place.projections.last()?,
            C::Project(_, projection) => projection,
            _ => return None,
        };
        match projection {
            Projection::Column(_, Type::MutSpan(_)) => Some(Acquisition::MutSpan),
            Projection::Column(..) => Some(Acquisition::Span),
            _ => None,
        }
    }
}
