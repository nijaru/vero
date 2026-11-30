use super::*;
use crate::{
    ast,
    check::{
        Declaration, Input, Symbol, aliases,
        flow::Flow,
        typing::{Call, Typing},
    },
    ir::{
        IntegerType, Ty,
        origins::Origin,
        parameters::{Parameter, TypeParameter, TypeRequirement},
    },
    source::Result,
};
use std::collections::BTreeMap;

// Exercise the production header and lexical passes independently of the
// operational family schemas, which belong to the subsequent migration.
fn front_end(
    source: &str,
    inspect: impl FnOnce(&CheckedProgram, &Names<'_>, &[FunctionDefinition<'_>]) -> Result<()>,
) -> Result<()> {
    let inputs = [Input {
        name: "main".into(),
        syntax: crate::parser::parse(source, 0)?,
        imports: BTreeMap::new(),
        member_roots: Default::default(),
        standard: None,
    }];
    let mut program = CheckedProgram {
        implementations: vec![],
        alias_parameters: vec![],
        records: vec![],
        enums: vec![],
        signatures: vec![],
        trait_signatures: vec![],
        traits: Default::default(),
        functions: vec![],
        entry: None,
        warnings: vec![],
    };
    let mut functions = vec![];
    let mut definitions = vec![];
    let mut symbols = BTreeMap::new();
    for declaration in &inputs[0].syntax.declarations {
        let (name, public, symbol) = match declaration {
            ast::Decl::Function(syntax) => {
                let id = functions.len();
                functions.push(FunctionDefinition {
                    module: 0,
                    syntax,
                    implementation: None,
                });
                (&syntax.name, syntax.public, Symbol::Function(id))
            }
            ast::Decl::Alias {
                name,
                public,
                parameters,
                bounds,
                ty,
                ..
            } => {
                let id = definitions.len();
                program
                    .alias_parameters
                    .push(Scope::generic(Owner::Alias(id), parameters)?.1);
                definitions.push(aliases::Definition {
                    module: 0,
                    name,
                    parameters,
                    bounds,
                    ty,
                });
                (name, *public, Symbol::Alias(id))
            }
            _ => panic!("function/alias fixture"),
        };
        symbols.insert(
            name.clone(),
            Declaration {
                symbol,
                public,
                span: crate::source::Span {
                    source: 0,
                    start: 0,
                    end: 0,
                },
            },
        );
    }
    let names = Names {
        inputs: &inputs,
        module_owners: &[0],
        local_members: &[BTreeMap::new()],
        symbols: vec![symbols],
        methods: Default::default(),
        traits: Default::default(),
        aliases: aliases::Aliases::new(definitions),
    };
    names.resolve_aliases(&program)?;
    check(&mut program, &names, &functions)?;
    inspect(&program, &names, &functions)
}

#[test]
fn sized_kinds_come_from_the_whole_interface_not_reference_targets() {
    for (source, required) in [
        ("fn f[T](value:T)->void{}", true),
        ("fn f[T]()->T{loop{}}", true),
        ("fn f[T]()->List[T]{loop{}}", true),
        ("type Values[T]=List[T]\nfn f[T]()->Values[T]{loop{}}", true),
        ("type Empty[T:Sized]=void\nfn f[T]()->Empty[T]{}", true),
        ("fn f[T](value:ref T)->ref T{value}", false),
        (
            "type Identity[T]=T\nfn f[T](value:ref Identity[T])->ref T{value}",
            false,
        ),
        ("fn f[T]()->void{}", false),
    ] {
        front_end(source, |program, _, _| {
            let parameter = Ty::Parameter(TypeParameter {
                owner: Owner::Function(0),
                index: 0,
            });
            assert_eq!(
                program.signatures[0]
                    .type_requirements
                    .contains(&TypeRequirement::Sized(parameter)),
                required,
                "{source}"
            );
            Ok(())
        })
        .unwrap();
    }
    for source in [
        "fn f[T](callback:fnptr(T)->bool)->void{}",
        "fn f[T,origin a](callback:fnptr()->ref[a] List[T])->void where T:origin a {}",
        "type Empty[T:Sized]=bool\nfn f[T](callback:fnptr()->Empty[T])->void{}",
    ] {
        front_end(source, |program, _, _| {
            let signature = &program.signatures[0];
            assert!(
                signature
                    .type_requirements
                    .iter()
                    .all(|required| !matches!(required, TypeRequirement::Sized(_)))
            );
            let Ty::FunctionPointer(contract) = &signature.params[0].ty else {
                panic!("callback type")
            };
            let parameter = Ty::Parameter(TypeParameter {
                owner: Owner::Function(0),
                index: 0,
            });
            assert!(
                contract
                    .type_requirements
                    .contains(&TypeRequirement::Sized(parameter))
            );
            Ok(())
        })
        .unwrap();
    }
}

