use super::*;
use crate::check::{Declaration, Input, Symbol, aliases};
use crate::ir::{IntegerType, parameters::TypeParameter};
use std::collections::BTreeMap;

fn checked(source: &str) -> Result<CheckedProgram> {
    crate::check::check(&[Input {
        name: "test".into(),
        syntax: crate::parser::parse(source, 0)?,
        imports: BTreeMap::new(),
        member_roots: Default::default(),
        standard: None,
    }])
}

// Run real type elaboration and owner closure without the independent T010
// borrowing-execution gate, installing the completed owner before closure.
fn interface(base: &str, source: &str) -> Result<(Vec<Ty>, Bounds, Vec<TypeRequirement>)> {
    let base = Input {
        name: "base".into(),
        syntax: crate::parser::parse(base, 0)?,
        imports: BTreeMap::new(),
        member_roots: Default::default(),
        standard: None,
    };
    let mut program = crate::check::check(&[base])?;
    let inputs = [Input {
        name: "test".into(),
        syntax: crate::parser::parse(source, 1)?,
        imports: BTreeMap::new(),
        member_roots: Default::default(),
        standard: None,
    }];
    let mut symbols = BTreeMap::new();
    for (id, record) in program.records.iter().enumerate() {
        symbols.insert(
            record.name.clone(),
            Declaration {
                symbol: Symbol::Record(id),
                span: Span {
                    source: 0,
                    start: 0,
                    end: 0,
                },
                public: false,
            },
        );
    }
    let mut definitions = Vec::new();
    let mut function = None;
    for declaration in &inputs[0].syntax.declarations {
        match declaration {
            ast::Decl::Alias {
                name,
                ty,
                bounds,
                parameters,
                ..
            } => {
                let id = definitions.len();
                program
                    .alias_parameters
                    .push(Scope::generic(Owner::Alias(id), parameters)?.1);
                definitions.push(aliases::Definition {
                    module: 0,
                    name,
                    ty,
                    bounds,
                    parameters,
                });
                symbols.insert(
                    name.clone(),
                    Declaration {
                        symbol: Symbol::Alias(id),
                        span: Span {
                            source: 0,
                            start: 0,
                            end: 0,
                        },
                        public: false,
                    },
                );
            }
            ast::Decl::Function(syntax) => function = Some(syntax),
            _ => panic!("interface fixture contains aliases and one function"),
        }
    }
    let names = Names {
        inputs: &inputs,
        module_owners: &[0],
        local_members: &[BTreeMap::new()],
        symbols: vec![symbols],
        methods: BTreeMap::new(),
        traits: Default::default(),
        aliases: aliases::Aliases::new(definitions),
    };
    names.resolve_aliases(&program)?;
    let function = function.expect("fixture function");
    let (mut scope, mut parameters) =
        Scope::function(0, &Default::default(), &function.parameters)?;
    names.generic_bounds(&program, 0, &function.bounds, &mut scope)?;
    let mut inputs = Vec::new();
    for param in &function.params {
        let ty = names.type_in(
            &program,
            0,
            param.ty.as_ref().expect("written parameter type"),
            &mut scope,
            Position::Input,
        )?;
        well_formed::requirements(&program, &ty, &mut scope.requirements);
        inputs.push(ty);
    }
    for ty in &scope.type_arguments {
        well_formed::requirements(&program, ty, &mut scope.requirements);
    }
    let expanded = parameters::expand_requirements(&program, &scope.type_requirements);
    scope.type_requirements.clear();
    for required in expanded {
        scope.require(required);
    }
    let bounds = scope.requirements.clone();
    let assumptions = scope.type_requirements.clone();
    parameters.origins = scope.labels.clone();
    program.signatures.push(crate::ir::Signature {
        implementation: None,
        lexical_implementation: None,
        list_operation: None,
        name: function.name.clone(),
        parameters,
        type_requirements: assumptions.clone(),
        bounds: bounds.clone(),
        params: Vec::new(),
        result: Ty::Integer(IntegerType::I64),
    });
    let replacements = scope.close_pointers(&program, &bounds, &assumptions)?;
    Ok((
        inputs.iter().map(|ty| replace(ty, &replacements)).collect(),
        bounds,
        assumptions,
    ))
}

