use super::*;

impl Checker<'_> {
    pub(super) fn register_list(&mut self) {
        use ListOp::*;
        use ParamIntent::{Mut, Read, Take};

        let elem = Type::Param(0);
        let list = Type::List(Box::new(elem.clone()));
        for (name, op, inputs, ret, error) in [
            ("new", New, vec![], list.clone(), None),
            (
                "from",
                From,
                vec![("items", Read, Type::Span(Box::new(elem.clone())))],
                list.clone(),
                None,
            ),
            (
                "push",
                Push,
                vec![("self", Mut, list.clone()), ("item", Take, elem.clone())],
                Type::Void,
                None,
            ),
            (
                "try_push",
                TryPush,
                vec![("self", Mut, list.clone()), ("item", Take, elem.clone())],
                Type::Void,
                Some(self.allocation_refusal(elem.clone())),
            ),
            (
                "pop",
                Pop,
                vec![("self", Mut, list.clone())],
                Type::Option(Box::new(elem)),
                None,
            ),
        ] {
            self.register_container_intrinsic(
                name,
                list.clone(),
                Some("T"),
                inputs,
                ret,
                error,
                vec![],
                BuiltinOp::List(op),
            );
            if op == From {
                self.checked.functions.last_mut().unwrap().generics.params[0]
                    .bounds
                    .push(TraitRef {
                        trait_id: self.checked.builtins.copy_trait,
                        args: vec![],
                    });
            }
        }
    }
}
