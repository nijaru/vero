#[cfg(test)]
mod tests;

use super::{FunctionChecker, capabilities::Supply};
use crate::ir::{
    Expr, Passing, Place, PlaceRoot, Ty,
    borrowing::Component,
    incoming::{Incoming, InputDescriptor},
    loans::{Access, LoanId, Site, Target},
    origins::{Bounds, Owner},
};
use crate::source::Span;

#[derive(Clone, Copy)]
pub(super) struct Operand<'a> {
    pub ty: &'a Ty,
    pub borrowing: &'a crate::ir::borrowing::Borrowing,
    pub place: Option<&'a Place>,
    pub span: Span,
}

impl<'a> From<&'a Expr> for Operand<'a> {
    fn from(value: &'a Expr) -> Self {
        Self {
            ty: &value.ty,
            borrowing: &value.borrowing,
            place: value.place.as_ref(),
            span: value.span,
        }
    }
}

#[derive(Default)]
pub(super) struct Candidates {
    pub roots: Vec<LoanId>,
    pub positions: std::collections::BTreeSet<crate::ir::capabilities::Position>,
    pub places: std::collections::BTreeSet<Place>,
    // None means no eligible formal occurrence, not absent actual DATA.
    pub supply: Option<Supply>,
    derivation: Option<crate::check::authority::proof::Proof>,
}

impl Candidates {
    fn include(&mut self, input: &Input) {
        let supply = &input.supply;
        self.derivation = Some(self.derivation.as_ref().map_or_else(
            || input.derived.clone(),
            |previous| previous.and(&input.derived),
        ));
        self.supply = Some(match &self.supply {
            None => supply.clone(),
            Some(previous) => Supply::alternatives([previous, supply]),
        });
    }

    pub fn derived(&self) -> crate::check::authority::proof::Proof {
        self.derivation
            .clone()
            .unwrap_or_else(crate::check::authority::proof::Proof::yes)
    }

    pub fn when_present(&self) -> crate::check::authority::proof::Proof {
        self.supply
            .as_ref()
            .map_or_else(crate::check::authority::proof::Proof::yes, |supply| {
                supply.when_present().clone()
            })
    }

    pub fn data(&self, shared_static: bool) -> Supply {
        self.supply.clone().unwrap_or_else(|| {
            if shared_static {
                Supply::real()
            } else {
                Supply::lifetime()
            }
        })
    }
}

enum ParentTarget<'a> {
    Descriptor,
    Referent { ty: &'a Ty, wanted: &'a Ty },
}

enum ParentRoute {
    Descriptor,
    Referent { path: Vec<Component>, exact: bool },
}

pub(super) struct InputStorage {
    pub destination: Place,
    pub component: Vec<Component>,
}

impl InputStorage {
    pub fn descriptor(&self) -> Place {
        let mut place = self.destination.clone();
        place.fields.extend_from_slice(&self.component);
        place
    }
}

pub(super) struct Input {
    pub source: Incoming,
    pub ty: Ty,
    // Interpretation of the captured occurrence, separate from formal suppliers.
    pub actual: Ty,
    pub family_graph: Option<crate::ir::borrowing::Borrowing>,
    pub roots: Vec<LoanId>,
    pub positions: std::collections::BTreeSet<crate::ir::capabilities::Position>,
    pub passing: Passing,
    pub writable: bool,
    pub storage: Option<InputStorage>,
    pub supply: Supply,
    pub inactive: bool,
    pub derived: crate::check::authority::proof::Proof,
}

