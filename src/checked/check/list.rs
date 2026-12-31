use super::io::{io_function, params, trait_ref};
use super::*;

fn elements(param: usize) -> DependencySource {
    DependencySource::inherited(param, vec![LoanProjection::Index(None)])
}

impl Checker<'_> {
    pub(super) fn register_list(&mut self) {
        use ListOp::*;
        use ParamIntent::{Mut, Read};

        let elem = Type::Param(0);
        let list = Type::List(Box::new(elem.clone()));
        let allocation_error = Type::Enum(self.checked.builtins.allocation_error_enum, vec![]);
        for (name, op) in [
            ("filled", Filled),
            ("resize", Resize),
            ("extend", Extend),
            ("extend_reserved", ExtendReserved),
            ("append", Append),
        ] {
            let mut inputs = Vec::new();
            let mutates = op != Filled;
            if mutates {
                inputs.push(("self", Mut, list.clone()));
            }
            inputs.push(match op {
                Append => ("other", Mut, list.clone()),
                Extend | ExtendReserved => (
                    "items",
                    ParamIntent::RangeRead,
                    Type::Span(Box::new(elem.clone())),
                ),
                _ => ("n", Read, Type::Int),
            });
            if matches!(op, Filled | Resize) {
                inputs.push(("value", Read, elem.clone()));
            }
            let id = self.register_container_intrinsic(
                name,
                list.clone(),
                Some("T"),
                inputs,
                if mutates { Type::Void } else { list.clone() },
                (op != ExtendReserved).then(|| allocation_error.clone()),
                vec![],
                BuiltinOp::List(op),
            );
            let f = &mut self.checked.functions[id.0];
            match op {
                Filled => f.from_sources.push(DependencySource::inherited(1, vec![])),
                Resize => f.params[0]
                    .writeback_from
                    .push(DependencySource::inherited(2, vec![])),
                _ => f.params[0].writeback_from.push(elements(1)),
            }
            if op != Append {
                self.require_copy_element();
            }
        }
        for (name, op, inputs, ret, error) in [
            (
                "from",
                From,
                vec![(
                    "items",
                    ParamIntent::RangeRead,
                    Type::Span(Box::new(elem.clone())),
                )],
                list.clone(),
                Some(allocation_error),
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
                match op {
                    From | Pop | SwapRemove => vec![elements(0)],
                    _ => vec![],
                },
                BuiltinOp::List(op),
            );
            if op == From {
                self.require_copy_element();
            }
        }
    }

    pub(super) fn register_push_methods(&mut self) {
        let item = Type::Param(0);
        let deque = Type::Deque(Box::new(item.clone()));
        for (owner, name, param, op) in [
            (
                Type::List(Box::new(item.clone())),
                "push",
                "item",
                BuiltinOp::List(ListOp::PushRecover),
            ),
            (
                Type::Table(TableKind::Owned, Box::new(item.clone())),
                "push",
                "row",
                BuiltinOp::Table(TableOp::PushRecover),
            ),
            (
                deque.clone(),
                "push_front",
                "item",
                BuiltinOp::Deque(DequeOp::PushFrontRecover),
            ),
            (
                deque,
                "push_back",
                "item",
                BuiltinOp::Deque(DequeOp::PushBackRecover),
            ),
        ] {
            let id = self.register_item_insertion(
                owner.clone(),
                name,
                param,
                Type::Void,
                self.checked.builtins.allocation_error_enum,
                op,
            );
            if matches!(owner, Type::List(_)) {
                self.checked.builtins.list_push = id;
            }
        }
    }

    pub(super) fn register_item_insertion(
        &mut self,
        owner: Type,
        name: &str,
        param: &str,
        result: Type,
        error: EnumId,
        op: BuiltinOp,
    ) -> FnId {
        let item = Type::Param(0);
        let error = Type::Enum(error, vec![]);
        let recover = format!("{name}_recover");
        let inputs = vec![
            ("self", ParamIntent::Mut, owner.clone()),
            (param, ParamIntent::Take, item.clone()),
        ];
        let sequence = matches!(owner, Type::List(_) | Type::Deque(_));
        let bounds = io::binder(
            "T",
            if sequence {
                vec![]
            } else {
                vec![trait_ref(self.checked.builtins.storable_trait)]
            },
        );
        let id = self.register_intrinsic(
            &recover,
            Some(owner),
            1,
            bounds.clone(),
            inputs.clone(),
            result.clone(),
            Some(Type::Tuple(vec![error.clone(), item])),
            vec![],
            op,
        );
        let mut push = io_function(name, params(&inputs), result, Some(error));
        if sequence {
            let recover = &mut self.checked.functions[id.0];
            let item = DependencySource::inherited(1, vec![]);
            recover.params[0].writeback_from.push(item.clone());
            recover.from_sources.push(item.clone());
            push.params[0].writeback_from.push(item);
        }
        self.collection_body(
            push,
            bounds,
            &format!(
                "fn body() {{ return self.{recover}(take {param}) catch (err, _) => fail err }}"
            ),
        )
    }

    pub(super) fn collection_body(
        &mut self,
        mut f: CheckedFunction,
        generics: GenericParams,
        source: &str,
    ) -> FnId {
        f.inherent_on = Some(f.params[0].ty.clone());
        f.impl_generic_count = generics.params.len();
        f.generics = generics;
        self.check_io_body(&mut f, source);
        self.push_io_function(f)
    }

    fn register_sequence_methods(&mut self, owner: &Type) {
        use ParamIntent::{Mut, Read, Take};
        let b = self.checked.builtins;
        let elem = Type::Param(0);
        let list = matches!(owner, Type::List(_));
        let bounds = |required: Option<TraitId>| GenericParams {
            params: vec![GenericParam {
                callable: None,
                name: "T".into(),
                bounds: vec![],
                implicit: false,
                const_ty: None,
                default: None,
            }],
            predicates: required
                .into_iter()
                .map(|id| (elem.clone(), vec![trait_ref(id)]))
                .collect(),
            ..Default::default()
        };
        let read = ("self", Read, owner.clone());
        let write = ("self", Mut, owner.clone());
        let copy = || bounds(Some(b.copy_trait));
        for (name, source) in [
            ("first", "fn body() { return self.get(0) }"),
            ("last", "fn body() { return self.get(self.len() - 1) }"),
        ] {
            let mut f = io_function(
                name,
                params(std::slice::from_ref(&read)),
                Type::Option(Box::new(elem.clone())),
                None,
            );
            f.from_sources.push(elements(0));
            self.collection_body(f, copy(), source);
        }
        self.collection_body(
            io_function(
                "binary_search",
                params(&[read.clone(), ("target", Read, elem.clone())]),
                Type::Int,
                Some(Type::Int),
            ),
            bounds(Some(b.order_trait)),
            r#"fn body() {
                var lo = 0
                var hi = self.len()
                for lo < hi {
                    let mid = lo + (hi - lo) / 2
                    let order = self[mid].cmp(target)
                    if order == .Equal { return mid }
                    if order == .Less { lo = mid + 1 } else { hi = mid }
                }
                fail lo
            }"#,
        );
        let predicate = io::callback(vec![(Read, elem.clone())], Type::Bool);
        if list {
            let allocation = Type::Enum(b.allocation_error_enum, vec![]);
            let mut insert = io_function(
                "insert",
                params(&[
                    write.clone(),
                    ("index", Read, Type::Int),
                    ("value", Take, elem.clone()),
                ]),
                Type::Void,
                Some(allocation),
            );
            insert.params[0]
                .writeback_from
                .push(DependencySource::inherited(2, vec![]));
            self.collection_body(
                insert,
                bounds(None),
                r#"fn body() {
                    var i = self.len()
                    assert(index >= 0 and index <= i)
                    self.push(take value)?
                    for i > index {
                        self.swap(i, i - 1)
                        i -= 1
                    }
                }"#,
            );
            let mut remove = io_function(
                "remove",
                params(&[write.clone(), ("index", Read, Type::Int)]),
                elem.clone(),
                None,
            );
            remove.from_sources.push(elements(0));
            self.collection_body(
                remove,
                bounds(None),
                r#"fn body() {
                    let last = self.len() - 1
                    assert(index >= 0 and index <= last)
                    for i in index..last { self.swap(i, i + 1) }
                    return self.swap_remove(last)
                }"#,
            );
            // Move survivors to the prefix. All rejected owners remain in the
            // initialized suffix, so truncate performs exactly their cleanup.
            self.collection_body(
                io_function(
                    "retain",
                    params(&[write, ("keep", Read, predicate)]),
                    Type::Void,
                    None,
                ),
                bounds(None),
                r#"fn body() {
                    var kept = 0
                    for i in 0..self.len() {
                        if keep(self[i]) {
                            if kept != i { self.swap(kept, i) }
                            kept += 1
                        }
                    }
                    self.truncate(kept)
                }"#,
            );
        } else {
            self.collection_body(
                io_function(
                    "position",
                    params(&[read, ("pred", Read, predicate)]),
                    Type::Option(Box::new(Type::Int)),
                    None,
                ),
                bounds(None),
                r#"fn body() {
                    for i in 0..self.len() { if pred(self[i]) { return Some(i) } }
                    return None
                }"#,
            );
        }
        if matches!(owner, Type::MutSpan(_)) {
            for (name, input, selector, source) in [
                (
                    "fill",
                    ("value", Read, elem.clone()),
                    vec![],
                    "fn body() { for i in 0..self.len() { self[i] = value } }",
                ),
                (
                    "copy_from",
                    (
                        "src",
                        ParamIntent::RangeRead,
                        Type::Span(Box::new(elem.clone())),
                    ),
                    vec![LoanProjection::Index(None)],
                    "fn body() { assert(self.len() == src.len()); for i in 0..self.len() { self[i] = src[i] } }",
                ),
            ] {
                let mut f = io_function(
                    name,
                    params(&[("self", Mut, owner.clone()), input]),
                    Type::Void,
                    None,
                );
                // Storable copies never carry a writeback loan, including when
                // the source is a temporary array. Views inherit their backing.
                let mut independent = copy();
                independent.params[0]
                    .bounds
                    .push(trait_ref(b.storable_trait));
                self.collection_body(f.clone(), independent, source);
                f.params[0]
                    .writeback_from
                    .push(DependencySource::inherited(1, selector));
                self.collection_body(f, copy(), source);
            }
        }
    }

    pub(super) fn register_sequence_traits(&mut self) {
        let b = self.checked.builtins;
        let count = GenericParam {
            callable: None,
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
                    callable: None,
                    name: "T".into(),
                    bounds: vec![io::trait_ref(bound)],
                    implicit: false,
                    const_ty: None,
                    default: None,
                }];
                if matches!(owner, Type::Array { .. }) {
                    params.push(count.clone());
                }
                GenericParams {
                    params,
                    ..Default::default()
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
                return self.len().cmp(other.len())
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
                return Some(self.len().cmp(other.len()))
            }"#,
            );
            if !matches!(owner, Type::Array { .. }) {
                self.register_sequence_methods(&owner);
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
