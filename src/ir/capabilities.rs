use super::{CheckedProgram, borrowing::Component, incoming::Incoming, loans::Access};
use crate::source::Span;
use std::collections::{BTreeMap, BTreeSet};

// Interface positions, not a summary of the callee's selected physical owner.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Port {
    Result(Vec<Component>),
    Slot(Incoming),
}

impl Port {
    pub(crate) fn incompatible(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Result(a), Self::Result(b)) => super::presence::incompatible(a, b),
            (Self::Slot(a), Self::Slot(b)) if a.parameter == b.parameter => {
                match (a.storage(), b.storage()) {
                    (Some((x, a)), Some((y, b))) if x == y && !x.is_repeated() => {
                        super::presence::incompatible(&a, &b)
                    }
                    (None, None) => {
                        let path = |x: &Incoming| {
                            x.route
                                .iter()
                                .map(|s| {
                                    let super::incoming::Step::Component(c) = s else {
                                        unreachable!("implicit slot route")
                                    };
                                    c.clone()
                                })
                                .collect::<Vec<_>>()
                        };
                        super::presence::incompatible(&path(a), &path(b))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub(crate) fn exclusive_minimum(&self, access: Access) -> bool {
        access == Access::Exclusive && self.finite()
    }

    pub fn finite(&self) -> bool {
        match self {
            Self::Result(path) => !path.contains(&Component::Element),
            Self::Slot(source) => !source.is_repeated(),
        }
    }
}

// Source, scope cleanup, and replacement have separate finite identities.
// Cleanup paths are owner-relative; replacement paths are destination-relative.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallSite {
    Source(Span),
    Cleanup {
        exit: Span,
        owner: super::cleanup::Owner,
        path: Vec<Component>,
    },
    Replacement {
        assignment: Span,
        path: Vec<Component>,
    },
}

impl CallSite {
    fn is_repeated(&self) -> bool {
        match self {
            Self::Source(_) => false,
            Self::Cleanup { path, .. } | Self::Replacement { path, .. } => {
                path.contains(&Component::Element)
            }
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Self::Source(span)
            | Self::Cleanup { exit: span, .. }
            | Self::Replacement {
                assignment: span, ..
            } => *span,
        }
    }
}

// Finite value positions within one checked function frame. A binding's value
// can change without changing its issuance site's retention summary.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Position {
    Local(usize, Vec<Component>),
    Incoming(Incoming, Vec<Component>),
    Temporary(Span, Vec<Component>),
    Expression(Span, Vec<Component>),
    // A signature-directed borrow, distinct from source operations at this span.
    Adjustment(Span, Vec<Component>),
    // A provisional reference view, not a selected pattern binding's value.
    Guard(Span, usize),
    // An evaluated borrowed operand address, separate from its descriptors.
    Address(Span),
    // A current storage view qualified by the lending descriptor's DATA.
    // Acquisition/preparation freezes it into a separate ordinary position.
    Loaded(Span, Box<Position>),
    // A checked transaction's captured canonical address alternative. DATA and
    // entitlement still come from the original descriptor, not this coordinate.
    Selected(Span, Box<Position>, super::Place),
    Exit(Span, Vec<Component>),
    // A typed observation behind this current pointer, not another owner.
    Referent(Box<Position>, Vec<Component>),
    Lifetime(Span, Vec<Component>, super::origins::Origin),
    Prepared(CallSite, Vec<super::incoming::Step>),
    Destruction(CallSite, super::Place),
    // Concrete graph substitution is qualified by the whole opaque port; its
    // inner coordinates belong to the actual type, never a projected T route.
    FamilyInput(Span, Incoming, Vec<Component>),
    FamilyOutput(Span, Port, Vec<Component>),
}

impl Position {
    pub(crate) fn storage_role(&self) -> &Self {
        match self {
            Self::Loaded(_, source) => source,
            _ => self,
        }
    }

    // Inner paths may omit an enclosing Element, notably after substituting
    // an opaque graph or opening a pointee. Retain that population context;
    // equal coordinates do not identify one member or one current tag.
    fn is_repeated(&self) -> bool {
        let path = match self {
            Self::Local(_, path)
            | Self::Temporary(_, path)
            | Self::Expression(_, path)
            | Self::Adjustment(_, path)
            | Self::Exit(_, path)
            | Self::Lifetime(_, path, _) => path,
            Self::Incoming(source, path) | Self::FamilyInput(_, source, path) => {
                if source.is_repeated() {
                    return true;
                }
                path
            }
            Self::FamilyOutput(_, port, path) => {
                if !port.finite() {
                    return true;
                }
                path
            }
            Self::Referent(owner, path) => {
                if owner.is_repeated() {
                    return true;
                }
                path
            }
            Self::Loaded(_, source) => return source.is_repeated(),
            Self::Selected(_, _, target) => return Self::repeated_storage(target),
            Self::Prepared(site, route) => {
                return site.is_repeated()
                    || route.contains(&super::incoming::Step::Component(Component::Element));
            }
            Self::Destruction(site, target) => {
                return site.is_repeated() || Self::repeated_storage(target);
            }
            Self::Guard(..) | Self::Address(_) => return false,
        };
        path.contains(&Component::Element)
    }

