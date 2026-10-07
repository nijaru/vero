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
            records: vec![Record {
                name: "Row".into(),
                origins: vec!["middle".into(), "inner".into()],
                bounds: Bounds::default(),
                fields: vec![(
                    "piece".into(),
                    Ty::Reference {
                        origin: origin(Owner::Record(0), 0),
                        access: Access::Shared,
                        referent: Box::new(Ty::View(origin(Owner::Record(0), 1))),
                    },
                )],
                copyable: true,
                needs_drop: false,
                contains_borrow: true,
            }],
            enums: vec![],
            signatures: vec![Signature {
                name: "f".into(),
                origins: vec!["outer".into(), "middle".into(), "inner".into()],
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
            entry: 0,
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
        assert_eq!(program.incoming_type(0, &view), Ty::View(inner));
        assert!(program.signatures[0].bounds.outlives(inner, outer));
        assert!(!program.signatures[0].bounds.outlives(outer, inner));
        assert_ne!(storage, piece);
        assert_ne!(piece, view);
    }
}
