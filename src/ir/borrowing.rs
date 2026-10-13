use super::{
    CheckedProgram, Ty,
    capabilities::{Port, Position},
    incoming::Incoming,
    loans::LoanId,
    parameters::TypeParameter,
};
use std::collections::{BTreeMap, BTreeSet};

// Paths locate descriptor values inside owned storage. They are not referent
// projections: a stored reference and the storage it lends are distinct places.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Component {
    Field(usize),
    Variant(usize),
    Element,
}

// A leaf is either a known descriptor or an opaque whole graph. In particular,
// a family has no invented origin, access kind, or representative loan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Leaf {
    Descriptor(Ty),
    Family(TypeParameter),
}

impl Leaf {
    pub fn ty(&self) -> Ty {
        match self {
            Self::Descriptor(ty) => ty.clone(),
            Self::Family(parameter) => Ty::Parameter(*parameter),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Exposure {
    Full,
    Readonly,
}

// These finite gates certify exact graph substitution, not fresh peer authority.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Transport {
    pub function: usize,
    pub port: Port,
    pub source: Incoming,
    pub exposure: Exposure,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Alternative {
    pub source: Incoming,
    pub calls: BTreeSet<Transport>,
}

// Each map entry is ONE whole occurrence. Its path and Borrowing::presence guard
// its existence and multiplicity (Element means all coexistent instances).
// Incoming denotes the entire unknown capability graph, including relationships
// with other incoming graphs; equal type parameters never identify contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Family {
    pub parameter: TypeParameter,
    pub alternatives: BTreeSet<Alternative>,
    pub exposure: Exposure,
    pub positions: BTreeSet<Position>,
}

impl Family {
    pub fn incoming(
        parameter: TypeParameter,
        source: Incoming,
        exposure: Exposure,
        position: Position,
    ) -> Self {
        Self {
            parameter,
            alternatives: BTreeSet::from([Alternative {
                source,
                calls: BTreeSet::new(),
            }]),
            exposure,
            positions: BTreeSet::from([position]),
        }
    }

    fn merge(&mut self, other: &Self) {
        assert_eq!(self.parameter, other.parameter, "same occurrence type");
        self.alternatives.extend(other.alternatives.iter().cloned());
        self.positions.extend(other.positions.iter().cloned());
        self.exposure = self.exposure.max(other.exposure);
    }

    pub fn called(&mut self, transport: Transport) {
        self.alternatives = self
            .alternatives
            .iter()
            .cloned()
            .map(|mut alternative| {
                alternative.calls.insert(transport.clone());
                alternative
            })
            .collect();
        self.exposure = self.exposure.max(transport.exposure);
    }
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
    families: BTreeMap<Vec<Component>, Family>,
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

    pub fn families(&self) -> impl Iterator<Item = (&[Component], &Family)> {
        self.families
            .iter()
            .map(|(path, family)| (path.as_slice(), family))
    }

    pub fn family(&self, path: &[Component]) -> Option<&Family> {
        self.families.get(path)
    }

    pub fn insert_family(&mut self, path: Vec<Component>, family: Family) {
        assert!(
            !self
                .components
                .keys()
                .any(|stored| stored.starts_with(&path) || path.starts_with(stored)),
            "opaque family cannot overlap a descriptor"
        );
        self.families
            .entry(path)
            .and_modify(|stored| stored.merge(&family))
            .or_insert(family);
    }

    pub fn locate_family(
        &mut self,
        path: &[Component],
        positions: impl IntoIterator<Item = Position>,
    ) {
        self.families
            .get_mut(path)
            .expect("whole family occurrence")
            .positions = positions.into_iter().collect();
    }

    pub fn called(&mut self, transport: Transport) {
        for family in self.families.values_mut() {
            family.called(transport.clone());
        }
    }

    pub fn readonly_families(&mut self) {
        for family in self.families.values_mut() {
            family.exposure = Exposure::Readonly;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.components.is_empty() && self.families.is_empty()
    }

    pub fn insert(&mut self, path: Vec<Component>, loans: impl IntoIterator<Item = LoanId>) {
        let mut loans = loans.into_iter().peekable();
        if loans.peek().is_none() {
            return;
        }
        assert!(
            !self
                .families
                .keys()
                .any(|stored| stored.starts_with(&path) || path.starts_with(stored)),
            "descriptor cannot project into an opaque family"
        );
        let stored = &mut self.components.entry(path).or_default().loans;
        stored.extend(loans);
        stored.sort_unstable();
        stored.dedup();
    }

    pub fn merge(&mut self, other: &Self) {
        self.presence.merge(&other.presence);
        for (path, family) in &other.families {
            self.insert_family(path.clone(), family.clone());
        }
        for (path, descriptor) in &other.components {
            self.components
                .entry(path.clone())
                .or_default()
                .merge(descriptor);
        }
    }

    pub fn embed(&mut self, component: Component, value: &Self) {
        self.presence.embed(component.clone(), &value.presence);
        for (path, family) in &value.families {
            let mut nested = vec![component.clone()];
            nested.extend_from_slice(path);
            self.insert_family(nested, family.clone());
        }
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
        assert!(
            !self
                .families
                .keys()
                .any(|path| prefix.len() > path.len() && prefix.starts_with(path)),
            "cannot project inside an opaque family"
        );
        for (path, family) in &self.families {
            if path.starts_with(prefix) {
                selected
                    .families
                    .insert(path[prefix.len()..].to_vec(), family.clone());
            }
        }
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
        assert!(
            !self
                .families
                .keys()
                .any(|stored| path.len() > stored.len() && path.starts_with(stored)),
            "cannot replace inside an opaque family"
        );
        self.presence.replace(path, &value.presence);
        self.families.retain(|stored, _| !stored.starts_with(path));
        self.components
            .retain(|stored, _| !stored.starts_with(path));
        for (suffix, family) in &value.families {
            let mut stored = path.to_vec();
            stored.extend_from_slice(suffix);
            self.insert_family(stored, family.clone());
        }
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
        self.borrow_leaves(ty)
            .into_iter()
            .filter_map(|(path, leaf)| match leaf {
                Leaf::Descriptor(ty) => Some((path, ty)),
                Leaf::Family(_) => None,
            })
            .collect()
    }

    pub(crate) fn borrow_leaves(&self, ty: &Ty) -> Vec<(Vec<Component>, Leaf)> {
        self.components(ty, false)
    }

    // Only custom cleanup reads descriptors. Automatic cleanup recursively
    // destroys owned fields, but never follows a plain reference or view.
    pub(crate) fn cleanup_components(&self, ty: &Ty) -> Vec<(Vec<Component>, Leaf)> {
        self.components(ty, true)
    }

    fn components(&self, ty: &Ty, cleanup_only: bool) -> Vec<(Vec<Component>, Leaf)> {
        fn visit(
            program: &CheckedProgram,
            ty: &Ty,
            path: &mut Vec<Component>,
            leaves: &mut Vec<(Vec<Component>, Leaf)>,
            cleanup_only: bool,
        ) {
            if let Ty::Parameter(parameter) = ty {
                leaves.push((path.clone(), Leaf::Family(*parameter)));
                return;
            }
            // Memoized nominal facts keep shared borrow-free graphs shared.
            if !program.contains_borrow(ty) {
                return;
            }
            let schema = program.destruction(ty);
            let cleanup_only = cleanup_only && schema.hook.is_none();
            if ty.borrow().is_some() {
                if !cleanup_only {
                    leaves.push((path.clone(), Leaf::Descriptor(ty.clone())));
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
    fn families_transport_whole_occurrences_without_conflating_equal_shapes() {
        use super::{Exposure, Family, Transport};
        use crate::ir::{
            capabilities::Port, incoming::Incoming, origins::Owner, parameters::TypeParameter,
        };
        let parameter = TypeParameter {
            owner: Owner::Function(0),
            index: 0,
        };
        let source = Incoming::new(0, vec![]).contents(&[Component::Field(2)]);
        let left = Family::incoming(
            parameter,
            source.clone(),
            Exposure::Full,
            Position::Local(0, vec![]),
        );
        let right = Family::incoming(
            parameter,
            Incoming::new(1, vec![]),
            Exposure::Full,
            Position::Local(1, vec![]),
        );
        let mut value = Borrowing::default();
        value.insert_family(vec![Component::Field(0)], left.clone());
        value.insert_family(vec![Component::Field(1)], right.clone());
        assert_ne!(
            left.alternatives, right.alternatives,
            "same T is not same graph"
        );
        assert!(
            value.loans().next().is_none(),
            "an unknown graph has no representative loan"
        );
        let mut wrapped = Borrowing::default();
        wrapped.embed(Component::Variant(0), &value);
        wrapped.presence.select(&[], 0);
        assert!(!wrapped.presence.may_contain(&[Component::Variant(1)]));
        assert_eq!(wrapped.project(Component::Variant(0)), value);
        let mut branch = wrapped.clone();
        let mut readonly = value.project(Component::Field(1));
        readonly.readonly_families();
        branch.replace(&[Component::Variant(0), Component::Field(0)], &readonly);
        wrapped.merge(&branch);
        let selected = wrapped.project(Component::Variant(0));
        let merged = selected.family(&[Component::Field(0)]).unwrap();
        assert_eq!(merged.alternatives.len(), 2);
        assert_eq!(merged.exposure, Exposure::Readonly);
        assert_eq!(selected.family(&[Component::Field(1)]), Some(&right));
        let mut moved = value.project(Component::Field(0));
        moved.readonly_families();
        moved.locate_family(&[], [Position::Local(7, vec![])]);
        let gate = Transport {
            function: 2,
            port: Port::Result(vec![]),
            source: Incoming::new(0, vec![]),
            exposure: Exposure::Full,
        };
        moved.called(gate.clone());
        let family = moved.family(&[]).unwrap();
        assert_eq!(
            family.exposure,
            Exposure::Readonly,
            "relocation cannot restore Ex"
        );
        assert_eq!(family.positions, [Position::Local(7, vec![])].into());
        let alternative = family.alternatives.first().unwrap();
        assert_eq!(
            alternative.source, source,
            "external graph identity survives wrappers and calls"
        );
        assert_eq!(alternative.calls, [gate].into());
        wrapped.replace(&[], &moved);
        assert_eq!(wrapped, moved);
    }

    #[test]
    fn opaque_family_cannot_be_internally_projected_or_replaced() {
        use super::{Exposure, Family};
        use crate::ir::{incoming::Incoming, origins::Owner, parameters::TypeParameter};
        let mut value = Borrowing::default();
        value.insert_family(
            vec![],
            Family::incoming(
                TypeParameter {
                    owner: Owner::Function(0),
                    index: 0,
                },
                Incoming::new(0, vec![]),
                Exposure::Full,
                Position::Local(0, vec![]),
            ),
        );
        assert!(std::panic::catch_unwind(|| value.project(Component::Field(0))).is_err());
        assert!(
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || value.replace(&[Component::Field(0)], &Borrowing::default())
            ))
            .is_err()
        );
    }

    #[test]
    fn family_schema_ends_at_each_type_parameter_occurrence() {
        use super::Leaf;
        use crate::ir::{
            Param, Passing, Ty,
            incoming::Incoming,
            origins::Owner,
            parameters::{Argument, TypeParameter},
        };
        let mut program = crate::check_source(
            "struct Pair[T]{left:T,right:T}\nfn schema[T]()->I64{0}\nfn main()->I64{0}",
        )
        .unwrap();
        let parameter = TypeParameter {
            owner: Owner::Function(0),
            index: 0,
        };
        let ty = Ty::Record(0, vec![Argument::Type(Ty::Parameter(parameter))]);
        program.signatures[0].params.push(Param {
            name: "value".into(),
            passing: Passing::Take,
            adjustment: crate::ir::ArgumentAdjustment::Value,
            mutable: false,
            ty: ty.clone(),
        });
        let leaves = program.borrow_leaves(&ty);
        assert_eq!(
            leaves,
            vec![
                (vec![Component::Field(0)], Leaf::Family(parameter)),
                (vec![Component::Field(1)], Leaf::Family(parameter))
            ]
        );
        let schema = program.input_schema(0, Passing::Take, &ty);
        assert_eq!(schema.len(), 2);
        for (field, leaf) in schema.iter().enumerate() {
            let source = Incoming::new(0, vec![Component::Field(field)]);
            assert_eq!(leaf.source, source);
            assert_eq!(program.incoming_type(0, &source), Ty::Parameter(parameter));
            assert!(!leaf.contents);
            assert_eq!(leaf.parent, None);
        }
        let reference = Ty::Reference {
            origin: crate::ir::origins::Origin::Static,
            access: crate::ir::loans::Access::Shared,
            referent: Box::new(Ty::Parameter(parameter)),
        };
        program.signatures[0].params[0].ty = reference.clone();
        let schema = program.input_schema(0, Passing::ReadCopy, &reference);
        assert_eq!(schema.len(), 2);
        assert_eq!(schema[1].source, Incoming::new(0, vec![]).contents(&[]));
        assert_eq!(schema[1].parent, Some(0));
        assert_eq!(schema[1].ty, Ty::Parameter(parameter));
        assert_eq!(schema[1].passing, Passing::Shared);
        assert!(!schema[1].writable);
        assert!(
            !schema[1].contents,
            "T cannot acquire invented internal routes"
        );
        assert_eq!(
            program.incoming_type(0, &schema[1].source),
            Ty::Parameter(parameter)
        );
    }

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
                copy_marker: true,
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
                copy_marker: true,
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
                parameters: crate::ir::parameters::Parameters {
                    types: vec![],
                    origins: vec!["input".into()],
                    order: vec![crate::ir::parameters::Parameter::Origin(0)],
                },
                type_requirements: vec![],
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
