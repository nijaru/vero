use super::{Candidates, FunctionChecker, Input, SupplierKind};
use crate::ir::{
    Passing, Place, PlaceRoot, Ty,
    borrowing::Component,
    incoming::Incoming,
    loans::{Access, Site, Target},
    origins::{Bounds, Origin, Owner},
};

enum ParentTarget<'a> {
    Descriptor,
    Referent { ty: &'a Ty, wanted: &'a Ty },
}

enum ParentRoute {
    Descriptor,
    Referent { path: Vec<Component>, exact: bool },
}

impl FunctionChecker<'_> {
    pub(in crate::check::body) fn candidate_parents(
        &mut self,
        inputs: &[Input],
        bounds: &Bounds,
        output: &Ty,
        site: &crate::ir::capabilities::CallSite,
        destination: usize,
        referent_destination: Option<&Incoming>,
    ) -> Candidates {
        let (origin, access) = output.borrow().expect("outgoing descriptor");
        let mut parents = Candidates::default();
        for input in inputs {
            let Some((_, capability)) = input.ty.borrow() else {
                continue;
            };
            if access == Access::Exclusive
                && input
                    .positions
                    .iter()
                    .any(|position| self.capabilities.is_readonly(position))
            {
                continue;
            }
            if referent_destination == Some(&input.source) {
                continue;
            }
            for route in self.parent_routes(&input.ty, input.passing, output, bounds) {
                match route {
                    ParentRoute::Descriptor => {
                        parents.include(input, SupplierKind::Transported, &self.capabilities);
                        parents.roots.extend_from_slice(&input.roots);
                        for position in &input.positions {
                            parents
                                .places
                                .extend(self.capabilities.value(position).places.iter().cloned());
                        }
                    }
                    ParentRoute::Referent { path, exact } => {
                        // The caller must retain missing supplier obligations;
                        // no loan or address is fabricated for an absent input.
                        if access == Access::Exclusive
                            && capability == Access::Exclusive
                            && Self::slot_origin(input, inputs)
                                .is_some_and(|slot| !bounds.outlives(slot, origin))
                            && !self.may_displace(input, inputs, bounds)
                        {
                            continue;
                        }
                        parents.include(input, SupplierKind::Fresh, &self.capabilities);
                        if !exact {
                            parents.address = crate::check::body::capabilities::Address::Enclosing;
                        }
                        if input.roots.is_empty() {
                            continue;
                        }
                        let place = Place {
                            root: PlaceRoot::Through {
                                storage: vec![],
                                loans: input.roots.clone(),
                                positions: input.positions.iter().cloned().collect(),
                                access,
                                holder: None,
                            },
                            fields: path.clone(),
                        };
                        // A callee cannot borrow a parameter's own referent
                        // into that referent. Only this SAME formal capability
                        // supplies that guarantee; caller-side owner overlap
                        // across distinct arguments must still diagnose.
                        parents.places.extend(self.physical(&place));
                        let root = self.loans.issue(
                            Site::Lend(site.clone(), destination, input.source.clone(), path),
                            access,
                            Some(if exact {
                                Target::Storage(place)
                            } else {
                                Target::Enclosing(place)
                            }),
                            input.roots.iter().copied(),
                        );
                        // Slot-limited lending retains storage. Longer lending
                        // requires possible displacement, so its independent
                        // owned descriptor need not retain the old slot.
                        if capability == Access::Exclusive
                            && let Some((container, _)) = input.source.storage()
                            && let Some(outer) = inputs
                                .iter()
                                .find(|candidate| candidate.source == container)
                            && let Some((slot_origin, _)) = outer.ty.borrow()
                            && bounds.outlives(slot_origin, origin)
                            && let Some(storage) = &input.storage
                            && let Some(guard) =
                                self.descriptor_storage(&storage.descriptor(), site.span())
                        {
                            self.loans.retain_storage(root, [guard.loan]);
                            parents.validity.merge(&guard.validity);
                        }
                        parents.roots.push(root);
                    }
                }
            }
        }
        parents.roots.sort_unstable();
        parents.roots.dedup();
        parents
    }

    // The same declaration-only eligibility query drives call suppliers and
    // rooted Shared producer obligations. No caller DATA or private body route
    // may decide whether this header promises a minimum.
    pub(in crate::check::body) fn requires_shared_data(
        &mut self,
        port: &crate::ir::capabilities::Port,
        output: &Ty,
    ) -> bool {
        if !port.finite() || output.borrow().map(|(_, access)| access) != Some(Access::Shared) {
            return false;
        }
        let signature = &self.program.signatures[self.function];
        let excluded = match port {
            crate::ir::capabilities::Port::Slot(source) => {
                source.storage().map(|(source, _)| source)
            }
            _ => None,
        };
        let mut pending = signature
            .params
            .iter()
            .enumerate()
            .map(|(parameter, declaration)| {
                let remaining = excluded
                    .as_ref()
                    .filter(|source| source.parameter == parameter)
                    .map(|source| source.route.clone());
                (declaration.ty.clone(), remaining)
            })
            .collect::<Vec<_>>();
        let mut visited = std::collections::BTreeSet::new();
        // This is an existential type query, not an occurrence inventory.
        // Stop at a match and share equivalent subgraphs. The one excluded
        // containing descriptor keeps its remaining route in the memo key.
        while let Some((ty, remaining)) = pending.pop() {
            if !visited.insert((ty.clone(), remaining.clone())) {
                continue;
            }
            if remaining.as_ref().is_none_or(|route| !route.is_empty()) && ty.borrow().is_some() {
                let eligible =
                    match Self::parent_target(&ty, Passing::Shared, output, &signature.bounds) {
                        Some(ParentTarget::Descriptor) => true,
                        Some(ParentTarget::Referent { ty, wanted }) => {
                            self.lends_type(ty, wanted, &signature.bounds)
                        }
                        None => false,
                    };
                if eligible {
                    return true;
                }
            }
            let suffix = |step| {
                remaining
                    .as_ref()
                    .and_then(|route| route.strip_prefix(&[step]).map(<[_]>::to_vec))
            };
            if let Ty::Reference { referent, .. } = ty {
                pending.push((*referent, suffix(crate::ir::incoming::Step::Dereference)));
            } else if self.program.contains_borrow(&ty) {
                for (component, child) in self.program.destruction(&ty).contents.components() {
                    pending.push((
                        child,
                        suffix(crate::ir::incoming::Step::Component(component)),
                    ));
                }
            }
        }
        false
    }

    fn slot_origin(input: &Input, inputs: &[Input]) -> Option<Origin> {
        let (container, _) = input.source.storage()?;
        inputs
            .iter()
            .find(|candidate| candidate.source == container)?
            .ty
            .borrow()
            .map(|(origin, _)| origin)
    }

    fn may_displace(&mut self, input: &Input, inputs: &[Input], bounds: &Bounds) -> bool {
        // Unknown families may hide replacement suppliers. An explicit optional
        // slot, however, only opens the inventory if THAT candidate can supply
        // the required type/origin; an unrelated shorter slot is not a spare.
        if inputs
            .iter()
            .any(|candidate| matches!(candidate.ty, Ty::Parameter(_)))
        {
            return true;
        }
        let (origin, _) = input.ty.borrow().expect("displaced descriptor");
        inputs.iter().any(|candidate| {
            if self
                .parent_routes(&candidate.ty, candidate.passing, &input.ty, bounds)
                .is_empty()
            {
                return false;
            }
            let extractable = candidate.writable
                && candidate.source.route.iter().any(|step| {
                    matches!(
                        step,
                        crate::ir::incoming::Step::Component(
                            Component::Variant(_) | Component::Element
                        )
                    )
                });
            candidate.source.storage().is_none()
                || extractable
                || Self::slot_origin(candidate, inputs)
                    .is_some_and(|slot| bounds.outlives(slot, origin))
        })
    }

    fn parent_routes(
        &mut self,
        input: &Ty,
        passing: Passing,
        output: &Ty,
        bounds: &Bounds,
    ) -> Vec<ParentRoute> {
        match Self::parent_target(input, passing, output, bounds) {
            Some(ParentTarget::Descriptor) => vec![ParentRoute::Descriptor],
            Some(ParentTarget::Referent { ty, wanted }) => {
                let mut routes = vec![];
                // Copying Shared or transporting a whole Ex descriptor does
                // not freshly borrow its referent through the current slot.
                if input.borrow().map(|(_, access)| access)
                    == output.borrow().map(|(_, access)| access)
                    && matches!(output, Ty::Reference { .. })
                    && self
                        .inference
                        .potential_applications(self.program, ty, wanted, true, bounds)
                {
                    routes.push(ParentRoute::Descriptor);
                }
                routes.extend(
                    self.lending_paths(ty, wanted, bounds)
                        .into_iter()
                        .map(|(path, exact)| ParentRoute::Referent { path, exact }),
                );
                routes
            }
            None => vec![],
        }
    }

    fn parent_target<'a>(
        input: &'a Ty,
        passing: Passing,
        output: &'a Ty,
        bounds: &Bounds,
    ) -> Option<ParentTarget<'a>> {
        let (origin, access) = output.borrow().expect("outgoing descriptor");
        let (incoming, capability) = input.borrow()?;
        if !bounds.outlives(incoming, origin)
            || (access == Access::Exclusive
                && (capability != Access::Exclusive || passing == Passing::Shared))
        {
            return None;
        }
        match input {
            Ty::ByteView(_) | Ty::TextView(_)
                if matches!(output, Ty::ByteView(_) | Ty::TextView(_)) =>
            {
                Some(ParentTarget::Descriptor)
            }
            // Validation can lend text from arbitrary byte storage. Eligibility
            // follows headers, not a private validation/selection body.
            Ty::Reference { referent, .. } => {
                let wanted = match output {
                    Ty::ByteView(_) | Ty::TextView(_) => &Ty::Bytes,
                    Ty::Reference { referent, .. } => referent.as_ref(),
                    _ => unreachable!("outgoing storage descriptor"),
                };
                Some(ParentTarget::Referent {
                    ty: referent,
                    wanted,
                })
            }
            _ => None,
        }
    }

    pub(in crate::check::body) fn lending_paths(
        &mut self,
        ty: &Ty,
        wanted: &Ty,
        bounds: &Bounds,
    ) -> Vec<(Vec<Component>, bool)> {
        // With no stored descriptors on either side, retaining the enclosing
        // owner is sufficient and preserves sharing in nominal schema DAGs.
        // Borrow-containing addresses require exact paths for content queries.
        let mut matching = vec![];
        let mut pending = vec![(vec![], ty.clone())];
        while let Some((path, ty)) = pending.pop() {
            if !self.program.contains_borrow(&ty) {
                if !self.program.contains_borrow(wanted) && self.lends_type(&ty, wanted, bounds) {
                    // Equal types do not identify an address either: recursive
                    // owned storage may lend a descendant of this same type.
                    matching.push((path, false));
                }
                continue;
            }
            if self
                .inference
                .potential_applications(self.program, &ty, wanted, true, bounds)
            {
                matching.push((path.clone(), true));
            }
            match ty {
                Ty::Record(id, args) => {
                    let ty = Ty::Record(id, args);
                    for field in 0..self.program.records[id].fields.len() {
                        let mut path = path.clone();
                        path.push(Component::Field(field));
                        pending.push((path, self.program.field_type(&ty, field)));
                    }
                }
                Ty::Enum(id, args) => {
                    let ty = Ty::Enum(id, args);
                    for variant in 0..self.program.enums[id].variants.len() {
                        if let Some(payload) = self.program.variant_type(&ty, variant) {
                            let mut path = path.clone();
                            path.push(Component::Variant(variant));
                            pending.push((path, payload));
                        }
                    }
                }
                Ty::Result(ok, error) => {
                    for (variant, ty) in [*ok, *error].into_iter().enumerate() {
                        let mut path = path.clone();
                        path.push(Component::Variant(variant));
                        pending.push((path, ty));
                    }
                }
                Ty::List(item) => {
                    let mut path = path;
                    path.push(Component::Element);
                    pending.push((path, *item));
                }
                // A stored reference is a value, not an inline referent. Its
                // separately enumerated capability supplies further lending.
                _ => {}
            }
        }
        matching
    }

    fn lends_type(&mut self, ty: &Ty, wanted: &Ty, bounds: &Bounds) -> bool {
        let mut pending = vec![ty.clone()];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(ty) = pending.pop() {
            if self
                .inference
                .potential_applications(self.program, &ty, wanted, true, bounds)
            {
                return true;
            }
            match ty {
                Ty::Record(id, args) if seen.insert((Owner::Record(id), args.clone())) => {
                    let ty = Ty::Record(id, args);
                    pending.extend(
                        (0..self.program.records[id].fields.len())
                            .map(|field| self.program.field_type(&ty, field)),
                    );
                }
                Ty::Enum(id, args) if seen.insert((Owner::Enum(id), args.clone())) => {
                    let ty = Ty::Enum(id, args);
                    pending.extend(
                        (0..self.program.enums[id].variants.len())
                            .filter_map(|variant| self.program.variant_type(&ty, variant)),
                    );
                }
                Ty::List(item) => pending.push(*item),
                Ty::Result(ok, error) => {
                    pending.push(*ok);
                    pending.push(*error);
                }
                _ => {}
            }
        }
        false
    }
}
