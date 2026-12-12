use super::*;

impl Checker<'_> {
    fn search_traits(&self) -> [(TraitId, ParamIntent); 2] {
        let b = self.checked.builtins;
        [
            (b.each_trait, ParamIntent::Read),
            (b.each_stream_trait, ParamIntent::Mut),
        ]
    }

    pub(super) fn register_search_defaults(&mut self) {
        for (trait_id, intent) in self.search_traits() {
            for project in [false, true] {
                let span = builtin_span();
                let generic = |name: &str, bounds| GenericParam {
                    name: name.into(),
                    bounds,
                    implicit: false,
                    const_ty: None,
                    default: None,
                };
                let method_generics = GenericParams {
                    params: if project {
                        vec![generic("U", vec![])]
                    } else {
                        vec![]
                    },
                    predicates: vec![],
                };
                let result = if project {
                    Type::Option(Box::new(Type::Param(3)))
                } else {
                    Type::Bool
                };
                let name = if project { "find_map" } else { "find" };
                let mut params = vec![CheckedParam {
                    local: LocalId(0),
                    name: "self".into(),
                    intent,
                    regions: Vec::new(),
                    writeback_from: Vec::new(),
                    ty: Type::Param(0),
                    span,
                }];
                let mut callback = |name: &str, result: Type| {
                    params.push(CheckedParam {
                        local: LocalId(params.len()),
                        name: name.into(),
                        intent: ParamIntent::Read,
                        regions: Vec::new(),
                        writeback_from: Vec::new(),
                        span,
                        ty: Type::Callable(Box::new(CallableSignature {
                            effects: CallableEffects::default(),
                            abi: CallableAbi::Native,
                            owned: false,
                            mode: CallableMode::Serial,
                            params: vec![(ParamIntent::Read, Type::Param(1))],
                            result,
                        })),
                    });
                };
                if project {
                    callback("project", result.clone());
                } else {
                    callback("pred", Type::Bool);
                    callback("visit_match", Type::Void);
                }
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
                let id = FnId(self.checked.functions.len());
                self.checked.functions.push(CheckedFunction {
                    name: name.into(),
                    inherent_on: None,
                    impl_trait: None,
                    impl_generic_count: 3,
                    is_pub: false,
                    is_builtin: true,
                    generics,
                    params: params.clone(),
                    accessor: None,
                    return_ty: result.clone(),
                    result_header_err: Some(Type::Param(2)),
                    from_sources: vec![],
                    locals: vec![],
                    body: empty_block(span),
                    boundary: FunctionBoundary::Safe,
                    may_suspend: false,
                    once_captures: vec![],
                    span,
                });
                self.checked.traits[trait_id.0]
                    .methods
                    .push(CheckedTraitMethod {
                        name: name.into(),
                        portable: false,
                        generics: method_generics,
                        params,
                        return_ty: result,
                        result_header_err: Some(Type::Param(2)),
                        from_sources: vec![],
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
                let source = if method.name == "find" {
                    format!(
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
                    )
                } else {
                    format!(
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
                    )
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
                    &[],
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
