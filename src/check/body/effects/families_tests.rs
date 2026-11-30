use super::*;
use crate::{
    check::{Names, aliases::Aliases},
    ir::{
        borrowing::Component,
        capabilities::Position,
        incoming::Incoming,
        origins::Owner,
        parameters::{Argument, TypeParameter},
    },
};
use std::collections::BTreeMap;

// Exercise the operational boundary directly: this branch intentionally does
// not own generic function syntax, call inference, or closed specialization.
fn with_checker(test: impl FnOnce(&mut FunctionChecker<'_>, crate::source::Span)) {
    let source = "struct Graph[origin a]{parent:mut[a] i64,child:ref[a] i64}\nfn main()->i64{var x=1;0}\nfn abstract[T]()->i64{0}\nfn identity[T](value:T)->T{value}\nfn mutate[T](value:mut T)->void{}\nfn list_identity[T](values:List[T])->List[T]{values}\nenum E{Empty,Full}\nstruct Handle[origin a]{slot:mut[a] E}\nstruct SlotHandle[origin s,origin d]{slot:mut[s] ref[d] i64,backup:ref[d] i64}\nenum MaybeSlot[origin s,origin d]{Empty,Full(mut[s] ref[d] i64)}\nfn consume[T](value:T)->void{}\nfn publish[origin s,origin d](handle:SlotHandle[origin s,origin d])->void{deref handle.slot=handle.backup}";
    let program = crate::check_source(source).unwrap();
    let inputs = [crate::check::Input {
        name: "main".into(),
        syntax: crate::parser::parse(source, 0).unwrap(),
        imports: BTreeMap::new(),
        member_roots: Default::default(),
        standard: None,
    }];
    let names = Names {
        inputs: &inputs,
        module_owners: &[0],
        local_members: &[BTreeMap::new()],
        symbols: vec![BTreeMap::new()],
        aliases: Aliases::new(vec![]),
        methods: BTreeMap::new(),
        traits: Default::default(),
    };
    let crate::ast::Decl::Function(main) = &inputs[0].syntax.declarations[1] else {
        unreachable!()
    };
    let prepared = crate::check::body::Prepared::resolve(&program, &names, 0, 0, main).unwrap();
    let mut warnings = Vec::new();
    let suppliers = crate::check::families::Suppliers::new(&program);
    let mut checker = FunctionChecker::new(&suppliers, &mut warnings, 0, prepared);
    checker.depth = 1;
    checker.bind(0, Borrowing::default());
    test(&mut checker, main.span);
}

#[test]
fn frozen_graphs_preserve_lineage_without_granting_acquisition_readiness() {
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
            temporary: None,
            place: None,
            span,
        };
        let site = crate::ir::capabilities::CallSite::Source(span);
        assert_eq!(
            checker
                .prepare_operand(operand, Passing::Take, &site)
                .unwrap_err()
                .code,
            "B002",
            "a generic parameter cannot hide the actual owning envelope"
        );
        checker.active_arguments.clear();
        let incoming = checker.input_descriptors(0, Passing::Take, &formal, operand);
        let revision = checker.loans.revision();
        let output = checker.freeze_value(&graph, span);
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
                .prepare_operand(operand, Passing::Take, &site)
                .is_err(),
            "explicit descriptor schemas still require exercise of the known roots"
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
            temporary: None,
            ty: &parent_ty,
            borrowing: &parent_graph,
            place: None,
            span,
        };
        assert_eq!(
            checker
                .prepare_operand(readonly_operand, Passing::Take, &site)
                .unwrap_err()
                .code,
            "B004",
            "moving a readonly wrapper cannot regain Ex"
        );
        assert_eq!(incoming[0].family_graph.as_ref().unwrap(), &graph);
    });
}

#[test]
fn hook_free_opaque_operations_preserve_hidden_tags_but_exposed_shapes_invalidate() {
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
                temporary: None,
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
                CallHeader::new(checker.program, 5, vec![actual.clone()], vec![])
            };
            let site = crate::ir::capabilities::CallSite::Source(span);
            checker
                .function_effects(&header, &[operand], &site, None)
                .unwrap();
            assert_eq!(
                checker.states[&0].borrowing.presence.may_contain(&full),
                borrowed && !nested,
                "known writable storage invalidates; opaque hook-free contents cannot dereference"
            );
        });
    }
}

