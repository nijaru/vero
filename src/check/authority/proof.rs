use crate::ir::capabilities::{Capabilities, Port};
use std::collections::BTreeSet;

// Checked callee obligations, never executable IR or a request to recheck a
// body. Private sibling permission is not an interface fact.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::check) enum Fact {
    Data(usize, Port),
    DataWhenPresent(usize, Port),
    Derived(usize, Port),
    Family(crate::ir::borrowing::FamilyContract),
}

// Every retained supplier/path must satisfy its obligations. None is false;
// an empty set is true. Set union keeps repeated loop/call requirements finite.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::check) struct Proof {
    facts: Option<BTreeSet<Fact>>,
}

impl Proof {
    pub fn yes() -> Self {
        Self {
            facts: Some(BTreeSet::new()),
        }
    }

    pub fn no() -> Self {
        Self::default()
    }

    pub fn fact(fact: Fact) -> Self {
        Self {
            facts: Some(BTreeSet::from([fact])),
        }
    }

    pub fn and(&self, other: &Self) -> Self {
        Self {
            facts: self
                .facts
                .as_ref()
                .zip(other.facts.as_ref())
                .map(|(left, right)| left.union(right).cloned().collect()),
        }
    }

    pub fn evaluate(&self, published: &[Capabilities]) -> bool {
        self.validate(published, |_| false)
    }

    // Normal-return contracts are only checked at the validation boundary,
    // never when deriving an independently established capability.
    pub fn validate(
        &self,
        published: &[Capabilities],
        continuing_family: impl Fn(&crate::ir::borrowing::FamilyContract) -> bool,
    ) -> bool {
        self.facts.as_ref().is_some_and(|facts| {
            facts.iter().all(|fact| match fact {
                Fact::DataWhenPresent(function, port) => {
                    published[*function].data_when_present.contains(port)
                }
                Fact::Data(function, port) => published[*function].data.contains(port),
                Fact::Derived(function, port) => published[*function].derived.contains(port),
                Fact::Family(transport) => {
                    use crate::ir::borrowing::Exposure;
                    continuing_family(transport)
                        || published[transport.function]
                            .families
                            .contains(&(transport.port.clone(), transport.exposure))
                        || (transport.exposure == Exposure::Readonly
                            && published[transport.function]
                                .families
                                .contains(&(transport.port.clone(), Exposure::Full)))
                }
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::incoming::Incoming;

    #[test]
    fn conjunctions_preserve_obligations_and_stabilize_cycles() {
        let result = Port::Result(vec![]);
        let slot = Port::Slot(Incoming::new(0, vec![]));
        let a = Proof::fact(Fact::Derived(0, result.clone()));
        let b = Proof::fact(Fact::DataWhenPresent(1, slot.clone()));
        let both = a.and(&b);
        assert_eq!(a.and(&a), a);
        assert_eq!(a.and(&Proof::yes()), a);
        assert_eq!(a.and(&Proof::no()), Proof::no());
        assert_eq!(both.and(&a), both);

        for (has_a, has_b) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut published = [Capabilities::default(), Capabilities::default()];
            // Wrong function, port, and kind must not satisfy an obligation.
            published[1].derived.insert(result.clone());
            published[0].derived.insert(slot.clone());
            published[0].data_when_present.insert(slot.clone());
            published[1].data_when_present.insert(result.clone());
            published[1].data.insert(slot.clone());
            if has_a {
                published[0].derived.insert(result.clone());
            }
            if has_b {
                published[1].data_when_present.insert(slot.clone());
            }
            assert_eq!(both.evaluate(&published), has_a && has_b);
        }

        let first = Proof::yes().and(&a);
        let second = first.and(&a);
        assert_eq!(first, a);
        assert_eq!(second, first);
        let other = Proof::fact(Fact::Derived(1, result.clone()));
        let outgoing = [other, a];
        let mut published = [Capabilities::default(), Capabilities::default()];
        assert!(outgoing.iter().all(|proof| !proof.evaluate(&published)));
        published[1].derived.insert(result.clone());
        assert!(outgoing[0].evaluate(&published));
        assert!(!outgoing[1].evaluate(&published));
        published[0].derived.insert(result);
        assert!(outgoing[1].evaluate(&published));
        assert!(Proof::yes().evaluate(&[]));
        assert!(!Proof::no().evaluate(&[]));
    }
}
