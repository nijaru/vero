use super::{CheckedProgram, Ty, capabilities::Position, loans::LoanId};
use std::collections::{BTreeMap, BTreeSet};

// Paths locate descriptor values inside owned storage. They are not referent
// projections: a stored reference and the storage it lends are distinct places.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Component {
    Field(usize),
    Variant(usize),
    Element,
}

// A descriptor occurrence carries its obligations and evaluation-point roles
// together. Value transport must never relocate one without the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Descriptor {
    loans: Vec<LoanId>,
    positions: BTreeSet<Position>,
}

impl Descriptor {
    fn merge(&mut self, other: &Self) {
        self.loans.extend_from_slice(&other.loans);
        self.loans.sort_unstable();
        self.loans.dedup();
        self.positions.extend(other.positions.iter().cloned());
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Borrowing {
    components: BTreeMap<Vec<Component>, Descriptor>,
    pub presence: super::presence::Presence,
}

impl Borrowing {
    pub fn roots(&self) -> &[LoanId] {
        self.at(&[])
    }

    pub fn at(&self, path: &[Component]) -> &[LoanId] {
        self.components
            .get(path)
            .map_or(&[], |descriptor| &descriptor.loans)
    }

    pub fn loans(&self) -> impl Iterator<Item = LoanId> + '_ {
        self.components
            .values()
            .flat_map(|descriptor| descriptor.loans.iter().copied())
    }

    pub fn components(&self) -> impl Iterator<Item = (&[Component], &[LoanId])> {
        self.components
            .iter()
            .map(|(path, descriptor)| (path.as_slice(), descriptor.loans.as_slice()))
    }

    pub fn positions_at(&self, path: &[Component]) -> impl Iterator<Item = &Position> {
        self.components
            .get(path)
            .into_iter()
            .flat_map(|descriptor| &descriptor.positions)
    }

    pub fn positions(&self) -> impl Iterator<Item = &Position> {
        self.components
            .values()
            .flat_map(|descriptor| &descriptor.positions)
    }

    pub fn locate(&mut self, path: &[Component], positions: impl IntoIterator<Item = Position>) {
        self.components
            .get_mut(path)
            .expect("live descriptor position")
            .positions = positions.into_iter().collect();
    }

    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
    }

    pub fn insert(&mut self, path: Vec<Component>, loans: impl IntoIterator<Item = LoanId>) {
        let mut loans = loans.into_iter().peekable();
        if loans.peek().is_none() {
            return;
        }
        let stored = &mut self.components.entry(path).or_default().loans;
        stored.extend(loans);
        stored.sort_unstable();
        stored.dedup();
    }

    pub fn merge(&mut self, other: &Self) {
        self.presence.merge(&other.presence);
        for (path, descriptor) in &other.components {
            self.components
                .entry(path.clone())
                .or_default()
                .merge(descriptor);
        }
    }

    pub fn embed(&mut self, component: Component, value: &Self) {
        self.presence.embed(component.clone(), &value.presence);
        for (path, descriptor) in &value.components {
            let mut nested = Vec::with_capacity(path.len() + 1);
            nested.push(component.clone());
            nested.extend_from_slice(path);
            self.components.entry(nested).or_default().merge(descriptor);
        }
    }

    pub fn project(&self, component: Component) -> Self {
        self.subtree(&[component])
    }

    pub fn subtree(&self, prefix: &[Component]) -> Self {
        let mut selected = Self {
            presence: self.presence.subtree(prefix),
            ..Self::default()
        };
        for (path, descriptor) in &self.components {
            if path.starts_with(prefix) {
                selected
                    .components
                    .insert(path[prefix.len()..].to_vec(), descriptor.clone());
            }
        }
        selected
    }

    pub fn replace(&mut self, path: &[Component], value: &Self) {
        self.presence.replace(path, &value.presence);
        self.components
            .retain(|stored, _| !stored.starts_with(path));
        for (suffix, descriptor) in &value.components {
            let mut stored = path.to_vec();
            stored.extend_from_slice(suffix);
            self.components.insert(stored, descriptor.clone());
        }
    }
}

impl CheckedProgram {
    pub(crate) fn component_type(&self, ty: &Ty, path: &[Component]) -> Ty {
        let mut ty = ty.clone();
        for component in path {
            ty = match (component, &ty) {
                (Component::Field(field), Ty::Record(..)) => self.field_type(&ty, *field),
                (Component::Variant(variant), Ty::Enum(..)) => self
                    .variant_type(&ty, *variant)
                    .expect("checked component selects a payload"),
                (Component::Variant(0), Ty::Result(ok, _)) => *ok.clone(),
                (Component::Variant(1), Ty::Result(_, error)) => *error.clone(),
                (Component::Element, Ty::List(item)) => *item.clone(),
                _ => panic!("component must follow its checked storage type"),
            };
        }
        ty
    }

    pub(crate) fn borrow_components(&self, ty: &Ty) -> Vec<(Vec<Component>, Ty)> {
        self.components(ty, false)
    }

    // Only custom cleanup reads descriptors. Automatic cleanup recursively
    // destroys owned fields, but never follows a plain reference or view.
    pub(crate) fn cleanup_components(&self, ty: &Ty) -> Vec<(Vec<Component>, Ty)> {
        self.components(ty, true)
    }

