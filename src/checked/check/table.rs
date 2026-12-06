//! Resolution and check-once row eligibility for the built-in table family.

use super::*;

impl Checker<'_> {
    pub(super) fn table_declaration(name: &str) -> Option<Declaration> {
        Some(Declaration::Table(match name {
            "Table" => TableKind::Owned,
            "TableSpan" => TableKind::Shared,
            "MutTableSpan" => TableKind::Exclusive,
            _ => return None,
        }))
    }

    pub(super) fn table_type(
        &mut self,
        kind: TableKind,
        args: &[TypeArgument],
        env: &mut TypeEnv,
        span: Span,
    ) -> Result<Type> {
        let [row] = self
            .resolve_type_args(args, env, span)?
            .try_into()
            .map_err(|_| invalid(span, format!("{} expects one row type", kind.name())))?;
        if self.validate_bounds {
            self.check_table_row(&row, &env.generics, span)?;
        } else {
            // Row fields and custom Drop impls may be declared later.
            self.pending_tables
                .push((row.clone(), env.generics.clone(), span));
        }
        Ok(Type::Table(kind, Box::new(row)))
    }

    pub(in crate::checked) fn check_table_row(
        &self,
        row: &Type,
        generics: &GenericParams,
        span: Span,
    ) -> Result<()> {
        let row = row.normalize(&self.checked, generics);
        let Type::Struct(id, ref args) = row else {
            return Err(invalid(span, "Table row type must be a nominal struct"));
        };
        let s = &self.checked.structs[id.0];
        if s.is_view
            || s.fields.iter().any(|field| {
                field
                    .ty
                    .substitute(args)
                    .may_carry_view(&self.checked, generics)
            })
        {
            return Err(
                Diagnostic::invalid("V1006", "Table row cannot carry dependent views").at(span),
            );
        }
        if ownership::may_have_custom_drop(&self.checked, generics, &row) {
            return Err(invalid(span, "Table row cannot have custom Drop"));
        }
        Ok(())
    }
}
