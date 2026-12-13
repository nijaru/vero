use super::*;

impl Checker<'_> {
    pub(super) fn register_list(&mut self) {
        use ListOp::*;
        use ParamIntent::{Mut, Read, Take};

        let elem = Type::Param(0);
        let list = Type::List(Box::new(elem.clone()));
        let allocation_error = Type::Enum(self.checked.builtins.allocation_error_enum, vec![]);
        for (name, fallible, op) in [
            ("with_capacity", "try_with_capacity", WithCapacity),
            ("filled", "try_filled", Filled),
            ("reserve", "try_reserve", Reserve),
            ("resize", "try_resize", Resize),
        ] {
            let mut inputs = Vec::new();
            let mutates = matches!(op, Reserve | Resize);
            if mutates {
                inputs.push(("self", Mut, list.clone()));
            }
            inputs.push((
                if op == Reserve { "additional" } else { "n" },
                Read,
                Type::Int,
            ));
            if matches!(op, Filled | Resize) {
                inputs.push(("value", Read, elem.clone()));
            }
            for (method, error) in [(name, None), (fallible, Some(allocation_error.clone()))] {
                self.register_container_intrinsic(
                    method,
                    list.clone(),
                    Some("T"),
                    inputs.clone(),
                    if mutates { Type::Void } else { list.clone() },
                    error,
                    vec![],
                    BuiltinOp::List(op),
                );
                if matches!(op, Filled | Resize) {
                    self.require_copy_element();
                }
            }
        }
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
                Type::Option(Box::new(elem.clone())),
                None,
            ),
            (
                "clear",
                Clear,
                vec![("self", Mut, list.clone())],
                Type::Void,
                None,
            ),
            (
                "truncate",
                Truncate,
                vec![("self", Mut, list.clone()), ("new_len", Read, Type::Int)],
                Type::Void,
                None,
            ),
            (
                "swap_remove",
                SwapRemove,
                vec![("self", Mut, list.clone()), ("index", Read, Type::Int)],
                elem,
                None,
            ),
            (
                "try_append",
                TryAppend,
                vec![("self", Mut, list.clone()), ("other", Mut, list.clone())],
                Type::Void,
                Some(allocation_error),
            ),
            (
                "append",
                Append,
                vec![("self", Mut, list.clone()), ("other", Mut, list.clone())],
                Type::Void,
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
                self.require_copy_element();
            }
        }
    }

    fn require_copy_element(&mut self) {
        // This is a requirement of the operation, not of List itself. Keep
        // resize visible on non-Copy lists so the call reports the missing bound.
        let copy = TraitRef {
            trait_id: self.checked.builtins.copy_trait,
            args: vec![],
        };
        self.checked
            .functions
            .last_mut()
            .unwrap()
            .generics
            .predicates
            .push((Type::Param(0), vec![copy]));
    }
}
