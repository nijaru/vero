use super::io::{io_function, params};
use super::*;
use ParamIntent::{Mut, Read, Take};

impl Checker<'_> {
    // Share List's checked sizing operations across owning collections. The
    // read-only form of Reserve queries capacity without requesting growth.
    fn register_capacity_methods(&mut self, owner: &Type, generics: &GenericParams) {
        let mut register = |name, op, inputs, result, fallible: bool| {
            let error =
                fallible.then(|| Type::Enum(self.checked.builtins.allocation_error_enum, vec![]));
            self.register_intrinsic(
                name,
                Some(owner.clone()),
                generics.params.len(),
                generics.clone(),
                inputs,
                result,
                error,
                vec![],
                BuiltinOp::List(op),
            );
        };
        register(
            "capacity",
            ListOp::Reserve,
            vec![("self", Read, owner.clone())],
            Type::Int,
            false,
        );
        if matches!(owner, Type::List(_)) {
            return; // List already registers the mutating and constructor forms.
        }
        for (ctor, reserve, fallible) in [
            ("with_capacity", "reserve", false),
            ("try_with_capacity", "try_reserve", true),
        ] {
            register(
                ctor,
                ListOp::WithCapacity,
                vec![("n", Read, Type::Int)],
                owner.clone(),
                fallible,
            );
            register(
                reserve,
                ListOp::Reserve,
                vec![
                    ("self", Mut, owner.clone()),
                    ("additional", Read, Type::Int),
                ],
                Type::Void,
                fallible,
            );
        }
    }

    pub(super) fn register_set_and_map_traversals(&mut self) {
        let b = self.checked.builtins;
        let generics = |map: bool| GenericParams {
            params: [
                (
                    if map { "K" } else { "T" },
                    vec![io::trait_ref(b.equal_trait), io::trait_ref(b.hash_trait)],
                ),
                ("V", vec![]),
            ]
            .into_iter()
            .take(if map { 2 } else { 1 })
            .map(|(name, bounds)| GenericParam {
                name: name.into(),
                bounds,
                implicit: false,
                const_ty: None,
                default: None,
            })
            .collect(),
            predicates: vec![],
        };
        let key = Type::Param(0);
        let value = Type::Param(1);
        let map = Type::map(key.clone(), value.clone());
        let map_args = vec![key.clone(), value.clone()];
        let pair = Type::Tuple(map_args.clone());
        let set_id = self.collection_wrapper(
            "Set",
            true,
            false,
            generics(false),
            Type::map(key.clone(), Type::Void),
        );
        self.checked.builtins.set_struct = set_id;
        let set = Type::Struct(set_id, vec![key.clone()]);
        let set_gen = generics(false);
        for (name, op, intent, ret, error) in [
            ("new", SetOp::New, None, set.clone(), None),
            ("len", SetOp::Len, Some(Read), Type::Int, None),
            ("contains", SetOp::Contains, Some(Read), Type::Bool, None),
            ("insert", SetOp::Insert, Some(Mut), Type::Bool, None),
            (
                "try_insert",
                SetOp::TryInsert,
                Some(Mut),
                Type::Bool,
                Some(self.allocation_refusal(key.clone())),
            ),
            (
                "remove",
                SetOp::Remove,
                Some(Mut),
                Type::Option(Box::new(key.clone())),
                None,
            ),
            ("eq", SetOp::Equal, Some(Read), Type::Bool, None),
        ] {
            let mut ps = intent
                .into_iter()
                .map(|i| ("self", i, set.clone()))
                .collect::<Vec<_>>();
            if !matches!(op, SetOp::New | SetOp::Len) {
                if op == SetOp::Equal {
                    ps.push(("other", Read, set.clone()));
                } else {
                    ps.push((
                        "item",
                        if matches!(op, SetOp::Insert | SetOp::TryInsert) {
                            Take
                        } else {
                            Read
                        },
                        key.clone(),
                    ));
                }
            }
            let mut f = io_function(name, params(&ps), ret, error);
            let equal = op == SetOp::Equal;
            f.generics = set_gen.clone();
            f.impl_generic_count = 1;
            let id = self.primitive(
                BuiltinOp::Set(op, None),
                (!equal).then_some(set.clone()),
                f,
                None,
            );
            if equal {
                self.collection_impl(set.clone(), io::trait_ref(b.equal_trait), id);
            }
        }
        let map_gen = generics(true);
        self.register_capacity_methods(&map, &map_gen);
        self.register_capacity_methods(&set, &set_gen);
        let mut unbounded = set_gen.clone();
        unbounded.params[0].bounds.clear();
        for owner in [
            Type::List(Box::new(key.clone())),
            Type::Deque(Box::new(key.clone())),
            Type::Table(TableKind::Owned, Box::new(key.clone())),
            Type::pool(PoolKind::Pool, key.clone()),
        ] {
            self.register_capacity_methods(&owner, &unbounded);
        }
        for (owner, item, visit, generics) in [
            (set, key.clone(), EntryVisit::Set, set_gen),
            (map.clone(), pair.clone(), EntryVisit::Pair, map_gen.clone()),
        ] {
            for (trait_id, name, intent) in [
                (b.each_trait, "each", Read),
                (b.each_take_trait, "each_take", Take),
            ] {
                let witness = TraitRef {
                    trait_id,
                    args: vec![item.clone(), Type::Never],
                };
                let callback = self.checked.traits[trait_id.0].methods[0].params[1]
                    .ty
                    .substitute(&[owner.clone(), item.clone(), Type::Never]);
                let mut f = io_function(
                    name,
                    params(&[("self", intent, owner.clone()), ("visit", Read, callback)]),
                    Type::Void,
                    None,
                );
                f.generics = generics.clone();
                f.impl_generic_count = generics.params.len();
                let id = self.primitive(
                    BuiltinOp::HashTraverse {
                        item: visit,
                        intent,
                        visit: None,
                    },
                    None,
                    f,
                    None,
                );
                self.collection_impl(owner.clone(), witness, id);
            }
        }
        for (name, item, visit, trait_id, receiver, intent) in [
            (
                "keys",
                key.clone(),
                EntryVisit::Key,
                b.each_trait,
                Read,
                Read,
            ),
            (
                "values",
                value.clone(),
                EntryVisit::Value,
                b.each_trait,
                Read,
                Read,
            ),
            (
                "values_mut",
                value.clone(),
                EntryVisit::ValueMut,
                b.each_mut_trait,
                Mut,
                Mut,
            ),
        ] {
            let wrapper = self.collection_wrapper(
                name,
                false,
                true,
                map_gen.clone(),
                Type::Span(Box::new(map.clone())),
            );
            let hidden = Type::Struct(wrapper, map_args.clone());
            let witness = TraitRef {
                trait_id,
                args: vec![item.clone(), Type::Never],
            };
            let opaque = OpaqueId(self.checked.opaques.len());
            self.checked.opaques.push(CheckedOpaque {
                bounds: vec![witness.clone()],
                callable: None,
                dependent: true,
                hidden: Some(hidden.clone()),
                span: builtin_span(),
            });
            let mut f = io_function(
                name,
                params(&[("self", receiver, map.clone())]),
                Type::Opaque(opaque, map_args.clone()),
                None,
            );
            f.generics = map_gen.clone();
            f.impl_generic_count = 2;
            self.primitive(BuiltinOp::MapView, Some(map.clone()), f, Some(0));
            let method = &self.checked.traits[trait_id.0].methods[0];
            let callback = method.params[1]
                .ty
                .substitute(&[hidden.clone(), item, Type::Never]);
            let mut f = io_function(
                &method.name,
                params(&[
                    ("self", receiver, hidden.clone()),
                    ("visit", Read, callback),
                ]),
                Type::Void,
                None,
            );
            f.generics = map_gen.clone();
            f.impl_generic_count = 2;
            let id = self.primitive(
                BuiltinOp::HashTraverse {
                    item: visit,
                    intent,
                    visit: None,
                },
                None,
                f,
                None,
            );
            self.collection_impl(hidden, witness, id);
        }
        let visitor = Type::Callable(Box::new(CallableSignature {
            effects: CallableEffects::default(),
            abi: CallableAbi::Native,
            owned: false,
            mode: CallableMode::Mut,
            params: vec![(Read, key), (Mut, value)],
            result: Type::Enum(b.control_enum, vec![]),
        }));
        let mut f = io_function(
            "each_entry_mut",
            params(&[("self", Mut, map.clone()), ("visit", Read, visitor)]),
            Type::Void,
            None,
        );
        f.generics = map_gen;
        f.impl_generic_count = 2;
        self.primitive(
            BuiltinOp::HashTraverse {
                item: EntryVisit::EntryMut,
                intent: Mut,
                visit: None,
            },
            Some(map),
            f,
            None,
        );
    }

    fn collection_impl(&mut self, target_ty: Type, trait_ref: TraitRef, method: FnId) {
        self.io_impl(target_ty, trait_ref, vec![], method);
        self.checked.impls.last_mut().unwrap().generics =
            self.checked.functions[method.0].generics.clone();
    }

    pub(super) fn collection_wrapper(
        &mut self,
        name: &str,
        is_pub: bool,
        is_view: bool,
        generics: GenericParams,
        ty: Type,
    ) -> StructId {
        let id = StructId(self.checked.structs.len());
        self.checked.structs.push(CheckedStruct {
            name: name.into(),
            is_pub,
            is_view,
            repr_c: false,
            is_hash: false,
            is_copy: false,
            is_clone: false,
            is_equal: false,
            is_order: false,
            is_debug: false,
            generics,
            fields: vec![CheckedField {
                name: "$map".into(),
                is_pub: false,
                ty,
                span: builtin_span(),
            }],
            regions: vec![],
            span: builtin_span(),
        });
        id
    }
}
