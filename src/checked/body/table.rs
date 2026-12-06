//! Resolve table calls and columns before ownership analysis. No row member
//! lookup or eligibility checks are needed after specialization.

use super::*;

impl Body<'_, '_> {
    pub(super) fn table_new(
        &self,
        head_args: Option<Vec<Type>>,
        explicit: Option<&[Type]>,
        args: &[ast::Argument],
        expected: Option<&Type>,
        span: Span,
    ) -> Result<(Type, C)> {
        if !args.is_empty() || explicit.is_some() {
            return Err(invalid(
                span,
                "Table.new takes no arguments; write Table[T].new() to specify the row type",
            ));
        }
        let row = match head_args {
            Some(args) => {
                let [row] = args
                    .try_into()
                    .map_err(|_| invalid(span, "Table expects one row type"))?;
                Box::new(row)
            }
            None => match expected.map(|ty| self.normalize(ty)) {
                Some(Type::Table(TableKind::Owned, row)) => row,
                _ => {
                    return Err(invalid(
                        span,
                        "cannot infer Table row type; write Table[T].new()",
                    ));
                }
            },
        };
        let ty = Type::Table(TableKind::Owned, row);
        self.checker.check_view_storage(&ty, &self.env, span)?;
        Ok((
            ty,
            C::Call(CallTarget::Builtin(BuiltinOp::Table(TableOp::New)), vec![]),
        ))
    }

    pub(super) fn table_method(
        &mut self,
        base: &CheckedExpr,
        name: &str,
        explicit: Option<&[Type]>,
        args: &[ast::Argument],
        span: Span,
    ) -> Result<Option<(Type, C)>> {
        use TableKind::*;
        use TableOp::*;
        let Type::Table(kind, row) = self.normalize(&base.ty) else {
            return Ok(None);
        };
        // `Span` and `SplitAt` retain the same receiver dependency as their
        // sequence counterparts. An exclusive split refines it into two regions.
        let (op, ty, access, param) = match (kind, name) {
            (_, "len") => (Len, Type::Int, Acquisition::Read, None),
            (Owned, "span") => (Span, Type::Table(Shared, row), Acquisition::Read, None),
            (Owned, "span_mut") => (SpanMut, Type::Table(Exclusive, row), Acquisition::Mut, None),
            (Owned, "swap_remove") => (
                SwapRemove,
                *row,
                Acquisition::Mut,
                Some(("index", ParamIntent::Read, Type::Int)),
            ),
            (Owned, "push" | "try_push") => {
                let (op, ty) = if name == "push" {
                    (Push, Type::Void)
                } else {
                    let error = Type::Enum(self.program().builtins.allocation_error_enum, vec![]);
                    (
                        TryPush,
                        Type::result(Type::Void, Type::Tuple(vec![error, *row.clone()])),
                    )
                };
                (
                    op,
                    ty,
                    Acquisition::Mut,
                    Some(("row", ParamIntent::Take, *row)),
                )
            }
            (Shared | Exclusive, "split_at") => {
                let view = Type::Table(kind, row);
                let access = if kind == Shared {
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
            self.writable_expr(base)?;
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
        let wants_mut = exclusive || matches!(expected, Some(Type::MutSpan(_)));
        let writable = self.writable_expr(&base);
        let is_exclusive_view = *kind == TableKind::Exclusive;
        // A fresh exclusive descriptor already grants access to its backing.
        // A named immutable descriptor can still lend a shared column.
        let can_mutate = writable.is_ok() || (is_exclusive_view && base.place().is_none());
        let ty = if *kind != TableKind::Shared
            && (wants_mut
                || (is_exclusive_view && can_mutate && !matches!(expected, Some(Type::Span(_)))))
        {
            if !can_mutate {
                writable?;
            }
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

    pub(super) fn share_column(expr: &mut CheckedExpr) {
        let Type::MutSpan(elem) = &expr.ty else {
            return;
        };
        let projection = match &mut expr.kind {
            C::Place(place) => place.projections.last_mut(),
            C::Project(_, projection) => Some(projection),
            _ => None,
        };
        if let Some(Projection::Column(_, ty)) = projection {
            expr.ty = Type::Span(elem.clone());
            ty.clone_from(&expr.ty);
            if let C::Place(place) = &mut expr.kind {
                place.ty.clone_from(&expr.ty);
            }
        }
    }

    pub(super) fn exclusive_column(
        &mut self,
        source: &ast::Expr,
        expected: Option<&Type>,
        span: Span,
    ) -> Result<CheckedExpr> {
        let mut expr = self.expr_with_access(source, expected, true)?;
        if Self::column_acquisition(&expr) != Some(Acquisition::MutSpan) {
            return Err(invalid(
                span,
                "mut expression requires a writable table column",
            ));
        }
        expr.span = span;
        Ok(expr)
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
