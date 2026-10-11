use super::{CheckedProgram, Ty, borrowing::Component};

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

impl CheckedProgram {
    // One typed schema for continuing caller slots, including storage reached
    // through entitled exclusive descriptors. A readonly route never becomes
    // writable merely because a deeper descriptor has exclusive access.
    pub(crate) fn writable_slots(
        &self,
        function: usize,
    ) -> std::collections::BTreeMap<Incoming, Ty> {
        let mut slots = std::collections::BTreeMap::new();
        let mut pending = self.signatures[function]
            .params
            .iter()
            .enumerate()
            .map(|(parameter, declaration)| {
                (
                    Incoming::new(parameter, vec![]),
                    declaration.ty.clone(),
                    matches!(
                        declaration.passing,
                        super::Passing::Take | super::Passing::Exclusive
                    ),
                    declaration.passing == super::Passing::Exclusive,
                )
            })
            .collect::<Vec<_>>();
        while let Some((base, ty, entitled, writable)) = pending.pop() {
            for (path, leaf) in self.borrow_components(&ty) {
                let mut source = base.clone();
                source.route.extend(path.into_iter().map(Step::Component));
                if writable {
                    slots.insert(source.clone(), leaf.clone());
                }
                if entitled
                    && let Ty::Reference {
                        access: super::loans::Access::Exclusive,
                        referent,
                        ..
                    } = leaf
                {
                    pending.push((source.contents(&[]), *referent, true, true));
                }
            }
        }
        slots
    }

    pub(crate) fn incoming_type(&self, function: usize, incoming: &Incoming) -> Ty {
        let mut ty = self.signatures[function].params[incoming.parameter]
            .ty
            .clone();
        for step in &incoming.route {
            ty = match (step, &ty) {
                (Step::Dereference, Ty::Reference { referent, .. }) => *referent.clone(),
                (Step::Component(Component::Field(field)), Ty::Record(..)) => {
                    self.field_type(&ty, *field)
                }
                (Step::Component(Component::Variant(variant)), Ty::Enum(..)) => self
                    .variant_type(&ty, *variant)
                    .expect("incoming route selects a payload"),
                (Step::Component(Component::Variant(0)), Ty::Result(ok, _)) => *ok.clone(),
                (Step::Component(Component::Variant(1)), Ty::Result(_, error)) => *error.clone(),
                (Step::Component(Component::Element), Ty::List(item)) => *item.clone(),
                _ => panic!("incoming route must follow its checked parameter type"),
            };
        }
        assert!(ty.borrow().is_some(), "incoming source is a descriptor");
        ty
    }
}

#[cfg(test)]
mod tests {
    use super::Incoming;
    use crate::ir::{
        CheckedProgram, Param, Passing, Record, Signature, Ty,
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
            alias_origins: vec![],
            records: vec![Record {
                module: 0,
                name: "Row".into(),
                origins: vec!["middle".into(), "inner".into()],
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
                origins: vec!["outer".into(), "middle".into(), "inner".into()],
                explicit_origins: 0..3,
                bounds,
                params: vec![Param {
                    name: "row".into(),
                    passing: Passing::ReadCopy,
                    mutable: false,
                    ty: Ty::Reference {
                        origin: outer,
                        access: Access::Shared,
                        referent: Box::new(Ty::Record(0, vec![middle, inner])),
                    },
                }],
                result: Ty::Unit,
            }],
            functions: vec![],
            entry: None,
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
        program.signatures[0].params[0].passing = Passing::Take;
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
        program.signatures[0].params[0].passing = Passing::Shared;
        assert!(program.writable_slots(0).is_empty());
        program.signatures[0].params[0].passing = Passing::Exclusive;
        assert!(program.writable_slots(0).contains_key(&storage));
    }
}