    fn repeated_storage(place: &super::Place) -> bool {
        place.fields.contains(&Component::Element)
            || match &place.root {
                super::PlaceRoot::Incoming(source) => source.is_repeated(),
                super::PlaceRoot::Through { positions, .. } => {
                    positions.iter().any(Self::is_repeated)
                }
                super::PlaceRoot::Local(_) | super::PlaceRoot::Temporary(_) => false,
            }
    }

    pub(crate) fn incompatible(&self, other: &Self) -> bool {
        let paths = match (self, other) {
            (Self::Local(x, a), Self::Local(y, b)) if x == y => Some((a, b)),
            (Self::Referent(x, a), Self::Referent(y, b)) if x == y && !x.is_repeated() => {
                Some((a, b))
            }
            (Self::Temporary(x, a), Self::Temporary(y, b))
            | (Self::Expression(x, a), Self::Expression(y, b))
            | (Self::Adjustment(x, a), Self::Adjustment(y, b))
            | (Self::Exit(x, a), Self::Exit(y, b))
                if x == y =>
            {
                Some((a, b))
            }
            (Self::Incoming(x, a), Self::Incoming(y, b)) if x == y && !x.is_repeated() => {
                Some((a, b))
            }
            (Self::FamilyInput(x, a, left), Self::FamilyInput(y, b, right))
                if x == y && a == b && !a.is_repeated() =>
            {
                Some((left, right))
            }
            (Self::FamilyOutput(x, a, left), Self::FamilyOutput(y, b, right))
                if x == y && a == b && a.finite() =>
            {
                Some((left, right))
            }
            // Lifetime summaries and prepared addresses do not identify an
            // enclosing owned occurrence, even when their source spans agree.
            _ => None,
        };
        paths.is_some_and(|(a, b)| super::presence::incompatible(a, b))
    }
}

#[cfg(test)]
mod tests {
    use super::super::incoming::Step;
    use super::*;
    #[test]
    fn opaque_tag_exclusion_preserves_enclosing_member_multiplicity() {
        let span = Span {
            source: 0,
            start: 1,
            end: 2,
        };
        let single = Incoming::new(0, vec![]);
        let member = Incoming::new(0, vec![Component::Element]);
        for (port, one) in [
            (Port::Result(vec![]), true),
            (Port::Result(vec![Component::Element]), false),
            (Port::Slot(single.clone()), true),
            (Port::Slot(member), false),
            (Port::Slot(single.contents(&[Component::Element])), false),
        ] {
            for input in [false, true] {
                if input && matches!(&port, Port::Result(_)) {
                    continue;
                }
                let position = |path| match (&port, input) {
                    (Port::Slot(source), true) => Position::FamilyInput(span, source.clone(), path),
                    _ => Position::FamilyOutput(span, port.clone(), path),
                };
                // Opening referents must not reset the enclosing population to
                // one pointer value. Finite opaque values keep their exclusions.
                for depth in 0..=2 {
                    let variant = |tag| {
                        if depth == 0 {
                            return position(vec![Component::Variant(tag)]);
                        }
                        let mut owner = position(vec![]);
                        for _ in 1..depth {
                            owner = Position::Referent(Box::new(owner), vec![]);
                        }
                        Position::Referent(Box::new(owner), vec![Component::Variant(tag)])
                    };
                    let left = variant(0);
                    let right = variant(1);
                    assert_eq!(left.incompatible(&right), one, "{left:?} / {right:?}");
                    assert_eq!(right.incompatible(&left), one, "{right:?} / {left:?}");
                }
            }
        }
    }

    #[test]
    fn referent_tag_exclusion_requires_a_single_pointer_value() {
        let span = Span {
            source: 0,
            start: 1,
            end: 2,
        };
        let member = vec![Component::Element];
        let slot = |fields| super::super::Place {
            root: super::super::PlaceRoot::Local(0),
            fields,
        };
        for (owner, one) in [
            (Position::Local(0, vec![]), true),
            (Position::Local(0, member.clone()), false),
            (
                Position::Incoming(Incoming::new(0, vec![]).contents(&member), vec![]),
                false,
            ),
            (
                Position::Loaded(span, Box::new(Position::Local(0, member.clone()))),
                false,
            ),
            (Position::Prepared(CallSite::Source(span), vec![]), true),
            (
                Position::Prepared(
                    CallSite::Source(span),
                    vec![Step::Component(Component::Element)],
                ),
                false,
            ),
            (
                Position::Prepared(
                    CallSite::Replacement {
                        assignment: span,
                        path: member.clone(),
                    },
                    vec![],
                ),
                false,
            ),
            (
                Position::Destruction(CallSite::Source(span), slot(vec![])),
                true,
            ),
            (
                Position::Destruction(CallSite::Source(span), slot(member.clone())),
                false,
            ),
            (
                Position::Selected(span, Box::new(Position::Local(0, vec![])), slot(vec![])),
                true,
            ),
            (
                Position::Selected(span, Box::new(Position::Local(0, vec![])), slot(member)),
                false,
            ),
        ] {
            let left = Position::Referent(Box::new(owner.clone()), vec![Component::Variant(0)]);
            let right = Position::Referent(Box::new(owner), vec![Component::Variant(1)]);
            assert_eq!(left.incompatible(&right), one, "{left:?} / {right:?}");
        }
    }

