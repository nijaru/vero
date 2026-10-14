use super::*;
use crate::{
    check::{Names, aliases::Aliases},
    ir::{
        borrowing::Component,
        capabilities::{Port, Position},
        incoming::Incoming,
        origins::Owner,
        parameters::{Argument, TypeParameter},
    },
};
use std::collections::BTreeMap;

// Exercise the operational boundary directly: this branch intentionally does
// not own generic function syntax, call inference, or closed specialization.
fn with_checker(test: impl FnOnce(&mut FunctionChecker<'_>, crate::source::Span)) {
    let source = "struct Graph['a]{parent:&'a mut I64,child:&'a I64}\nfn main()->I64{var x=1;0}\nfn abstract[T]()->I64{0}\nfn identity[T](value:T)->T{value}\nfn mutate[T](value:&mut T)->Unit{}\nenum E{Empty,Full}\nstruct Handle['a]{slot:&'a mut E}";
    let program = crate::check_source(source).unwrap();
    let inputs = [crate::check::Input {
        name: "main".into(),
        syntax: crate::parser::parse(source, 0).unwrap(),
        imports: BTreeMap::new(),
        standard: None,
    }];
    let names = Names {
        inputs: &inputs,
        symbols: vec![BTreeMap::new()],
        aliases: Aliases::new(vec![]),
        methods: BTreeMap::new(),
    };
    let crate::ast::Decl::Function(main) = &inputs[0].syntax.declarations[1] else {
        unreachable!()
    };
    let prepared = crate::check::body::Prepared::resolve(&program, &names, 0, 0, main).unwrap();
    let routes = Default::default();
    let mut checker = FunctionChecker::new(&program, &routes, 0, prepared);
    checker.depth = 1;
    checker.bind(0, Borrowing::default());
    test(&mut checker, main.span);
}

#[test]
fn local_family_transport_preserves_lineage_but_does_not_entitle_ordinary_calls() {
    with_checker(|checker, span| {
        let owner = Place {
            root: PlaceRoot::Local(0),
            fields: vec![],
        };
        let parent = checker.borrow_site(
            &owner,
            Access::Exclusive,
            Site::Borrow(span),
            Position::Local(10, vec![]),
        );
        let referent = Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: parent.roots().to_vec(),
                positions: parent.positions_at(&[]).cloned().collect(),
                access: Access::Exclusive,
                holder: None,
            },
            fields: vec![],
        };
        let child = checker.borrow_site(
            &referent,
            Access::Shared,
            Site::Adjustment(span),
            Position::Local(11, vec![]),
        );
        let mut graph = Borrowing::default();
        graph.embed(Component::Field(0), &parent);
        graph.embed(Component::Field(1), &child);
        let actual = Ty::Record(0, vec![Argument::Origin(Origin::inferred(0, span, 0))]);
        let formal = Ty::Parameter(TypeParameter {
            owner: Owner::Function(1),
            index: 0,
        });
        let operand = super::super::inputs::Operand {
            ty: &actual,
            borrowing: &graph,
            place: None,
            span,
        };
        let site = crate::ir::capabilities::CallSite::Source(span);
        assert_eq!(
            checker
                .prepare_owned_operand(operand, &formal, &site)
                .unwrap_err()
                .code,
            "B002",
            "a generic parameter cannot hide the actual owning envelope"
        );
        checker.active_arguments.clear();
        let incoming = checker.input_descriptors(0, Passing::Take, &formal, operand);
        let revision = checker.loans.revision();
        let output = checker
            .family_transport(&incoming, &formal, 1, Port::Result(vec![]), span)
            .unwrap();
        assert_eq!(checker.loans.revision(), revision, "no fresh output loans");
        assert_eq!(
            output.loans().collect::<Vec<_>>(),
            graph.loans().collect::<Vec<_>>()
        );
        let outgoing_parent = output.positions_at(&[Component::Field(0)]).next().unwrap();
        let outgoing_child = output.positions_at(&[Component::Field(1)]).next().unwrap();
        assert_eq!(
            checker
                .capabilities
                .permission(outgoing_child, outgoing_parent),
            crate::check::authority::proof::Proof::no(),
            "the child still suspends the parent"
        );
        assert!(
            checker
                .prepare_owned_operand(operand, &actual, &site)
                .is_err(),
            "explicit descriptor schemas still require exercise of the known roots"
        );

        // An output port must not overwrite another whole graph's frozen roles.
        let second = checker
            .family_transport(
                &incoming,
                &formal,
                1,
                Port::Result(vec![Component::Field(1)]),
                span,
            )
            .unwrap();
        assert_ne!(
            output.positions().collect::<Vec<_>>(),
            second.positions().collect::<Vec<_>>()
        );
        assert_eq!(
            checker
                .capabilities
                .permission(outgoing_child, outgoing_parent),
            crate::check::authority::proof::Proof::no()
        );

        let readonly = checker.readonly_graph(&output, span, &Incoming::new(0, vec![]));
        let frozen = checker.freeze_value(&readonly, span);
        for position in frozen.positions() {
            assert!(
                checker.capabilities.is_readonly(position),
                "relocation retains the usable-exposure clamp"
            );
        }
        let parent = frozen.positions_at(&[Component::Field(0)]).next().unwrap();
        assert_eq!(
            checker.capabilities.value(parent).access,
            Access::Exclusive,
            "readonly does not erase underlying exclusive obligations"
        );
        let parent_graph = frozen.project(Component::Field(0));
        let parent_ty = Ty::Reference {
            origin: Origin::inferred(0, span, 0),
            access: Access::Exclusive,
            referent: Box::new(Ty::Integer(crate::ir::IntegerType::I64)),
        };
        let readonly_operand = super::super::inputs::Operand {
            ty: &parent_ty,
            borrowing: &parent_graph,
            place: None,
            span,
        };
        assert_eq!(
            checker
                .prepare_owned_operand(readonly_operand, &parent_ty, &site)
                .unwrap_err()
                .code,
            "B004",
            "moving a readonly wrapper cannot regain Ex"
        );
        assert_eq!(incoming[0].family_graph.as_ref().unwrap(), &graph);
    });
}

