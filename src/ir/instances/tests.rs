use super::*;
use crate::ir::{
    Arm, Call, Expr, ExprKind, Function, Param, Passing, PatternBinding, PreparedOperand, Stmt,
    Tag,
    origins::{Origin, Owner},
    parameters::{Parameter, Parameters, TypeParameter},
};
use crate::source::Span;

const SPAN: Span = Span {
    source: 0,
    start: 10,
    end: 20,
};
fn rigid(function: usize, index: usize) -> Ty {
    Ty::Parameter(TypeParameter {
        owner: Owner::Function(function),
        index,
    })
}
fn expression(ty: Ty, kind: ExprKind) -> Expr {
    Expr {
        ty,
        kind,
        span: SPAN,
        place: None,
        temporary: None,
        borrowing: Default::default(),
        case_targets: None,
    }
}
fn body(statements: Vec<Stmt>) -> Block {
    Block {
        span: SPAN,
        statements,
        tail: Some(Box::new(expression(Ty::Unit, ExprKind::Unit))),
        ty: Ty::Unit,
    }
}

// Typed IR fixtures isolate specialization from frontend inference. Each
// template reads its symbolic inputs and returns Unit; calls carry the frozen
// shared contract and explicit checked type vectors.
fn program(arities: &[usize]) -> CheckedProgram {
    let mut program = CheckedProgram {
        implementations: vec![],
        alias_parameters: vec![],
        records: vec![],
        enums: vec![],
        signatures: vec![],
        trait_signatures: vec![],
        traits: Default::default(),
        functions: vec![],
        entry: Some(crate::ir::Entry {
            function: arities.iter().position(|&arity| arity == 0).unwrap(),
            output: crate::ir::EntryOutput::Success(crate::ir::EntrySuccess::Unit),
        }),
        warnings: vec![],
    };
    for (id, &arity) in arities.iter().enumerate() {
        let params: Vec<_> = (0..arity)
            .map(|index| Param {
                default: None,
                name: format!("p{index}"),
                mutable: false,
                ty: rigid(id, index),
            })
            .collect();
        let locals = params
            .iter()
            .map(|p| Local {
                name: p.name.clone(),
                ty: p.ty.clone(),
                mutable: p.mutable,
                parameter: true,
                depth: 1,
            })
            .collect();
        program.signatures.push(Signature {
            implementation: None,
            lexical_implementation: None,
            list_operation: None,
            name: format!("f{id}"),
            parameters: Parameters {
                types: (0..arity).map(|i| format!("T{i}")).collect(),
                origins: vec![],
                order: (0..arity).map(Parameter::Type).collect(),
                ..Default::default()
            },
            type_requirements: vec![],
            bounds: Default::default(),
            params,
            result: Ty::Unit,
        });
        program.functions.push(Function {
            capabilities: Default::default(),
            loans: Default::default(),
            locals,
            body: body(vec![]),
        });
    }
    program
}

fn call(target: usize, types: Vec<Ty>) -> Expr {
    let args = types
        .iter()
        .map(|ty| {
            let kind = match ty {
                Ty::Parameter(parameter) => ExprKind::Local(parameter.index),
                Ty::Bool => ExprKind::Bool(false),
                Ty::Integer(_) => ExprKind::Int(0),
                Ty::List(_) => ExprKind::Call {
                    target: Call::Builtin(crate::ir::Builtin::List),
                    types: vec![],
                    origins: vec![],
                    delivery: vec![],
                    args: vec![],
                },
                Ty::Reference { .. } => ExprKind::Local(0),
                _ => unreachable!("fixture value"),
            };
            PreparedOperand {
                value: expression(ty.clone(), kind),
                storage: crate::ir::OperandStorage::Owned,
            }
        })
        .collect();
    expression(
        Ty::Unit,
        ExprKind::Call {
            target: Call::Function(target),
            delivery: vec![],
            types,
            origins: vec![],
            args,
        },
    )
}
fn set_calls(program: &mut CheckedProgram, source: usize, edges: Vec<Expr>) {
    program.functions[source].body = body(edges.into_iter().map(Stmt::Expr).collect());
}
fn i64_ty() -> Ty {
    Ty::Integer(crate::ir::IntegerType::I64)
}

