use super::{CheckedProgram, Passing, Signature, Ty, borrowing::Component, loans::Access};

// A source route identifies an explicit incoming descriptor. Dereferencing a
// descriptor enters its referent's values; it is not a stored-value component.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Incoming {
    pub parameter: usize,
    pub route: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Step {
    Component(Component),
    Dereference,
}

impl Incoming {
    pub fn new(parameter: usize, component: Vec<Component>) -> Self {
        Self {
            parameter,
            route: component.into_iter().map(Step::Component).collect(),
        }
    }

    pub fn is_repeated(&self) -> bool {
        self.route.contains(&Step::Component(Component::Element))
    }

    // One schema occurrence has one current tag, including tags enclosing a
    // reference whose referent is opened later. Element routes summarize many
    // instances and cannot provide that exclusion after the element boundary.
    pub fn incompatible(&self, other: &Self) -> bool {
        if self.parameter != other.parameter {
            return false;
        }
        for (left, right) in self.route.iter().zip(&other.route) {
            if left == right {
                if *left == Step::Component(Component::Element) {
                    return false;
                }
                continue;
            }
            return matches!((left, right),
                (Step::Component(Component::Variant(a)), Step::Component(Component::Variant(b)))
                if a != b);
        }
        false
    }

    // The original descriptor supplying the last referent address and the
    // component stored there. No dereference means an implicit parameter slot.
    pub fn storage(&self) -> Option<(Self, Vec<Component>)> {
        let index = self
            .route
            .iter()
            .rposition(|step| *step == Step::Dereference)?;
        let component = self.route[index + 1..]
            .iter()
            .map(|step| {
                let Step::Component(component) = step else {
                    unreachable!("last dereference")
                };
                component.clone()
            })
            .collect();
        Some((
            Self {
                parameter: self.parameter,
                route: self.route[..index].to_vec(),
            },
            component,
        ))
    }

    pub fn contents(&self, component: &[Component]) -> Self {
        let mut route = self.route.clone();
        route.push(Step::Dereference);
        route.extend(component.iter().cloned().map(Step::Component));
        Self {
            parameter: self.parameter,
            route,
        }
    }
}

// The declaration's descriptor roles, independent of any invocation's DATA,
// loans, presence or storage. Parent indices precede their referent contents.
// Shared routes still expose readable descriptors, but never writable slots.
pub(crate) struct InputDescriptor {
    pub source: Incoming,
    pub ty: Ty,
    pub component: Vec<Component>,
    pub parent: Option<usize>,
    pub contents: bool,
    pub passing: Passing,
    pub writable: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Schema {
    Input,
    Preparation,
    Writable,
    Result,
}

impl CheckedProgram {
    // No authority check is needed below a graph containing only Shared
    // descriptors. Visit types once, not every path through a shared DAG.
    pub(crate) fn may_contain_exclusive(&self, root: &Ty) -> bool {
        let mut pending = vec![root.clone()];
        let mut visited = std::collections::BTreeSet::new();
        while let Some(ty) = pending.pop() {
            if !visited.insert(ty.clone()) {
                continue;
            }
            match ty {
                Ty::Parameter(_) => return true,
                Ty::Reference {
                    access: Access::Exclusive,
                    ..
                } => return true,
                Ty::Reference { referent, .. } => pending.push(*referent),
                _ if self.contains_borrow(&ty) => {
                    pending.extend(self.storage_shape(&ty).components().map(|(_, child)| child))
                }
                _ => {}
            }
        }
        false
    }

    pub(crate) fn preparation_schema(&self, passing: Passing, ty: &Ty) -> Vec<InputDescriptor> {
        self.input_schema_for(0, passing, ty, Schema::Preparation)
            .expect("preparation schema")
    }

    pub(crate) fn result_schema(&self, ty: &Ty) -> Option<Vec<InputDescriptor>> {
        self.input_schema_for(0, Passing::Take, ty, Schema::Result)
    }

    pub(crate) fn input_schema(
        &self,
        parameter: usize,
        passing: Passing,
        ty: &Ty,
    ) -> Vec<InputDescriptor> {
        self.input_schema_for(parameter, passing, ty, Schema::Input)
            .expect("ordinary schema")
    }

