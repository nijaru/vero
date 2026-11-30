//! Check each initialized custom hook's receiver and effects.
use super::FunctionChecker;
use crate::{
    ir::{Place, Ty, capabilities::CallSite},
    source::Result,
};

impl FunctionChecker<'_> {
    pub(super) fn destruction_hook(
        &mut self,
        function: usize,
        ty: &Ty,
        place: &Place,
        site: &CallSite,
    ) -> Result<()> {
        use crate::ir::{
            capabilities::Position,
            loans::{Access, Site},
            origins::{Origin, Site as OriginSite},
        };
        self.destruction_storage(place, site)?;
        // Sparse canonical storage must still give every conditional descriptor
        // a position. Completion preserves missing DATA instead of seeding it.
        self.complete_storage_projection(place, ty, site.span());
        // Identity names the exact captured storage, without reembedding the
        // receiver's observation ancestry in each nested destruction key.
        // Authorization still borrows the original place below; a canonical
        // address alone never grants cleanup authority.
        let storage = self
            .whole_storage_targets(place)
            .and_then(|targets| (targets.len() == 1).then(|| targets[0].clone()))
            .unwrap_or_else(|| place.clone());
        let borrowing = self.borrow_site(
            place,
            Access::Exclusive,
            Site::Destruction(site.clone(), storage.clone()),
            Position::Destruction(site.clone(), storage),
        );
        let origin = Origin::Inferred {
            function: self.function,
            site: OriginSite::Destruction(borrowing.roots()[0]),
            index: 0,
        };
        self.inference.witness_type(self.program, ty, origin);
        self.supply_origin(origin, borrowing.positions_at(&[]).cloned());
        let receiver = Ty::Reference {
            origin,
            access: Access::Exclusive,
            referent: Box::new(ty.clone()),
        };
        let header =
            crate::check::call_header::CallHeader::destructor(self.program, function, ty, origin);
        let operand = crate::check::body::inputs::Operand {
            ty: &receiver,
            borrowing: &borrowing,
            temporary: None,
            place: None,
            span: site.span(),
        };
        let base = self.active_arguments.len();
        self.prepare_operand(operand, crate::ir::Passing::Take, site)?;
        // Invocation owns this receiver now. As for an ordinary source call,
        // its prepared copy is not another live argument during effects;
        // enclosing preparations remain held below this boundary.
        self.active_arguments.truncate(base);
        let result = self.function_effects(&header, &[operand], site, None)?;
        assert!(
            result.is_empty(),
            "Drop returns void without borrowed output"
        );
        Ok(())
    }
}