impl FunctionChecker<'_> {
    pub(super) fn input_descriptors(
        &mut self,
        parameter: usize,
        passing: Passing,
        formal: &Ty,
        value: Operand<'_>,
    ) -> Vec<Input> {
        self.descriptor_inputs(value, self.program.input_schema(parameter, passing, formal))
    }

    pub(super) fn preparation_descriptors(
        &mut self,
        passing: Passing,
        ty: &Ty,
        value: Operand<'_>,
    ) -> Vec<Input> {
        self.descriptor_inputs(value, self.program.preparation_schema(passing, ty))
    }

    pub(super) fn result_descriptors(&mut self, value: Operand<'_>) -> Option<Vec<Input>> {
        let schema = self.program.result_schema(value.ty)?;
        Some(self.descriptor_inputs(value, schema))
    }

    fn descriptor_inputs(
        &mut self,
        value: Operand<'_>,
        schema: Vec<InputDescriptor>,
    ) -> Vec<Input> {
        struct Contents {
            actual: Ty,
            borrowing: crate::ir::borrowing::Borrowing,
            storage: Option<Place>,
            ancestor: Supply,
            absent: bool,
            present: bool,
        }
        let root = Contents {
            actual: value.ty.clone(),
            borrowing: value.borrowing.clone(),
            storage: value.place.cloned(),
            ancestor: Supply::real(),
            absent: false,
            present: true,
        };
        let mut inputs = vec![];
        let mut referents: Vec<Option<Contents>> = vec![];
        for InputDescriptor {
            source,
            ty: leaf,
            component: path,
            parent,
            contents,
            passing,
            writable,
        } in schema
        {
            let state = parent.map_or(&root, |index| {
                referents[index]
                    .as_ref()
                    .expect("checked referent contents")
            });
            let borrowing = &state.borrowing;
            let actual = self
                .inference
                .ty(&self.program.component_type(&state.actual, &path));
            if matches!(leaf, Ty::Parameter(_)) {
                let mut graph = borrowing.subtree(&path);
                if passing == Passing::Shared {
                    graph = self.readonly_graph(&graph, value.span, &source);
                }
                let roots = graph.loans().collect();
                let positions = graph.positions().cloned().collect();
                let storage = state.storage.as_ref().map(|destination| InputStorage {
                    destination: destination.clone(),
                    component: path.clone(),
                });
                let inactive = state.absent || !borrowing.presence.may_contain(&path);
                let supply = if inactive {
                    Supply::absent()
                } else {
                    state.ancestor.clone()
                };
                referents.push(None);
                inputs.push(Input {
                    source,
                    ty: leaf,
                    actual,
                    roots,
                    positions,
                    passing,
                    writable,
                    storage,
                    family_graph: Some(graph),
                    supply,
                    inactive,
                    derived: crate::check::authority::proof::Proof::no(),
                });
                continue;
            }
            let roots = borrowing.at(&path).to_vec();
            let positions = borrowing
                .positions_at(&path)
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            let absent = state.absent || !borrowing.presence.may_contain(&path);
            let present = state.present && borrowing.presence.contains_always(&path);
            let mut supply = if absent {
                Supply::absent()
            } else {
                Supply::alternatives(
                    positions
                        .iter()
                        .map(|position| &self.capabilities.value(position).supply),
                )
            }
            .within(&state.ancestor);
            if !present {
                supply = supply.without_universal();
            }
            use crate::check::authority::proof::Proof;
            let derived = if absent {
                Proof::yes()
            } else if positions.is_empty() {
                Proof::no()
            } else {
                positions.iter().fold(Proof::yes(), |proof, position| {
                    proof.and(&self.capabilities.value(position).derived)
                })
            }
            .and(supply.when_present());
            let referent = if contents {
                let place = Place {
                    root: PlaceRoot::Through {
                        storage: vec![],
                        loans: roots.clone(),
                        positions: positions.iter().cloned().collect(),
                        access: if passing == Passing::Shared {
                            Access::Shared
                        } else {
                            leaf.borrow().expect("input descriptor").1
                        },
                        holder: None,
                    },
                    fields: vec![],
                };
                let Ty::Reference {
                    referent: actual, ..
                } = self.program.component_type(&state.actual, &path)
                else {
                    unreachable!("checked actual reference shape")
                };
                let borrowing = if roots.is_empty() {
                    crate::ir::borrowing::Borrowing::default()
                } else {
                    self.contents(&place, &actual, value.span)
                };
                Some(Contents {
                    actual: *actual,
                    borrowing,
                    storage: (!roots.is_empty()).then_some(place),
                    ancestor: supply.clone(),
                    absent,
                    present,
                })
            } else {
                None
            };
            let storage = state.storage.as_ref().map(|destination| InputStorage {
                destination: destination.clone(),
                component: path,
            });
            referents.push(referent);
            inputs.push(Input {
                source,
                ty: leaf,
                actual,
                family_graph: None,
                roots,
                positions,
                passing,
                writable,
                storage,
                supply,
                inactive: absent,
                derived,
            });
        }
        inputs
    }

    pub(super) fn candidate_parents(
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
            for route in self.parent_routes(&input.ty, input.passing, output, bounds) {
                match route {
                    ParentRoute::Descriptor => {
                        parents.include(input);
                        parents.roots.extend_from_slice(&input.roots);
                        parents.positions.extend(input.positions.iter().cloned());
                        for position in &input.positions {
                            parents
                                .places
                                .extend(self.capabilities.value(position).places.iter().cloned());
                        }
                    }
                    ParentRoute::Referent { path, exact } => {
                        // The caller must retain missing supplier obligations;
                        // no loan or address is fabricated for an absent input.
                        if referent_destination == Some(&input.source) {
                            continue;
                        }
                        parents.include(input);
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
                        parents.positions.extend(input.positions.iter().cloned());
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
                        // An interface may return a child through continuing
                        // exclusive descriptor storage only for that storage's
                        // region. A longer result excludes this lending route;
                        // displacement via whole-owner exchange stays possible.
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
                            self.loans.retain_storage(root, [guard]);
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
    pub(super) fn requires_shared_data(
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

    fn parent_routes(
        &mut self,
        input: &Ty,
        passing: Passing,
        output: &Ty,
        bounds: &Bounds,
    ) -> Vec<ParentRoute> {
        match Self::parent_target(input, passing, output, bounds) {
            Some(ParentTarget::Descriptor) => vec![ParentRoute::Descriptor],
            Some(ParentTarget::Referent { ty, wanted }) => self
                .lending_paths(ty, wanted, bounds)
                .into_iter()
                .map(|(path, exact)| ParentRoute::Referent { path, exact })
                .collect(),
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

    pub(super) fn lending_paths(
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
                .potential_applications(&ty, wanted, true, bounds)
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
                .potential_applications(&ty, wanted, true, bounds)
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