    fn input_schema_for(
        &self,
        parameter: usize,
        passing: Passing,
        ty: &Ty,
        query: Schema,
    ) -> Option<Vec<InputDescriptor>> {
        let mut descriptors = vec![];
        let mut pending = vec![(
            Incoming::new(parameter, vec![]),
            None,
            ty.clone(),
            passing,
            matches!(passing, Passing::Take | Passing::Exclusive),
            passing == Passing::Exclusive,
            std::collections::BTreeSet::new(),
        )];
        while let Some((base, parent, ty, passing, entitled, writable, mut ancestors)) =
            pending.pop()
        {
            // Slot queries must not expand read-only referent graphs. In
            // particular, a shared DAG need not become an exponential tree
            // just to establish that none of its descendants is writable.
            if query == Schema::Writable && !entitled && !writable {
                continue;
            }
            if matches!(query, Schema::Preparation | Schema::Result) && parent.is_some() {
                // Pure Shared descendants add no exclusive entitlement. Their
                // real transitive loans still participate in retention/access;
                // expanding every typed path would turn a DAG into a tree.
                if !self.may_contain_exclusive(&ty) {
                    continue;
                }
                if query == Schema::Result && !ancestors.insert(ty.clone()) {
                    return None;
                }
            }
            for (component, leaf) in self.borrow_leaves(&ty) {
                let leaf = leaf.ty();
                let mut source = base.clone();
                source
                    .route
                    .extend(component.iter().cloned().map(Step::Component));
                let mut contents = false;
                if let Ty::Reference {
                    access, referent, ..
                } = &leaf
                    && (matches!(referent.as_ref(), Ty::Parameter(_))
                        || self.contains_borrow(referent))
                {
                    contents = true;
                    let nested_passing = if *access == Access::Shared || passing == Passing::Shared
                    {
                        Passing::Shared
                    } else {
                        passing
                    };
                    let entitled = entitled && *access == Access::Exclusive;
                    pending.push((
                        source.contents(&[]),
                        Some(descriptors.len()),
                        *referent.clone(),
                        nested_passing,
                        entitled,
                        entitled,
                        ancestors.clone(),
                    ));
                }
                descriptors.push(InputDescriptor {
                    source,
                    ty: leaf,
                    component,
                    parent,
                    contents,
                    passing,
                    writable,
                });
            }
        }
        Some(descriptors)
    }

    pub(crate) fn writable_slots(
        &self,
        signature: &Signature,
    ) -> std::collections::BTreeMap<Incoming, Ty> {
        signature
            .params
            .iter()
            .enumerate()
            .flat_map(|(parameter, declaration)| {
                self.input_schema_for(parameter, Passing::Take, &declaration.ty, Schema::Writable)
                    .expect("writable schema")
            })
            .filter(|descriptor| descriptor.writable)
            .map(|descriptor| (descriptor.source, descriptor.ty))
            .collect()
    }

    // Only a finite last receiver can qualify separation of captured metadata
    // from its fixed-data frontier. Repeated receivers may share the lending
    // limit below, but do not identify a finite metadata address.
    pub(crate) fn fixed_data_receiver(
        &self,
        signature: &Signature,
        source: &Incoming,
    ) -> Option<Incoming> {
        let (receiver, path) = source.storage()?;
        // Qualify the LAST receiver, not an enclosing reference that can
        // be shed by extracting an intervening descriptor.
        self.fixed_data_frontier(signature, &receiver, &path)
            .then_some(receiver)
    }

    // Different receivers with the same rigid storage origin obey the same
    // lending limit. Their installed fixed-data frontiers remain compatible:
    // a child of current storage cannot reach any frontier's data origin, and
    // a detached suspended parent cannot be installed beside its child.
    // Repeated receivers obey the same limit for every coexisting occurrence.
    // This groups access obligations, not addresses or receiver identities.
    // Borrowing referents and opaque T obey the same acquisition/lease rules;
    // metadata address separation remains a stricter, independent query.
    pub(crate) fn joint_storage_origin(
        &self,
        signature: &Signature,
        source: &Incoming,
    ) -> Option<super::origins::Origin> {
        let (receiver, path) = source.storage()?;
        let origin = self.storage_lending_origin(signature, &receiver, &path)?;
        let bounds = &signature.bounds;
        // Normalize only declaration-proved equivalence. Equal caller
        // substitutions cannot strengthen the checked interface.
        bounds
            .iter()
            .flat_map(|(a, b)| [a, b])
            .chain([origin])
            .filter(|other| bounds.outlives(origin, *other) && bounds.outlives(*other, origin))
            .min()
    }

