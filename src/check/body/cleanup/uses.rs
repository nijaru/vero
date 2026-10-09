//! Implicit header calls at initialized owned cleanup positions.
//!
//! Runtime cleanup of builtins and plain descriptors needs no header call.
use super::{FunctionChecker, Owner};
use crate::{ir::Ty, source::Span};

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn cleanup_storage(
        &mut self,
        place: &crate::ir::Place,
        owner: &Owner,
        path: &[crate::ir::borrowing::Component],
        span: Span,
    ) -> crate::source::Result<()> {
        use crate::ir::PlaceRoot;
        let root = match owner {
            Owner::Local(id) => {
                assert!(
                    !self.locals[*id]
                        .parameter
                        .is_some_and(crate::ir::Passing::borrowed),
                    "cleanup cannot own caller storage"
                );
                PlaceRoot::Local(*id)
            }
            Owner::Temporary(source) => PlaceRoot::Temporary(*source),
        };
        assert_eq!(place.root, root, "cleanup owns this exact storage root");
        assert_eq!(place.fields, path, "cleanup owns this exact subtree");
        self.available(place, span)?;
        // The initialized owner's cleanup authority is independent of binding
        // writability. It does not change any descriptor's referent authority.
        self.conflict(place, true, span)
    }

    pub(in crate::check::body) fn cleanup_owner(
        &mut self,
        owner: &Owner,
        exit: Span,
    ) -> crate::source::Result<()> {
        use crate::ir::{Place, PlaceRoot, borrowing::Component};
        let (root, ty) = match owner {
            Owner::Local(id) => {
                let Some(state) = self.states.get(id) else {
                    unreachable!("registered local owner");
                };
                if !state.alive || state.moved {
                    return Ok(());
                }
                (PlaceRoot::Local(*id), self.locals[*id].ty.clone())
            }
            Owner::Temporary(span) => {
                let Some(value) = self.temporary_contents.get(span) else {
                    // An affine transfer disabled this source slot.
                    return Ok(());
                };
                (PlaceRoot::Temporary(*span), value.ty.clone())
            }
        };
        enum Visit {
            Enter(Vec<Component>, Ty),
            Leave(crate::ir::origins::Owner),
        }
        let ty = self.inference.ty(&ty);
        if !self.program.has_drop_hook(&ty) || !self.program.inhabited(&ty) {
            return Ok(());
        }
        // Destruction owns the entire storage subtree, including indirect
        // descendants. This proof covers every occurrence at a recursive edge.
        self.cleanup_storage(
            &Place {
                root: root.clone(),
                fields: vec![],
            },
            owner,
            &[],
            exit,
        )?;
        let mut pending = vec![Visit::Enter(vec![], ty)];
        let mut active = std::collections::BTreeSet::new();
        while let Some(visit) = pending.pop() {
            let (path, ty) = match visit {
                Visit::Enter(path, ty) => (path, ty),
                Visit::Leave(nominal) => {
                    active.remove(&nominal);
                    continue;
                }
            };
            if !self.program.has_drop_hook(&ty) || !self.program.inhabited(&ty) {
                continue;
            }
            if let Some(nominal) = crate::check::methods::owner(&ty) {
                if !active.insert(nominal) {
                    // Only borrow-free owned cycles are admitted. Their hooks
                    // have no lending or caller-slot effects; universal headers
                    // and whole-root storage entitlement cover repeated uses.
                    assert!(
                        !self.program.contains_borrow(&ty),
                        "finite borrowed cleanup schema"
                    );
                    continue;
                }
                pending.push(Visit::Leave(nominal));
            }
            let place = Place {
                root: root.clone(),
                fields: path.clone(),
            };
            if let Some(function) = self.program.destructor(&ty) {
                self.cleanup_hook(function, &ty, &place, owner, exit)?;
            }
            // Preserve declaration/index order on the finite schema. Native
            // cleanup executes all actual elements, not this proof traversal.
            let children = match &ty {
                Ty::Record(id, _) => (0..self.program.records[*id].fields.len())
                    .map(|field| (Component::Field(field), self.program.field_type(&ty, field)))
                    .collect::<Vec<_>>(),
                Ty::Enum(id, _) => (0..self.program.enums[*id].variants.len())
                    .filter_map(|variant| {
                        self.program
                            .variant_type(&ty, variant)
                            .map(|payload| (Component::Variant(variant), payload))
                    })
                    .collect(),
                Ty::Result(ok, error) => vec![
                    (Component::Variant(0), *ok.clone()),
                    (Component::Variant(1), *error.clone()),
                ],
                Ty::List(item) => vec![(Component::Element, *item.clone())],
                _ => vec![],
            };
            for (component, child) in children.into_iter().rev() {
                let mut nested = path.clone();
                nested.push(component);
                pending.push(Visit::Enter(nested, child));
            }
        }
        Ok(())
    }

    fn cleanup_hook(
        &mut self,
        function: usize,
        ty: &Ty,
        place: &crate::ir::Place,
        owner: &Owner,
        exit: Span,
    ) -> crate::source::Result<()> {
        use crate::ir::capabilities::CallSite;
        let header = crate::check::call_header::CallHeader::destructor(self.program, function, ty);
        let site = CallSite::Cleanup {
            exit,
            owner: owner.clone(),
            path: place.fields.clone(),
        };
        let borrowing = self.contents(place, ty, exit);
        let operand = super::super::inputs::Operand {
            ty,
            borrowing: &borrowing,
            place: Some(place),
            span: exit,
        };
        let base = self.active_arguments.len();
        self.prepare_argument(operand, header.signature.params[0].passing, &site)?;
        let result = self.function_effects(&header, &[operand], &site)?;
        self.active_arguments.truncate(base);
        assert!(
            result.is_empty(),
            "Drop returns Unit without borrowed output"
        );
        Ok(())
    }
}