#[test]
fn nominal_sized_requirements_follow_inline_storage_not_phantom_arguments() {
    let program = crate::check_source("struct Inline[T]{value:T}\nstruct RefOnly[origin a,T]{value:ref[a] T}\nstruct Phantom[T]{id:i64}\nstruct Container[T]{values:List[T]}\nenum Maybe[T]{Some(T),None}\nfn main()->i64{0}").unwrap();
    for (name, required) in [
        ("Inline", true),
        ("RefOnly", false),
        ("Phantom", false),
        ("Container", true),
    ] {
        let (id, declaration) = program
            .records
            .iter()
            .enumerate()
            .find(|(_, declaration)| declaration.name == name)
            .expect("fixture record");
        let parameter = Ty::Parameter(TypeParameter {
            owner: Owner::Record(id),
            index: 0,
        });
        assert_eq!(
            declaration
                .type_requirements
                .contains(&TypeRequirement::Sized(parameter)),
            required,
            "{}",
            declaration.name
        );
    }
    let (id, declaration) = program
        .enums
        .iter()
        .enumerate()
        .find(|(_, declaration)| declaration.name == "Maybe")
        .expect("fixture enum");
    let parameter = Ty::Parameter(TypeParameter {
        owner: Owner::Enum(id),
        index: 0,
    });
    assert!(
        declaration
            .type_requirements
            .contains(&TypeRequirement::Sized(parameter))
    );
}

#[test]
fn input_facts_freeze_all_parameters_and_output_facts_must_be_proved() {
    for parameters in ["value:T, witness:Checked[T]", "witness:Checked[T], value:T"] {
        front_end(
            &format!(
                "type Checked[T:Copy]=T\nfn f[T,origin a]({parameters})->ref[a] T where T:origin a{{loop{{}}}}"
            ),
            |program, _, _| {
                let signature = &program.signatures[0];
                assert!(matches!(
                    signature.parameters.order.as_slice(),
                    [Parameter::Type(0), Parameter::Origin(0)]
                ));
                let rigid = Ty::Parameter(TypeParameter {
                    owner: Owner::Function(0),
                    index: 0,
                });
                assert!(program.copyable(&rigid));
                assert!(!program.must_use(&rigid));
                assert!(program.contains_borrow(&rigid));
                assert!(program.inhabited(&rigid));
                assert!(!program.needs_drop(&rigid));
                assert!(!program.has_drop_hook(&rigid));
                assert!(
                    signature
                        .type_requirements
                        .contains(&TypeRequirement::Copy(rigid))
                );
                Ok(())
            },
        )
        .unwrap();
    }
    front_end(
        "fn f[T](value:T, read:T, reference:ref T)->ref T{reference}",
        |program, _, _| {
            let signature = &program.signatures[0];
            assert_eq!(signature.parameters.order.len(), 1);
            assert_eq!(signature.parameters.origins.len(), 1);
            assert!(!program.copyable(&signature.params[0].ty));
            assert!(program.copyable(&signature.params[2].ty));
            assert!(program.needs_drop(&signature.params[0].ty));
            assert!(program.has_drop_hook(&signature.params[0].ty));
            Ok(())
        },
    )
    .unwrap();
    for source in [
        "type Checked[T:Copy]=T\nfn bad[T](value:T)->Checked[T]{value}",
        "fn bad[T,origin a](value:T)->ref[a] T{loop{}}",
    ] {
        assert_eq!(
            front_end(source, |_, _, _| Ok(())).unwrap_err().code,
            "T001",
            "{source}"
        );
    }
    front_end(
        "fn valid[T,origin a](value:ref[a] T)->ref[a] T{value}",
        |_, _, _| Ok(()),
    )
    .unwrap();
}

