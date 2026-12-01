mod shared;
pub use shared::Shared;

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
        access == Access::Exclusive
    }

    pub fn finite(&self) -> bool {
        match self {
            Self::Result(path) => !path.contains(&Component::Element),
            Self::Slot(source) => !source.is_repeated(),
        }
    }
}

// A member binder captures a canonical whole collection in one address world.
// Relative coordinates select ONE actual owned occurrence; the original
// coordinates continue to represent all other members.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MemberScope {
    pub site: CallSite,
    pub population: super::Place,
}

impl MemberScope {
    pub fn new(site: CallSite, population: super::Place) -> Self {
        // The captured population already carries its parent binder. Keeping
        // that parent again through the site would double the key at every
        // nesting level. Retain only the root destruction site's provenance.
        fn root(site: &CallSite) -> CallSite {
            match site {
                CallSite::Member { scope, .. } => root(&scope.site),
                CallSite::Disposal { site, source, path } => CallSite::Disposal {
                    site: root(site).into(),
                    source: source.clone(),
                    path: path.clone(),
                },
                _ => site.clone(),
            }
        }
        Self {
            site: root(&site),
            population,
        }
    }

    pub fn within(&self, scope: &Self) -> bool {
        self == scope || self.population.root.within(scope)
    }
}

impl super::PlaceRoot {
    pub fn within(&self, scope: &MemberScope) -> bool {
        match self {
            Self::Member(member) => member.within(scope),
            Self::Through { positions, .. } => positions.iter().any(|p| p.within(scope)),
            _ => false,
        }
    }
}

// Source, scope cleanup, and replacement have separate finite identities.
// Cleanup paths are owner-relative; replacement paths are destination-relative.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CallSite {
    Source(Span),
    Policy {
        call: Span,
        operand: usize,
    },
    Cleanup {
        exit: Span,
        owner: super::cleanup::Owner,
        path: Vec<Component>,
    },
    Replacement {
        assignment: Span,
        path: Vec<Component>,
    },
    Member {
        scope: Shared<MemberScope>,
        path: Vec<Component>,
    },
    Disposal {
        site: Shared<CallSite>,
        source: Incoming,
        path: Vec<Component>,
    },
}

impl CallSite {
    fn is_repeated(&self) -> bool {
        match self {
            Self::Source(_) | Self::Policy { .. } => false,
            Self::Disposal { site, source, path } => {
                site.is_repeated() || source.is_repeated() || path.contains(&Component::Element)
            }
            Self::Cleanup { path, .. }
            | Self::Replacement { path, .. }
            | Self::Member { path, .. } => path.contains(&Component::Element),
        }
    }

    pub fn within(&self, scope: &MemberScope) -> bool {
        match self {
            Self::Member { scope: member, .. } => member.within(scope),
            Self::Disposal { site, .. } => site.within(scope),
            _ => false,
        }
    }

    pub fn cleanup(&self) -> Option<&super::cleanup::Owner> {
        match self {
            Self::Cleanup { owner, .. } => Some(owner),
            Self::Member { scope, .. } => scope.site.cleanup(),
            _ => None,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Self::Member { scope, .. } => scope.site.span(),
            Self::Disposal { site, .. } => site.span(),
            Self::Source(span)
            | Self::Policy { call: span, .. }
            | Self::Cleanup { exit: span, .. }
            | Self::Replacement {
                assignment: span, ..
            } => *span,
        }
    }
}