    // An owned long result cannot retain a child of current storage without
    // the last receiver's lease reaching its origin. Detaching a descriptor can
    // supply such a result, but cannot reinstall its suspended parent. Check
    // these peers together on cleaned exits; this grants no outside readiness.
    // Keep each eligible class independent: checking a result against one
    // class neither erases nor establishes its obligation toward another.
    pub(crate) fn joint_result_origins(
        &self,
        signature: &Signature,
    ) -> std::collections::BTreeMap<
        Vec<Component>,
        std::collections::BTreeSet<super::origins::Origin>,
    > {
        let results = self
            .borrow_leaves(&signature.result)
            .into_iter()
            .filter_map(|(path, leaf)| {
                let Ty::Reference {
                    origin,
                    access: Access::Exclusive,
                    ..
                } = leaf.ty()
                else {
                    return None;
                };
                Some((path, origin))
            })
            .collect::<Vec<_>>();
        if results.is_empty() {
            return Default::default();
        }
        let groups = self
            .writable_slots(signature)
            .keys()
            .filter_map(|source| self.joint_storage_origin(signature, source))
            .collect::<std::collections::BTreeSet<_>>();
        results
            .into_iter()
            .filter_map(|(path, origin)| {
                let eligible = groups
                    .iter()
                    .copied()
                    .filter(|storage| !signature.bounds.outlives(*storage, origin))
                    .collect::<std::collections::BTreeSet<_>>();
                (!eligible.is_empty()).then_some((path, eligible))
            })
            .collect()
    }

    // A fresh invocation cannot lend receiver metadata into this fixed-data
    // frontier. Query rigid declaration bounds, never caller substitutions.
    // Stores still require ready values and reject actual self-retention.
    pub(crate) fn fixed_data_frontier(
        &self,
        signature: &Signature,
        receiver: &Incoming,
        path: &[Component],
    ) -> bool {
        let Ty::Reference {
            referent: storage, ..
        } = self.incoming_type(signature, receiver)
        else {
            return false;
        };
        let Ty::Reference { referent, .. } = self.component_type(&storage, path) else {
            return false;
        };
        !receiver.is_repeated()
            && !self.contains_borrow(&referent)
            && self
                .storage_lending_origin(signature, receiver, path)
                .is_some()
    }

    fn storage_lending_origin(
        &self,
        signature: &Signature,
        receiver: &Incoming,
        path: &[Component],
    ) -> Option<super::origins::Origin> {
        let Ty::Reference {
            origin: storage_origin,
            access: Access::Exclusive,
            referent: storage,
        } = self.incoming_type(signature, receiver)
        else {
            return None;
        };
        let Ty::Reference {
            origin,
            access: Access::Exclusive,
            ..
        } = self.component_type(&storage, path)
        else {
            return None;
        };
        (!signature.bounds.outlives(storage_origin, origin)).then_some(storage_origin)
    }

    pub(crate) fn incoming_type(&self, signature: &Signature, incoming: &Incoming) -> Ty {
        let mut ty = signature.params[incoming.parameter].ty.clone();
        for step in &incoming.route {
            ty = match (step, &ty) {
                (Step::Dereference, Ty::Reference { referent, .. }) => *referent.clone(),
                (Step::Component(component), _) => {
                    self.component_type(&ty, std::slice::from_ref(component))
                }
                _ => panic!("incoming route must follow its checked parameter type"),
            };
        }
        assert!(
            ty.borrow().is_some() || matches!(ty, Ty::Parameter(_)),
            "incoming source ends at a descriptor or whole family"
        );
        ty
    }
}

#[cfg(test)]
mod tests {
    use super::Incoming;
    use crate::ir::{
        CheckedProgram, Param, Record, Signature, Ty,
        borrowing::Component,
        loans::Access,
        origins::{Bounds, Origin, Owner},
    };

