use super::{
    CheckedProgram, Ty,
    capabilities::{Port, Position, Shared},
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

// Invocation dependencies certify a public port/exposure promise. Source
// occurrence provenance lives in Alternative, not in this guarantee.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FamilyContract {
    pub function: usize,
    pub port: Port,
    pub exposure: Exposure,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Alternative {
    pub source: Incoming,
    pub calls: BTreeSet<FamilyContract>,
}

// Each map entry is ONE whole occurrence. Its path and Borrowing::presence guard
// its existence and multiplicity (Element means all coexistent instances).
// Incoming denotes the entire unknown capability graph, including relationships
// with other incoming graphs; equal type parameters never identify contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Family {
    pub parameter: TypeParameter,
    pub alternatives: BTreeSet<Alternative>,
    // An opaque result from a structural policy, not an incoming occurrence.
    // This evidence is local to a body checked as an exact policy relay.
    pub policy_result: bool,
    // A result of an applied trait requirement, not the receiver's incoming
    // graph. Its independent associated equation fixes this family's type.
    pub bound_results: BTreeSet<super::traits::BoundMethod>,
    // A checked indexed policy supplies a fresh whole error, not an input
    // occurrence. Its enclosing signature constrains the caller-side sources.
    pub indexed_error: bool,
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
            policy_result: false,
            bound_results: BTreeSet::new(),
            indexed_error: false,
            exposure,
            positions: BTreeSet::from([position]),
        }
    }

    fn merge(&mut self, other: &Self) {
        assert_eq!(self.parameter, other.parameter, "same occurrence type");
        self.alternatives.extend(other.alternatives.iter().cloned());
        self.policy_result |= other.policy_result;
        self.bound_results.extend(&other.bound_results);
        self.indexed_error |= other.indexed_error;
        self.positions.extend(other.positions.iter().cloned());
        self.exposure = self.exposure.max(other.exposure);
    }

    pub fn called(&mut self, transport: FamilyContract) {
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct MemberOrder {
    members: Shared<Vec<Borrowing>>,
    // If present, the last member exists only on the append's success row.
    append: Option<Position>,
}

impl MemberOrder {
    fn observations(&self) -> impl Iterator<Item = &Position> {
        self.append.iter().chain(
            self.members
                .iter()
                .flat_map(|member| member.positions().chain(member.discriminants.values())),
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Borrowing {
    components: BTreeMap<Vec<Component>, Descriptor>,
    families: BTreeMap<Vec<Component>, Family>,
    // Only tags with an associated relational effect have coordinates.
    discriminants: BTreeMap<Vec<Component>, Position>,
    // A whole occurrence that cannot exist, conditional on checked public
    // contracts. This is neither an empty supplied graph nor a constructor tag.
    vacancies: BTreeMap<Vec<Component>, BTreeSet<FamilyContract>>,
    // Exact storage refinement, not another set of held owners. Only the
    // canonical collection reads this order, and ordinary value projection
    // or transport uses the Element inventory without the refinement.
    ordered_members: BTreeMap<Vec<Component>, MemberOrder>,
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

    pub fn discriminants(&self) -> impl Iterator<Item = (&[Component], &Position)> {
        self.discriminants
            .iter()
            .map(|(path, position)| (path.as_slice(), position))
    }

    pub fn observations(&self) -> impl Iterator<Item = &Position> {
        self.observations_below(&[])
    }

    pub fn observations_below<'a>(
        &'a self,
        prefix: &'a [Component],
    ) -> impl Iterator<Item = &'a Position> {
        // Retirement includes exact ordinal roles under the retiring base.
        // A general subtree projection does not transfer those observations.
        self.components
            .iter()
            .filter(move |(path, _)| path.starts_with(prefix))
            .flat_map(|(_, descriptor)| &descriptor.positions)
            .chain(
                self.discriminants()
                    .filter(move |(path, _)| path.starts_with(prefix))
                    .map(|(_, position)| position),
            )
            .chain(
                self.ordered_members
                    .iter()
                    .filter(move |(base, _)| base.starts_with(prefix))
                    .flat_map(|(_, order)| order.observations()),
            )
    }

    pub fn ordered_members(&self, base: &[Component]) -> Option<&[Self]> {
        self.resolve_member_order(base, |_| None)
    }

    pub fn resolve_member_order(
        &self,
        base: &[Component],
        appended: impl FnOnce(&Position) -> Option<bool>,
    ) -> Option<&[Self]> {
        let order = self.ordered_members.get(base)?;
        if let Some(outcome) = &order.append
            && !appended(outcome)?
        {
            return order.members.split_last().map(|(_, prefix)| prefix);
        }
        Some(&order.members)
    }

    pub fn set_member_order(&mut self, base: Vec<Component>, members: Vec<Self>) {
        self.install_member_order(base, members, None);
    }

    pub fn set_append_order(
        &mut self,
        base: Vec<Component>,
        members: Vec<Self>,
        outcome: Position,
    ) {
        assert!(!members.is_empty(), "a conditional append has a tail");
        self.install_member_order(base, members, Some(outcome));
    }

    fn install_member_order(
        &mut self,
        base: Vec<Component>,
        members: Vec<Self>,
        append: Option<Position>,
    ) {
        assert!(!base.contains(&Component::Element), "one exact collection");
        assert!(
            members
                .iter()
                .all(|member| member.ordered_members.is_empty())
        );
        self.ordered_members.insert(
            base,
            MemberOrder {
                members: members.into(),
                append,
            },
        );
    }

    pub fn remove_member_order(&mut self, base: &[Component]) -> BTreeSet<Position> {
        self.ordered_members
            .remove(base)
            .map_or_else(BTreeSet::new, |order| {
                order.observations().cloned().collect()
            })
    }

    pub fn forget_member_order(&mut self, path: &[Component]) {
        self.ordered_members
            .retain(|base, _| !base.starts_with(path) && !path.starts_with(base));
    }

    pub fn discriminant(&self, path: &[Component]) -> Option<&Position> {
        self.discriminants.get(path)
    }

    pub fn locate_discriminant(&mut self, path: Vec<Component>, position: Position) {
        self.discriminants.insert(path, position);
    }

    pub fn forget_discriminants(&mut self, prefix: &[Component]) {
        self.discriminants
            .retain(|path, _| !path.starts_with(prefix));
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

    pub fn called(&mut self, transport: FamilyContract) {
        for family in self.families.values_mut() {
            family.called(transport.clone());
        }
        for calls in self.vacancies.values_mut() {
            calls.insert(transport.clone());
        }
    }

    pub fn readonly_families(&mut self) {
        for family in self.families.values_mut() {
            family.exposure = Exposure::Readonly;
        }
    }

    pub fn vacancy(&self, path: &[Component]) -> Option<&BTreeSet<FamilyContract>> {
        self.vacancies
            .iter()
            .find_map(|(prefix, calls)| path.starts_with(prefix).then_some(calls))
    }

    pub fn vacate(&mut self, path: &[Component], calls: BTreeSet<FamilyContract>) {
        if self.vacancy(path).is_some() {
            return;
        }
        self.components
            .retain(|stored, _| !stored.starts_with(path));
        self.families.retain(|stored, _| !stored.starts_with(path));
        self.vacancies.retain(|stored, _| !stored.starts_with(path));
        self.vacancies.insert(path.to_vec(), calls);
        self.forget_member_order(path);
        self.forget_discriminants(path);
        self.widen_vacancies();
    }

    fn widen_vacancies(&mut self) {
        // Like Presence's all-member envelope, retain one collection-summary
        // level, not an ever-deeper history through recursive owned values.
        // Forgetting a nested certificate grants neither presence nor DATA.
        self.vacancies.retain(|path, _| {
            path.iter()
                .filter(|part| **part == Component::Element)
                .nth(1)
                .is_none()
        });
    }

    pub fn may_contain(&self, path: &[Component]) -> bool {
        self.vacancy(path).is_none() && self.presence.may_contain(path)
    }

    pub fn contains_always(&self, path: &[Component]) -> bool {
        self.may_contain(path) && self.presence.contains_always(path)
    }

    pub fn forget_vacancies(&mut self, path: &[Component]) {
        self.vacancies
            .retain(|stored, _| !stored.starts_with(path) && !path.starts_with(stored));
    }

    pub fn has_capabilities(&self) -> bool {
        !self.components.is_empty() || !self.families.is_empty()
    }

    pub fn is_empty(&self) -> bool {
        !self.has_capabilities() && self.vacancies.is_empty()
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
        // Absence survives an alternative join only if both values exclude the
        // occurrence. A real borrow-free value is still present, not neutral.
        let vacancies = self
            .vacancies
            .keys()
            .chain(other.vacancies.keys())
            .filter(|path| !self.may_contain(path) && !other.may_contain(path))
            .map(|path| {
                let calls = self
                    .vacancy(path)
                    .into_iter()
                    .chain(other.vacancy(path))
                    .flat_map(|calls| calls.iter().cloned())
                    .collect();
                (path.clone(), calls)
            })
            .collect();
        self.vacancies = vacancies;
        // This is evidence about a current occurrence, not alternative tag
        // guesses. Keep it only if every alternative has that coordinate.
        self.discriminants
            .retain(|path, position| other.discriminants.get(path) == Some(position));
        // In particular an append back-edge and its unmodified entry cannot
        // grow an unbounded sequence during fixed-point checking.
        self.ordered_members
            .retain(|path, members| other.ordered_members.get(path) == Some(members));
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
        for (path, calls) in &value.vacancies {
            let mut nested = vec![component.clone()];
            nested.extend_from_slice(path);
            self.vacancies.insert(nested, calls.clone());
        }
        self.widen_vacancies();
        self.presence.embed(component.clone(), &value.presence);
        for (path, position) in value.discriminants() {
            let mut nested = vec![component.clone()];
            nested.extend_from_slice(path);
            self.locate_discriminant(nested, position.clone());
        }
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
        for (path, position) in self.discriminants() {
            if let Some(suffix) = path.strip_prefix(prefix) {
                selected.locate_discriminant(suffix.to_vec(), position.clone());
            }
        }
        for (path, calls) in &self.vacancies {
            if prefix.starts_with(path) {
                selected.vacancies.insert(vec![], calls.clone());
            } else if path.starts_with(prefix) {
                selected
                    .vacancies
                    .insert(path[prefix.len()..].to_vec(), calls.clone());
            }
        }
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

    // Completing a typed projection can add schema facts, but cannot
    // replace a descriptor, family, or order observation of current storage.
    pub fn complete_projection(&mut self, base: &[Component], completed: &Self) {
        self.presence.embed_at(base, &completed.presence);
        for (path, descriptor) in &completed.components {
            let mut stored = base.to_vec();
            stored.extend_from_slice(path);
            if let std::collections::btree_map::Entry::Vacant(entry) = self.components.entry(stored)
            {
                assert!(
                    !self.families.keys().any(|family| {
                        entry.key().starts_with(family) || family.starts_with(entry.key())
                    }),
                    "completed descriptor cannot overlap an opaque family"
                );
                entry.insert(descriptor.clone());
            }
        }
    }

    pub fn replace(&mut self, path: &[Component], value: &Self) {
        self.forget_member_order(path);
        assert!(
            !self
                .families
                .keys()
                .any(|stored| path.len() > stored.len() && path.starts_with(stored)),
            "cannot replace inside an opaque family"
        );
        self.presence.replace(path, &value.presence);
        self.forget_discriminants(path);
        for (suffix, position) in value.discriminants() {
            let mut stored = path.to_vec();
            stored.extend_from_slice(suffix);
            self.locate_discriminant(stored, position.clone());
        }
        self.forget_vacancies(path);
        for (suffix, calls) in &value.vacancies {
            let mut stored = path.to_vec();
            stored.extend_from_slice(suffix);
            self.vacancies.insert(stored, calls.clone());
        }
        self.widen_vacancies();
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
                (Component::Field(field), Ty::Record(..) | Ty::Tuple(_)) => {
                    self.field_type(&ty, *field)
                }
                (Component::Variant(variant), Ty::Enum(..)) => self
                    .variant_type(&ty, *variant)
                    .expect("checked component selects a payload"),
                (Component::Variant(0), Ty::Result(ok, _)) => *ok.clone(),
                (Component::Variant(1), Ty::Result(_, error)) => *error.clone(),
                (Component::Element, Ty::List(item) | Ty::Slice(item) | Ty::Array(item, _)) => {
                    *item.clone()
                }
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
        self.components(ty, false, false)
    }

    // A pointer can publish only ports that occur in an inhabitable result.
    // Named-declaration proofs still use the full schema, including absence.
    pub(crate) fn returnable_borrow_leaves(&self, ty: &Ty) -> Vec<(Vec<Component>, Leaf)> {
        self.components(ty, false, true)
    }

    // Only custom cleanup reads descriptors. Automatic cleanup recursively
    // destroys owned fields, but never follows a plain reference or view.
    pub(crate) fn cleanup_components(&self, ty: &Ty) -> Vec<(Vec<Component>, Leaf)> {
        self.components(ty, true, false)
    }

    fn components(
        &self,
        ty: &Ty,
        cleanup_only: bool,
        returnable: bool,
    ) -> Vec<(Vec<Component>, Leaf)> {
        fn visit(
            program: &CheckedProgram,
            ty: &Ty,
            path: &mut Vec<Component>,
            leaves: &mut Vec<(Vec<Component>, Leaf)>,
            cleanup_only: bool,
            returnable: bool,
        ) {
            if returnable && !program.inhabited(ty) {
                return;
            }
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
                let shape = if cleanup_only {
                    schema.contents
                } else {
                    program.storage_shape(ty)
                };
                for (component, child) in shape.components() {
                    path.push(component);
                    visit(program, &child, path, leaves, cleanup_only, returnable);
                    path.pop();
                }
            }
        }
        let mut leaves = vec![];
        visit(self, ty, &mut vec![], &mut leaves, cleanup_only, returnable);
        leaves
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Holder {
    Exact(BTreeSet<Position>),
    // The current whole value, never a selected runtime member or an index.
    Population(BTreeSet<Position>),
}

#[cfg(test)]
mod tests {
    use super::{Borrowing, Component};
    use crate::ir::capabilities::Position;

    #[test]
    fn families_transport_whole_occurrences_without_conflating_equal_shapes() {
        use super::{Exposure, Family, FamilyContract};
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
        let gate = FamilyContract {
            function: 2,
            port: Port::Result(vec![]),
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
    fn vacancy_is_proof_bearing_absence_not_missing_or_borrow_free_metadata() {
        use super::{Exposure, FamilyContract};
        use crate::ir::capabilities::Port;
        let contract = FamilyContract {
            function: 0,
            port: Port::Result(vec![Component::Variant(0)]),
            exposure: Exposure::Full,
        };
        let mut vacant = Borrowing::default();
        vacant.vacate(&[], [contract.clone()].into());
        assert!(!vacant.may_contain(&[]));
        assert!(vacant.families().next().is_none());
        assert!(vacant.loans().next().is_none());
        let real_scalar = Borrowing::default();
        for (mut left, right) in [
            (vacant.clone(), real_scalar.clone()),
            (real_scalar.clone(), vacant.clone()),
        ] {
            left.merge(&right);
            assert!(left.may_contain(&[]), "a real scalar is not vacant");
            assert!(left.vacancy(&[]).is_none());
        }
        let mut nested = Borrowing::default();
        nested.embed(Component::Variant(0), &vacant);
        assert!(nested.may_contain(&[]), "no private constructor choice");
        assert_eq!(nested.project(Component::Variant(0)), vacant);
        let mut same = nested.clone();
        same.merge(&nested);
        assert_eq!(same, nested);
        nested.replace(&[Component::Variant(0)], &real_scalar);
        assert!(nested.may_contain(&[Component::Variant(0)]));
        let second = FamilyContract {
            function: 1,
            ..contract.clone()
        };
        vacant.called(second.clone());
        assert_eq!(vacant.vacancy(&[]), Some(&[contract, second].into()));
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
            "struct Pair[T]{left:T,right:T}\nfn schema[T]()->i64{0}\nfn main()->i64{0}",
        )
        .unwrap();
        let parameter = TypeParameter {
            owner: Owner::Function(0),
            index: 0,
        };
        let ty = Ty::Record(0, vec![Argument::Type(Ty::Parameter(parameter))]);
        program.signatures[0].params.push(Param {
            default: None,
            name: "value".into(),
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
            assert_eq!(
                program.incoming_type(&program.signatures[0], &source),
                Ty::Parameter(parameter)
            );
            assert!(!leaf.contents);
            assert_eq!(leaf.parent, None);
        }
        let reference = Ty::Reference {
            origin: crate::ir::origins::Origin::Static,
            access: crate::ir::loans::Access::Shared,
            referent: Box::new(Ty::Parameter(parameter)),
        };
        program.signatures[0].params[0].ty = reference.clone();
        let schema = program.input_schema(0, Passing::Shared, &reference);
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
            program.incoming_type(&program.signatures[0], &schema[1].source),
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
                    ..Default::default()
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
                    ..Default::default()
                },
                type_requirements: vec![],
                marker: false,
                copy_marker: true,
                bounds: Bounds::default(),
                named_fields: Default::default(),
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
            trait_signatures: vec![],
            traits: Default::default(),
            signatures: vec![Signature {
                implementation: None,
                lexical_implementation: None,
                list_operation: None,
                name: "f".into(),
                parameters: crate::ir::parameters::Parameters {
                    types: vec![],
                    origins: vec!["input".into()],
                    order: vec![crate::ir::parameters::Parameter::Origin(0)],
                    ..Default::default()
                },
                type_requirements: vec![],
                bounds: Bounds::default(),
                params: vec![],
                result: Ty::Unit,
            }],
            functions: vec![],
            entry: None,
            warnings: vec![],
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
        assert_eq!(program.type_name(&ty), "Entry[origin input]");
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