    #[test]
    fn tag_conflicts_require_one_current_occurrence_before_any_element() {
        let v0 = vec![Component::Variant(0)];
        let v1 = vec![Component::Variant(1)];
        assert!(Position::Local(0, v0.clone()).incompatible(&Position::Local(0, v1.clone())));
        assert!(!Position::Local(0, v0.clone()).incompatible(&Position::Local(1, v1.clone())));
        assert!(
            !Position::Local(0, vec![Component::Field(0), Component::Variant(0)]).incompatible(
                &Position::Local(0, vec![Component::Field(1), Component::Variant(1)])
            )
        );
        assert!(
            !Position::Local(0, vec![Component::Element, Component::Variant(0)]).incompatible(
                &Position::Local(0, vec![Component::Element, Component::Variant(1)])
            )
        );
        assert!(
            Position::Local(0, vec![Component::Variant(0), Component::Element]).incompatible(
                &Position::Local(0, vec![Component::Variant(1), Component::Element])
            )
        );
        assert!(Port::Result(v0.clone()).incompatible(&Port::Result(v1.clone())));
        assert!(!Port::Result(v0.clone()).incompatible(&Port::Slot(Incoming::new(0, v1.clone()))));
        assert!(
            Port::Slot(Incoming::new(0, vec![]).contents(&v0))
                .incompatible(&Port::Slot(Incoming::new(0, vec![]).contents(&v1)))
        );
        assert!(
            !Port::Slot(Incoming::new(0, vec![Component::Field(0)]).contents(&v0)).incompatible(
                &Port::Slot(Incoming::new(0, vec![Component::Field(1)]).contents(&v1))
            )
        );
        let summary = Incoming::new(0, vec![Component::Element]);
        assert!(
            !Position::Incoming(summary.clone(), v0.clone())
                .incompatible(&Position::Incoming(summary.clone(), v1.clone()))
        );
        assert!(
            !Port::Slot(summary.contents(&v0)).incompatible(&Port::Slot(summary.contents(&v1)))
        );
        let address = Incoming {
            parameter: 0,
            route: vec![Step::Dereference],
        };
        assert!(
            Position::Incoming(address.clone(), v0).incompatible(&Position::Incoming(address, v1))
        );
    }
}

#[derive(Default)]
pub struct Capabilities {
    // Checked whole-family provenance; Result ports additionally promise readiness.
    pub families: BTreeSet<(Port, super::borrowing::Exposure)>,
    // Descriptor DATA is supplied at this port on every continuing exit.
    pub data: BTreeSet<Port>,
    // DATA whenever each port instance exists; Shared Element roles quantify
    // over every coexistent member, including vacuity for verified empty owners.
    pub data_when_present: BTreeSet<Port>,
    // Whenever present: qualified exclusive transport from entitled inputs.
    pub derived: BTreeSet<Port>,
}

impl Capabilities {
    pub fn check_schema(&self, program: &CheckedProgram, function: usize) {
        let signature = &program.signatures[function];
        let mut ports = BTreeMap::new();
        for (path, leaf) in program.borrow_components(&signature.result) {
            ports.insert(
                Port::Result(path),
                leaf.borrow().expect("result descriptor").1,
            );
        }
        for (source, leaf) in program.writable_slots(function) {
            if matches!(leaf, super::Ty::Parameter(_)) {
                continue;
            }
            ports.insert(
                Port::Slot(source),
                leaf.borrow().expect("caller-slot descriptor").1,
            );
        }
        let family_ports = program
            .borrow_leaves(&signature.result)
            .into_iter()
            .filter_map(|(path, leaf)| {
                matches!(leaf, super::borrowing::Leaf::Family(_)).then_some(Port::Result(path))
            })
            .chain(
                program
                    .writable_slots(function)
                    .into_iter()
                    .filter_map(|(source, leaf)| {
                        matches!(leaf, super::Ty::Parameter(_)).then_some(Port::Slot(source))
                    }),
            )
            .collect::<BTreeSet<_>>();
        assert!(
            self.families
                .iter()
                .all(|(port, _)| family_ports.contains(port)),
            "whole-family interface ports"
        );
        assert!(
            self.data_when_present
                .iter()
                .all(|port| ports.contains_key(port)
                    && (port.finite() || ports.get(port) == Some(&Access::Shared))),
            "finite or shared all-instance conditional DATA ports"
        );
        assert!(
            self.data.iter().all(|port| ports.contains_key(port)),
            "unconditional DATA interface ports"
        );
        assert!(
            self.derived
                .iter()
                .all(|port| port.finite() && ports.get(port) == Some(&Access::Exclusive)),
            "qualified exclusive interface ports"
        );
    }
}
