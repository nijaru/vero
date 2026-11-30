use super::*;
use crate::{ast, ir::CheckedProgram};
use crate::{
    check::Names,
    ir::{
        Param, Passing, Signature,
        borrowing::Holder,
        capabilities::Position,
        incoming::Incoming,
        origins::{Bounds, Owner},
    },
};

// Explicit metadata for this isolated Frame fixture, not source declarations.
fn bind_local(
    checker: &mut FunctionChecker<'_>,
    id: usize,
    name: &str,
    ty: Ty,
    borrowing: crate::ir::borrowing::Borrowing,
) {
    assert_eq!(id, checker.locals.len(), "fixture binding order");
    checker.locals.push(crate::ir::Local {
        name: name.into(),
        ty,
        mutable: false,
        parameter: false,
        depth: checker.depth,
    });
    checker.bind(id, borrowing);
}

#[test]
fn exact_current_holders_waive_only_the_loaded_descriptor() {
    let syntax = crate::parser::parse(
        "fn f[origin a,origin b](r:mut[a] mut[b] i64)->i64 where origin b:a {0}",
        0,
    )
    .unwrap();
    let ast::Decl::Function(syntax) = &syntax.declarations[0] else {
        unreachable!()
    };
    let origin = |index| Origin::Parameter {
        owner: Owner::Function(0),
        index,
    };
    let inner = Ty::Reference {
        origin: origin(1),
        access: Access::Exclusive,
        referent: Box::new(Ty::Integer(crate::ir::IntegerType::I64)),
    };
    let outer = Ty::Reference {
        origin: origin(0),
        access: Access::Exclusive,
        referent: Box::new(inner.clone()),
    };
    let mut bounds = Bounds::default();
    bounds.require(origin(1), origin(0));
    // Isolate exact-role handling and recursive DATA grants in the checker.
    // Collection-summary cases below remain source-rejected.
    let program = CheckedProgram {
        implementations: vec![],
        alias_parameters: vec![],
        records: vec![],
        enums: vec![],
        trait_signatures: vec![],
        traits: Default::default(),
        signatures: vec![Signature {
            implementation: None,
            lexical_implementation: None,
            list_operation: None,
            name: "f".into(),
            parameters: crate::ir::parameters::Parameters {
                types: vec![],
                origins: vec!["a".into(), "b".into()],
                order: (0..2)
                    .map(crate::ir::parameters::Parameter::Origin)
                    .collect(),
                ..Default::default()
            },
            type_requirements: vec![],
            bounds,
            params: vec![Param {
                default: None,
                name: "r".into(),
                mutable: false,
                ty: outer.clone(),
            }],
            result: Ty::Integer(crate::ir::IntegerType::I64),
        }],
        functions: vec![],
        entry: None,
        warnings: vec![],
    };
    let names = Names {
        inputs: &[],
        module_owners: &[],
        local_members: &[],
        symbols: vec![],
        methods: Default::default(),
        traits: Default::default(),
        aliases: crate::check::aliases::Aliases::new(vec![]),
    };
    let prepared = crate::check::body::Prepared::resolve(&program, &names, 0, 0, syntax).unwrap();
    let mut warnings = Vec::new();
    let suppliers = crate::check::families::Suppliers::new(&program);
    let mut checker = FunctionChecker::new(&suppliers, &mut warnings, 0, prepared);
    checker.live.use_local(0);
    let span = |start| Span {
        source: 0,
        start,
        end: start + 1,
    };
    let mut value = checker.expression(outer.clone(), ExprKind::Local(0), span(1));
    value.place = Some(Place {
        root: PlaceRoot::Local(0),
        fields: vec![],
    });
    value.borrowing = checker.states[&0].borrowing.clone();
    assert_eq!(
        checker.descriptor_holder(&value, &[]),
        Some(Holder::Exact([Position::Local(0, vec![])].into()))
    );
    // Freezing retains an address for other purposes, not an exemption for
    // whatever descriptor currently occupies that address.
    let mut frozen = checker.expression(outer.clone(), ExprKind::Local(0), span(2));
    frozen.place = value.place.clone();
    frozen.borrowing = checker.freeze_value(&value.borrowing, span(2));
    assert_eq!(checker.descriptor_holder(&frozen, &[]), None);

    let mut temporary = checker.expression(outer.clone(), ExprKind::Local(0), span(3));
    temporary.borrowing = value.borrowing.clone();
    let place = checker.materialize_temporary(&mut temporary);
    temporary.borrowing = checker.contents(&place, &outer, span(3));
    temporary.place = Some(place);
    assert_eq!(
        checker.descriptor_holder(&temporary, &[]),
        Some(Holder::Exact([Position::Temporary(span(3), vec![])].into()))
    );

    let loaded = checker.dereference(value, span(4), false).unwrap();
    assert_eq!(
        checker.descriptor_holder(&loaded, &[]),
        Some(Holder::Exact(
            [Position::Incoming(Incoming::new(0, vec![]), vec![])].into()
        ))
    );
    let mut original = checker.expression(outer, ExprKind::Local(0), span(4));
    original.place = Some(Place {
        root: PlaceRoot::Local(0),
        fields: vec![],
    });
    original.borrowing = checker.states[&0].borrowing.clone();
    let original = checker.dereference(original, span(4), false).unwrap();
    let referent = checker
        .dereference(original, span(5), true)
        .unwrap()
        .place
        .unwrap();
    checker.conflict(&referent, true, span(6)).unwrap();
    let baseline = checker.snapshot();
    for access in [Access::Shared, Access::Exclusive] {
        checker.restore(baseline.clone());
        let child = checker.borrow_place_at(
            &referent,
            access,
            span(if access == Access::Exclusive { 107 } else { 7 }),
            BorrowSite::Source,
        );
        let ty = Ty::Reference {
            origin: origin(1),
            access,
            referent: Box::new(Ty::Integer(crate::ir::IntegerType::I64)),
        };
        bind_local(&mut checker, 1, "child", ty, child);
        checker.live.use_local(1);
        assert_eq!(
            checker.conflict(&referent, true, span(8)).unwrap_err().code,
            "B002"
        );
        if access == Access::Exclusive {
            assert_eq!(
                checker
                    .conflict(&referent, false, span(8))
                    .unwrap_err()
                    .code,
                "B002"
            );
        } else {
            checker.conflict(&referent, false, span(8)).unwrap();
        }
        // Granting the outer pointer's storage is not granting only that
        // storage: calls must also check the referenced descriptor's DATA.
        let before_call = checker.snapshot();
        for passing in [Passing::Take, Passing::Shared] {
            // Failed source checking aborts rather than rolling back a prepared
            // transfer. Each isolated attempt must start from the same frame.
            checker.restore(before_call.clone());
            let ty = program.signatures[0].params[0].ty.clone();
            let mut argument = checker.expression(ty, ExprKind::Local(0), span(108));
            argument.place = Some(Place {
                root: PlaceRoot::Local(0),
                fields: vec![],
            });
            argument.borrowing = checker.states[&0].borrowing.clone();
            let granted = if passing == Passing::Shared {
                checker
                    .borrow_argument(argument, false, span(110))
                    .and_then(|argument| checker.own_argument(argument))
            } else {
                checker.own_argument(argument)
            };
            if passing == Passing::Take || access == Access::Exclusive {
                assert_eq!(
                    granted
                        .err()
                        .expect("nested DATA must remain suspended")
                        .code,
                    "B002"
                );
            } else {
                granted.unwrap_or_else(|error| panic!("compatible nested read: {error:?}"));
                // Each readonly route freezes a Shared DATA reservation, even
                // when the descriptor held in that storage is exclusive.
                let ty = program.signatures[0].params[0].ty.clone();
                let mut again = checker.expression(ty, ExprKind::Local(0), span(109));
                again.place = Some(Place {
                    root: PlaceRoot::Local(0),
                    fields: vec![],
                });
                again.borrowing = checker.states[&0].borrowing.clone();
                let again = checker.borrow_argument(again, false, span(111)).unwrap();
                checker
                    .own_argument(again)
                    .unwrap_or_else(|error| panic!("repeated readonly grant: {error:?}"));
            }
            checker.active_arguments.clear();
        }
        checker.restore(before_call);
        // The parent still permits its child; the waiver did not erase either
        // the descendant's obligation or its directed authority.
        let mut child =
            checker.expression(checker.locals[1].ty.clone(), ExprKind::Local(1), span(9));
        child.place = Some(Place {
            root: PlaceRoot::Local(1),
            fields: vec![],
        });
        child.borrowing = checker.states[&1].borrowing.clone();
        checker.dereference(child, span(9), true).unwrap();
        checker.locals.truncate(1);
    }
    checker.restore(baseline);
    // Selecting between a suspended parent and its child cannot waive both.
    let parent =
        checker.borrow_place_at(&referent, Access::Exclusive, span(20), BorrowSite::Source);
    bind_local(&mut checker, 1, "parent", inner.clone(), parent);
    let mut parent = checker.expression(inner.clone(), ExprKind::Local(1), span(21));
    parent.place = Some(Place {
        root: PlaceRoot::Local(1),
        fields: vec![],
    });
    parent.borrowing = checker.states[&1].borrowing.clone();
    let parent_data = checker
        .dereference(parent, span(21), true)
        .unwrap()
        .place
        .unwrap();
    let child = checker.borrow_place_at(
        &parent_data,
        Access::Exclusive,
        span(22),
        BorrowSite::Source,
    );
    bind_local(&mut checker, 2, "child", inner.clone(), child);
    checker.live.union(&crate::check::flow::Live::from([1, 2]));
    let mut selector = crate::ir::borrowing::Borrowing::default();
    for local in [1, 2] {
        selector.merge(&checker.borrow_place_at(
            &Place {
                root: PlaceRoot::Local(local),
                fields: vec![],
            },
            Access::Shared,
            span(23 + local),
            BorrowSite::Source,
        ));
    }
    let slots = Place {
        root: PlaceRoot::Through {
            storage: vec![],
            loans: selector.loans().collect(),
            positions: selector.positions().cloned().collect(),
            access: Access::Shared,
            holder: None,
        },
        fields: vec![],
    };
    let mut selected = checker.expression(inner.clone(), ExprKind::Local(1), span(26));
    selected.borrowing = checker.contents(&slots, &inner, span(26));
    selected.place = Some(slots);
    assert_eq!(
        checker.descriptor_holder(&selected, &[]),
        Some(Holder::Exact(
            [Position::Local(1, vec![]), Position::Local(2, vec![])].into()
        ))
    );
    assert_eq!(
        checker
            .dereference(selected, span(27), true)
            .err()
            .expect("ambiguous parent access must be rejected")
            .code,
        "B002"
    );

    // A collection's single symbolic Element position still describes many
    // possible descriptor slots, not one exact holder.
    let mut child = checker.expression(inner.clone(), ExprKind::Local(2), span(28));
    child.place = Some(Place {
        root: PlaceRoot::Local(2),
        fields: vec![],
    });
    child.borrowing = checker.states[&2].borrowing.clone();
    let child_data = checker
        .dereference(child, span(28), true)
        .unwrap()
        .place
        .unwrap();
    let element =
        checker.borrow_place_at(&child_data, Access::Exclusive, span(29), BorrowSite::Source);
    let mut elements = crate::ir::borrowing::Borrowing::default();
    elements.embed(crate::ir::borrowing::Component::Element, &element);
    bind_local(
        &mut checker,
        3,
        "elements",
        Ty::List(Box::new(inner.clone())),
        elements,
    );
    let element_slot = Place {
        root: PlaceRoot::Local(3),
        fields: vec![crate::ir::borrowing::Component::Element],
    };
    let mut element = checker.expression(inner.clone(), ExprKind::Local(3), span(30));
    element.borrowing = checker.contents(&element_slot, &inner, span(30));
    element.place = Some(element_slot);
    assert_eq!(checker.descriptor_holder(&element, &[]), None);
    let population = Position::Local(3, vec![crate::ir::borrowing::Component::Element]);
    let mut collection = checker.expression(
        Ty::List(Box::new(inner.clone())),
        ExprKind::Local(3),
        span(30),
    );
    collection.borrowing = checker.states[&3].borrowing.clone();
    collection.place = Some(Place {
        root: PlaceRoot::Local(3),
        fields: vec![],
    });
    let mut input = checker
        .preparation_descriptors(
            crate::ir::Passing::Take,
            &collection.ty,
            (&collection).into(),
        )
        .pop()
        .expect("collection descriptor");
    let holder = checker
        .population_holder(&input)
        .expect("whole current collection");
    assert_eq!(holder, Holder::Population([population.clone()].into()));
    assert_eq!(
        checker.capabilities.permission(&population, &population),
        crate::check::authority::proof::Proof::no()
    );
    assert_eq!(
        checker
            .capabilities
            .holder_permission(&population, &population, &holder),
        crate::check::authority::proof::Proof::yes()
    );
    let storage = input.storage.take();
    input.storage = Some(super::super::inputs::InputStorage {
        destination: element.place.clone().unwrap(),
        component: vec![],
    });
    assert_eq!(checker.population_holder(&input), None);
    input.storage = storage;
    let frozen = checker.freeze_value(&element.borrowing, span(31));
    input.positions = frozen.positions().cloned().collect();
    assert_eq!(checker.population_holder(&input), None);

    // Element summaries can also be hidden in an incoming dereference route,
    // with no Element remaining in the final storage-field suffix.
    drop(checker);
    drop(suppliers);
    let mut program = program;
    let nested = program.signatures[0].params[0].ty.clone();
    program.signatures[0].params[0].ty = Ty::Reference {
        origin: origin(0),
        access: Access::Exclusive,
        referent: Box::new(Ty::List(Box::new(nested))),
    };
    let syntax = crate::parser::parse(
        "fn f[origin a,origin b](r:mut[a] List[mut[a] mut[b] i64])->i64 where origin b:a {0}",
        0,
    )
    .unwrap();
    let ast::Decl::Function(syntax) = &syntax.declarations[0] else {
        unreachable!()
    };
    let prepared = crate::check::body::Prepared::resolve(&program, &names, 0, 0, syntax).unwrap();
    let mut warnings = Vec::new();
    let suppliers = crate::check::families::Suppliers::new(&program);
    let mut checker = FunctionChecker::new(&suppliers, &mut warnings, 0, prepared);
    let address = Incoming::new(0, vec![]).contents(&[crate::ir::borrowing::Component::Element]);
    let storage = Place {
        root: PlaceRoot::Incoming(address.clone()),
        fields: vec![],
    };
    let mut element = checker.expression(inner.clone(), ExprKind::Local(0), span(31));
    element.borrowing = checker.contents(&storage, &inner, span(31));
    element.place = Some(storage);
    assert_eq!(
        element
            .borrowing
            .positions_at(&[])
            .cloned()
            .collect::<Vec<_>>(),
        vec![Position::Incoming(address, vec![])]
    );
    assert_eq!(checker.descriptor_holder(&element, &[]), None);
}
