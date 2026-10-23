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
                if query == Schema::Result && component.contains(&Component::Element) {
                    continue;
                }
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