fn pointer(ty: &Ty) -> &PointerContract {
    let Ty::FunctionPointer(contract) = ty else {
        panic!("expected pointer: {ty:?}")
    };
    contract
}

#[test]
fn completed_outer_inputs_supply_copy_composition_without_querying_signature() {
    for params in [
        "p:fnptr()->Checked[Result[T,i64]], witness:Checked[T]",
        "witness:Checked[T], p:fnptr()->Checked[Result[T,i64]]",
    ] {
        interface(
            "",
            &format!("type Checked[T:Copy]=i64\nfn f[T]({params})->i64{{0}}"),
        )
        .unwrap();
    }
    let error = interface(
        "",
        "type Checked[T:Copy]=i64\nfn f[T](p:fnptr()->Checked[T])->i64{0}",
    )
    .unwrap_err();
    assert_eq!(error.code, "T001");
}

#[test]
fn private_input_domain_never_becomes_an_outer_or_sibling_assumption() {
    let (inputs, bounds, assumptions) = interface(
        "",
        "type Checked[T:Copy]=i64\nfn f[T](p:fnptr(Checked[T])->Checked[Result[T,i64]])->i64{0}",
    )
    .unwrap();
    assert!(assumptions.is_empty());
    assert_eq!(bounds.iter().count(), 0);
    assert!(
        pointer(&inputs[0])
            .type_requirements
            .contains(&TypeRequirement::Copy(Ty::Parameter(TypeParameter {
                owner: Owner::Function(0),
                index: 0
            })))
    );
    let error = interface(
        "",
        "type Checked[T:Copy]=i64\nfn f[T](p:fnptr(Checked[T])->i64,q:fnptr()->Checked[T])->i64{0}",
    )
    .unwrap_err();
    assert_eq!(error.code, "T001");
}

#[test]
fn nominal_input_well_formedness_stays_inside_the_pointer_domain() {
    let (inputs, outer, assumptions) = interface(
        "struct Row[origin data]{key:ByteView[origin data]}",
        "fn f(compare:fnptr(ref Row,ref Row)->bool)->i64{0}",
    )
    .unwrap();
    assert_eq!(outer.iter().count(), 0);
    assert!(assumptions.is_empty());
    let contract = pointer(&inputs[0]);
    assert_eq!(contract.origin_count, 4);
    for (data, reference) in [(1, 0), (3, 2)] {
        assert!(contract.bounds.outlives(
            Origin::Bound {
                depth: 0,
                index: data
            },
            Origin::Bound {
                depth: 0,
                index: reference
            }
        ));
    }
}

