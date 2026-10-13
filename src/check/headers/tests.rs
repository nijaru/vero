use super::*;
use crate::{
    ast,
    check::{
        Declaration, Input, Symbol, aliases,
        flow::Flow,
        typing::{Call, Typing},
    },
    ir::{
        ArgumentAdjustment, IntegerType, Passing,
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
        standard: None,
    }];
    let mut program = CheckedProgram {
        implementations: vec![],
        alias_parameters: vec![],
        records: vec![],
        enums: vec![],
        signatures: vec![],
        functions: vec![],
        entry: None,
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
        symbols.insert(name.clone(), Declaration { symbol, public });
    }
    let names = Names {
        inputs: &inputs,
        symbols: vec![symbols],
        methods: Default::default(),
        aliases: aliases::Aliases::new(definitions),
    };
    names.resolve_aliases(&program)?;
    check(&mut program, &names, &functions)?;
    inspect(&program, &names, &functions)
}

#[test]
fn input_facts_freeze_all_parameters_and_output_facts_must_be_proved() {
    for parameters in ["value:T, witness:Checked[T]", "witness:Checked[T], value:T"] {
        front_end(
            &format!(
                "type Checked[T:Copy]=T\nfn f[T,'a]({parameters})->&'a T where T:'a{{loop{{}}}}"
            ),
            |program, _, _| {
                let signature = &program.signatures[0];
                assert!(matches!(
                    signature.parameters.order.as_slice(),
                    [Parameter::Type(0), Parameter::Origin(0)]
                ));
                assert!(
                    signature
                        .params
                        .iter()
                        .all(|p| p.passing == Passing::ReadCopy)
                );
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
        "fn f[T](move value:T, read:T, reference:&T)->&T{reference}",
        |program, _, _| {
            let signature = &program.signatures[0];
            assert_eq!(signature.parameters.order.len(), 1);
            assert_eq!(signature.parameters.origins.len(), 1);
            assert_eq!(signature.params[0].passing, Passing::Take);
            assert_eq!(signature.params[1].passing, Passing::Shared);
            assert_eq!(signature.params[0].adjustment, ArgumentAdjustment::Value);
            assert_eq!(
                signature.params[2].adjustment,
                ArgumentAdjustment::Reference
            );
            assert!(program.needs_drop(&signature.params[0].ty));
            assert!(program.has_drop_hook(&signature.params[0].ty));
            Ok(())
        },
    )
    .unwrap();
    for source in [
        "type Checked[T:Copy]=T\nfn bad[T](value:T)->Checked[T]{value}",
        "fn bad[T,'a](value:T)->&'a T{loop{}}",
    ] {
        assert_eq!(
            front_end(source, |_, _, _| Ok(())).unwrap_err().code,
            "T001",
            "{source}"
        );
    }
    front_end(
        "fn valid[T,'a](value:&'a T)->&'a T{value}",
        |_, _, _| Ok(()),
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
    for application in ["id(n)", "id[_](n)", "id[U8](n)", "id[Id[_]](n)"] {
        infer(&format!("type Id[T]=T\nfn id[T](move value:T)->T{{value}}\nfn use_u8(n:U8)->Unit{{()}}\nfn main()->U8{{let n=1;use_u8(n);{application}}}"), std::slice::from_ref(&u8_ty)).unwrap();
    }
    infer(
        "fn make[T]()->List[T]{list()}\nfn main()->List[U8]{make()}",
        std::slice::from_ref(&u8_ty),
    )
    .unwrap();
    infer(
        "fn id[T](move value:T)->T{value}\nfn main()->I64{id(7)}",
        &[Ty::Integer(IntegerType::I64)],
    )
    .unwrap();
    for source in [
        "fn unused[T](n:I64)->I64{n}\nfn main()->I64{unused(7)}",
        "fn same[T](a:T,b:T)->T{a}\nfn main()->I64{same(1,true)}",
        "fn id[T](move value:T)->T{value}\nfn main()->I64{id[Bool](7)}",
        "fn id[T,'a](move value:T)->T{value}\nfn main()->I64{id['static,I64](7)}",
        "fn id[T](move value:T)->T{value}\nfn main()->I64{id[I64,'static](7)}",
    ] {
        assert_eq!(infer(source, &[]).unwrap_err().code, "T001", "{source}");
    }
}

#[test]
fn methods_expose_only_written_slots_and_keep_internal_origins_distinct() {
    let program = crate::check_source("struct Row['data]{data:ByteView['data]}\nimpl['owner] Row['owner]{fn bind[T,'call](self:Row['owner],p:&'call I64,q:&I64)->I64{*p+*q}}\nfn main()->I64{0}").unwrap();
    let function = program
        .signatures
        .iter()
        .position(|s| s.name == "bind")
        .unwrap();
    let caller = program.entry.as_ref().unwrap().function;
    let names = Names {
        inputs: &[],
        symbols: vec![],
        methods: Default::default(),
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
                path: vec!["U8".into()],
                args: vec![],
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
        span,
    )
    .unwrap();
    assert!(matches!(
        header.signature.parameters.order.as_slice(),
        [Parameter::Type(0), Parameter::Origin(1)]
    ));
    assert_eq!(header.origins.len(), 3);
    assert_eq!(
        header
            .origins
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    assert_eq!(header.types, [Ty::Integer(IntegerType::U8)]);
}

#[test]
fn call_requirements_survive_erasure_and_do_not_specialize_invalid_bodies() {
    for source in [
        "fn f[T:Copy](n:I64)->I64{n}\nfn main()->I64{f[Bytes](7)}",
        "type Checked[T:Copy]=Unit\nfn f[T](n:Checked[T])->I64{7}\nfn main()->I64{f[Bytes](())}",
        "type Checked[T:Copy]=Unit\nfn f[T](n:I64)->I64{n}\nfn main()->I64{f[Checked[Bytes]](7)}",
    ] {
        assert_eq!(infer(source, &[]).unwrap_err().code, "T001", "{source}");
    }
    let large = format!("{}Unit{}", "D[".repeat(13), "]".repeat(13));
    let source = format!(
        "type D[T]=Result[T,T]\nfn f[T](a:T,b:T,c:T,d:T)->Unit{{()}}\nfn main(move n:{large})->Unit{{f(n,n,n,n)}}"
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
        "fn f[T:Copy](n:I64)->I64{n}\nfn main()->I64{f[U8](7)}",
        &[Ty::Integer(IntegerType::U8)],
    )
    .unwrap();
    let error = crate::check_source("fn bad[T](n:T)->T{n+n}\nfn main()->I64{bad[I64](7)}")
        .err()
        .unwrap();
    assert_eq!(error.code, "T001");
    assert_eq!(
        crate::check_source("fn main[T]()->I64{0}")
            .err()
            .unwrap()
            .code,
        "T001"
    );
    for actual in ["ByteView", "&'_ I64", "Erase[ByteView]"] {
        let source = format!(
            "type Erase[T]=Unit\nfn f[T](n:I64)->I64{{n}}\nfn main()->I64{{f[{actual}](7)}}"
        );
        let error = crate::check_source(&source).err().unwrap();
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(
            error.message.contains("ambiguous application origin"),
            "{error:?}"
        );
    }
    crate::check_source("fn f[T](n:I64)->I64{n}\nfn main()->I64{f[ByteView['static]](7)}").unwrap();
    // Typed, phantom function binders and ordinary methods need no family storage.
    crate::check_source(
        "struct S{}\nimpl S{fn value[T:Copy](self:S)->I64{7}}\nfn main()->I64{S{}.value[U8]()}",
    )
    .unwrap();
}
