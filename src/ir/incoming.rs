use super::{CheckedProgram, Passing, Ty, borrowing::Component, loans::Access};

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
                _ if self.contains_borrow(&ty) => pending.extend(
                    self.destruction(&ty)
                        .contents
                        .components()
                        .map(|(_, child)| child),
                ),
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
        function: usize,
    ) -> std::collections::BTreeMap<Incoming, Ty> {
        self.signatures[function]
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
        function: usize,
        source: &Incoming,
    ) -> Option<Incoming> {
        let (receiver, path) = source.storage()?;
        // Qualify the LAST receiver, not an enclosing reference that can
        // be shed by extracting an intervening descriptor.
        self.fixed_data_frontier(function, &receiver, &path)
            .then_some(receiver)
    }

    // Different receivers with the same rigid storage origin obey the same
    // lending limit. Their installed fixed-data frontiers remain compatible:
    // a child of current storage cannot reach any frontier's data origin, and
    // a detached suspended parent cannot be installed beside its child.
    // Repeated receivers obey the same limit for every coexisting occurrence.
    // This groups access obligations, not addresses or receiver identities.
    pub(crate) fn joint_storage_origin(
        &self,
        function: usize,
        source: &Incoming,
    ) -> Option<super::origins::Origin> {
        let (receiver, path) = source.storage()?;
        let origin = self.fixed_data_lending_origin(function, &receiver, &path)?;
        let bounds = &self.signatures[function].bounds;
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
    // Keep unrelated eligible classes conservative rather than conflating them.
    pub(crate) fn joint_result_origins(
        &self,
        function: usize,
    ) -> std::collections::BTreeMap<Vec<Component>, super::origins::Origin> {
        let signature = &self.signatures[function];
        let results = self
            .borrow_leaves(&signature.result)
            .into_iter()
            .filter_map(|(path, leaf)| {
                let Ty::Reference {
                    origin,
                    access: Access::Exclusive,
                    referent,
                } = leaf.ty()
                else {
                    return None;
                };
                (!self.contains_borrow(&referent)).then_some((path, origin))
            })
            .collect::<Vec<_>>();
        if results.is_empty() {
            return Default::default();
        }
        let groups = self
            .writable_slots(function)
            .keys()
            .filter_map(|source| self.joint_storage_origin(function, source))
            .collect::<std::collections::BTreeSet<_>>();
        results
            .into_iter()
            .filter_map(|(path, origin)| {
                let mut eligible = groups
                    .iter()
                    .copied()
                    .filter(|storage| !signature.bounds.outlives(*storage, origin));
                let storage = eligible.next()?;
                eligible.next().is_none().then_some((path, storage))
            })
            .collect()
    }

    // A fresh invocation cannot lend receiver metadata into this fixed-data
    // frontier. Query rigid declaration bounds, never caller substitutions.
    // Stores still require ready values and reject actual self-retention.
    pub(crate) fn fixed_data_frontier(
        &self,
        function: usize,
        receiver: &Incoming,
        path: &[Component],
    ) -> bool {
        !receiver.is_repeated()
            && self
                .fixed_data_lending_origin(function, receiver, path)
                .is_some()
    }

    fn fixed_data_lending_origin(
        &self,
        function: usize,
        receiver: &Incoming,
        path: &[Component],
    ) -> Option<super::origins::Origin> {
        let Ty::Reference {
            origin: storage_origin,
            access: Access::Exclusive,
            referent: storage,
        } = self.incoming_type(function, receiver)
        else {
            return None;
        };
        let Ty::Reference {
            origin,
            access: Access::Exclusive,
            referent,
        } = self.component_type(&storage, path)
        else {
            return None;
        };
        (!self.contains_borrow(&referent)
            && !self.signatures[function]
                .bounds
                .outlives(storage_origin, origin))
        .then_some(storage_origin)
    }

    pub(crate) fn incoming_type(&self, function: usize, incoming: &Incoming) -> Ty {
        let mut ty = self.signatures[function].params[incoming.parameter]
            .ty
            .clone();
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
                "fn touch['s,'a](xs:&'s mut List[&'a mut I64])->Unit{}",
                true,
            ),
            (
                "fn touch['s,'a](xs:&'s mut List[&'a mut I64])->Unit where 's:'a{}",
                false,
            ),
            ("fn touch['a](xs:&'a mut List[&'a mut I64])->Unit{}", false),
            (
                "fn touch['s,'b,'a](xs:&'s mut List[&'a mut I64])->Unit where 's:'b,'b:'a{}",
                false,
            ),
            (
                "fn touch['s](xs:&'s mut List[&'static mut I64])->Unit{}",
                true,
            ),
            (
                "fn touch['a](xs:&'static mut List[&'a mut I64])->Unit{}",
                false,
            ),
            (
                "struct Link['t,'a]{items:&'t mut List[&'a mut I64]}\nfn touch['s,'t,'a](xs:&'s mut Link['t,'a])->Unit{}",
                true,
            ),
            (
                "struct Link['t,'a]{items:&'t mut List[&'a mut I64]}\nfn touch['s,'t,'a](xs:&'s mut Link['t,'a])->Unit where 't:'a{}",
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
                .writable_slots(function)
                .into_keys()
                .filter(Incoming::is_repeated)
                .collect::<Vec<_>>();
            assert_eq!(frontiers.len(), 1, "{source}");
            assert_eq!(
                program
                    .fixed_data_receiver(function, &frontiers[0])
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
                "fn touch['p,'data](xs:List[&'p mut &'data mut I64])->Unit{}",
                true,
            ),
            (
                "fn touch['p,'data](xs:List[&'p mut &'data mut I64])->Unit where 'p:'data{}",
                false,
            ),
            (
                "fn touch['p,'data](xs:List[&'p mut &'data I64])->Unit{}",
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
                .writable_slots(function)
                .into_keys()
                .filter(|source| {
                    source
                        .storage()
                        .is_some_and(|(receiver, _)| receiver.is_repeated())
                })
                .collect::<Vec<_>>();
            assert_eq!(nested.len(), 1, "{source}");
            assert!(program.fixed_data_receiver(function, &nested[0]).is_none());
            assert_eq!(
                program.joint_storage_origin(function, &nested[0]).is_some(),
                joint,
                "{source}"
            );
        }
    }

    #[test]
    fn fixed_data_receivers_keep_addresses_separate_from_origin_groups() {
        for (source, same_receiver, same_group) in [
            (
                "struct Pair['a,'b]{left:&'a mut I64,right:List[&'b mut I64]}\nfn touch['a,'b](x:&mut Pair['a,'b])->Unit where 'a:'b{}",
                true,
                true,
            ),
            (
                "struct Link['s,'a]{left:&'s mut List[&'a mut I64],right:&'s mut List[&'a mut I64]}\nfn touch['s,'a](x:&mut Link['s,'a])->Unit{}",
                false,
                true,
            ),
            (
                "fn touch['s,'t,'a](left:&'s mut &'a mut I64,right:&'t mut &'a mut I64)->Unit{}",
                false,
                false,
            ),
            (
                "fn touch['s,'a,'b](left:&'s mut &'a mut I64,right:&'s mut &'b mut U8)->Unit{}",
                false,
                true,
            ),
            (
                "fn touch['s,'t,'a](left:&'s mut &'a mut I64,right:&'t mut &'a mut I64)->Unit where 's:'t,'t:'s{}",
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
            let frontiers = program.writable_slots(function);
            let receivers = frontiers
                .keys()
                .filter_map(|source| program.fixed_data_receiver(function, source))
                .collect::<Vec<_>>();
            let groups = frontiers
                .keys()
                .filter_map(|source| program.joint_storage_origin(function, source))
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
                "fn probe['s,'d](slot:&'s mut &'d mut I64)->&'d mut I64{loop{}}",
                true,
            ),
            (
                "fn probe['s,'d](slot:&'s mut &'d mut I64)->&'s mut I64{loop{}}",
                false,
            ),
            (
                "fn probe['s,'d,'r,'b](slot:&'s mut &'d mut I64)->&'r mut I64 where 's:'b,'b:'r{loop{}}",
                false,
            ),
            (
                "fn probe['s,'d](slot:&'s mut &'d mut I64)->&'static mut I64{loop{}}",
                true,
            ),
            (
                "fn probe['d](slot:&'static mut &'d mut I64)->&'d mut I64{loop{}}",
                false,
            ),
            (
                "fn probe['s,'t,'d](a:&'s mut &'d mut I64,b:&'t mut &'d mut I64)->&'d mut I64{loop{}}",
                false,
            ),
            (
                "fn probe['s,'t,'d](a:&'s mut &'d mut I64,b:&'t mut &'d mut I64)->&'d mut I64 where 's:'t,'t:'s{loop{}}",
                true,
            ),
            (
                "struct Link['last,'d]{slot:&'last mut &'d mut I64}\nfn probe['outer,'last,'d,'r](link:&'outer mut Link['last,'d])->&'r mut I64 where 'last:'r{loop{}}",
                false,
            ),
            (
                "struct Slot['d]{item:&'d mut I64}\nfn probe['s,'d,'r](slot:&'s mut Slot['d])->&'r mut Slot['d] where 'd:'r{loop{}}",
                false,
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
                program.joint_result_origins(function).contains_key(&[][..]),
                qualified,
                "{source}"
            );
        }
    }

    #[test]
    fn incoming_routes_preserve_each_descriptor_origin() {
        let origin = |owner, index| Origin::Parameter { owner, index };
        let outer = origin(Owner::Function(0), 0);
        let middle = origin(Owner::Function(0), 1);
        let inner = origin(Owner::Function(0), 2);
        let mut bounds = Bounds::default();
        bounds.require(inner, middle);
        bounds.require(middle, outer);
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
            signatures: vec![Signature {
                implementation: None,
                name: "f".into(),
                parameters: crate::ir::parameters::Parameters {
                    types: vec![],
                    origins: vec!["outer".into(), "middle".into(), "inner".into()],
                    order: (0..3)
                        .map(crate::ir::parameters::Parameter::Origin)
                        .collect(),
                },
                type_requirements: vec![],
                bounds,
                params: vec![Param {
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
            }],
            functions: vec![],
            entry: None,
            warnings: vec![],
        };
        let storage = Incoming::new(0, vec![]);
        let piece = storage.contents(&[Component::Field(0)]);
        let view = piece.contents(&[]);
        for (source, expected) in [(&storage, outer), (&piece, middle), (&view, inner)] {
            assert_eq!(
                program.incoming_type(0, source).borrow().unwrap().0,
                expected
            );
        }
        assert_eq!(program.incoming_type(0, &view), Ty::ByteView(inner));
        assert!(program.signatures[0].bounds.outlives(inner, outer));
        assert!(!program.signatures[0].bounds.outlives(outer, inner));
        assert_ne!(storage, piece);
        assert_ne!(piece, view);
        assert!(program.writable_slots(0).is_empty());
        let mut program = program;
        let Ty::Reference { access, .. } = &mut program.signatures[0].params[0].ty else {
            unreachable!()
        };
        *access = Access::Exclusive;
        assert_eq!(
            program
                .writable_slots(0)
                .keys()
                .cloned()
                .collect::<Vec<_>>(),
            vec![piece.clone()]
        );
        let Ty::Reference { access, .. } = &mut program.records[0].fields[0].ty else {
            unreachable!()
        };
        *access = Access::Exclusive;
        let slots = program.writable_slots(0);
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
        let Ty::Reference { access, .. } = &mut program.signatures[0].params[0].ty else {
            unreachable!()
        };
        *access = Access::Shared;
        program.signatures[0].params[0].mutable = true;
        assert!(program.writable_slots(0).is_empty());
    }
}