#[test]
fn closed_instances_are_shared_distinct_and_preserve_owned_parameters() {
    let mut program = program(&[0, 1, 1]);
    set_calls(
        &mut program,
        0,
        vec![
            call(1, vec![i64_ty()]),
            call(1, vec![Ty::List(Box::new(i64_ty()))]),
            call(1, vec![i64_ty()]),
        ],
    );
    // Symbolic monomorphic recursion must resolve back to the same instance.
    set_calls(&mut program, 1, vec![call(1, vec![rigid(1, 0)])]);
    validate_recursion(&program).unwrap();
    let instances = Instances::build(&program).unwrap();
    assert_eq!(
        instances.functions.len(),
        3,
        "unused generic declaration is not emitted"
    );
    assert_eq!(instances.functions[1].arguments, [i64_ty()]);
    assert_eq!(
        instances.functions[2].arguments,
        [Ty::List(Box::new(i64_ty()))]
    );
    for instance in &instances.functions[1..] {
        assert!(instance.locals[0].parameter);
        assert_eq!(instance.locals[0].ty, instance.arguments[0]);
        assert_eq!(
            super::calls(&instance.body)[0].0,
            if instance.arguments[0] == i64_ty() {
                1
            } else {
                2
            }
        );
    }
    let calls = super::calls(&instances.functions[0].body);
    assert_eq!(calls.iter().map(|c| c.0).collect::<Vec<_>>(), [1, 2, 1]);
}

#[test]
fn finite_native_closures_can_exceed_an_implementation_budget() {
    let mut program = program(&vec![0; INSTANCE_COUNT + 1]);
    // A chain reachable from the actual entry, not unused declarations.
    for id in 0..INSTANCE_COUNT {
        set_calls(&mut program, id, vec![call(id + 1, vec![])]);
    }
    let error = match Instances::build(&program) {
        Ok(_) => panic!("finite graph must exceed the instance budget"),
        Err(error) => error,
    };
    assert!(error.contains("implementation resource budget"), "{error}");
    assert!(!error.contains("unbounded"), "{error}");
}

#[test]
fn specialization_preserves_acquired_operands_and_abandoned_prefixes() {
    let program = crate::check_source(
        "fn id[T](value:T)->T{value}\n\
         fn forward[T](value:T)->T{id(value)}\n\
         fn first[T:Copy](value:T,n:i64)->T{value}\n\
         fn copied[T:Copy](value:T)->T{first(value,0)}\n\
         fn forced[T:Copy](value:T)->T{first(move value,0)}\n\
         fn interrupted[T:Copy](value:T)->T{first(value,{return value})}\n\
         fn interrupted_forced[T:Copy](value:T,other:T)->T{first(move value,{return other})}\n\
         fn main()->i64{forward(1)+copied(2)+forced(3)+interrupted(4)+interrupted_forced(5,6)}",
    )
    .unwrap();
    let instances = Instances::build(&program).unwrap();
    for (name, copy, prefix) in [
        ("forward", false, false),
        ("copied", true, false),
        ("forced", false, false),
        ("interrupted", true, true),
        ("interrupted_forced", false, true),
    ] {
        let declaration = program
            .signatures
            .iter()
            .position(|signature| signature.name == name)
            .unwrap();
        let instance = instances
            .functions
            .iter()
            .find(|instance| instance.declaration == declaration)
            .unwrap();
        let tail = instance.body.tail.as_ref().unwrap();
        let operands = match (&tail.kind, prefix) {
            (ExprKind::Call { args, .. }, false) => args,
            (ExprKind::Sequence { prefix, .. }, true) => prefix,
            _ => panic!("unexpected prepared operation for {name}"),
        };
        let operand = &operands[0];
        assert_eq!(operand.storage, crate::ir::OperandStorage::Owned);
        assert_eq!(operand.value.ty, i64_ty());
        assert!(
            matches!(
                (&operand.value.kind, copy),
                (ExprKind::Copy(_), true) | (ExprKind::Move(_), false)
            ),
            "{name}"
        );
    }
}

