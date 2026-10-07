use super::{CheckedProgram, Ty, loans::LoanId};
use std::collections::BTreeMap;

// Paths locate descriptor values inside owned storage. They are not referent
// projections: a stored reference and the storage it lends are distinct places.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Component {
    Field(usize),
    Variant(usize),
    Element,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Borrowing {
    components: BTreeMap<Vec<Component>, Vec<LoanId>>,
}

impl Borrowing {
    pub fn roots(&self) -> &[LoanId] {
        self.at(&[])
    }

    pub fn at(&self, path: &[Component]) -> &[LoanId] {
        self.components.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn loans(&self) -> impl Iterator<Item = LoanId> + '_ {
        self.components.values().flatten().copied()
    }

    pub fn components(&self) -> impl Iterator<Item = (&[Component], &[LoanId])> {
        self.components
            .iter()
            .map(|(path, loans)| (path.as_slice(), loans.as_slice()))
    }

    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
    }

    pub fn insert(&mut self, path: Vec<Component>, loans: impl IntoIterator<Item = LoanId>) {
        let loans = loans.into_iter().collect::<Vec<_>>();
        if loans.is_empty() {
            return;
        }
        let stored = self.components.entry(path).or_default();
        stored.extend(loans);
        stored.sort_unstable();
        stored.dedup();
    }

    pub fn merge(&mut self, other: &Self) {
        for (path, loans) in &other.components {
            self.insert(path.clone(), loans.iter().copied());
        }
    }

    pub fn embed(&mut self, component: Component, value: &Self) {
        for (path, loans) in &value.components {
            let mut nested = Vec::with_capacity(path.len() + 1);
            nested.push(component.clone());
            nested.extend_from_slice(path);
            self.insert(nested, loans.iter().copied());
        }
    }

    pub fn project(&self, component: Component) -> Self {
        let mut selected = Self::default();
        for (path, loans) in &self.components {
            if path.first() == Some(&component) {
                selected.insert(path[1..].to_vec(), loans.iter().copied());
            }
        }
        selected
    }

    pub fn replace(&mut self, path: &[Component], value: &Self) {
        self.components
            .retain(|stored, _| !stored.starts_with(path));
        for (suffix, loans) in &value.components {
            let mut stored = path.to_vec();
            stored.extend_from_slice(suffix);
            self.insert(stored, loans.iter().copied());
        }
    }
}

impl CheckedProgram {
    pub(crate) fn borrow_components(&self, ty: &Ty) -> Vec<(Vec<Component>, Ty)> {
        fn visit(
            program: &CheckedProgram,
            ty: &Ty,
            path: &mut Vec<Component>,
            leaves: &mut Vec<(Vec<Component>, Ty)>,
        ) {
            // Memoized nominal facts keep shared borrow-free graphs shared.
            if !program.contains_borrow(ty) {
                return;
            }
            if ty.borrow().is_some() {
                leaves.push((path.clone(), ty.clone()));
            } else if let Ty::List(item) = ty {
                path.push(Component::Element);
                visit(program, item, path, leaves);
                path.pop();
            } else if let Ty::Result(ok, error) = ty {
                for (variant, payload) in [ok, error].into_iter().enumerate() {
                    path.push(Component::Variant(variant));
                    visit(program, payload, path, leaves);
                    path.pop();
                }
            } else if let Ty::Record(id) = ty {
                for (field, (_, ty)) in program.records[*id].fields.iter().enumerate() {
                    path.push(Component::Field(field));
                    visit(program, ty, path, leaves);
                    path.pop();
                }
            } else if let Ty::Enum(id) = ty {
                for (variant, (_, payload)) in program.enums[*id].variants.iter().enumerate() {
                    if let Some(payload) = payload {
                        path.push(Component::Variant(variant));
                        visit(program, payload, path, leaves);
                        path.pop();
                    }
                }
            }
        }
        let mut leaves = vec![];
        visit(self, ty, &mut vec![], &mut leaves);
        leaves
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Holder {
    pub local: usize,
    pub component: Vec<Component>,
}

#[cfg(test)]
mod tests {
    use super::{Borrowing, Component};

    #[test]
    fn component_replacement_preserves_siblings_and_joined_candidates() {
        let mut left = Borrowing::default();
        left.insert(vec![], [1]);
        let mut right = Borrowing::default();
        right.insert(vec![], [2]);
        let mut aggregate = Borrowing::default();
        aggregate.embed(Component::Field(0), &left);
        aggregate.embed(Component::Field(1), &right);
        let mut variant = Borrowing::default();
        variant.embed(Component::Variant(0), &aggregate);

        let mut other_branch = variant.clone();
        other_branch.replace(&[Component::Variant(0), Component::Field(0)], &right);
        variant.merge(&other_branch);
        let selected = variant.project(Component::Variant(0));
        assert_eq!(selected.project(Component::Field(0)).roots(), [1, 2]);
        assert_eq!(selected.project(Component::Field(1)).roots(), [2]);
        assert!(variant.project(Component::Variant(1)).is_empty());

        variant.replace(
            &[Component::Variant(0), Component::Field(0)],
            &Borrowing::default(),
        );
        assert_eq!(variant.loans().collect::<Vec<_>>(), [2]);
        variant.replace(&[], &left);
        assert_eq!(variant.roots(), [1]);
        assert_eq!(variant.loans().collect::<Vec<_>>(), [1]);
    }
}
