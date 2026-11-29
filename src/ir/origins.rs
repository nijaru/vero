use crate::source::Span;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Owner {
    Alias(usize),
    Implementation(usize),
    Function(usize),
    TraitMethod(usize),
    Record(usize),
    Enum(usize),
    // Elaboration-only namespace; closed pointer contracts never retain it.
    Invocation(Span),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Site {
    Source(Span),
    Adjustment(Span),
    Component(super::TypeVariable),
    Destruction(super::loans::LoanId),
}

// Declaration parameters are rigid. Inferred origins identify a semantic use
// or call substitution, not an owner or a runtime capability. An implicit
// adjustment cannot alias the source call's indexed origin substitutions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Origin {
    Static,
    // De Bruijn invocation scope, independent of declaration identities.
    Bound {
        depth: usize,
        index: usize,
    },
    Parameter {
        owner: Owner,
        index: usize,
    },
    Inferred {
        function: usize,
        site: Site,
        index: usize,
    },
}

impl Origin {
    pub fn reparent(self, from: Owner, to: Owner) -> Self {
        match self {
            Self::Parameter { owner, index } if owner == from => {
                Self::Parameter { owner: to, index }
            }
            other => other,
        }
    }

    pub fn inferred(function: usize, site: Span, index: usize) -> Self {
        Self::Inferred {
            function,
            site: Site::Source(site),
            index,
        }
    }

    pub fn component(function: usize, variable: super::TypeVariable, index: usize) -> Self {
        Self::Inferred {
            function,
            site: Site::Component(variable),
            index,
        }
    }

    pub fn adjustment(function: usize, site: Span) -> Self {
        Self::Inferred {
            function,
            site: Site::Adjustment(site),
            index: 0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Bounds {
    relations: BTreeSet<(Origin, Origin)>,
}

impl Bounds {
    pub fn iter(&self) -> impl Iterator<Item = (Origin, Origin)> + '_ {
        self.relations.iter().copied()
    }

    pub fn require(&mut self, longer: Origin, shorter: Origin) {
        self.relations.insert((longer, shorter));
    }

    pub fn outlives(&self, longer: Origin, shorter: Origin) -> bool {
        if longer == Origin::Static || longer == shorter {
            return true;
        }
        let mut pending = vec![longer];
        let mut seen = BTreeSet::new();
        while let Some(origin) = pending.pop() {
            // An origin reaching static is equivalent to it, including when
            // static is only an intermediate node on this query's path.
            if origin == Origin::Static {
                return true;
            }
            if !seen.insert(origin) {
                continue;
            }
            for &(from, to) in &self.relations {
                if from == origin {
                    if to == shorter {
                        return true;
                    }
                    pending.push(to);
                }
            }
        }
        false
    }
}