    #[test]
    fn joint_minimum_uses_rigid_last_receiver_bounds() {
        for (source, expected) in [
            (
                "fn touch[origin s,origin a](xs:mut[s] List[mut[a] i64])->void{}",
                true,
            ),
            (
                "fn touch[origin s,origin a](xs:mut[s] List[mut[a] i64])->void where origin s:a{}",
                false,
            ),
            (
                "fn touch[origin a](xs:mut[a] List[mut[a] i64])->void{}",
                false,
            ),
            (
                "fn touch[origin s,origin b,origin a](xs:mut[s] List[mut[a] i64])->void where origin s:b,origin b:a{}",
                false,
            ),
            (
                "fn touch[origin s](xs:mut[s] List[mut[static] i64])->void{}",
                true,
            ),
            (
                "fn touch[origin a](xs:mut[static] List[mut[a] i64])->void{}",
                false,
            ),
            (
                "struct Link[origin t,origin a]{items:mut[t] List[mut[a] i64]}\nfn touch[origin s,origin t,origin a](xs:mut[s] Link[origin t,origin a])->void{}",
                true,
            ),
            (
                "struct Link[origin t,origin a]{items:mut[t] List[mut[a] i64]}\nfn touch[origin s,origin t,origin a](xs:mut[s] Link[origin t,origin a])->void where origin t:a{}",
                false,
            ),
        ] {
            let program =
                crate::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
            let (function, _) = program
                .signatures
                .iter()
                .enumerate()
                .find(|(_, signature)| signature.name == "touch")
                .unwrap();
            let frontiers = program
                .writable_slots(&program.signatures[function])
                .into_keys()
                .filter(Incoming::is_repeated)
                .collect::<Vec<_>>();
            assert_eq!(frontiers.len(), 1, "{source}");
            assert_eq!(
                program
                    .fixed_data_receiver(&program.signatures[function], &frontiers[0])
                    .is_some(),
                expected,
                "{source}"
            );
        }
    }

    #[test]
    fn repeated_lending_limits_do_not_qualify_finite_metadata() {
        for (source, joint) in [
            (
                "fn touch[origin p,origin data](xs:List[mut[p] mut[data] i64])->void{}",
                true,
            ),
            (
                "fn touch[origin p,origin data](xs:List[mut[p] mut[data] i64])->void where origin p:data{}",
                false,
            ),
            (
                "fn touch[origin p,origin data](xs:List[mut[p] ref[data] i64])->void{}",
                false,
            ),
        ] {
            let program = crate::check_source(source).unwrap();
            let function = program
                .signatures
                .iter()
                .position(|signature| signature.name == "touch")
                .unwrap();
            let nested = program
                .writable_slots(&program.signatures[function])
                .into_keys()
                .filter(|source| {
                    source
                        .storage()
                        .is_some_and(|(receiver, _)| receiver.is_repeated())
                })
                .collect::<Vec<_>>();
            assert_eq!(nested.len(), 1, "{source}");
            assert!(
                program
                    .fixed_data_receiver(&program.signatures[function], &nested[0])
                    .is_none()
            );
            assert_eq!(
                program
                    .joint_storage_origin(&program.signatures[function], &nested[0])
                    .is_some(),
                joint,
                "{source}"
            );
        }
    }

    #[test]
    fn fixed_data_receivers_keep_addresses_separate_from_origin_groups() {
        for (source, same_receiver, same_group) in [
            (
                "struct Pair[origin a,origin b]{left:mut[a] i64,right:List[mut[b] i64]}\nfn touch[origin a,origin b](x:mut Pair[origin a,origin b])->void where origin a:b{}",
                true,
                true,
            ),
            (
                "struct Link[origin s,origin a]{left:mut[s] List[mut[a] i64],right:mut[s] List[mut[a] i64]}\nfn touch[origin s,origin a](x:mut Link[origin s,origin a])->void{}",
                false,
                true,
            ),
            (
                "fn touch[origin s,origin t,origin a](left:mut[s] mut[a] i64,right:mut[t] mut[a] i64)->void{}",
                false,
                false,
            ),
            (
                "fn touch[origin s,origin a,origin b](left:mut[s] mut[a] i64,right:mut[s] mut[b] u8)->void{}",
                false,
                true,
            ),
            (
                "fn touch[origin s,origin t,origin a](left:mut[s] mut[a] i64,right:mut[t] mut[a] i64)->void where origin s:t,origin t:s{}",
                false,
                true,
            ),
        ] {
            let program = crate::check_source(source).unwrap();
            let function = program
                .signatures
                .iter()
                .position(|signature| signature.name == "touch")
                .unwrap();
            let frontiers = program.writable_slots(&program.signatures[function]);
            let receivers = frontiers
                .keys()
                .filter_map(|source| {
                    program.fixed_data_receiver(&program.signatures[function], source)
                })
                .collect::<Vec<_>>();
            let groups = frontiers
                .keys()
                .filter(|source| {
                    program
                        .fixed_data_receiver(&program.signatures[function], source)
                        .is_some()
                })
                .filter_map(|source| {
                    program.joint_storage_origin(&program.signatures[function], source)
                })
                .collect::<Vec<_>>();
            assert_eq!(receivers.len(), 2, "{source}");
            assert_eq!(groups.len(), 2, "{source}");
            assert_eq!(receivers[0] == receivers[1], same_receiver, "{source}");
            assert_eq!(groups[0] == groups[1], same_group, "{source}");
        }
    }

