use super::{FunctionChecker, capabilities::Supply};
use crate::ir::{
    Expr, Passing, Place, PlaceRoot, Ty,
    borrowing::Component,
    incoming::{Incoming, Step},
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

pub(super) struct Input {
    pub source: Incoming,
    pub ty: Ty,
    pub roots: Vec<LoanId>,
    pub positions: std::collections::BTreeSet<crate::ir::capabilities::Position>,
    pub passing: Passing,
    pub storage: Option<Place>,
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
        let span = value.span;
        let mut inputs = vec![];
        let mut pending = vec![(
            Incoming::new(parameter, vec![]),
            formal.clone(),
            value.ty.clone(),
            value.borrowing.clone(),
            passing,
            value.place.cloned(),
            Supply::real(),
            false,
            true,
        )];
        while let Some((
            base,
            ty,
            actual,
            borrowing,
            passing,
            storage,
            ancestor,
            ancestor_absent,
            ancestor_present,
        )) = pending.pop()
        {
            let actual_leaves = self
                .program
                .borrow_components(&actual)
                .into_iter()
                .collect::<std::collections::BTreeMap<_, _>>();
            for (path, leaf) in self.program.borrow_components(&ty) {
                let mut source = base.clone();
                source
                    .route
                    .extend(path.iter().cloned().map(Step::Component));
                let roots = borrowing.at(&path).to_vec();
                let positions = borrowing
                    .positions_at(&path)
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>();
                let absent = ancestor_absent || !borrowing.presence.may_contain(&path);
                let present = ancestor_present && borrowing.presence.contains_always(&path);
                let mut supply = if absent {
                    Supply::absent()
                } else {
                    Supply::alternatives(
                        positions
                            .iter()
                            .map(|position| &self.capabilities.value(position).supply),
                    )
                }
                .within(&ancestor);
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
                if let Ty::Reference {
                    access, referent, ..
                } = &leaf
                    && self.program.contains_borrow(referent)
                {
                    let place = Place {
                        root: PlaceRoot::Through {
                            loans: roots.clone(),
                            positions: borrowing.positions_at(&path).cloned().collect(),
                            access: if passing == Passing::Shared {
                                Access::Shared
                            } else {
                                *access
                            },
                            holder: None,
                        },
                        fields: vec![],
                    };
                    let Ty::Reference {
                        referent: actual_referent,
                        ..
                    } = &actual_leaves[&path]
                    else {
                        unreachable!("checked actual reference shape")
                    };
                    let contents = if roots.is_empty() {
                        crate::ir::borrowing::Borrowing::default()
                    } else {
                        self.contents(&place, actual_referent, span)
                    };
                    let nested_passing = if *access == Access::Shared || passing == Passing::Shared
                    {
                        Passing::Shared
                    } else {
                        passing
                    };
                    pending.push((
                        source.contents(&[]),
                        *referent.clone(),
                        *actual_referent.clone(),
                        contents,
                        nested_passing,
                        (!roots.is_empty()).then_some(place),
                        supply.clone(),
                        absent,
                        present,
                    ));
                }
                let storage = storage.as_ref().map(|storage| {
                    let mut storage = storage.clone();
                    storage.fields.extend_from_slice(&path);
                    storage
                });
                inputs.push(Input {
                    source,
                    ty: leaf,
                    roots,
                    positions,
                    passing,
                    storage,
                    supply,
                    inactive: absent,
                    derived,
                });
            }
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
            let (incoming, capability) = input.ty.borrow().expect("incoming descriptor");
            if !bounds.outlives(incoming, origin)
                || (access == Access::Exclusive
                    && (capability != Access::Exclusive || input.passing == Passing::Shared))
            {
                continue;
            }
            match &input.ty {
                Ty::ByteView(_) | Ty::TextView(_)
                    if matches!(output, Ty::ByteView(_) | Ty::TextView(_)) =>
                {
                    parents.include(input);
                    parents.roots.extend_from_slice(&input.roots);
                    parents.positions.extend(input.positions.iter().cloned());
                    for position in &input.positions {
                        parents
                            .places
                            .extend(self.capabilities.value(position).places.iter().cloned());
                    }
                }
                // Validation can lend text from arbitrary byte storage. Source
                // candidates follow headers, not a callee's validation/selection
                // body; byte and text views retain the same underlying owners.
                Ty::Reference { referent, .. } => {
                    let wanted = match output {
                        Ty::ByteView(_) | Ty::TextView(_) => &Ty::Bytes,
                        Ty::Reference { referent, .. } => referent.as_ref(),
                        _ => unreachable!("outgoing storage descriptor"),
                    };
                    for (path, exact) in self.lending_paths(referent, wanted, bounds) {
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
                        parents.roots.push(root);
                    }
                }
                _ => {}
            }
        }
        parents.roots.sort_unstable();
        parents.roots.dedup();
        parents
    }

    fn lending_paths(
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
            if self.inference.applications(&ty, wanted, true, bounds) {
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
            if self.inference.applications(&ty, wanted, true, bounds) {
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
