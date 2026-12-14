use super::*;

fn generic(name: &str, bounds: Vec<TraitRef>) -> GenericParam {
    GenericParam {
        name: name.into(),
        bounds,
        implicit: false,
        const_ty: None,
        default: None,
    }
}

pub(super) fn callback(params: Vec<(ParamIntent, Type)>, result: Type) -> Type {
    Type::Callable(Box::new(CallableSignature {
        effects: CallableEffects::default(),
        abi: CallableAbi::Native,
        owned: false,
        mode: CallableMode::Serial,
        params,
        result,
    }))
}

impl Checker<'_> {
    fn search_traits(&self) -> [(TraitId, ParamIntent); 2] {
        let b = self.checked.builtins;
        [
            (b.each_trait, ParamIntent::Read),
            (b.each_stream_trait, ParamIntent::Mut),
        ]
    }

    pub(super) fn register_search_defaults(&mut self) {
        use ParamIntent::{Read, Take};
        let span = builtin_span();
        let item = (Read, Type::Param(1));
        let acc = Type::Param(3);
        let option = Type::Option(Box::new(acc.clone()));
        // The producer error is always the outer error header (erased for
        // never). A step error stays distinguishable inside it.
        let fallible = Type::result(acc.clone(), Type::Param(4));
        let step = |result| callback(vec![(Take, acc.clone()), item.clone()], result);
        for (trait_id, intent) in self.search_traits() {
            for (name, types, inputs, result) in [
                (
                    "find",
                    vec![],
                    vec![
                        ("pred", Read, callback(vec![item.clone()], Type::Bool)),
                        (
                            "visit_match",
                            Read,
                            callback(vec![item.clone()], Type::Void),
                        ),
                    ],
                    Type::Bool,
                ),
                (
                    "find_map",
                    vec!["U"],
                    vec![(
                        "project",
                        Read,
                        callback(vec![item.clone()], option.clone()),
                    )],
                    option.clone(),
                ),
                (
                    "fold",
                    vec!["Acc"],
                    vec![
                        ("init", Take, acc.clone()),
                        ("step", Read, step(acc.clone())),
                    ],
                    acc.clone(),
                ),
                (
                    "try_fold",
                    vec!["Acc", "F"],
                    vec![
                        ("init", Take, acc.clone()),
                        ("step", Read, step(fallible.clone())),
                    ],
                    fallible.clone(),
                ),
            ] {
                let method_generics = GenericParams {
                    params: types
                        .into_iter()
                        .map(|name| generic(name, vec![]))
                        .collect(),
                    predicates: vec![],
                };
                let mut inputs = inputs;
                inputs.insert(0, ("self", intent, Type::Param(0)));
                let params = io::params(&inputs);
                let mut generics = GenericParams {
                    params: vec![
                        generic(
                            "Self",
                            vec![TraitRef {
                                trait_id,
                                args: vec![Type::Param(1), Type::Param(2)],
                            }],
                        ),
                        generic("Item", vec![]),
                        generic("E", vec![]),
                    ],
                    predicates: vec![],
                };
                generics
                    .params
                    .extend(method_generics.params.iter().cloned());
                let from_sources = if matches!(name, "fold" | "try_fold") {
                    vec![DependencySource::inherited(1, vec![])]
                } else {
                    vec![]
                };
                let mut f =
                    io::io_function(name, params.clone(), result.clone(), Some(Type::Param(2)));
                f.is_pub = false;
                f.impl_generic_count = 3;
                f.generics = generics;
                f.from_sources = from_sources.clone();
                let id = self.push_io_function(f);
                self.checked.traits[trait_id.0]
                    .methods
                    .push(CheckedTraitMethod {
                        name: name.into(),
                        portable: false,
                        generics: method_generics,
                        params,
                        return_ty: result,
                        result_header_err: Some(Type::Param(2)),
                        from_sources,
                        default_body: Some(id),
                        span,
                    });
            }
        }
    }

    pub(super) fn check_search_defaults(&mut self) -> Result<()> {
        // Check these standard definitions through the ordinary traversal,
        // callback and ownership checkers, before native specialization.
        for (trait_id, intent) in self.search_traits() {
            let receiver = if intent == ParamIntent::Mut {
                "mut self"
            } else {
                "self"
            };
            let methods = self.checked.traits[trait_id.0].methods[1..].to_vec();
            for method in methods {
                let source = match method.name.as_str() {
                    "find" => format!(
                        "fn body() {{
                        var found = false
                        for item in {receiver} {{
                            if pred(item) {{
                                visit_match(item)
                                found = true
                                break
                            }}
                        }}?
                        found
                    }}"
                    ),
                    "find_map" => format!(
                        "fn body() {{
                        var found: U? = .None
                        for item in {receiver} {{
                            if let .Some(value) = project(item) {{
                                found = .Some(take value)
                                break
                            }}
                        }}?
                        found
                    }}"
                    ),
                    "fold" | "try_fold" => {
                        // Replace the captured slot before transferring its owner.
                        // Every continuing visit reinstalls exactly one accumulator.
                        let (step, finish) = if method.name == "try_fold" {
                            (
                                "match step(take acc, item) {
                                Ok(next) => { state = Some(take next) },
                                Err(err) => return Err(take err),
                            }",
                                "Ok(take result)",
                            )
                        } else {
                            ("state = Some(step(take acc, item))", "take result")
                        };
                        format!(
                            "fn body() {{
                            var state: Acc? = Some(take init)
                            for item in {receiver} {{
                                let Some(acc) = replace(mut state, None) else {{ loop {{}} }}
                                {step}
                            }}?
                            let Some(result) = take state else {{ loop {{}} }}
                            {finish}
                        }}"
                        )
                    }
                    _ => unreachable!(),
                };
                let parsed = crate::syntax::parse(&source, builtin_span().file)
                    .expect("standard search syntax");
                let DeclKind::Function(f) = &parsed.declarations[0].kind else {
                    unreachable!()
                };
                let id = method.default_body.unwrap();
                let generics = self.checked.functions[id.0].generics.clone();
                let (locals, body) = body::check(
                    self,
                    generics,
                    Some(Type::Param(0)),
                    None,
                    &method.params,
                    &method.from_sources,
                    method.return_ty,
                    method.result_header_err,
                    None,
                    false,
                    f.body.as_ref().unwrap(),
                )?;
                self.checked.functions[id.0].locals = locals;
                self.checked.functions[id.0].body = body;
            }
        }
        Ok(())
    }
}