    #[test]
    fn long_result_peers_follow_rigid_last_receiver_bounds() {
        for (source, qualified) in [
            (
                "fn probe[origin s,origin d](slot:mut[s] mut[d] i64)->mut[d] i64{loop{}}",
                true,
            ),
            (
                "fn probe[origin s,origin d](slot:mut[s] mut[d] i64)->mut[s] i64{loop{}}",
                false,
            ),
            (
                "fn probe[origin s,origin d,origin r,origin b](slot:mut[s] mut[d] i64)->mut[r] i64 where origin s:b,origin b:r{loop{}}",
                false,
            ),
            (
                "fn probe[origin s,origin d](slot:mut[s] mut[d] i64)->mut[static] i64{loop{}}",
                true,
            ),
            (
                "fn probe[origin d](slot:mut[static] mut[d] i64)->mut[d] i64{loop{}}",
                false,
            ),
            (
                "fn probe[origin s,origin t,origin d](a:mut[s] mut[d] i64,b:mut[t] mut[d] i64)->mut[d] i64{loop{}}",
                true,
            ),
            (
                "fn probe[origin s,origin t,origin d](a:mut[s] mut[d] i64,b:mut[t] mut[d] i64)->mut[d] i64 where origin s:t,origin t:s{loop{}}",
                true,
            ),
            (
                "struct Link[origin last,origin d]{slot:mut[last] mut[d] i64}\nfn probe[origin outer,origin last,origin d,origin r](link:mut[outer] Link[origin last,origin d])->mut[r] i64 where origin last:r{loop{}}",
                true,
            ),
            (
                "struct Slot[origin d]{item:mut[d] i64}\nfn probe[origin s,origin d,origin r](slot:mut[s] Slot[origin d])->mut[r] Slot[origin d] where origin d:r{loop{}}",
                true,
            ),
            (
                "fn probe[origin s,origin d,T](slot:mut[s] Option[mut[d] Slice[T]])->mut[d] T{loop{}}",
                true,
            ),
        ] {
            let program =
                crate::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
            let function = program
                .signatures
                .iter()
                .position(|signature| signature.name == "probe")
                .unwrap();
            assert_eq!(
                program
                    .joint_result_origins(&program.signatures[function])
                    .contains_key(&[][..]),
                qualified,
                "{source}"
            );
        }
    }

    #[test]
    fn generic_joint_frontiers_do_not_establish_metadata_separation_or_ghost_data() {
        for body in ["loop{}", "None[never].unwrap()"] {
            let source = format!(
                "fn ghost[origin s,origin d,T](slot:mut[s] Option[mut[d] Slice[T]])->Option[mut[d] T]{{{body}}};fn main()->i64{{0}}"
            );
            let program = crate::check_source(&source).unwrap();
            let function = program
                .signatures
                .iter()
                .position(|signature| signature.name == "ghost")
                .unwrap();
            let signature = &program.signatures[function];
            let slots = program.writable_slots(signature);
            assert!(!slots.is_empty());
            let frontiers = slots
                .iter()
                .filter(|(_, ty)| ty.borrow().is_some())
                .collect::<Vec<_>>();
            assert_eq!(frontiers.len(), 1);
            for (source, _) in frontiers {
                assert!(program.joint_storage_origin(signature, source).is_some());
                assert!(program.fixed_data_receiver(signature, source).is_none());
            }
            assert!(!program.joint_result_origins(signature).is_empty());
            let guarantees = &program.functions[function].capabilities;
            assert!(guarantees.data.is_empty());
            assert!(guarantees.data_when_present.is_empty());
            assert!(guarantees.derived.is_empty());
        }
    }