#[test]
fn late_outer_static_facts_affect_elision_in_either_parameter_order() {
    let base = "struct Static[origin a] where origin a:static {}";
    for params in [
        "p:fnptr(ByteView[origin a],ByteView[origin b])->ByteView,w:Static[origin a]",
        "w:Static[origin a],p:fnptr(ByteView[origin a],ByteView[origin b])->ByteView",
    ] {
        let (inputs, _, _) = interface(
            base,
            &format!("fn f[origin a,origin b]({params})->i64{{0}}"),
        )
        .unwrap();
        let contract = inputs
            .iter()
            .find_map(|ty| {
                if let Ty::FunctionPointer(contract) = ty {
                    Some(contract)
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(contract.origin_count, 0);
        assert_eq!(
            contract.result,
            Ty::ByteView(Origin::Parameter {
                owner: Owner::Function(0),
                index: 1
            })
        );
    }
}

#[test]
fn omitted_nominal_inputs_are_fresh_and_nested_frames_bind_once() {
    let (inputs, _, _) = interface(
        "struct Phantom[origin a]{}",
        "fn f(p:fnptr(Phantom,Phantom)->i64)->i64{0}",
    )
    .unwrap();
    let contract = pointer(&inputs[0]);
    assert_eq!(contract.origin_count, 2);
    for (index, ty) in contract.params.iter().enumerate() {
        assert_eq!(
            ty,
            &Ty::Record(0, vec![Argument::Origin(Origin::Bound { depth: 0, index })])
        );
    }
    let (inputs, _, _) = interface(
        "",
        "fn f(p:fnptr(fnptr(ref i64)->ref i64,ref i64)->ref i64)->i64{0}",
    )
    .unwrap();
    let outer = pointer(&inputs[0]);
    let inner = pointer(&outer.params[0]);
    assert_eq!(outer.origin_count, 1);
    assert_eq!(inner.origin_count, 1);
    assert_eq!(outer.params[1], outer.result);
    assert_eq!(inner.params[0], inner.result);
    assert_eq!(
        outer.result.borrow().unwrap().0,
        Origin::Bound { depth: 0, index: 0 }
    );
    assert_eq!(
        inner.result.borrow().unwrap().0,
        Origin::Bound { depth: 0, index: 0 }
    );
    let (inputs, _, _) = interface(
        "",
        "fn f(p:for[origin a] fnptr(fnptr(ref[a] i64)->ref[a] i64)->i64)->i64{0}",
    )
    .unwrap();
    let inner = pointer(&pointer(&inputs[0]).params[0]);
    assert_eq!(inner.origin_count, 0);
    assert_eq!(
        inner.result.borrow().unwrap().0,
        Origin::Bound { depth: 1, index: 0 }
    );
}

#[test]
fn output_bounds_are_goals_and_erased_output_arguments_still_validate() {
    let error = interface(
        "",
        "fn f(p:for[origin a,origin b] fnptr(ByteView[origin a])->ref[a] ByteView[origin b])->i64{0}",
    )
    .unwrap_err();
    assert_eq!(error.code, "B003");
    let error = interface("", "type Erase[T]=i64\ntype Checked[T:Copy]=i64\nfn f(p:fnptr()->Erase[Checked[Bytes]])->i64{0}").unwrap_err();
    assert_eq!(error.code, "T001");
    assert!(error.message.contains("Copy"));
}

#[test]
fn aliases_instantiate_pending_free_terms_and_preserve_erased_outer_requirements() {
    let (inputs, _, _) = interface("", "type Checked[T:Copy]=i64\ntype P[T]=fnptr()->Checked[T]\nfn f[T](p:P[T],w:Checked[T])->i64{0}").unwrap();
    assert_eq!(pointer(&inputs[0]).result, Ty::Integer(IntegerType::I64));
    let (_, _, assumptions) = interface("", "type Checked[T:Copy]=i64\ntype Erase[T]=fnptr()->i64\nfn f[T](p:Erase[Checked[T]])->i64{0}").unwrap();
    assert!(
        assumptions.contains(&TypeRequirement::Copy(Ty::Parameter(TypeParameter {
            owner: Owner::Function(0),
            index: 0
        })))
    );
}

#[test]
fn alias_arguments_insert_complete_independent_invocation_frames() {
    let (inputs, _, _) = interface(
        "",
        "type P[T]=fnptr(T)->i64\nfn f(p:P[fnptr(ref i64)->ref i64])->i64{0}",
    )
    .unwrap();
    let inner = pointer(&pointer(&inputs[0]).params[0]);
    assert_eq!(inner.origin_count, 1);
    assert_eq!(
        inner.result.borrow().unwrap().0,
        Origin::Bound { depth: 0, index: 0 }
    );
    assert_eq!(inner.params[0], inner.result);
}

#[test]
fn nominal_owners_keep_pointer_domains_private_and_later_nominal_inputs_supply_real_facts() {
    let program = checked("type Checked[T:Copy]=i64\n@derive(Copy) struct Holder[T]{callback:fnptr(Checked[T])->bool}\n@derive(Copy) enum Choice[T]{Some(fnptr(Checked[T])->bool),None}").unwrap();
    assert!(program.records[0].type_requirements.is_empty());
    assert!(program.enums[0].type_requirements.is_empty());
    for ty in [
        Ty::Record(0, vec![Argument::Type(Ty::Bytes)]),
        Ty::Enum(0, vec![Argument::Type(Ty::Bytes)]),
    ] {
        assert!(program.copyable(&ty));
        assert!(!program.contains_borrow(&ty));
    }
    for params in [
        "p:fnptr()->Checked[Result[T,i64]],w:Witness[T]",
        "w:Witness[T],p:fnptr()->Checked[Result[T,i64]]",
    ] {
        let program = checked(&format!("type Checked[T:Copy]=i64\nstruct Witness[T]{{value:Checked[T]}}\nfn f[T]({params})->i64{{0}}")).unwrap();
        assert!(
            program.signatures[0]
                .type_requirements
                .contains(&TypeRequirement::Copy(Ty::Parameter(TypeParameter {
                    owner: Owner::Function(0),
                    index: 0
                })))
        );
    }
}

#[test]
fn nominal_copy_proof_is_structural_but_requires_the_positive_marker() {
    interface(
        "@derive(Copy) struct Wrapper[T]{value:T}",
        "type Checked[T:Copy]=i64\nfn f[T](p:fnptr(Checked[T])->Checked[Wrapper[T]])->i64{0}",
    )
    .unwrap();
    let error = interface(
        "struct Wrapper[T]{value:T}",
        "type Checked[T:Copy]=i64\nfn f[T](p:fnptr(Checked[T])->Checked[Wrapper[T]])->i64{0}",
    )
    .unwrap_err();
    assert_eq!(error.code, "T001");
    interface(
        "@derive(Copy) struct Phantom[T]{}",
        "type Checked[T:Copy]=i64\nfn f(p:fnptr()->Checked[Phantom[Bytes]])->i64{0}",
    )
    .unwrap();
}

#[test]
fn output_elision_uses_unary_correlated_static_and_fixed_sources_not_new_binders() {
    for source in [
        "fn f(p:fnptr(ref i64)->ref i64)->i64{0}",
        "fn f(p:for[origin a] fnptr(ref[a] i64,ref[a] i64)->ref i64)->i64{0}",
        "fn f(p:fnptr(ref[static] i64)->ref i64)->i64{0}",
        "fn f[origin a](p:fnptr(ref[a] i64)->ref i64)->i64{0}",
    ] {
        let (inputs, _, _) = interface("", source).unwrap();
        let contract = pointer(&inputs[0]);
        assert_eq!(contract.params[0], contract.result, "{source}");
    }
    for source in [
        "fn f(p:fnptr()->ref i64)->i64{0}",
        "fn f(p:fnptr(ref i64,ref i64)->ref i64)->i64{0}",
        "fn f(p:fnptr(ref ByteView,ByteView)->ByteView)->i64{0}",
    ] {
        assert_eq!(interface("", source).unwrap_err().code, "B003", "{source}");
    }
}

#[test]
fn real_header_invalid_generic_pointer_reports_copy_not_a_signature_panic() {
    let error = checked("type Checked[T:Copy]=i64\nfn f[T](p:fnptr()->Checked[T])->i64{0}")
        .err()
        .expect("invalid pointer output");
    assert_eq!(error.code, "T001");
    assert!(error.message.contains("Copy"));
}

#[test]
fn aliases_wait_for_final_nominal_fields_and_keep_identical_erased_shapes_distinct() {
    checked("type Checked[T:Copy]=i64\ntype P=fnptr()->Checked[Later]\n@derive(Copy) struct Later{value:i64}\nfn value()->i64{7}\nfn main()->i64{let f:P=value;f()}").unwrap();
    let program = checked("struct Need[origin a,origin b] where origin a:b {}\ntype Erase[T]=i64\ntype P[origin a,origin b]=fnptr(Erase[Need[origin a,origin b]])->i64\nfn f[origin a,origin b,origin c,origin d](p:P[origin a,origin b],q:P[origin c,origin d])->i64{0}").unwrap();
    let signature = &program.signatures[0];
    assert_eq!(signature.bounds.iter().count(), 0);
    let origin = |index| Origin::Parameter {
        owner: Owner::Function(0),
        index,
    };
    let left = pointer(&signature.params[0].ty);
    let right = pointer(&signature.params[1].ty);
    assert!(left.bounds.outlives(origin(0), origin(1)));
    assert!(!left.bounds.outlives(origin(2), origin(3)));
    assert!(right.bounds.outlives(origin(2), origin(3)));
    assert!(!right.bounds.outlives(origin(0), origin(1)));
    for contract in [left, right] {
        assert_eq!(contract.origin_count, 0);
        assert!(
            contract
                .bounds
                .iter()
                .all(|(longer, shorter)| !super::identity_edge(longer, shorter))
        );
    }
}

#[test]
fn local_free_output_obligations_survive_for_operational_admission_but_bound_goals_do_not() {
    let program = checked("fn host[T](x:T)->i64{0}").unwrap();
    let span = Span {
        source: 0,
        start: 0,
        end: 1,
    };
    let owner = Owner::Invocation(span);
    let a = Origin::inferred(0, span, 0);
    let b = Origin::inferred(0, span, 1);
    let mut output_bounds = Bounds::default();
    output_bounds.require(a, b);
    let required = TypeRequirement::Outlives {
        ty: Ty::Parameter(TypeParameter {
            owner: Owner::Function(0),
            index: 0,
        }),
        origin: a,
    };
    let pending = PointerWf {
        span,
        invocation_owner: owner,
        domain_bounds: Bounds::default(),
        domain_type_requirements: vec![],
        input_validation_terms: vec![],
        output_bounds,
        output_type_requirements: vec![required.clone()],
        output_validation_terms: vec![],
        template: Ty::FunctionPointer(Box::new(PointerContract::closed(
            vec![],
            Ty::Integer(IntegerType::I64),
        ))),
        output_origins: Default::default(),
        nested: vec![],
    };
    let (_, residual) =
        finish_local(&program, vec![pending.clone()], &Bounds::default(), &[]).unwrap();
    assert!(residual.bounds.outlives(a, b));
    assert!(residual.types.contains(&required));
    assert_eq!(
        finish(&program, vec![pending.clone()], &Bounds::default(), &[])
            .unwrap_err()
            .code,
        "B003"
    );
    let mut bound = pending;
    bound
        .output_bounds
        .require(Origin::Parameter { owner, index: 0 }, b);
    assert_eq!(
        finish_local(&program, vec![bound], &Bounds::default(), &[])
            .err()
            .expect("invocation goal cannot escape")
            .code,
        "B003"
    );
}

#[test]
fn actual_local_applications_prove_copy_instead_of_discarding_unknown_requirements() {
    for source in [
        "fn id[T:Copy](x:T)->T{x}\nfn f[T](x:T)->T{id(x)}",
        "type Checked[T:Copy]=i64\nfn f[T](x:T)->i64{let n:Checked[T]=0;n}",
        "type Checked[T:Copy]=i64\nfn id[T:Copy](x:T)->T{x}\nfn f[T](p:fnptr(Checked[T])->bool,x:T)->T{id(x)}",
    ] {
        let error = checked(source).err().expect("unknown Copy must be proved");
        assert_eq!(error.code, "T001", "{source}: {error:?}");
        assert!(error.message.contains("Copy"), "{source}: {error:?}");
    }
    for source in [
        "fn id[T:Copy](x:T)->T{x}\nfn f[T:Copy](x:T)->T{id(x)}",
        "fn id[T:Copy](x:T)->T{x}\nfn f[T:Copy](x:Result[T,i64])->Result[T,i64]{id(x)}",
        "type Checked[T:Copy]=i64\nfn id[T:Copy](x:T)->T{x}\nfn f[T](witness:Checked[T],x:T)->T{id(x)}",
    ] {
        checked(source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
}

#[test]
fn pointer_is_copy_and_outlives_independently_of_signature_dependencies() {
    let (inputs, _, _) = interface("", "fn f[T](p:fnptr(T,ByteView)->i64)->i64{0}").unwrap();
    let ty = &inputs[0];
    let program = crate::check::check(&[Input {
        name: "empty".into(),
        syntax: crate::parser::parse("", 0).unwrap(),
        imports: BTreeMap::new(),
        member_roots: Default::default(),
        standard: None,
    }])
    .unwrap();
    assert!(program.copyable(ty));
    assert!(!program.contains_borrow(ty));
    assert!(
        ty.has_parameters(),
        "dependency queries still visit the domain"
    );
    assert!(program.type_requirements(ty).is_empty());
    let mut bounds = Bounds::default();
    well_formed::requirements(&program, ty, &mut bounds);
    assert_eq!(bounds.iter().count(), 0);
    assert!(parameters::type_outlives(
        &program,
        ty,
        Origin::Static,
        &[],
        &bounds
    ));
    let mut scope = Scope::body(0, &[]);
    scope.require_type_outlives(ty, Origin::Static);
    assert!(scope.type_requirements.is_empty());
    assert_eq!(scope.requirements.iter().count(), 0);
}
