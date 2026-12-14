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
            ("extend", "try_extend", Extend),
            ("append", "try_append", Append),
        ] {
            let mut inputs = Vec::new();
            let mutates = matches!(op, Reserve | Resize | Extend | Append);
            if mutates {
                inputs.push(("self", Mut, list.clone()));
            }
            inputs.push(match op {
                Append => ("other", Mut, list.clone()),
                Extend => ("items", Read, Type::Span(Box::new(elem.clone()))),
                Reserve => ("additional", Read, Type::Int),
                _ => ("n", Read, Type::Int),
            });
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
                if matches!(op, Filled | Resize | Extend) {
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

    pub(super) fn register_sequence_traits(&mut self) {
        let b = self.checked.builtins;
        let count = GenericParam {
            name: "N".into(),
            bounds: vec![],
            implicit: false,
            const_ty: Some(Type::Int),
            default: None,
        };
        let item = Box::new(Type::Param(0));
        let array = Type::Array {
            elem: item.clone(),
            len: Box::new(count.argument(1)),
        };
        let list = Type::List(item.clone());
        for owner in [
            array,
            Type::Span(item.clone()),
            Type::MutSpan(item),
            list.clone(),
        ] {
            let generics = |bound| {
                let mut params = vec![GenericParam {
                    name: "T".into(),
                    bounds: vec![io::trait_ref(bound)],
                    implicit: false,
                    const_ty: None,
                    default: None,
                }];
                if matches!(owner, Type::Array { .. }) {
                    params.push(count.clone());
                }
                if owner == list {
                    params[0].bounds.push(io::trait_ref(b.storable_trait));
                }
                GenericParams {
                    params,
                    predicates: vec![],
                }
            };
            self.collection_method(
                owner.clone(),
                generics(b.order_trait),
                b.order_trait,
                r#"fn body() {
                for i in 0..min(self.len(), other.len()) {
                    let order = self[i].cmp(other[i])
                    if order != .Equal { return order }
                }
                self.len().cmp(other.len())
            }"#,
            );
            self.collection_method(
                owner.clone(),
                generics(b.partial_order_trait),
                b.partial_order_trait,
                r#"fn body() {
                for i in 0..min(self.len(), other.len()) {
                    let Some(order) = self[i].partial_cmp(other[i]) else { return None }
                    if order != .Equal { return Some(order) }
                }
                Some(self.len().cmp(other.len()))
            }"#,
            );
            if !matches!(owner, Type::Array { .. }) {
                self.collection_method(
                    owner.clone(),
                    generics(b.hash_trait),
                    b.hash_trait,
                    r#"fn body() {
                    self.len().hash(mut hasher)
                    for i in 0..self.len() { self[i].hash(mut hasher) }
                }"#,
                );
            }
            if owner == list {
                let bounds = generics(b.clone_trait);
                self.collection_method(
                    list.clone(),
                    bounds,
                    b.clone_trait,
                    r#"fn body() {
                    var out = List[T].with_capacity(self.len())
                    for i in 0..self.len() { out.push(self[i].clone()) }
                    take out
                }"#,
                );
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
