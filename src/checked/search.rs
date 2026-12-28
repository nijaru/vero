use super::*;

// Synthetic bodies have no entry in the caller's source map. Render their
// locations here, before the diagnostic crosses the checker boundary.
fn builtin_error(name: &str, source: &str, mut error: Diagnostic) -> Diagnostic {
    let mut sources = crate::diag::SourceMap::default();
    let file = match sources.add_bundled(format!("builtin/{name}.vro").into(), source) {
        Ok(file) => file,
        Err(err) => return err,
    };
    for span in error
        .primary
        .iter_mut()
        .chain(error.related.iter_mut().map(|(span, _)| span))
    {
        span.file = file;
    }
    Diagnostic::new(
        "V1011",
        DiagClass::ImplementationLimit,
        format!("invalid builtin {name}: {}", error.render_human(&sources)),
    )
}

#[test]
fn builtin_errors_render_without_caller_sources() {
    let mut err = Diagnostic::invalid("V1005", "escaping loan").at(builtin_span());
    err.related.push((builtin_span(), "original loan".into()));
    let err = builtin_error("fold", "fn body() {}", err);
    let sources = crate::diag::SourceMap::default();
    for rendered in [err.render_human(&sources), err.render_json_line(&sources)] {
        for expected in [
            "builtin/fold.vro",
            "V1005",
            "escaping loan",
            "original loan",
        ] {
            assert!(rendered.contains(expected), "{rendered}");
        }
    }
}

fn generic(name: &str, bounds: Vec<TraitRef>) -> GenericParam {
    GenericParam {
        callable: None,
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
        send: false,
        share: false,
        mode: CallableMode::Serial,
        params,
        result,
    }))
}

impl Builtins {
    pub(crate) fn search_traits(self) -> [(TraitId, ParamIntent); 2] {
        [
            (self.each_trait, ParamIntent::Read),
            (self.pull_trait, ParamIntent::Mut),
        ]
    }

    pub(crate) fn is_search_trait(self, id: TraitId) -> bool {
        self.search_traits().iter().any(|(t, _)| *t == id)
    }
}

