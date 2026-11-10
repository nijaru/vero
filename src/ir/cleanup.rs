//! Shared ordering of interleaved lexical and full-expression cleanup regions.
//!
//! Checking retains owned dependencies through these regions; lowering associates
//! their storage with initialization flags. Neither consumer chooses a different
//! order for normal exits and jumps.
use super::{CheckedProgram, Ty, borrowing::Component};

// Immediate owned structure, not borrowed referents. This remains shallow so
// indirection and shared nominal graphs never require an expanded cleanup tree.
// A hook runs before these children; alternatives are exclusive, while every
// element of a collection is destroyed in ascending order.
pub(crate) struct Destruction {
    pub hook: Option<usize>,
    pub contents: Contents,
}

pub(crate) enum Contents {
    None,
    Bytes,
    Fields(Vec<Ty>),
    Variants(Vec<Option<Ty>>),
    Elements(Ty),
}

impl Contents {
    pub fn components(self) -> impl DoubleEndedIterator<Item = (Component, Ty)> {
        let (fields, variants, element) = match self {
            Self::None | Self::Bytes => (vec![], vec![], None),
            Self::Fields(fields) => (fields, vec![], None),
            Self::Variants(variants) => (vec![], variants, None),
            Self::Elements(ty) => (vec![], vec![], Some(ty)),
        };
        fields
            .into_iter()
            .enumerate()
            .map(|(field, ty)| (Component::Field(field), ty))
            .chain(
                variants
                    .into_iter()
                    .enumerate()
                    .filter_map(|(variant, ty)| ty.map(|ty| (Component::Variant(variant), ty))),
            )
            .chain(element.map(|ty| (Component::Element, ty)))
    }
}

impl CheckedProgram {
    /// Immediate storage projections, including non-owning unsized sequences.
    /// This is not a value layout or a destruction obligation.
    pub(crate) fn storage_shape(&self, ty: &Ty) -> Contents {
        match ty {
            Ty::Slice(item) => Contents::Elements(*item.clone()),
            _ => self.destruction(ty).contents,
        }
    }

    /// Finite source-owned inline product nodes. Indirections, variants, unknown
    /// parameters and custom-Drop owners remain intact leaves. Every node has
    /// presence independently of the readiness of its descendants (including ZSTs).
    pub(crate) fn owned_nodes(&self, ty: &Ty) -> Vec<Vec<Component>> {
        let mut nodes = vec![];
        let mut pending = vec![(vec![], ty.clone())];
        while let Some((path, ty)) = pending.pop() {
            nodes.push(path.clone());
            if matches!(ty, Ty::Record(..)) && self.inhabited(&ty) && self.destructor(&ty).is_none()
            {
                let Contents::Fields(fields) = self.destruction(&ty).contents else {
                    unreachable!("record fields")
                };
                for (field, child) in fields.into_iter().enumerate().rev() {
                    let mut nested = path.clone();
                    nested.push(Component::Field(field));
                    pending.push((nested, child));
                }
            }
        }
        nodes
    }

    pub(crate) fn destruction(&self, ty: &Ty) -> Destruction {
        let contents = match ty {
            Ty::Bytes => Contents::Bytes,
            Ty::List(item) => Contents::Elements(*item.clone()),
            Ty::Result(ok, error) => {
                Contents::Variants(vec![Some(*ok.clone()), Some(*error.clone())])
            }
            Ty::Record(id, _) => Contents::Fields(
                (0..self.records[*id].fields.len())
                    .map(|field| self.field_type(ty, field))
                    .collect(),
            ),
            Ty::Enum(id, _) => Contents::Variants(
                (0..self.enums[*id].variants.len())
                    .map(|variant| self.variant_type(ty, variant))
                    .collect(),
            ),
            _ => Contents::None,
        };
        Destruction {
            hook: self.destructor(ty),
            contents,
        }
    }
}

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

    // Complete a head below selected arm owners without changing region indices.
    pub fn take(&mut self, region: usize) -> Vec<T> {
        std::mem::take(&mut self.regions[region])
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
