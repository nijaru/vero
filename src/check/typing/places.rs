//! Typed owned-storage recipes shared by liveness reads and writes.
use super::Elaborator;
use crate::{ast, ir::Ty};

impl Elaborator<'_> {
    pub(super) fn index_metadata_place(
        &self,
        base: &ast::Expr,
    ) -> Option<crate::check::flow::LocalPlace> {
        // Fat-reference dereference keeps the descriptor slot as its recipe.
        // Thin indirections instead select their referent address before effects.
        if matches!(self.resolved(self.facts.ty(base.span)), Ty::Slice(_))
            && let Some(local) = self.flow.local(base)
            && self.flow.is_target_parameter(local)
        {
            return Some(crate::check::flow::LocalPlace {
                local,
                fields: vec![],
            });
        }
        let preparation = match &base.kind {
            ast::ExprKind::Deref(inner)
                if matches!(self.resolved(self.facts.ty(base.span)), Ty::Slice(_)) =>
            {
                inner.as_ref()
            }
            _ => base,
        };
        if matches!(self.resolved(self.facts.ty(preparation.span)), Ty::Reference { referent, .. } if !matches!(referent.as_ref(), Ty::Slice(_)))
        {
            return None;
        }
        self.direct_local_place(preparation)
    }

    // One typed recipe for stored component identity, shared by data demand,
    // indexed metadata reads, and strong stores. No edge traverses a reference.
    pub(super) fn direct_local_place(
        &self,
        syntax: &ast::Expr,
    ) -> Option<crate::check::flow::LocalPlace> {
        use crate::ir::borrowing::Component;
        match &syntax.kind {
            ast::ExprKind::Name(_) => self
                .flow
                .local(syntax)
                .filter(|&local| !self.flow.is_target_parameter(local))
                .map(|local| crate::check::flow::LocalPlace {
                    local,
                    fields: vec![],
                }),
            ast::ExprKind::Field(base, _) | ast::ExprKind::Bracket { base, .. } => {
                let mut place = self.direct_local_place(base)?;
                let component = match &syntax.kind {
                    // Deferred lexical fields do not yet have a projection.
                    ast::ExprKind::Field(..) => match self.facts.fields.get(&syntax.span)? {
                        super::Field::Record(field) => Component::Field(*field),
                        _ => return None,
                    },
                    _ if self.facts.indices.contains(&syntax.span) => Component::Element,
                    _ => return None,
                };
                if matches!(
                    self.resolved(self.facts.ty(base.span)),
                    Ty::Reference { .. }
                ) {
                    return None;
                }
                place.fields.push(component);
                Some(place)
            }
            _ => None,
        }
    }
}
