use crate::source::Span;
use std::collections::BTreeSet;

// Declaration parameters are rigid. Inferred origins identify a local use or
// call substitution, not an owner or a runtime capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Origin {
    Static,
    Parameter {
        function: usize,
        index: usize,
    },
    Inferred {
        function: usize,
        site: Span,
        index: usize,
    },
}

impl Origin {
    pub fn inferred(function: usize, site: Span, index: usize) -> Self {
        Self::Inferred {
            function,
            site,
            index,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Bounds {
    relations: BTreeSet<(Origin, Origin)>,
}

impl Bounds {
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