#[test]
fn output_elision_filters_only_publicly_static_input_origins() {
    // Inspect the frozen interface without consulting any function body.
    for (source, selected) in [
        (
            "fn f(data:ByteView,label:ByteView[origin static])->ByteView{loop{}}",
            Some(0),
        ),
        (
            "fn f(label:ByteView[origin static],data:ByteView)->ByteView{loop{}}",
            Some(1),
        ),
        (
            "fn f(data:ref i64,label:ByteView[origin static])->ref i64{loop{}}",
            Some(0),
        ),
        (
            "fn f(data:ByteView,value:ref[static] i64)->ref i64{loop{}}",
            Some(0),
        ),
        (
            "fn f(slot:ref ByteView[origin static],label:ByteView[origin static])->ByteView{loop{}}",
            Some(0),
        ),
        (
            "type Slot[origin a,origin b]=ref[a] ByteView[origin b]\nfn f(slot:Slot,label:ByteView[origin static])->ByteView{loop{}}",
            Some(0),
        ),
        (
            "fn f[T](slot:ref T,label:ByteView[origin static])->ref T where T:origin static{loop{}}",
            Some(0),
        ),
        (
            "fn f[origin label](data:ByteView,label:ByteView[origin label])->ByteView where origin label:static{loop{}}",
            Some(0),
        ),
        (
            "fn f[origin label,origin middle](data:ByteView,label:ByteView[origin label])->ByteView where origin label:middle,origin middle:static{loop{}}",
            Some(0),
        ),
        (
            "type Label[origin a]=ByteView[origin a] where origin a:static\nfn f[origin a](data:ByteView,label:Label[origin a])->ByteView{loop{}}",
            Some(0),
        ),
        (
            "fn f[origin a](data:ByteView,slot:ref[static] ref[a] i64)->ByteView{loop{}}",
            Some(0),
        ),
        (
            "fn f(label:ByteView[origin static])->ByteView{loop{}}",
            None,
        ),
        (
            "fn f[origin a](label:ByteView[origin a])->ByteView where origin a:static{loop{}}",
            None,
        ),
        (
            "type Erased[origin a]=i64 where origin a:static\nfn f[origin a](data:ByteView,ignored:Erased[origin a])->ByteView{loop{}}",
            Some(0),
        ),
        (
            "fn f(data:ByteView,value:ref[static] i64)->ref[static] i64{loop{}}",
            None,
        ),
    ] {
        front_end(source, |program, _, _| {
            let signature = &program.signatures[0];
            let expected = selected.map_or(Origin::Static, |index| {
                types::embedded_origins(&signature.params[index].ty)[0]
            });
            assert_eq!(
                types::embedded_origins(&signature.result),
                vec![expected],
                "{source}"
            );
            Ok(())
        })
        .unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
}

#[test]
fn static_equivalence_survives_output_well_formedness_proof() {
    front_end(
        "fn f[origin a](label:ByteView[origin a],data:ByteView)->ref ByteView[origin a] where origin a:static{loop{}}",
        |program, _, _| {
            let signature = &program.signatures[0];
            let label = types::embedded_origins(&signature.params[0].ty)[0];
            let data = types::embedded_origins(&signature.params[1].ty)[0];
            // Selection normalizes static candidates, not named input binders
            // or explicitly written occurrences of them in the output.
            assert_eq!(
                types::embedded_origins(&signature.result),
                vec![data, label]
            );
            assert!(signature.bounds.outlives(label, data));
            Ok(())
        },
    )
    .unwrap();
}

fn infer(source: &str, expected: &[Ty]) -> Result<()> {
    front_end(source, |program, names, definitions| {
        let caller = definitions.len() - 1;
        let syntax = definitions[caller].syntax;
        let mut flow = Flow::resolve(syntax)?;
        let (typing, _) = Typing::resolve(program, names, 0, caller, syntax, &mut flow)?;
        let tail = syntax.body.tail.as_ref().expect("fixture call tail");
        let Call::Function { types, .. } = typing.call(tail.span) else {
            panic!("resolved call")
        };
        assert_eq!(types, expected);
        Ok(())
    })
}

#[test]
fn call_types_infer_from_arguments_later_numeric_uses_and_expected_results() {
    let u8_ty = Ty::Integer(IntegerType::U8);
    for application in ["id(n)", "id[_](n)", "id[u8](n)", "id[Id[_]](n)"] {
        infer(&format!("type Id[T]=T\nfn id[T](value:T)->T{{value}}\nfn use_u8(n:u8)->void{{()}}\nfn main()->u8{{let n=1;use_u8(n);{application}}}"), std::slice::from_ref(&u8_ty)).unwrap();
    }
    infer(
        "fn make[T]()->List[T]{List[_].new()}\nfn main()->List[u8]{make()}",
        std::slice::from_ref(&u8_ty),
    )
    .unwrap();
    infer(
        "fn id[T](value:T)->T{value}\nfn main()->i64{id(7)}",
        &[Ty::Integer(IntegerType::I64)],
    )
    .unwrap();
    for source in [
        "fn unused[T](n:i64)->i64{n}\nfn main()->i64{unused(7)}",
        "fn same[T](a:T,b:T)->T{a}\nfn main()->i64{same(1,true)}",
        "fn id[T](value:T)->T{value}\nfn main()->i64{id[bool](7)}",
        "fn id[T,origin a](value:T)->T{value}\nfn main()->i64{id[origin static,i64](7)}",
        "fn id[T](value:T)->T{value}\nfn main()->i64{id[i64,origin static](7)}",
    ] {
        assert_eq!(infer(source, &[]).unwrap_err().code, "T001", "{source}");
    }
}

#[test]
fn methods_expose_only_written_slots_and_keep_internal_origins_distinct() {
    let program = crate::check_source("struct Row[origin data]{data:ByteView[origin data]}\nimpl[origin owner] Row[origin owner]{fn bind[T,origin call](self:ref Row[origin owner],p:ref[call] i64,q:ref i64)->i64{deref p+deref q}}\nfn main()->i64{0}").unwrap();
    let function = program
        .signatures
        .iter()
        .position(|s| s.name == "bind")
        .unwrap();
    let caller = program.entry.as_ref().unwrap().function;
    let names = Names {
        inputs: &[],
        module_owners: &[],
        local_members: &[],
        symbols: vec![],
        methods: Default::default(),
        traits: Default::default(),
        aliases: aliases::Aliases::new(vec![]),
    };
    let span = crate::source::Span {
        source: 0,
        start: 0,
        end: 1,
    };
    let explicit = [
        ast::TypeArg::Type(ast::TypeExpr {
            kind: ast::TypeExprKind::Named {
                path: vec!["u8".into()],
                args: None,
            },
            span,
        }),
        ast::TypeArg::Origin(ast::OriginExpr {
            name: "_".into(),
            span,
        }),
    ];
    let (header, _) = crate::check::call_header::CallHeader::source(
        &program,
        &names,
        0,
        caller,
        function,
        Some(&explicit),
        2,
        true,
        crate::check::call_header::ApplicationKind::Call(&Ty::clone),
        span,
    )
    .unwrap();
    assert!(matches!(
        header.signature.parameters.order.as_slice(),
        [Parameter::Type(0), Parameter::Origin(1)]
    ));
    assert_eq!(header.origins.len(), 4);
    assert_eq!(
        header
            .origins
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    assert_eq!(header.types, [Ty::Integer(IntegerType::U8)]);
}

#[test]
fn call_requirements_survive_erasure_and_do_not_specialize_invalid_bodies() {
    for source in [
        "fn f[T:Copy](n:i64)->i64{n}\nfn main()->i64{f[Bytes](7)}",
        "type Checked[T:Copy]=void\nfn f[T](n:Checked[T])->i64{7}\nfn main()->i64{f[Bytes](())}",
        "type Checked[T:Copy]=void\nfn f[T](n:i64)->i64{n}\nfn main()->i64{f[Checked[Bytes]](7)}",
    ] {
        assert_eq!(infer(source, &[]).unwrap_err().code, "T001", "{source}");
    }
    let large = format!("{}void{}", "D[".repeat(13), "]".repeat(13));
    let source = format!(
        "type D[T]=Result[T,T]\nfn f[T](a:T,b:T,c:T,d:T)->void{{()}}\nfn main(n:{large})->void{{f(n,n,n,n)}}"
    );
    let error = infer(&source, &[]).unwrap_err();
    assert_eq!(
        &source[error.span.start..error.span.end],
        "f(n,n,n,n)",
        "{error:?}"
    );
    assert_eq!(error.code, "T010");
    assert!(error.message.contains("type-size limit"), "{error:?}");
    infer(
        "fn f[T:Copy](n:i64)->i64{n}\nfn main()->i64{f[u8](7)}",
        &[Ty::Integer(IntegerType::U8)],
    )
    .unwrap();
    let error = crate::check_source("fn bad[T](n:T)->T{n+n}\nfn main()->i64{bad[i64](7)}")
        .err()
        .unwrap();
    assert_eq!(error.code, "T001");
    assert_eq!(
        crate::check_source("fn main[T]()->i64{0}")
            .err()
            .unwrap()
            .code,
        "T001"
    );
    for actual in ["ByteView", "ref[_] i64", "Erase[ByteView]"] {
        let source = format!(
            "type Erase[T]=void\nfn f[T](n:i64)->i64{{n}}\nfn main()->i64{{f[{actual}](7)}}"
        );
        let error = crate::check_source(&source).err().unwrap();
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(
            error.message.contains("ambiguous application origin"),
            "{error:?}"
        );
    }
    crate::check_source("fn f[T](n:i64)->i64{n}\nfn main()->i64{f[ByteView[origin static]](7)}")
        .unwrap();
    // Typed, phantom function binders and ordinary methods need no family storage.
    crate::check_source(
        "struct S{}\nimpl S{fn value[T:Copy](self:ref S)->i64{7}}\nfn main()->i64{S{}.value[u8]()}",
    )
    .unwrap();
}

#[test]
fn standard_list_cannot_claim_effects_for_a_different_body() {
    let mut graph = crate::load::memory("fn main() {}").unwrap();
    let module = crate::stdlib::Module::Slice;
    let id = graph
        .inputs
        .iter()
        .position(|input| input.standard == Some(module))
        .unwrap();
    let source = module.source();
    for call in [
        "_reserve_list_or_trap(move self,",
        "_try_reserve_list(move self,",
        "_push_list_or_trap(move self,",
        "_try_push_list(move self,",
        "_pop_list(move self)",
        "_clear_list(move self)",
        "_remove_list(move self,",
        "_swap_remove_list(move self,",
    ] {
        let line = format!("\n        {call}");
        let modified = source.text().replace(
            &line,
            &format!("\n        deref self = List[T].new(){line}"),
        );
        assert_ne!(source.text(), modified);
        graph.inputs[id].syntax = crate::parser::parse(&modified, id).unwrap();
        let error = crate::check::check(&graph.inputs)
            .err()
            .expect("nonprimitive implementation");
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(error.message.contains("delegate directly"), "{error:?}");
    }
}