    fn components(&self, ty: &Ty, cleanup_only: bool) -> Vec<(Vec<Component>, Ty)> {
        fn visit(
            program: &CheckedProgram,
            ty: &Ty,
            path: &mut Vec<Component>,
            leaves: &mut Vec<(Vec<Component>, Ty)>,
            cleanup_only: bool,
        ) {
            // Memoized nominal facts keep shared borrow-free graphs shared.
            if !program.contains_borrow(ty) {
                return;
            }
            let schema = program.destruction(ty);
            let cleanup_only = cleanup_only && schema.hook.is_none();
            if ty.borrow().is_some() {
                if !cleanup_only {
                    leaves.push((path.clone(), ty.clone()));
                }
            } else {
                for (component, child) in schema.contents.components() {
                    path.push(component);
                    visit(program, &child, path, leaves, cleanup_only);
                    path.pop();
                }
            }
        }
        let mut leaves = vec![];
        visit(self, ty, &mut vec![], &mut leaves, cleanup_only);
        leaves
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Holder(pub BTreeSet<Position>);

#[cfg(test)]
mod tests {
    use super::{Borrowing, Component};
    use crate::ir::capabilities::Position;

    #[test]
    fn nominal_components_instantiate_declaration_scoped_origins() {
        use crate::ir::origins::{Bounds, Origin, Owner};
        use crate::ir::{CheckedProgram, Enum, Record, Signature, Ty};

        let parameter = |owner| Origin::Parameter { owner, index: 0 };
        let record_origin = parameter(Owner::Record(0));
        let enum_origin = parameter(Owner::Enum(0));
        let function_origin = parameter(Owner::Function(0));
        let mut bounds = Bounds::default();
        bounds.require(record_origin, Origin::Static);
        let program = CheckedProgram {
            implementations: vec![],
            alias_parameters: vec![],
            records: vec![Record {
                module: 0,
                name: "Entry".into(),
                parameters: crate::ir::parameters::Parameters {
                    types: vec![],
                    origins: vec!["entry".into()],
                    order: vec![crate::ir::parameters::Parameter::Origin(0)],
                },
                type_requirements: vec![],
                marker: false,
                bounds,
                fields: vec![crate::ir::Field {
                    name: "choice".into(),
                    ty: Ty::Enum(
                        0,
                        vec![crate::ir::parameters::Argument::Origin(record_origin)],
                    ),
                    public: false,
                }],
                destructor: None,
                inhabited: true,
                copyable: true,
                needs_drop: false,
                has_drop_hook: false,
                contains_borrow: true,
                must_use: false,
            }],
            enums: vec![Enum {
                module: 0,
                name: "Choice".into(),
                parameters: crate::ir::parameters::Parameters {
                    types: vec![],
                    origins: vec!["choice".into()],
                    order: (0..1)
                        .map(crate::ir::parameters::Parameter::Origin)
                        .collect(),
                },
                type_requirements: vec![],
                marker: false,
                bounds: Bounds::default(),
                variants: vec![
                    ("Some".into(), Some(Ty::ByteView(enum_origin))),
                    ("None".into(), None),
                ],
                destructor: None,
                inhabited: true,
                copyable: true,
                needs_drop: false,
                has_drop_hook: false,
                contains_borrow: true,
                must_use: false,
            }],
            signatures: vec![Signature {
                implementation: None,
                name: "f".into(),
                origins: vec!["input".into()],
                explicit_origins: 0..1,
                bounds: Bounds::default(),
                params: vec![],
                result: Ty::Unit,
            }],
            functions: vec![],
            entry: None,
        };
        let ty = Ty::Record(
            0,
            vec![crate::ir::parameters::Argument::Origin(function_origin)],
        );
        let choice = program.field_type(&ty, 0);
        assert_eq!(
            choice,
            Ty::Enum(
                0,
                vec![crate::ir::parameters::Argument::Origin(function_origin)]
            )
        );
        assert_eq!(
            program.variant_type(&choice, 0),
            Some(Ty::ByteView(function_origin))
        );
        assert_eq!(program.variant_type(&choice, 1), None);
        assert_eq!(
            program.borrow_components(&ty),
            vec![(
                vec![Component::Field(0), Component::Variant(0)],
                Ty::ByteView(function_origin),
            )]
        );
        assert_eq!(
            program.application_bounds(&ty),
            [(function_origin, Origin::Static)]
        );
        assert_eq!(
            program.instantiate(
                &Ty::ByteView(enum_origin),
                Owner::Record(0),
                &[crate::ir::parameters::Argument::Origin(Origin::Static)]
            ),
            Ty::ByteView(enum_origin)
        );
        assert_eq!(
            ty.physical(),
            Ty::Record(
                0,
                vec![crate::ir::parameters::Argument::Origin(Origin::Static)]
            )
        );
        assert_eq!(program.type_name(&ty), "Entry['input]");
    }

    #[test]
    fn component_replacement_preserves_siblings_and_joined_candidates() {
        let mut left = Borrowing::default();
        left.insert(vec![], [1]);
        let left_position = Position::Local(3, vec![]);
        left.locate(&[], [left_position.clone()]);
        let mut right = Borrowing::default();
        right.insert(vec![], [2]);
        let right_position = Position::Local(4, vec![]);
        right.locate(&[], [right_position.clone()]);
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
        assert_eq!(
            selected
                .positions_at(&[Component::Field(0)])
                .collect::<Vec<_>>(),
            [&left_position, &right_position]
        );
        assert_eq!(
            selected
                .positions_at(&[Component::Field(1)])
                .collect::<Vec<_>>(),
            [&right_position]
        );
        assert!(variant.project(Component::Variant(1)).is_empty());

        variant.replace(
            &[Component::Variant(0), Component::Field(0)],
            &Borrowing::default(),
        );
        assert_eq!(variant.loans().collect::<Vec<_>>(), [2]);
        assert_eq!(variant.positions().collect::<Vec<_>>(), [&right_position]);
        variant.replace(&[], &left);
        assert_eq!(variant.roots(), [1]);
        assert_eq!(variant.loans().collect::<Vec<_>>(), [1]);
        assert_eq!(variant.positions().collect::<Vec<_>>(), [&left_position]);
    }
}
