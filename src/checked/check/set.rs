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
            )
        };
        register(
            "capacity",
            ListOp::Reserve,
            vec![("self", Read, owner.clone())],
            Type::Int,
            false,
        );
        if !matches!(owner, Type::List(_) | Type::Deque(_)) {
            register(
                "clear",
                ListOp::Clear,
                vec![("self", Mut, owner.clone())],
                Type::Void,
                false,
            );
        }
        let new = register(
            "new",
            ListOp::WithCapacity,
            vec![("capacity", Read, Type::Int)],
            owner.clone(),
            false,
        );
        register(
            "try_new",
            ListOp::WithCapacity,
            vec![("capacity", Read, Type::Int)],
            owner.clone(),
            true,
        );
        for (reserve, fallible) in [("reserve", false), ("try_reserve", true)] {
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
        self.default_capacity(new);
        if matches!(owner, Type::Table(..) | Type::Pool(..)) {
            let mut stored = generics.clone();
            for p in &mut stored.params {
                p.bounds
                    .push(io::trait_ref(self.checked.builtins.storable_trait));
            }
            self.collection_body(
                io_function(
                    "is_empty",
                    params(&[("self", Read, owner.clone())]),
                    Type::Bool,
                    None,
                ),
                stored,
                "fn body() { self.len() == 0 }",
            );
        }
    }

    pub(super) fn hash_generics(&self, map: bool) -> GenericParams {
        let b = self.checked.builtins;
        GenericParams {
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
        }
    }

    pub(super) fn register_set_and_map_traversals(&mut self) {
        let b = self.checked.builtins;
        let key = Type::Param(0);
        let value = Type::Param(1);
        let map = Type::map(key.clone(), value.clone());
        let map_args = vec![key.clone(), value.clone()];
        let pair = Type::Tuple(map_args.clone());
        let set_id = self.collection_wrapper(
            "Set",
            true,
            false,
            self.hash_generics(false),
            Type::map(key.clone(), Type::Void),
        );
        self.checked.builtins.set_struct = set_id;
        let set = Type::Struct(set_id, vec![key.clone()]);
        let set_gen = self.hash_generics(false);
        let text_set = Type::Struct(set_id, vec![Type::Text]);
        for (name, op, intent, ret) in [
            ("contains", SetOp::Contains, Read, Type::Bool),
            (
                "remove",
                SetOp::Remove,
                Mut,
                Type::Option(Box::new(Type::Text)),
            ),
        ] {
            self.register_intrinsic(
                name,
                Some(text_set.clone()),
                1,
                set_gen.clone(),
                vec![("self", intent, set.clone()), ("item", Read, Type::Str)],
                ret,
                None,
                vec![],
                BuiltinOp::Set(op, None),
            );
        }
        for (name, op, intent, ret, error) in [
            ("contains", SetOp::Contains, Read, Type::Bool, None),
            ("insert", SetOp::Insert, Mut, Type::Bool, None),
            (
                "try_insert",
                SetOp::TryInsert,
                Mut,
                Type::Bool,
                Some(self.allocation_refusal(key.clone())),
            ),
            (
                "remove",
                SetOp::Remove,
                Mut,
                Type::Option(Box::new(key.clone())),
                None,
            ),
            ("eq", SetOp::Equal, Read, Type::Bool, None),
        ] {
            let equal = op == SetOp::Equal;
            let operand = match op {
                SetOp::Equal => ("other", Read, set.clone()),
                SetOp::Insert | SetOp::TryInsert => ("item", Take, key.clone()),
                _ => ("item", Read, key.clone()),
            };
            let mut f = io_function(
                name,
                params(&[("self", intent, set.clone()), operand]),
                ret,
                error,
            );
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
        self.checked.structs[set_id.0].is_debug = true;
        let map_gen = self.hash_generics(true);
        for (owner, generics) in [(&map, &map_gen), (&set, &set_gen)] {
            self.register_capacity_methods(owner, generics);
            for (name, op, result) in [
                ("len", BuiltinOp::Len, Type::Int),
                ("is_empty", BuiltinOp::IsEmpty, Type::Bool),
            ] {
                self.register_intrinsic(
                    name,
                    Some(owner.clone()),
                    generics.params.len(),
                    generics.clone(),
                    vec![("self", Read, owner.clone())],
                    result,
                    None,
                    vec![],
                    op,
                );
            }
        }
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
            (set.clone(), key.clone(), EntryVisit::Set, set_gen.clone()),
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
        let mut storable = set_gen;
        storable.params[0]
            .bounds
            .push(io::trait_ref(b.storable_trait));
        let operands = params(&[("self", Read, set.clone()), ("other", Read, set.clone())]);
        self.collection_body(
            io_function("is_subset", operands.clone(), Type::Bool, None),
            storable.clone(),
            r#"fn body() {
                if self.len() > other.len() { return false }
                for item in self { if not other.contains(item) { return false } }
                true
            }"#,
        );
        // Producing another owner from shared inputs must not implicitly
        // clone affine keys. Only Copy sets offer the materializing forms.
        storable
            .predicates
            .push((key.clone(), vec![io::trait_ref(b.copy_trait)]));
        for (name, body) in [
            (
                "union",
                "for x in self { let _ = out.insert(x) }; for x in other { let _ = out.insert(x) }",
            ),
            (
                "intersection",
                "for x in self { if other.contains(x) { let _ = out.insert(x) } }",
            ),
            (
                "difference",
                "for x in self { if not other.contains(x) { let _ = out.insert(x) } }",
            ),
        ] {
            self.collection_body(
                io_function(name, operands.clone(), set.clone(), None),
                storable.clone(),
                &format!("fn body() {{ var out = Set[T].new(); {body}; take out }}"),
            );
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
        f.generics = map_gen.clone();
        f.impl_generic_count = 2;
        self.primitive(
            BuiltinOp::HashTraverse {
                item: EntryVisit::EntryMut,
                intent: Mut,
                visit: None,
            },
            Some(map.clone()),
            f,
            None,
        );
        let mut equality = map_gen;
        for p in &mut equality.params {
            p.bounds.push(io::trait_ref(b.storable_trait));
        }
        equality.params[1].bounds.push(io::trait_ref(b.equal_trait));
        self.collection_method(
            map,
            equality,
            b.equal_trait,
            r#"fn body() {
            if self.len() != other.len() { return false }
            for (key, value) in self {
                if let found = other.inspect(key) {
                    if value != found { return false }
                } else { return false }
            }
            true
        }"#,
        );
        self.register_sequence_traits();
        self.register_owner_operations();
    }

    fn register_owner_operations(&mut self) {
        let b = self.checked.builtins;
        let bounded = |bounds: &[TraitId]| GenericParams {
            params: vec![GenericParam {
                name: "T".into(),
                bounds: bounds.iter().copied().map(io::trait_ref).collect(),
                implicit: false,
                const_ty: None,
                default: None,
            }],
            predicates: vec![],
        };
        let t = Type::Param(0);
        for (name, intent, ret) in [("swap", Mut, Type::Void), ("replace", Take, t.clone())] {
            let id = self.register_intrinsic(
                name,
                None,
                0,
                bounded(&[]),
                vec![("dst", Mut, t.clone()), ("value", intent, t.clone())],
                ret,
                None,
                vec![],
                BuiltinOp::SequenceReorder(ReorderOp::Swap),
            );
            // Exchange the inherited dependencies as well as the stored bits.
            // Neither the return nor a writeback borrows a descriptor's place.
            let f = &mut self.checked.functions[id.0];
            f.params[0]
                .writeback_from
                .push(DependencySource::inherited(1, vec![]));
            let old = DependencySource::inherited(0, vec![]);
            if intent == Mut {
                f.params[1].writeback_from.push(old);
            } else {
                f.from_sources.push(old);
            }
            self.standard
                .entry("prelude")
                .or_default()
                .insert(name.into(), Declaration::Function(id));
        }
        let try_clone = b.try_clone_trait();
        self.collection_method(
            t.clone(),
            bounded(&[b.copy_trait]),
            b.copy_try_clone(),
            "fn body() { self }",
        );
        self.collection_method(
            Type::Text,
            GenericParams::default(),
            try_clone,
            "fn body() { self.share() }",
        );
        let bounds = bounded(&[try_clone, b.storable_trait]);
        self.collection_method(
            Type::List(Box::new(t.clone())),
            bounds.clone(),
            try_clone,
            r#"fn body() {
            var out = List[T].try_new(capacity: self.len())?
            for i in 0..self.len() {
                let item = self[i].try_clone() catch _ => fail .Refused
                out.push(take item)
            }
            take out
        }"#,
        );
        // Box forwards the payload method; the outer allocation can refuse
        // independently and returns the new owner for ordinary cleanup.
        self.collection_method(
            Type::Box(Box::new(t)),
            bounds,
            try_clone,
            r#"fn body() {
            let item = self.try_clone() catch _ => fail .Refused
            Box[T].try_new(take item) catch (err, _) => fail err
        }"#,
        );
    }

    // Use the same witness for eligibility, direct calls and specialization
    // inside a derived product, a map key or a sort comparator.
    pub(super) fn collection_method(
        &mut self,
        owner: Type,
        generics: GenericParams,
        trait_id: TraitId,
        source: &str,
    ) {
        let method = &self.checked.traits[trait_id.0].methods[0];
        let mut subst = vec![owner.clone()];
        let mut all = generics.clone();
        for param in &method.generics.params {
            subst.push(param.argument(all.params.len()));
            all.params.push(param.clone());
        }
        let mut inputs = method.params.clone();
        for param in &mut inputs {
            param.ty = param.ty.substitute(&subst);
        }
        let b = self.checked.builtins;
        let (error, bindings) = if [b.try_clone_trait(), b.copy_try_clone()].contains(&trait_id) {
            let error = Type::Enum(b.allocation_error_enum, vec![]);
            (Some(error.clone()), vec![("Error".into(), error)])
        } else {
            (None, vec![])
        };
        let mut f = io_function(
            &method.name,
            inputs,
            method.return_ty.substitute(&subst),
            error,
        );
        f.impl_generic_count = generics.params.len();
        f.generics = all;
        f.from_sources = method.from_sources.clone();
        self.check_io_body(&mut f, source);
        let id = self.push_io_function(f);
        self.io_impl(owner, io::trait_ref(trait_id), bindings, id);
        self.checked.impls.last_mut().unwrap().generics = generics;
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
