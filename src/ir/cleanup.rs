//! Shared ordering of interleaved lexical and full-expression cleanup regions.
//!
//! Checking retains owned dependencies through these regions; lowering associates
//! their storage with initialization flags. Neither consumer chooses a different
//! order for normal exits and jumps.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Owner {
    Local(usize),
    Temporary(crate::source::Span),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Regions<T> {
    regions: Vec<Vec<T>>,
}

impl<T> Default for Regions<T> {
    fn default() -> Self {
        Self {
            regions: vec![vec![]],
        }
    }
}

impl<T> Regions<T> {
    pub fn len(&self) -> usize {
        self.regions.len()
    }

    pub fn push(&mut self) {
        self.regions.push(vec![]);
    }

    pub fn register(&mut self, owner: T) {
        self.regions
            .last_mut()
            .expect("active cleanup region")
            .push(owner);
    }

    pub fn register_parameter(&mut self, owner: T) {
        self.register_in(0, owner);
    }

    pub fn register_in(&mut self, region: usize, owner: T) {
        self.regions[region].push(owner);
    }

    pub fn pop(&mut self) -> Vec<T> {
        assert!(
            self.regions.len() > 1,
            "function cleanup region remains active"
        );
        self.regions.pop().expect("active cleanup region")
    }

    pub fn reverse_from(&self, boundary: usize) -> impl Iterator<Item = &T> {
        self.regions[boundary..]
            .iter()
            .rev()
            .flat_map(|region| region.iter().rev())
    }

    pub fn truncate(&mut self, boundary: usize) {
        assert!(boundary > 0, "function cleanup region remains active");
        self.regions.truncate(boundary);
    }
}

impl<T: Clone + PartialEq> Regions<T> {
    pub fn merge(&mut self, other: &Self) {
        assert_eq!(self.len(), other.len(), "joined cleanup boundaries");
        for (owners, incoming) in self.regions.iter_mut().zip(&other.regions) {
            for owner in incoming {
                if !owners.contains(owner) {
                    owners.push(owner.clone());
                }
            }
        }
    }
}