#[test]
fn hidden_slot_reconstruction_retains_suppliers_without_retargeting_old_copies() {
    with_checker(|checker, span| {
        let origin = Origin::inferred(0, span, 0);
        let scalar = Ty::Integer(crate::ir::IntegerType::I64);
        let pointer = Ty::Reference {
            origin,
            access: Access::Shared,
            referent: Box::new(scalar.clone()),
        };
        for (id, name, ty) in [(1, "m", scalar), (2, "slot", pointer.clone())] {
            checker.locals.push(crate::ir::Local {
                name: name.into(),
                ty,
                mutable: true,
                parameter: false,
                depth: 1,
            });
            checker.bind(id, Borrowing::default());
        }
        let owner = |id| Place {
            root: PlaceRoot::Local(id),
            fields: vec![],
        };
        let n = checker.borrow_site(
            &owner(0),
            Access::Shared,
            Site::Pattern(10),
            Position::Local(2, vec![]),
        );
        checker.bind(2, n.clone());
        let old = checker.freeze_value(&n, span);
        let slot = checker.borrow_site(
            &owner(2),
            Access::Exclusive,
            Site::Pattern(11),
            Position::Local(10, vec![]),
        );
        let backup = checker.borrow_site(
            &owner(1),
            Access::Shared,
            Site::Pattern(12),
            Position::Local(11, vec![]),
        );
        let mut graph = Borrowing::default();
        graph.embed(Component::Field(0), &slot);
        graph.embed(Component::Field(1), &backup);
        let actual = Ty::Record(2, vec![Argument::Origin(origin), Argument::Origin(origin)]);
        // An activated owning operand occupies real temporary storage during
        // the ordinary consuming call through a record's embedded descriptor.
        checker.register_temporary(span, &actual, &graph);
        let graph = checker.temporary_contents[&span].borrowing.clone();
        let publish = checker
            .program
            .signatures
            .iter()
            .position(|signature| signature.name == "publish")
            .unwrap();
        let header = CallHeader::new(checker.program, publish, vec![], vec![origin, origin]);
        checker
            .function_effects(
                &header,
                &[super::super::inputs::Operand {
                    temporary: Some(span),
                    ty: &actual,
                    borrowing: &graph,
                    place: None,
                    span,
                }],
                &crate::ir::capabilities::CallSite::Source(span),
                None,
            )
            .unwrap();
        let current = &checker.states[&2].borrowing;
        let referent = |graph: &Borrowing| Place {
            root: PlaceRoot::Through {
                storage: vec![],
                loans: graph.roots().to_vec(),
                positions: graph.positions_at(&[]).cloned().collect(),
                access: Access::Shared,
                holder: None,
            },
            fields: vec![],
        };
        assert_eq!(
            checker.physical(&referent(current)),
            BTreeSet::from([owner(0), owner(1)]),
            "an interface call may publish a backup through hidden descriptor storage"
        );
        assert_eq!(
            checker.physical(&referent(&old)),
            BTreeSet::from([owner(0)]),
            "the pre-call copy still denotes its original data, not the rewritten slot"
        );
    });
}

#[test]
fn hidden_reachability_stops_at_typed_absence_not_historical_roots() {
    with_checker(|checker, span| {
        let origin = Origin::inferred(0, span, 0);
        let pointer = Ty::Reference {
            origin,
            access: Access::Shared,
            referent: Box::new(Ty::Integer(crate::ir::IntegerType::I64)),
        };
        checker.locals.push(crate::ir::Local {
            name: "slot".into(),
            ty: pointer,
            mutable: true,
            parameter: false,
            depth: 1,
        });
        let owner = |id| Place {
            root: PlaceRoot::Local(id),
            fields: vec![],
        };
        let data = checker.borrow_site(
            &owner(0),
            Access::Shared,
            Site::Pattern(20),
            Position::Local(10, vec![]),
        );
        checker.bind(1, data);
        let slot = checker.borrow_site(
            &owner(1),
            Access::Exclusive,
            Site::Pattern(21),
            Position::Local(11, vec![]),
        );
        let mut graph = Borrowing::default();
        graph.embed(Component::Variant(1), &slot);
        graph.presence.select(&[], 0);
        let actual = Ty::Enum(1, vec![Argument::Origin(origin), Argument::Origin(origin)]);
        let formal = Ty::Parameter(TypeParameter {
            owner: Owner::Function(1),
            index: 0,
        });
        let site = crate::ir::capabilities::CallSite::Source(span);
        let mut collect = |passing, graph: &Borrowing, missing_data: bool| {
            if missing_data {
                let position = Position::Local(11, vec![]);
                let derived = checker.capabilities.value(&position).derived.clone();
                checker.capabilities.qualify(
                    &position,
                    super::super::capabilities::Supply::lifetime(),
                    derived,
                );
            }
            let inputs = checker.input_descriptors(
                0,
                passing,
                &formal,
                super::super::inputs::Operand {
                    ty: &actual,
                    borrowing: graph,
                    temporary: None,
                    place: None,
                    span,
                },
            );
            checker
                .reachable_effects(&inputs, &site, false, None)
                .unwrap()
        };
        assert!(
            collect(Passing::Take, &graph, false).writes.is_empty(),
            "an absent descriptor cannot authorize writes through retained site history"
        );
        graph.presence.select(&[], 1);
        assert!(!collect(Passing::Take, &graph, false).writes.is_empty());
        assert!(collect(Passing::Shared, &graph, false).writes.is_empty());
        let missing = collect(Passing::Take, &graph, true);
        assert!(
            !missing.writes.is_empty(),
            "missing DATA cannot erase a retained descriptor's reachable storage"
        );
        assert_eq!(
            missing.outgoing[0].value.supply.when_present(),
            &crate::check::authority::proof::Proof::no(),
            "retaining dependencies cannot establish DATA"
        );
    });
}

