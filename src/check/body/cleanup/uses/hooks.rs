//! Complete checked hooks in one feasible metadata-address world.
use super::FunctionChecker;
use crate::{
    ir::{Place, PlaceRoot, Ty, borrowing::Component, capabilities::CallSite},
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
        if self.destruction_metadata_hook(function, ty, place, site)? {
            return Ok(());
        }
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

    fn destruction_metadata_hook(
        &mut self,
        function: usize,
        ty: &Ty,
        place: &Place,
        site: &CallSite,
    ) -> Result<bool> {
        use crate::ir::loans::Access;
        if !matches!(
            place.root,
            PlaceRoot::Local(_) | PlaceRoot::Temporary(_) | PlaceRoot::Member(_)
        ) {
            return Ok(false);
        }
        let contents = self.contents(place, ty, site.span());
        let Ty::Reference { referent, .. } = &self.program.signatures[function].params[0].ty else {
            unreachable!("checked Drop receiver");
        };
        // Only declaration-visible reference routes can drive this hook's
        // writes. Opaque fields stay whole; their own cleanup is checked later.
        for (path, leaf) in self.program.borrow_leaves(referent) {
            if !matches!(
                leaf,
                crate::ir::borrowing::Leaf::Descriptor(Ty::Reference {
                    access: Access::Exclusive,
                    ..
                })
            ) {
                continue;
            }
            let Ty::Reference {
                access: Access::Exclusive,
                referent,
                ..
            } = self.program.component_type(ty, &path)
            else {
                continue;
            };
            if path
                .iter()
                .any(|part| matches!(part, Component::Element | Component::Variant(_)))
                || !self.program.contains_borrow(&referent)
            {
                continue;
            }
            let positions = contents.positions_at(&path).cloned().collect::<Vec<_>>();
            let [position] = positions.as_slice() else {
                continue;
            };
            if position.is_repeated() {
                continue;
            }
            // This reference is mandatory in the hook's concrete receiver.
            // Its verified absence means no such member/payload exists, not
            // that an owning local with an empty payload was moved.
            if self.capabilities.value(position).supply.is_absent() {
                return Ok(true);
            }
            let pointer = Place {
                root: PlaceRoot::Through {
                    storage: vec![],
                    loans: contents.at(&path).to_vec(),
                    positions: positions.clone(),
                    access: Access::Exclusive,
                    holder: None,
                },
                fields: vec![],
            };
            if let Some(choices) = self.address_choices(&pointer) {
                // One owner or bound member supplies this descriptor, not an
                // entire residual inventory. Its metadata target and every hook
                // write share one address world; unselected pools keep their old
                // contents. This does not identify a source-level Element.
                let before = self.snapshot();
                self.selected_address_effects(choices, site.span(), |checker, selected| {
                    let target = selected
                        .selected_target()
                        .expect("selected destruction metadata");
                    checker.capabilities.narrow_address(position, &target);
                    checker.destruction_hook(function, ty, place, site)?;
                    Ok(crate::ir::borrowing::Borrowing::default())
                })?;
                let selected = self.snapshot();
                self.restore(before.clone());
                if self.capabilities.restrict_absent(position) {
                    // No receiver with this mandatory reference exists here.
                    // Keep the zero-member world unchanged; it may still own
                    // scalar leases which must be destroyed later.
                    let absent = self.snapshot();
                    self.join(&before, &[selected, absent], site.span(), &[], None);
                } else {
                    self.restore(selected);
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
}
