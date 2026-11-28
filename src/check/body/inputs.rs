mod lending;
pub(super) use lending::LendingTarget;

#[cfg(test)]
mod tests;

use super::{FunctionChecker, capabilities::Supply};
use crate::ir::{
    Expr, Passing, Place, PlaceRoot, Ty,
    borrowing::Component,
    incoming::{Incoming, InputDescriptor},
    loans::{Access, LoanId},
};
use crate::source::Span;

#[derive(Clone, Copy)]
pub(super) struct Operand<'a> {
    pub ty: &'a Ty,
    pub borrowing: &'a crate::ir::borrowing::Borrowing,
    pub place: Option<&'a Place>,
    pub temporary: Option<Span>,
    pub span: Span,
}

impl<'a> From<&'a Expr> for Operand<'a> {
    fn from(value: &'a Expr) -> Self {
        Self {
            ty: &value.ty,
            borrowing: &value.borrowing,
            place: value.place.as_ref(),
            temporary: value.temporary,
            span: value.span,
        }
    }
}

enum SupplierKind {
    Transported,
    Fresh,
}

#[derive(Default)]
pub(super) struct Candidates {
    pub roots: Vec<LoanId>,
    pub validity: crate::check::validity::Validity,
    pub address: super::capabilities::Address,
    pub positions: std::collections::BTreeSet<crate::ir::capabilities::Position>,
    pub places: std::collections::BTreeSet<Place>,
    pub opaque: super::capabilities::Opaque,
    // None means no eligible formal occurrence, not absent actual DATA.
    pub supply: Option<Supply>,
    derivation: Option<crate::check::authority::proof::Proof>,
    fresh: std::collections::BTreeSet<crate::ir::capabilities::Position>,
}

impl Candidates {
    fn include(&mut self, input: &Input, kind: SupplierKind, frame: &super::capabilities::Frame) {
        if input.positions.is_empty() && !input.inactive {
            self.opaque = super::capabilities::Opaque::Unknown;
        }
        for position in &input.positions {
            self.opaque.merge(&frame.value(position).opaque);
            if !frame.value(position).supply.is_absent() {
                self.address.merge(frame.value(position).address);
            }
        }
        if !input.inactive {
            self.validity.merge(&frame.validity(&input.positions));
        }
        self.positions.extend(input.positions.iter().cloned());
        if matches!(kind, SupplierKind::Fresh) {
            self.fresh.extend(input.positions.iter().cloned());
        }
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

    pub fn provenance(
        &self,
        families_cannot_supply: bool,
        constant: bool,
        qualification: crate::check::authority::proof::Proof,
    ) -> super::capabilities::Opaque {
        use super::capabilities::Opaque;
        if self.opaque != Opaque::None
            || !self.places.is_empty()
            || self.supply.as_ref().is_some_and(|supply| supply.possible)
        {
            return self.opaque.clone();
        }
        if constant {
            Opaque::None
        } else if families_cannot_supply {
            // Absent graphs, or a closed interface that cannot expose their
            // contents, provide no hidden source of this known descriptor.
            // That is not absence or DATA: any newly present value must still
            // satisfy the checked boundary with its real validity and loans.
            Opaque::external(qualification)
        } else {
            Opaque::Unknown
        }
    }

    pub fn preserved(&self) -> std::collections::BTreeSet<crate::ir::capabilities::Position> {
        self.positions.difference(&self.fresh).cloned().collect()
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

    pub fn established(&self) -> crate::check::authority::proof::Proof {
        self.supply
            .as_ref()
            .map_or_else(crate::check::authority::proof::Proof::yes, |supply| {
                supply.established_when_present().clone()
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
    // An absent enclosing reference has no destination. In contrast, an absent
    // payload inside a reachable slot can still be populated by this call.
    pub address_absent: bool,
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
            let address_absent = state.absent;
            let borrowing = &state.borrowing;
            let actual = self
                .inference
                .ty(&self.program.component_type(&state.actual, &path));
            if matches!(leaf, Ty::Parameter(_)) {
                let inactive = state.absent || !borrowing.may_contain(&path);
                let mut graph = borrowing.subtree(&path);
                if inactive {
                    graph.vacate(&[], borrowing.vacancy(&path).cloned().unwrap_or_default());
                }
                if passing == Passing::Shared {
                    graph = self.readonly_graph(&graph, value.span, &source);
                }
                let roots = graph.loans().collect();
                let positions = graph.positions().cloned().collect();
                let storage = state.storage.as_ref().map(|destination| InputStorage {
                    destination: destination.clone(),
                    component: path.clone(),
                });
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
                    address_absent,
                    derived: crate::check::authority::proof::Proof::no(),
                });
                continue;
            }
            let absent = state.absent || !borrowing.may_contain(&path);
            // Presence belongs to this captured address world. A cached view
            // can retain other candidates' DATA, but an absent occurrence is
            // not a supplier here and must not import their positions or loans.
            let roots = if absent {
                vec![]
            } else {
                borrowing.at(&path).to_vec()
            };
            let positions = if absent {
                Default::default()
            } else {
                borrowing
                    .positions_at(&path)
                    .cloned()
                    .collect::<std::collections::BTreeSet<_>>()
            };
            let present = state.present && borrowing.contains_always(&path);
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
                address_absent,
                derived,
            });
        }
        inputs
    }
}
