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
                    (Some((x, a)), Some((y, b)))
                        if x == y
                            && !x.route.iter().any(|s| {
                                matches!(s, super::incoming::Step::Component(Component::Element))
                            }) =>
                    {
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

    pub fn finite(&self) -> bool {
        match self {
            Self::Result(path) => !path.contains(&Component::Element),
            Self::Slot(source) => !source
                .route
                .iter()
                .any(|step| matches!(step, super::incoming::Step::Component(Component::Element))),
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
    // An evaluated borrowed operand address, separate from its descriptors.
    Address(Span),
    // A current storage view qualified by the lending descriptor's DATA.
    // Acquisition/preparation freezes it into a separate ordinary position.
    Loaded(Span, Box<Position>),
    // A checked transaction's captured canonical address alternative. DATA and
    // entitlement still come from the original descriptor, not this coordinate.
    Selected(Span, Box<Position>, super::Place),
    Exit(Span, Vec<Component>),
    Lifetime(Span, Vec<Component>, super::origins::Origin),
    Prepared(CallSite, Vec<super::incoming::Step>),
    Argument(CallSite),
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

    pub(crate) fn incompatible(&self, other: &Self) -> bool {
        let paths = match (self, other) {
            (Self::Local(x, a), Self::Local(y, b)) if x == y => Some((a, b)),
            (Self::Temporary(x, a), Self::Temporary(y, b))
            | (Self::Expression(x, a), Self::Expression(y, b))
            | (Self::Adjustment(x, a), Self::Adjustment(y, b))
            | (Self::Exit(x, a), Self::Exit(y, b))
                if x == y =>
            {
                Some((a, b))
            }
            (Self::Incoming(x, a), Self::Incoming(y, b))
                if x == y
                    && !x.route.iter().any(|s| {
                        matches!(s, super::incoming::Step::Component(Component::Element))
                    }) =>
            {
                Some((a, b))
            }
            (Self::FamilyInput(x, a, left), Self::FamilyInput(y, b, right)) if x == y && a == b => {
                Some((left, right))
            }
            (Self::FamilyOutput(x, a, left), Self::FamilyOutput(y, b, right))
                if x == y && a == b =>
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
    // Exact whole-graph identity, separate from descriptor DATA and peer authority.
    pub families: BTreeSet<(Port, Incoming, super::borrowing::Exposure)>,
    // Descriptor DATA is supplied at this port on every continuing exit.
    pub data: BTreeSet<Port>,
    // DATA whenever each port instance exists; Shared Element roles quantify
    // over every coexistent member, including vacuity for verified empty owners.
    pub data_when_present: BTreeSet<Port>,
    // Whenever present: qualified exclusive transport from entitled inputs.
    pub derived: BTreeSet<Port>,
    // Whenever BOTH are present: directed (retained, exercised) permission.
    pub permissions: BTreeSet<(Port, Port)>,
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
                .all(|(port, source, _)| family_ports.contains(port)
                    && matches!(
                        program.incoming_type(function, source),
                        super::Ty::Parameter(_)
                    )),
            "whole-family interface graph routes"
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
        assert!(
            self.permissions
                .iter()
                .all(|(held, accessed)| held != accessed
                    && held.finite()
                    && accessed.finite()
                    && ports.contains_key(held)
                    && ports.contains_key(accessed)),
            "resolved directed interface permissions"
        );
    }
}