impl Checker<'_> {
    pub(super) fn register_search_defaults(&mut self) {
        use ParamIntent::{Read, Take};
        let span = builtin_span();
        let item = (Read, Type::Param(1));
        let acc = Type::Param(3);
        let option = Type::Option(Box::new(acc.clone()));
        // The producer error is always the outer error header (erased for
        // never). A step error stays distinguishable inside it.
        let fallible = Type::result(acc.clone(), Type::Param(4));
        let step = |result| {
            let mut ty = callback(vec![(Take, acc.clone()), item.clone()], result);
            let Type::Callable(sig) = &mut ty else {
                unreachable!()
            };
            sig.effects
                .from
                .push(DependencySource::inherited(0, vec![]));
            ty
        };
        for (trait_id, intent) in self.checked.builtins.search_traits() {
            let pull = trait_id == self.checked.builtins.pull_trait;
            let predicate = ("pred", Read, callback(vec![item.clone()], Type::Bool));
            for (name, types, inputs, result) in [
                ("any", vec![], vec![predicate.clone()], Type::Bool),
                ("all", vec![], vec![predicate.clone()], Type::Bool),
                (
                    "find",
                    vec![],
                    if pull {
                        vec![predicate]
                    } else {
                        vec![
                            predicate,
                            (
                                "visit_match",
                                Read,
                                callback(vec![item.clone()], Type::Void),
                            ),
                        ]
                    },
                    if pull {
                        Type::Option(Box::new(item.1.clone()))
                    } else {
                        Type::Bool
                    },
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
                let mut from_sources = if matches!(name, "fold" | "try_fold") {
                    vec![DependencySource::inherited(1, vec![])]
                } else if pull && name == "find" {
                    vec![DependencySource::broad(0)]
                } else {
                    vec![]
                };
                // next's whole-result loan also covers a borrowed producer error.
                if pull && name != "find" {
                    use LoanProjection::{Field, Variant};
                    for source in &mut from_sources {
                        source.component = vec![Variant(VariantId::Ok), Field(0)];
                    }
                    from_sources.push(DependencySource {
                        resolved: None,
                        component: vec![Variant(VariantId::Err), Field(0)],
                        ..DependencySource::broad(0)
                    });
                }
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
                        lending: Default::default(),
                        name: name.into(),
                        portable: false,
                        generics: method_generics,
                        params,
                        return_ty: result,
                        result_header_err: Some(Type::Param(2)),
                        from_sources,
                        default_body: Some(MethodDefault::Function(id)),
                        span,
                    });
            }
            self.register_adapter(trait_id, intent, false);
            self.register_adapter(trait_id, intent, true);
        }
    }

    // Both adapters capture source and transform. Only Each takes a visitor.
    fn register_adapter(&mut self, trait_id: TraitId, intent: ParamIntent, map: bool) {
        use ParamIntent::Read;
        let b = self.checked.builtins;
        let item = Type::Param(1);
        let error = Type::Param(2);
        let out = if map { Type::Param(3) } else { item.clone() };
        let mut transform = callback(
            vec![(Read, item.clone())],
            if map { out.clone() } else { Type::Bool },
        );
        if map && let Type::Callable(sig) = &mut transform {
            // Pull drops the item before returning. Only its inherited backing
            // survives; Each keeps the item alive through the downstream visit.
            sig.effects.from.push(if trait_id == b.pull_trait {
                DependencySource::inherited(0, vec![])
            } else {
                DependencySource::broad(0)
            });
        }
        let pull = trait_id == b.pull_trait;
        let mut inputs = vec![
            ("source", intent, Type::Param(0)),
            (if map { "f" } else { "pred" }, Read, transform),
        ];
        let (name, result, body) = if pull {
            let (name, body) = if map {
                (
                    "$map_pull",
                    "fn body() { let Some(item) = source.next()? else { return None }; return Some(f(item)) }",
                )
            } else {
                (
                    "$filter_pull",
                    "fn body() { for let Some(item) = source.next()? { if pred(item) { return Some(take item) } }; return None }",
                )
            };
            (name, Type::Option(Box::new(out.clone())), body)
        } else {
            let visit = callback(
                vec![(Read, out.clone())],
                Type::Enum(b.control_enum, vec![]),
            );
            inputs.push(("visit", Read, visit));
            if map {
                (
                    "$map_each",
                    Type::Void,
                    "fn body() { source.each(|item| visit(f(item)))? }",
                )
            } else {
                (
                    "$filter_each",
                    Type::Void,
                    "fn body() { source.each(|item| if pred(item) { visit(item) } else { .More })? }",
                )
            }
        };
        let mut producer = io::io_function(name, io::params(&inputs), result, Some(error.clone()));
        if pull {
            producer.from_sources.push(DependencySource::broad(0));
        }
        producer.is_pub = false;
        producer.is_builtin = false;
        producer.generics.params = vec![
            generic(
                "S",
                vec![TraitRef {
                    trait_id,
                    args: vec![item, error.clone()],
                }],
            ),
            generic("Item", vec![]),
            generic("E", vec![]),
        ];
        if map {
            producer.generics.params.push(generic("Out", vec![]));
        }
        self.check_io_body(&mut producer, body);
        let mut params = producer.params[..2].to_vec();
        params[0].name = "self".into();
        let generics = GenericParams {
            params: producer.generics.params[3..].to_vec(),
            predicates: vec![],
        };
        let signature = CallableSignature {
            effects: CallableEffects::default(),
            abi: CallableAbi::Native,
            owned: false,
            send: false,
            share: false,
            mode: if intent.access() == ParamIntent::Mut {
                CallableMode::Mut
            } else {
                CallableMode::Serial
            },
            params: producer.params[2..]
                .iter()
                .map(|p| (p.intent, p.ty.clone()))
                .collect(),
            result: producer.call_type(),
        };
        // The callback shape is a private final argument of the opaque result.
        // Keep the source only in field zero, not twice per nested adapter.
        let count = producer.generics.params.len();
        let shape = ClosureShape {
            named_captures: false,
            function: self.push_io_function(producer),
            signature,
            type_args: (1..count).map(Type::Param).collect(),
            fields: vec![
                (
                    if intent.access() == ParamIntent::Mut {
                        Acquisition::Mut
                    } else {
                        Acquisition::Read
                    },
                    Type::Param(0),
                ),
                (Acquisition::Read, Type::Param(count)),
            ],
        };
        let span = builtin_span();
        let id = OpaqueId(self.checked.opaques.len());
        self.checked.opaques.push(CheckedOpaque {
            bounds: vec![TraitRef {
                trait_id,
                args: vec![out, error],
            }],
            callable: None,
            dependent: true,
            hidden: Some(Type::Closure(Box::new(shape))),
            span,
        });
        let mut args: Vec<_> = (0..count).map(Type::Param).collect();
        args.push(params[1].ty.clone());
        self.checked.traits[trait_id.0]
            .methods
            .push(CheckedTraitMethod {
                lending: Default::default(),
                name: if map { "map" } else { "filter" }.into(),
                portable: false,
                generics,
                params,
                return_ty: Type::Opaque(id, args),
                result_header_err: None,
                from_sources: vec![DependencySource::broad(0), DependencySource::broad(1)],
                default_body: Some(MethodDefault::EachAdapter),
                span,
            });
    }

    pub(super) fn check_search_defaults(&mut self) -> Result<()> {
        // Check these standard definitions through the ordinary traversal,
        // callback and ownership checkers, before native specialization.
        for (trait_id, intent) in self.checked.builtins.search_traits() {
            let pull = intent.access() == ParamIntent::Mut;
            let (iteration, propagate) = if pull {
                ("let Some(item) = self.next()?", "")
            } else {
                ("item in self", "?")
            };
            let methods = self.checked.traits[trait_id.0].methods[1..].to_vec();
            for method in methods {
                let Some(id) = method.default_function() else {
                    continue;
                };
                let source = match method.name.as_str() {
                    "any" | "all" => {
                        let decisive = method.name == "any";
                        let empty = !decisive;
                        format!(
                            "fn body() {{
                            for {iteration} {{
                                if pred(item) == {decisive} {{ return {decisive} }}
                            }}{propagate}
                            return {empty}
                        }}"
                        )
                    }
                    "find" if pull => "fn body() {
                        for let Some(item) = self.next()? {
                            if pred(item) { return Some(take item) }
                        }
                        return None
                    }"
                    .into(),
                    "find" => "fn body() {
                        var found = false
                        for item in self {
                            if pred(item) {
                                visit_match(item)
                                found = true
                                break
                            }
                        }?
                        return found
                    }"
                    .into(),
                    "find_map" => format!(
                        "fn body() {{
                        var found: U? = .None
                        for {iteration} {{
                            if let .Some(value) = project(item) {{
                                found = .Some(take value)
                                break
                            }}
                        }}{propagate}
                        return found
                    }}"
                    ),
                    "fold" if pull => "fn body() {
                        var acc = take init
                        for let Some(item) = self.next()? { acc = step(take acc, item) }
                        return take acc
                    }"
                    .into(),
                    "try_fold" if pull => "fn body() {
                        var acc = take init
                        for let Some(item) = self.next()? {
                            match step(take acc, item) {
                                Ok(next) => { acc = take next },
                                Err(err) => return Err(take err),
                            }
                        }
                        return Ok(take acc)
                    }"
                    .into(),
                    "fold" | "try_fold" => {
                        // Keep both outcomes in the same slot: either can carry
                        // backing inherited from the initial accumulator.
                        let (ty, init, pattern, step) = if method.name == "try_fold" {
                            (
                                "Result[Acc, F]",
                                "Ok(take init)",
                                "Ok(acc)",
                                "match step(take acc, item) {
                                Ok(next) => { state = Some(Ok(take next)) },
                                Err(err) => { state = Some(Err(take err)); break },
                             }",
                            )
                        } else {
                            (
                                "Acc",
                                "take init",
                                "acc",
                                "state = Some(step(take acc, item))",
                            )
                        };
                        format!(
                            "fn body() {{
                            var state: {ty}? = Some({init})
                            for item in self {{
                                let Some({pattern}) = replace(mut state, None) else {{ for {{}} }}
                                {step}
                            }}?
                            let Some(result) = take state else {{ for {{}} }}
                            return take result
                        }}"
                        )
                    }
                    _ => unreachable!(),
                };
                let parsed = crate::syntax::parse(&source, builtin_span().file)
                    .map_err(|err| builtin_error(&method.name, &source, err))?;
                let DeclKind::Function(f) = &parsed.declarations[0].kind else {
                    unreachable!()
                };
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
                    None,
                    f.body.as_ref().unwrap(),
                )
                .map_err(|err| builtin_error(&method.name, &source, err))?;
                self.checked.functions[id.0].locals = locals;
                self.checked.functions[id.0].body = body;
            }
        }
        Ok(())
    }
}
