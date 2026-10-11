use crate::ir::capabilities::{Capabilities, Port};
use std::collections::BTreeSet;

// Only published callee guarantees are symbols, never executable IR or a
// request to recheck a callee body. Derived retains its qualified exclusive
// meaning: transport from entitled explicit incoming inputs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::check) enum Fact {
    Data(usize, Port),
    DataWhenPresent(usize, Port),
    Derived(usize, Port),
    Permission(usize, Port, Port),
    Family(crate::ir::borrowing::Transport),
}

// An OR of minimal AND clauses. The finite function/port fact universe and
// canonical antichain let evaluation-point loop frames converge by equality,
// without accumulating loan epochs or proof history.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::check) struct Proof {
    clauses: BTreeSet<BTreeSet<Fact>>,
}

impl Proof {
    pub fn yes() -> Self {
        Self {
            clauses: BTreeSet::from([BTreeSet::new()]),
        }
    }

    pub fn no() -> Self {
        Self::default()
    }

    pub fn fact(fact: Fact) -> Self {
        Self {
            clauses: BTreeSet::from([BTreeSet::from([fact])]),
        }
    }

    pub fn and(&self, other: &Self) -> Self {
        let mut result = Self::no();
        for left in &self.clauses {
            for right in &other.clauses {
                result.insert(left.union(right).cloned().collect());
            }
        }
        result
    }

    pub fn or(&self, other: &Self) -> Self {
        let mut result = self.clone();
        for clause in &other.clauses {
            result.insert(clause.clone());
        }
        result
    }

    pub fn evaluate(&self, published: &[Capabilities]) -> bool {
        self.clauses.iter().any(|clause| {
            clause.iter().all(|fact| match fact {
                Fact::DataWhenPresent(function, port) => {
                    published[*function].data_when_present.contains(port)
                }
                Fact::Data(function, port) => published[*function].data.contains(port),
                Fact::Derived(function, port) => published[*function].derived.contains(port),
                Fact::Family(transport) => {
                    use crate::ir::borrowing::Exposure;
                    published[transport.function].families.contains(&(
                        transport.port.clone(),
                        transport.source.clone(),
                        transport.exposure,
                    )) || (transport.exposure == Exposure::Readonly
                        && published[transport.function].families.contains(&(
                            transport.port.clone(),
                            transport.source.clone(),
                            Exposure::Full,
                        )))
                }
                Fact::Permission(function, held, exercised) => published[*function]
                    .permissions
                    .contains(&(held.clone(), exercised.clone())),
            })
        })
    }

    fn insert(&mut self, clause: BTreeSet<Fact>) {
        // A weaker clause already proves this alternative. In particular,
        // the empty TRUE clause absorbs every other clause.
        if self.clauses.iter().any(|known| known.is_subset(&clause)) {
            return;
        }
        self.clauses.retain(|known| !clause.is_subset(known));
        self.clauses.insert(clause);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ir::incoming::Incoming;

    #[test]
    fn minimal_requirements_preserve_meaning_and_stabilize_cycles() {
        let result = Port::Result(vec![]);
        let slot = Port::Slot(Incoming::new(0, vec![]));
        let a = Proof::fact(Fact::Derived(0, result.clone()));
        let b = Proof::fact(Fact::Permission(1, result.clone(), slot.clone()));
        let either = a.or(&b);
        let both = a.and(&b);
        assert_eq!(either.and(&a), a);
        assert_eq!(both.or(&a), a);
        assert_eq!(a.or(&both), a);
        assert_eq!(a.and(&either), a);
        assert_eq!(a.or(&Proof::yes()), Proof::yes());
        assert_eq!(a.and(&Proof::no()), Proof::no());

        for (has_a, has_b) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut published = [Capabilities::default(), Capabilities::default()];
            // Wrong function, port, and direction must not satisfy a fact.
            published[1].derived.insert(result.clone());
            published[0].derived.insert(slot.clone());
            published[0]
                .permissions
                .insert((result.clone(), slot.clone()));
            published[1]
                .permissions
                .insert((slot.clone(), result.clone()));
            if has_a {
                published[0].derived.insert(result.clone());
            }
            if has_b {
                published[1]
                    .permissions
                    .insert((result.clone(), slot.clone()));
            }
            assert_eq!(either.evaluate(&published), has_a || has_b);
            assert_eq!(both.evaluate(&published), has_a && has_b);
            assert_eq!(either.and(&a).evaluate(&published), has_a);
        }

        let entry = Proof::yes();
        let first = entry.and(&a.and(&entry));
        let second = entry.and(&a.and(&first));
        assert_eq!(first, a);
        assert_eq!(second, first);
        assert_eq!(entry.and(&a.and(&second)), second);

        // Mutually dependent publications cannot bootstrap themselves. An OR
        // alternative requires a real fact too, not merely a cycle's presence.
        let other = Proof::fact(Fact::Derived(1, result.clone()));
        let outgoing = [other.or(&b), a.clone()];
        let mut published = [Capabilities::default(), Capabilities::default()];
        assert!(outgoing.iter().all(|proof| !proof.evaluate(&published)));
        published[1].permissions.insert((result.clone(), slot));
        assert!(outgoing[0].evaluate(&published));
        assert!(!outgoing[1].evaluate(&published));
        published[0].derived.insert(result);
        assert!(outgoing[1].evaluate(&published));
        assert!(Proof::yes().evaluate(&[]));
        assert!(!Proof::default().evaluate(&[]));
    }
}