#[test]
fn only_the_entry_roots_reachable_declarations_and_direct_calls() {
    let mut program = program(&[1, 0, 0, 0]);
    program.entry.as_mut().unwrap().function = 2;
    set_calls(
        &mut program,
        2,
        vec![call(0, vec![i64_ty()]), call(1, vec![])],
    );
    let instances = Instances::build(&program).unwrap();
    assert_eq!(instances.functions.len(), 3);
    assert_eq!(instances.root(2), 0);
    assert_eq!(instances.functions[0].declaration, 2);
    assert_eq!(instances.functions[1].declaration, 1);
    assert_eq!(instances.functions[2].declaration, 0);
    let targets: std::collections::BTreeSet<_> = super::calls(&instances.functions[0].body)
        .iter()
        .map(|call| call.0)
        .collect();
    assert_eq!(targets, [1, 2].into_iter().collect());
}

#[test]
fn unused_recursive_templates_reject_growth_reset_and_cycle_permutation() {
    for types in [vec![Ty::List(Box::new(rigid(1, 0)))], vec![i64_ty()]] {
        let mut program = program(&[0, 1]);
        set_calls(&mut program, 1, vec![call(1, types)]);
        let error = validate_recursion(&program).unwrap_err();
        assert_eq!(error.code, "T010");
        assert_eq!(error.span, SPAN);
        set_calls(&mut program, 0, vec![call(1, vec![i64_ty()])]);
        assert_eq!(
            validate_recursion(&program).unwrap_err().code,
            "T010",
            "a favorable root instance cannot rescue the template"
        );
    }
    let mut program = program(&[0, 2]);
    set_calls(
        &mut program,
        1,
        vec![call(1, vec![rigid(1, 1), rigid(1, 0)])],
    );
    assert_eq!(validate_recursion(&program).unwrap_err().code, "T010");
}

#[test]
fn mutual_binder_reordering_is_valid_only_when_all_cycles_compose_to_identity() {
    let mut program = program(&[0, 2, 2]);
    set_calls(&mut program, 0, vec![call(1, vec![i64_ty(), Ty::Bool])]);
    set_calls(
        &mut program,
        1,
        vec![call(2, vec![rigid(1, 1), rigid(1, 0)])],
    );
    set_calls(
        &mut program,
        2,
        vec![call(1, vec![rigid(2, 1), rigid(2, 0)])],
    );
    validate_recursion(&program).unwrap();
    let instances = Instances::build(&program).unwrap();
    assert_eq!(instances.functions.len(), 3);
    assert_eq!(instances.functions[2].arguments, [Ty::Bool, i64_ty()]);
    assert_eq!(super::calls(&instances.functions[2].body)[0].0, 1);
    // The additional edge conflicts with the same SCC's established binder map.
    program.functions[2]
        .body
        .statements
        .push(Stmt::Expr(call(1, vec![rigid(2, 0), rigid(2, 1)])));
    assert_eq!(validate_recursion(&program).unwrap_err().code, "T010");
}