// Static effect coordinates distinguish prospective values from outgoing
// values. They label observations, never simultaneous runtime objects.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EffectPart {
    Captured,
    Candidate(usize),
    Image,
    Outgoing,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EffectPort {
    Declared(Port, Vec<Component>),
    Reachable(Incoming, Vec<super::incoming::Step>),
    // A frozen whole-value tuple in a finite caller inventory, not a formal
    // Incoming route and not a physical destination.
    MemberCapture(usize, Vec<Component>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ExchangeSide {
    Left,
    Right,
}

// Finite observations within one checked function frame. A binding's value
// can change without changing its issuance site's retention summary.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Position {
    // Ownership observation only: no DATA, lineage, address, or permission.
    Initialization(super::Place),
    // Current sum tag; a relation coordinate, never a descriptor or permission.
    Discriminant(Shared<Position>),
    Local(usize, Vec<Component>),
    Incoming(Incoming, Vec<Component>),
    Temporary(Span, Vec<Component>),
    Member(Shared<MemberScope>, Vec<Component>),
    // Observation of the actual member at this ordinal of one known list.
    // It is not a source-addressable Element or an additional retained value.
    OrderedMember(Shared<super::Place>, usize, Vec<Component>),
    // Owner of the tag observation for the current conditional tail.
    ListAppend(Shared<super::Place>),
    // Ephemeral substitutions must not share span-only names across binders.
    Scoped(Shared<MemberScope>, Shared<Position>),
    Expression(Span, Vec<Component>),
    // Static descriptor prepared for an omitted argument, per formal slot.
    DefaultArgument(Span, usize),
    // Captured slot DATA must not alias either evaluated getter descriptor.
    Exchange(Span, ExchangeSide, Vec<Component>),
    // A signature-directed borrow, distinct from source operations at this span.
    Adjustment(Span, Vec<Component>),
    // A projected reborrow of the already activated forwarding receiver.
    RelayReceiver(Span, usize),
    // A provisional reference view, not a selected pattern binding's value.
    Guard(Span, usize),
    // An evaluated borrowed operand address, separate from its descriptors.
    Address(Span),
    // A current storage view qualified by the lending descriptor's DATA.
    // Acquisition/preparation freezes it into a separate ordinary position.
    Loaded(Span, Shared<Position>),
    // A checked transaction's captured canonical address alternative. DATA and
    // entitlement still come from the original descriptor, not this coordinate.
    Selected(Span, Shared<Position>, super::Place),
    Exit(Span, Vec<Component>),
    // A typed observation behind this current pointer, not another owner.
    Referent(Shared<Position>, Vec<Component>),
    Lifetime(Span, Vec<Component>, super::origins::Origin),
    Prepared(CallSite, Vec<super::incoming::Step>),
    Destruction(CallSite, super::Place),
    // Concrete graph substitution is qualified by the whole opaque port; its
    // inner coordinates belong to the actual type, never a projected T route.
    FamilyInput(Span, Incoming, Vec<Component>),
    FamilyOutput(Span, Port, Vec<Component>),
    Effect(CallSite, EffectPort, EffectPart),
}

impl Position {
    pub fn within(&self, scope: &MemberScope) -> bool {
        match self {
            Self::Member(member, _) => member.within(scope),
            Self::OrderedMember(base, ..) | Self::ListAppend(base) => base.root.within(scope),
            Self::Scoped(member, position) => member.within(scope) || position.within(scope),
            Self::Referent(owner, _) | Self::Loaded(_, owner) | Self::Discriminant(owner) => {
                owner.within(scope)
            }
            Self::Selected(_, owner, target) => owner.within(scope) || target.root.within(scope),
            Self::Prepared(site, _) | Self::Effect(site, _, _) => site.within(scope),
            Self::Destruction(site, target) => site.within(scope) || target.root.within(scope),
            _ => false,
        }
    }

    // Inner paths may omit an enclosing Element, notably after substituting
    // an opaque graph or opening a pointee. Retain that population context;
    // equal coordinates do not identify one member or one current tag.
    pub(crate) fn is_repeated(&self) -> bool {
        let path = match self {
            Self::Local(_, path)
            | Self::Member(_, path)
            | Self::OrderedMember(_, _, path)
            | Self::Temporary(_, path)
            | Self::Expression(_, path)
            | Self::Exchange(_, _, path)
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
            Self::Loaded(_, source) | Self::Scoped(_, source) | Self::Discriminant(source) => {
                return source.is_repeated();
            }
            Self::Selected(_, _, target) => return Self::repeated_storage(target),
            Self::ListAppend(base) => return Self::repeated_storage(base),
            Self::Effect(site, port, _) => {
                return site.is_repeated()
                    || match port {
                        EffectPort::MemberCapture(_, path) => path.contains(&Component::Element),
                        EffectPort::Declared(port, path) => {
                            !port.finite() || path.contains(&Component::Element)
                        }
                        EffectPort::Reachable(anchor, route) => {
                            anchor.is_repeated()
                                || route
                                    .contains(&super::incoming::Step::Component(Component::Element))
                        }
                    };
            }
            Self::Prepared(site, route) => {
                return site.is_repeated()
                    || route.contains(&super::incoming::Step::Component(Component::Element));
            }
            Self::Destruction(site, target) => {
                return site.is_repeated() || Self::repeated_storage(target);
            }
            Self::Initialization(_)
            | Self::Guard(..)
            | Self::Address(_)
            | Self::RelayReceiver(..)
            | Self::DefaultArgument(..) => return false,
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
                super::PlaceRoot::Local(_)
                | super::PlaceRoot::Temporary(_)
                | super::PlaceRoot::Member(_) => false,
            }
    }

    pub(crate) fn incompatible(&self, other: &Self) -> bool {
        let paths = match (self, other) {
            (Self::Local(x, a), Self::Local(y, b)) if x == y => Some((a, b)),
            (Self::Member(x, a), Self::Member(y, b)) if x == y => Some((a, b)),
            (Self::OrderedMember(x, i, a), Self::OrderedMember(y, j, b)) if x == y && i == j => {
                Some((a, b))
            }
            (Self::Scoped(x, a), Self::Scoped(y, b)) if x == y => return a.incompatible(b),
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
            (Self::Exchange(x, side_a, a), Self::Exchange(y, side_b, b))
                if x == y && side_a == side_b =>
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
            (
                Self::Effect(x, EffectPort::Declared(a, left), p),
                Self::Effect(y, EffectPort::Declared(b, right), q),
            ) if x == y && a == b && p == q && a.finite() && !x.is_repeated() => {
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
    fn member_identity_keeps_finite_tags_private_without_duplicating_ancestry() {
        let span = Span {
            source: 0,
            start: 1,
            end: 2,
        };
        let site = CallSite::Replacement {
            assignment: span,
            path: vec![],
        };
        let base = |id| super::super::Place {
            root: super::super::PlaceRoot::Local(id),
            fields: vec![],
        };
        let root = MemberScope::new(site.clone(), base(0));
        let other = MemberScope::new(site.clone(), base(1));
        let at = |scope: &MemberScope, path| Position::Member(scope.clone().into(), path);
        let a = at(&root, vec![Component::Variant(0)]);
        let b = at(&root, vec![Component::Variant(1)]);
        assert!(!a.is_repeated());
        assert!(a.incompatible(&b));
        assert!(!a.incompatible(&at(&other, vec![Component::Variant(1)])));
        let nested = at(&root, vec![Component::Element, Component::Variant(0)]);
        assert!(nested.is_repeated());
        assert!(!nested.incompatible(&at(&root, vec![Component::Element, Component::Variant(1)])));
        let observed = Position::Loaded(span, Position::Referent(a.into(), vec![]).into());
        assert!(observed.within(&root));
        let external = Position::Incoming(Incoming::new(0, vec![]), vec![]);
        assert!(
            !external.within(&root),
            "creation during a binder does not make canonical storage private"
        );

        let mut child = root.clone();
        for _ in 0..24 {
            child = MemberScope::new(
                CallSite::Member {
                    scope: child.clone().into(),
                    path: vec![],
                },
                super::super::Place {
                    root: super::super::PlaceRoot::Member(child.into()),
                    fields: vec![],
                },
            );
            assert_eq!(
                child.site, site,
                "parent identity occurs only in the captured population"
            );
            assert!(child.within(&root));
            assert!(!child.within(&other));
        }
    }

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
                            owner = Position::Referent(owner.into(), vec![]);
                        }
                        Position::Referent(owner.into(), vec![Component::Variant(tag)])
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
                Position::Loaded(span, Position::Local(0, member.clone()).into()),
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
                Position::Selected(span, Position::Local(0, vec![]).into(), slot(vec![])),
                true,
            ),
            (
                Position::Selected(span, Position::Local(0, vec![]).into(), slot(member)),
                false,
            ),
        ] {
            let left = Position::Referent(owner.clone().into(), vec![Component::Variant(0)]);
            let right = Position::Referent(owner.into(), vec![Component::Variant(1)]);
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
    // DATA whenever each port instance exists; Element roles quantify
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
        for (source, leaf) in program.writable_slots(&program.signatures[function]) {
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
                    .writable_slots(&program.signatures[function])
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
                .all(|port| ports.contains_key(port)),
            "all-instance conditional DATA ports"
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
    }
}