#[test]
fn repeated_family_transport_keeps_exclusive_class_through_readonly_views() {
    with_checker(|checker, span| {
        let function = checker
            .program
            .signatures
            .iter()
            .position(|signature| signature.name == "list_identity")
            .unwrap();
        let parameter = Ty::Parameter(TypeParameter {
            owner: Owner::Function(function),
            index: 0,
        });
        let actual = Ty::List(Box::new(Ty::Reference {
            origin: Origin::inferred(0, span, 0),
            access: Access::Exclusive,
            referent: Box::new(Ty::Integer(crate::ir::IntegerType::I64)),
        }));
        let descriptor = checker.borrow_site(
            &Place {
                root: PlaceRoot::Local(0),
                fields: vec![],
            },
            Access::Exclusive,
            Site::Borrow(span),
            Position::Local(10, vec![]),
        );
        // Isolate transport from this synthetic local's lack of incoming
        // lineage. Readonly capture must retire an otherwise qualified grant.
        let position = Position::Local(10, vec![]);
        let supply = checker.capabilities.value(&position).supply.clone();
        checker.capabilities.qualify(
            &position,
            supply,
            crate::check::authority::proof::Proof::yes(),
        );
        let readonly = checker.readonly_graph(&descriptor, span, &Incoming::new(0, vec![]));
        for (descriptor, expected) in [
            (descriptor, crate::check::authority::proof::Proof::yes()),
            (readonly, crate::check::authority::proof::Proof::no()),
        ] {
            let mut graph = Borrowing::default();
            graph.embed(Component::Element, &descriptor);
            let inputs = checker.input_descriptors(
                0,
                Passing::Take,
                &Ty::List(Box::new(parameter.clone())),
                super::super::inputs::Operand {
                    temporary: None,
                    ty: &actual,
                    borrowing: &graph,
                    place: None,
                    span,
                },
            );
            let effect = checker
                .family_transport(
                    &inputs,
                    &parameter,
                    function,
                    crate::ir::capabilities::Port::Result(vec![Component::Element]),
                    &crate::ir::capabilities::CallSite::Source(span),
                    &Default::default(),
                )
                .expect("a coherent population can be transported whole");
            assert!(!effect.outgoing.is_empty());
            for output in effect.outgoing {
                assert_eq!(
                    output.value.access,
                    Access::Exclusive,
                    "readonly exposure must not erase actual Ex obligations"
                );
                assert_eq!(
                    output.value.derived, expected,
                    "whole transport must not turn readonly DATA into writable lineage"
                );
            }
        }
    });
}

#[test]
fn family_ownership_keeps_exposure_parameter_and_call_requirements() {
    use crate::check::authority::proof::Proof;
    use crate::ir::{
        borrowing::{Exposure, Family, FamilyContract},
        capabilities::Port,
    };
    with_checker(|checker, _| {
        let parameter = TypeParameter {
            owner: Owner::Function(2),
            index: 0,
        };
        let family = Family::incoming(
            parameter,
            Incoming::new(0, vec![]),
            Exposure::Full,
            Position::Local(0, vec![]),
        );
        let permission = |family: &Family| checker.suppliers.ownership(2, parameter, family);
        assert_eq!(permission(&family), Proof::yes());
        let mut readonly = family.clone();
        readonly.exposure = Exposure::Readonly;
        assert_eq!(permission(&readonly), Proof::no());
        let mut wrong_parameter = family.clone();
        wrong_parameter.parameter.owner = Owner::Function(1);
        assert_eq!(permission(&wrong_parameter), Proof::no());
        let mut missing = family.clone();
        missing.alternatives.clear();
        assert_eq!(permission(&missing), Proof::no());

        let mut called = family;
        called.called(FamilyContract {
            function: 2,
            port: Port::Result(vec![]),
            exposure: Exposure::Full,
        });
        let proof = permission(&called);
        let mut published = checker
            .program
            .functions
            .iter()
            .map(|function| crate::ir::capabilities::Capabilities {
                families: function.capabilities.families.clone(),
                ..Default::default()
            })
            .collect::<Vec<_>>();
        assert!(proof.evaluate(&published));
        published[2].families.clear();
        assert!(
            !proof.evaluate(&published),
            "consumption cannot erase a callee obligation"
        );
    });
}

#[test]
fn unestablished_family_cleanup_diagnoses_before_owner_expiration() {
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
        // This checker is main, which has no incoming family supplier. Type
        // metadata alone cannot establish an owned graph for its destruction.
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
        checker.capabilities.set_initialized(0, false);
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