#[test]
fn origins_share_machine_instances_without_becoming_runtime_arguments() {
    let mut program = program(&[0, 1]);
    let reference = |origin| Ty::Reference {
        origin,
        access: crate::ir::loans::Access::Shared,
        referent: Box::new(i64_ty()),
    };
    let a = Origin::Parameter {
        owner: Owner::Function(0),
        index: 0,
    };
    let b = Origin::Parameter {
        owner: Owner::Function(0),
        index: 1,
    };
    // The root's reference inputs supply these types to the two checked calls.
    program.signatures[0].parameters.origins = vec!["a".into(), "b".into()];
    for (index, origin) in [a, b].into_iter().enumerate() {
        program.signatures[0].params.push(Param {
            default: None,
            name: format!("input{index}"),
            ty: reference(origin),
            mutable: false,
        });
        program.functions[0].locals.push(Local {
            name: format!("input{index}"),
            ty: reference(origin),
            parameter: true,
            mutable: false,
            depth: 1,
        });
    }
    let first = call(1, vec![reference(a)]);
    let mut second = call(1, vec![reference(b)]);
    let ExprKind::Call { args, .. } = &mut second.kind else {
        unreachable!()
    };
    args[0].value.kind = ExprKind::Local(1);
    set_calls(&mut program, 0, vec![first, second]);
    let instances = Instances::build(&program).unwrap();
    assert_eq!(instances.functions.len(), 2);
    assert_eq!(
        super::calls(&instances.functions[0].body)
            .iter()
            .map(|c| c.0)
            .collect::<Vec<_>>(),
        [1, 1]
    );
    assert_eq!(
        instances.functions[1].signature.params.len(),
        1,
        "no origin runtime slots"
    );
    assert_eq!(
        instances.functions[1].signature.params[0].ty,
        reference(Origin::Static)
    );
}

#[test]
fn specialization_preserves_symbolic_match_binding_and_reachability() {
    let mut program = program(&[0, 1]);
    set_calls(&mut program, 0, vec![call(1, vec![i64_ty()])]);
    let payload = rigid(1, 0);
    let result = Ty::Result(Box::new(payload.clone()), Box::new(Ty::Never));
    program.signatures[1].params[0].ty = result.clone();
    program.functions[1].locals[0].ty = result.clone();
    let borrowed = Ty::Reference {
        origin: Origin::inferred(1, SPAN, 0),
        access: crate::ir::loans::Access::Shared,
        referent: Box::new(payload),
    };
    program.functions[1].locals.push(Local {
        name: "payload".into(),
        ty: borrowed,
        mutable: false,
        parameter: false,
        depth: 1,
    });
    program.functions[1].body = body(vec![Stmt::Expr(expression(
        Ty::Unit,
        ExprKind::Match {
            value: Box::new(expression(result, ExprKind::Local(0))),
            dereferences: 0,
            consuming: false,
            retain_support: true,
            arms: vec![
                Arm {
                    retain_selected_support: false,
                    test: crate::ir::MatchTest::Variant(Tag::Ok),
                    tests: vec![],
                    guard: None,
                    next_pattern: vec![],
                    next_guard: None,
                    reachable: true,
                    bindings: vec![PatternBinding {
                        projection: vec![crate::ir::PatternProjection::Variant(Tag::Ok)],
                        local: 1,
                        passing: Passing::Shared,
                        discard: false,
                        span: SPAN,
                    }],
                    body: body(vec![]),
                },
                Arm {
                    retain_selected_support: false,
                    test: crate::ir::MatchTest::Variant(Tag::Err),
                    tests: vec![],
                    guard: None,
                    next_pattern: vec![],
                    next_guard: None,
                    reachable: false,
                    bindings: vec![],
                    body: body(vec![]),
                },
            ],
        },
    ))]);
    let Stmt::Expr(root_call) = &mut program.functions[0].body.statements[0] else {
        unreachable!()
    };
    let ExprKind::Call { args, .. } = &mut root_call.kind else {
        unreachable!()
    };
    args[0].value = expression(
        Ty::Result(Box::new(i64_ty()), Box::new(Ty::Never)),
        ExprKind::Construct {
            tag: Tag::Ok,
            payload: Some(Box::new(expression(i64_ty(), ExprKind::Int(0)))),
        },
    );
    let instances = Instances::build(&program).unwrap();
    let instance = &instances.functions[1];
    assert!(matches!(instance.locals[1].ty, Ty::Reference { .. }));
    let Stmt::Expr(expr) = &instance.body.statements[0] else {
        unreachable!()
    };
    let ExprKind::Match {
        consuming, arms, ..
    } = &expr.kind
    else {
        unreachable!()
    };
    assert!(!consuming);
    assert_eq!(arms[0].bindings[0].passing, Passing::Shared);
    assert!(!arms[1].reachable);
}