#[test]
fn family_mutation_widens_hidden_tags_but_shared_exposure_does_not() {
    for (nested, borrowed) in [(false, false), (true, false), (false, true), (true, true)] {
        with_checker(|checker, span| {
            let enum_ty = Ty::Enum(0, vec![]);
            checker.locals[0].ty = enum_ty.clone();
            checker
                .states
                .get_mut(&0)
                .unwrap()
                .borrowing
                .presence
                .select(&[], 0);
            let full = [Component::Variant(1)];
            assert!(!checker.states[&0].borrowing.presence.may_contain(&full));
            let pointer = checker.borrow_site(
                &Place {
                    root: PlaceRoot::Local(0),
                    fields: vec![],
                },
                Access::Exclusive,
                Site::Borrow(span),
                Position::Local(10, vec![]),
            );
            let (pointer, referent) = if nested {
                let ty = Ty::Record(1, vec![Argument::Origin(Origin::inferred(0, span, 0))]);
                checker.locals.push(crate::ir::Local {
                    name: "handle".into(),
                    ty: ty.clone(),
                    mutable: true,
                    parameter: false,
                    depth: 1,
                });
                let mut contents = Borrowing::default();
                contents.embed(Component::Field(0), &pointer);
                checker.bind(1, contents);
                let outer = checker.borrow_site(
                    &Place {
                        root: PlaceRoot::Local(1),
                        fields: vec![],
                    },
                    Access::Exclusive,
                    Site::Adjustment(span),
                    Position::Local(11, vec![]),
                );
                (outer, ty)
            } else {
                (pointer, enum_ty)
            };
            let actual = Ty::Reference {
                origin: Origin::inferred(0, span, 0),
                access: Access::Exclusive,
                referent: Box::new(referent),
            };
            let formal = Ty::Parameter(TypeParameter {
                owner: Owner::Function(2),
                index: 0,
            });
            let operand = super::super::inputs::Operand {
                ty: &actual,
                borrowing: &pointer,
                place: None,
                span,
            };
            let readonly = checker.input_descriptors(0, Passing::Shared, &formal, operand);
            assert!(checker.mutation_shapes(&readonly, span).is_empty());
            assert!(!checker.states[&0].borrowing.presence.may_contain(&full));

            let header = if borrowed {
                let Ty::Reference { referent, .. } = &actual else {
                    unreachable!()
                };
                CallHeader::new(
                    checker.program,
                    3,
                    vec![(**referent).clone()],
                    vec![Origin::inferred(0, span, 0)],
                )
            } else {
                CallHeader::new(checker.program, 2, vec![actual.clone()], vec![])
            };
            let site = crate::ir::capabilities::CallSite::Source(span);
            checker
                .function_effects(&header, &[operand], &site)
                .unwrap();
            assert!(
                checker.states[&0].borrowing.presence.may_contain(&full),
                "a generic owning call can write the enum through its hidden Ex pointer"
            );
        });
    }
}

#[test]
fn unknown_family_cleanup_diagnoses_before_owner_expiration() {
    use crate::ir::{
        borrowing::{Exposure, Family},
        cleanup::Owner as CleanupOwner,
    };
    with_checker(|checker, span| {
        let parameter = TypeParameter {
            owner: Owner::Function(1),
            index: 0,
        };
        let ty = Ty::Parameter(parameter);
        let mut graph = Borrowing::default();
        graph.insert_family(
            vec![],
            Family::incoming(
                parameter,
                Incoming::new(0, vec![]),
                Exposure::Full,
                Position::Local(0, vec![]),
            ),
        );
        checker.locals[0].ty = ty.clone();
        checker.states.get_mut(&0).unwrap().borrowing = graph.clone();
        checker.cleanup_regions.register(CleanupOwner::Local(0));
        let destination = Place {
            root: PlaceRoot::Local(0),
            fields: vec![],
        };
        assert_eq!(
            checker
                .replacement_uses(&destination, &ty, span)
                .unwrap_err()
                .code,
            "T010"
        );
        let error = checker
            .cleanup_edge(0, span, &Borrowing::default(), &Default::default(), (0, 0))
            .err()
            .unwrap();
        assert_eq!(
            error.code, "T010",
            "unused declarations and early exits must not invent an uneffectful Drop"
        );
        assert!(
            checker.states[&0].alive,
            "failed cleanup cannot expire its owner"
        );
        checker.states.get_mut(&0).unwrap().moved = true;
        checker
            .cleanup_owner(&CleanupOwner::Local(0), span)
            .unwrap();
        checker.register_temporary(span, &ty, &graph);
        assert_eq!(
            checker
                .cleanup_owner(&CleanupOwner::Temporary(span), span)
                .unwrap_err()
                .code,
            "T010",
            "abandoned prepared owners require destruction effects too"
        );
    });
}
