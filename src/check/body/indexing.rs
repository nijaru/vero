use super::FunctionChecker;
use crate::{
    ast,
    ir::{self, Expr, ExprKind, Place, PlaceRoot, Ty, borrowing::Component},
    source::{Result, Span},
};

pub(super) struct CapturedStorage {
    pub place: Place,
    pub span: Span,
    pub region: usize,
}

impl FunctionChecker<'_> {
    pub(super) fn index(
        &mut self,
        syntax_base: &ast::Expr,
        arguments: &ast::BracketArgs,
        span: Span,
        reading: bool,
    ) -> Result<Expr> {
        let [ast::BracketArg::Term(syntax_index)] = arguments.terms.as_slice() else {
            unreachable!("typed index argument")
        };
        // Dereferencing a fat reference, explicitly or through a target name,
        // selects a metadata slot without loading its current data loan yet.
        let mut base = match (&syntax_base.kind, self.typing.ty(syntax_base.span)) {
            (ast::ExprKind::Deref(inner), Ty::Slice(_)) => self.expr_access(inner, None, false)?,
            (ast::ExprKind::Name(_), Ty::Slice(_))
                if let Some(id) = self.flow.local(syntax_base)
                    && self.flow.is_target_parameter(id) =>
            {
                self.capabilities.forget_expression(syntax_base.span);
                self.live = self.flow.after[&syntax_base.span].clone();
                self.local_expression(id, syntax_base.span, false)?
            }
            _ => self.expr_access(syntax_base, None, false)?,
        };
        if !self.program.inhabited(&base.ty) {
            let scope = self.hypothetical();
            let mut index = self.expr(syntax_index, None)?;
            self.finish_hypothetical_operands(scope, std::iter::once(&mut index), span)?;
            return Ok(base);
        }
        // Resolve thin indirections now. The last fat descriptor is a storage
        // recipe: its current bits and borrowing must be loaded after effects.
        while matches!(&base.ty, Ty::Reference { referent, .. } if !matches!(referent.as_ref(), Ty::Slice(_)))
        {
            base = self.dereference(base, syntax_base.span, false)?;
        }
        let frozen_value = base.place.is_none();
        if frozen_value {
            base = self.own(base)?;
        }
        if let Some(Place {
            root: PlaceRoot::Through { positions, .. },
            ..
        }) = &mut base.place
        {
            let captured = ir::capabilities::Position::Address(span);
            self.capabilities
                .project(captured.clone(), &positions.iter().cloned().collect());
            *positions = vec![captured];
        }
        let held = self.active_values.len();
        // A temporary field has no independently replaceable source binding;
        // its prepared contents retain their loans just like a frozen value.
        if frozen_value
            || matches!(
                &base.place,
                Some(Place {
                    root: PlaceRoot::Temporary(_),
                    ..
                })
            )
        {
            self.active_values
                .extend(base.borrowing.positions().cloned());
        } else if let Some(Place {
            root: PlaceRoot::Through { positions, .. },
            ..
        }) = &base.place
        {
            self.active_values.extend(positions.iter().cloned());
        }
        let stable = self.index_storage.len();
        if let Some(place) = &base.place {
            for (offset, component) in place.fields.iter().enumerate() {
                if *component == Component::Element {
                    let mut container = place.clone();
                    container.fields.truncate(offset);
                    self.index_storage.push(CapturedStorage {
                        place: container,
                        span: syntax_base.span,
                        region: self.cleanup_regions.len() - 1,
                    });
                }
            }
        }
        let index = self.expr(syntax_index, Some(&Ty::Integer(ir::IntegerType::Int)))?;
        let index = self.own(index)?;
        self.index_storage.truncate(stable);
        self.active_values.truncate(held);
        if !self.program.inhabited(&index.ty) {
            return Ok(self.expression(
                Ty::Never,
                ExprKind::Index {
                    base: Box::new(base),
                    index: Box::new(index),
                },
                span,
            ));
        }
        if let Some(place) = &base.place {
            self.available(place, span)?;
            base.borrowing = self.contents(place, &base.ty, span);
        }
        if matches!(base.ty, Ty::Reference { .. }) {
            base = self.dereference(base, span, false)?;
        }
        let item = match &base.ty {
            Ty::List(item) | Ty::Slice(item) => *item.clone(),
            _ => unreachable!("typed sequence base"),
        };
        let mut place = base
            .place
            .clone()
            .unwrap_or_else(|| self.materialize_temporary(&mut base));
        self.available(&place, span)?;
        place.fields.push(Component::Element);
        if reading && self.program.copyable(&item) {
            self.conflict(&place, false, span)?;
        }
        let borrowing = self.contents(&place, &item, span);
        let mut value = self.expression(
            item,
            ExprKind::Index {
                base: Box::new(base),
                index: Box::new(index),
            },
            span,
        );
        value.place = Some(place);
        value.borrowing = borrowing;
        Ok(value)
    }
}
