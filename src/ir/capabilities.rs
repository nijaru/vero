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
    Exit(Span, Vec<Component>),
    Lifetime(Span, Vec<Component>, super::origins::Origin),
    Prepared(CallSite, Vec<super::incoming::Step>),
    Argument(CallSite),
}

#[derive(Default)]
pub struct Capabilities {
    // Descriptor DATA is supplied at this port on every continuing exit.
    pub data: BTreeSet<Port>,
    // For finite owned payload paths: DATA whenever this port exists.
    pub data_when_present: BTreeSet<Port>,
    // Qualified exclusive transport from entitled explicit incoming inputs.
    pub derived: BTreeSet<Port>,
    // (Retained port, exercised port): a directed all-exits permission.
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
            ports.insert(
                Port::Slot(source),
                leaf.borrow().expect("caller-slot descriptor").1,
            );
        }
        assert!(
            self.data_when_present
                .iter()
                .all(|port| ports.contains_key(port) && port.finite()),
            "finite conditional DATA ports"
        );
        assert!(
            self.data.iter().all(|port| ports.contains_key(port)),
            "unconditional DATA interface ports"
        );
        assert!(
            self.derived
                .iter()
                .all(|port| ports.get(port) == Some(&Access::Exclusive)),
            "qualified exclusive interface ports"
        );
        assert!(
            self.permissions
                .iter()
                .all(|(held, accessed)| held != accessed
                    && ports.contains_key(held)
                    && ports.contains_key(accessed)),
            "resolved directed interface permissions"
        );
    }
}