    #[test]
    fn standalone_contract_preserves_each_descriptor_origin() {
        let origin = |owner, index| Origin::Parameter { owner, index };
        let outer = origin(Owner::Function(0), 0);
        let middle = origin(Owner::Function(0), 1);
        let inner = origin(Owner::Function(0), 2);
        let mut bounds = Bounds::default();
        bounds.require(inner, middle);
        bounds.require(middle, outer);
        let mut signature = Signature {
            implementation: None,
            lexical_implementation: None,
            list_operation: None,
            name: "f".into(),
            parameters: crate::ir::parameters::Parameters {
                types: vec![],
                origins: vec!["outer".into(), "middle".into(), "inner".into()],
                order: (0..3)
                    .map(crate::ir::parameters::Parameter::Origin)
                    .collect(),
                ..Default::default()
            },
            type_requirements: vec![],
            bounds,
            params: vec![Param {
                default: None,
                name: "row".into(),
                mutable: false,
                ty: Ty::Reference {
                    origin: outer,
                    access: Access::Shared,
                    referent: Box::new(Ty::Record(
                        0,
                        vec![
                            crate::ir::parameters::Argument::Origin(middle),
                            crate::ir::parameters::Argument::Origin(inner),
                        ],
                    )),
                },
            }],
            result: Ty::Unit,
        };
        let program = CheckedProgram {
            implementations: vec![],
            alias_parameters: vec![],
            records: vec![Record {
                module: 0,
                name: "Row".into(),
                parameters: crate::ir::parameters::Parameters {
                    types: vec![],
                    origins: vec!["middle".into(), "inner".into()],
                    order: (0..2)
                        .map(crate::ir::parameters::Parameter::Origin)
                        .collect(),
                    ..Default::default()
                },
                type_requirements: vec![],
                marker: false,
                copy_marker: true,
                bounds: Bounds::default(),
                fields: vec![crate::ir::Field {
                    name: "piece".into(),
                    public: false,
                    ty: Ty::Reference {
                        origin: origin(Owner::Record(0), 0),
                        access: Access::Shared,
                        referent: Box::new(Ty::ByteView(origin(Owner::Record(0), 1))),
                    },
                }],
                destructor: None,
                inhabited: true,
                copyable: true,
                needs_drop: false,
                has_drop_hook: false,
                contains_borrow: true,
                must_use: false,
            }],
            enums: vec![],
            signatures: vec![],
            trait_signatures: vec![],
            traits: Default::default(),
            functions: vec![],
            entry: None,
            warnings: vec![],
        };
        let storage = Incoming::new(0, vec![]);
        let piece = storage.contents(&[Component::Field(0)]);
        let view = piece.contents(&[]);
        for (source, expected) in [(&storage, outer), (&piece, middle), (&view, inner)] {
            assert_eq!(
                program
                    .incoming_type(&signature, source)
                    .borrow()
                    .unwrap()
                    .0,
                expected
            );
        }
        assert_eq!(
            program.incoming_type(&signature, &view),
            Ty::ByteView(inner)
        );
        assert!(signature.bounds.outlives(inner, outer));
        assert!(!signature.bounds.outlives(outer, inner));
        assert_ne!(storage, piece);
        assert_ne!(piece, view);
        assert!(program.writable_slots(&signature).is_empty());
        let mut program = program;
        let Ty::Reference { access, .. } = &mut signature.params[0].ty else {
            unreachable!()
        };
        *access = Access::Exclusive;
        assert_eq!(
            program
                .writable_slots(&signature)
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            vec![piece.clone()]
        );
        let Ty::Reference { access, .. } = &mut program.records[0].fields[0].ty else {
            unreachable!()
        };
        *access = Access::Exclusive;
        let slots = program.writable_slots(&signature);
        assert_eq!(
            slots.keys().cloned().collect::<Vec<_>>(),
            vec![piece.clone(), view.clone()]
        );
        assert_eq!(
            piece.storage(),
            Some((storage.clone(), vec![Component::Field(0)]))
        );
        assert_eq!(view.storage(), Some((piece, vec![])));
        assert_eq!(storage.storage(), None);
        let Ty::Reference { access, .. } = &mut signature.params[0].ty else {
            unreachable!()
        };
        *access = Access::Shared;
        signature.params[0].mutable = true;
        assert!(program.writable_slots(&signature).is_empty());
    }
}
