use super::*;
use crate::{ir::parameters::TypeParameter, source::Span};
use std::collections::BTreeSet;

fn bound(depth: usize, index: usize) -> Origin {
    Origin::Bound { depth, index }
}

fn parameter(owner: Owner, index: usize) -> Origin {
    Origin::Parameter { owner, index }
}

fn invocation(start: usize) -> Owner {
    Owner::Invocation(Span {
        source: 0,
        start,
        end: start + 1,
    })
}

fn pointer(contract: PointerContract) -> Ty {
    Ty::FunctionPointer(Box::new(contract))
}

fn nested(params: Vec<Ty>, result: Ty) -> Ty {
    pointer(PointerContract {
        origin_count: 1,
        ..PointerContract::closed(params, result)
    })
}

#[test]
fn closing_is_alpha_structural_but_retains_fixed_origins_and_domain() {
    let fixed = parameter(Owner::Function(9), 0);
    let make = |owner| {
        let a = parameter(owner, 0);
        let b = parameter(owner, 1);
        let mut bounds = Bounds::default();
        bounds.require(a, b);
        bounds.require(fixed, a);
        PointerContract::bind(
            owner,
            2,
            bounds,
            vec![TypeRequirement::Outlives {
                ty: Ty::TextView(a),
                origin: b,
            }],
            vec![Ty::ByteView(a), Ty::TextView(fixed)],
            Ty::ByteView(b),
        )
    };
    let a = make(invocation(1));
    let b = make(invocation(50));
    assert_eq!(a, b);
    assert_eq!(a.cmp(&b), std::cmp::Ordering::Equal);
    assert_eq!(BTreeSet::from([a.clone(), b]).len(), 1);
    assert_eq!(
        a.params,
        vec![Ty::ByteView(bound(0, 0)), Ty::TextView(fixed)]
    );
    assert_eq!(a.result, Ty::ByteView(bound(0, 1)));
    assert!(a.bounds.outlives(bound(0, 0), bound(0, 1)));
    assert_eq!(
        a.type_requirements,
        vec![TypeRequirement::Outlives {
            ty: Ty::TextView(bound(0, 0)),
            origin: bound(0, 1),
        }]
    );

    let mut different = a.clone();
    different.origin_count += 1;
    assert_ne!(a, different);
    different = a.clone();
    different.bounds.require(bound(0, 1), bound(0, 0));
    assert_ne!(a, different);
    different = a.clone();
    different.type_requirements.clear();
    assert_ne!(a, different);
    different = a.clone();
    different.params[1] = Ty::TextView(Origin::Static);
    assert_ne!(a, different);
    different = a.clone();
    different.result = Ty::ByteView(bound(0, 0));
    assert_ne!(a, different);
}

#[test]
fn bind_and_open_preserve_independent_nested_scopes_and_free_origins() {
    let owner = invocation(3);
    let a = parameter(owner, 0);
    let fixed = parameter(Owner::Record(7), 1);
    let inferred = Origin::inferred(
        0,
        Span {
            source: 0,
            start: 8,
            end: 9,
        },
        0,
    );
    let inner = nested(
        vec![
            Ty::ByteView(bound(0, 0)), // inner's own slot
            Ty::TextView(a),
            Ty::TextView(bound(1, 2)), // free scope outside the new binder
            Ty::TextView(fixed),
            Ty::TextView(Origin::Static),
            Ty::TextView(inferred),
        ],
        nested(
            vec![Ty::ByteView(bound(0, 0)), Ty::ByteView(bound(1, 0))],
            Ty::TextView(a),
        ),
    );
    let params = vec![Ty::TextView(a), inner];
    let mut bounds = Bounds::default();
    bounds.require(a, fixed);
    let requirements = vec![TypeRequirement::Outlives {
        ty: Ty::ByteView(a),
        origin: fixed,
    }];
    let closed = PointerContract::bind(
        owner,
        1,
        bounds.clone(),
        requirements.clone(),
        params.clone(),
        Ty::TextView(a),
    );
    let Ty::FunctionPointer(inner) = &closed.params[1] else {
        panic!("inner pointer")
    };
    assert_eq!(inner.params[0], Ty::ByteView(bound(0, 0)));
    assert_eq!(inner.params[1], Ty::TextView(bound(1, 0)));
    assert_eq!(inner.params[2], Ty::TextView(bound(2, 2)));
    let Ty::FunctionPointer(deepest) = &inner.result else {
        panic!("deepest pointer")
    };
    assert_eq!(
        deepest.params,
        vec![Ty::ByteView(bound(0, 0)), Ty::ByteView(bound(1, 0))]
    );
    assert_eq!(deepest.result, Ty::TextView(bound(2, 0)));

    let opened = closed.open(&[a]);
    assert_eq!(opened.origin_count, 0);
    assert_eq!(opened.params, params);
    assert_eq!(opened.result, Ty::TextView(a));
    assert_eq!(opened.bounds, bounds);
    assert_eq!(opened.type_requirements, requirements);
}

#[test]
fn opening_shifts_inserted_origins_and_decrements_surviving_outer_references() {
    let mut bounds = Bounds::default();
    bounds.require(bound(0, 0), bound(1, 4));
    let contract = PointerContract {
        origin_count: 1,
        bounds,
        type_requirements: vec![TypeRequirement::Outlives {
            ty: nested(vec![Ty::ByteView(bound(1, 0))], Ty::TextView(bound(0, 0))),
            origin: bound(0, 0),
        }],
        params: vec![
            Ty::ByteView(bound(0, 0)),
            Ty::ByteView(bound(1, 4)),
            nested(
                vec![Ty::ByteView(bound(0, 0)), Ty::ByteView(bound(1, 0))],
                Ty::ByteView(bound(2, 4)),
            ),
        ],
        result: Ty::TextView(Origin::Static),
    };
    let opened = contract.open(&[bound(0, 3)]);
    for (template, actual) in contract.params.iter().zip(&opened.params) {
        assert_eq!(template.open_bound_origins(&[bound(0, 3)]), *actual);
    }
    assert_eq!(
        contract.result.open_bound_origins(&[bound(0, 3)]),
        opened.result
    );
    assert_eq!(opened.params[0], Ty::ByteView(bound(0, 3)));
    assert_eq!(opened.params[1], Ty::ByteView(bound(0, 4)));
    assert!(opened.bounds.outlives(bound(0, 3), bound(0, 4)));
    let Ty::FunctionPointer(inner) = &opened.params[2] else {
        panic!("inner pointer")
    };
    assert_eq!(
        inner.params,
        vec![Ty::ByteView(bound(0, 0)), Ty::ByteView(bound(1, 3))]
    );
    assert_eq!(inner.result, Ty::ByteView(bound(1, 4)));
    assert_eq!(
        opened.type_requirements,
        vec![TypeRequirement::Outlives {
            ty: nested(vec![Ty::ByteView(bound(1, 3))], Ty::TextView(bound(0, 0))),
            origin: bound(0, 3),
        }]
    );
}

#[test]
fn substitution_protects_local_slots_and_maps_free_origins_in_root_scope() {
    let fixed = parameter(Owner::Function(8), 0);
    let mut domain = Bounds::default();
    domain.require(bound(0, 0), fixed);
    let ty = pointer(PointerContract {
        origin_count: 1,
        bounds: domain,
        type_requirements: vec![TypeRequirement::Outlives {
            ty: Ty::TextView(fixed),
            origin: bound(0, 0),
        }],
        params: vec![
            Ty::TextView(bound(0, 0)),
            Ty::TextView(bound(1, 1)),
            nested(
                vec![Ty::TextView(bound(1, 0)), Ty::TextView(bound(0, 0))],
                Ty::TextView(fixed),
            ),
        ],
        result: Ty::TextView(Origin::Static),
    });
    let mapped = ty.substitute(&|origin| {
        if origin == fixed {
            bound(0, 2)
        } else if origin == bound(0, 1) {
            bound(0, 3)
        } else {
            assert_eq!(
                origin,
                Origin::Static,
                "internal bound variables must not reach substitution"
            );
            origin
        }
    });
    let Ty::FunctionPointer(contract) = mapped else {
        panic!("outer pointer")
    };
    assert_eq!(contract.params[0], Ty::TextView(bound(0, 0)));
    assert_eq!(contract.params[1], Ty::TextView(bound(1, 3)));
    assert!(contract.bounds.outlives(bound(0, 0), bound(1, 2)));
    assert_eq!(
        contract.type_requirements,
        vec![TypeRequirement::Outlives {
            ty: Ty::TextView(bound(1, 2)),
            origin: bound(0, 0),
        }]
    );
    let Ty::FunctionPointer(inner) = &contract.params[2] else {
        panic!("inner pointer")
    };
    assert_eq!(
        inner.params,
        vec![Ty::TextView(bound(1, 0)), Ty::TextView(bound(0, 0))]
    );
    assert_eq!(inner.result, Ty::TextView(bound(2, 2)));
}

#[test]
fn type_substitution_shifts_only_free_references_in_inserted_types_and_domains() {
    let parameter = TypeParameter {
        owner: Owner::Function(2),
        index: 0,
    };
    let mut bounds = Bounds::default();
    bounds.require(bound(1, 2), bound(0, 0));
    let replacement = pointer(PointerContract {
        origin_count: 1,
        bounds,
        type_requirements: vec![TypeRequirement::Outlives {
            ty: Ty::TextView(bound(1, 2)),
            origin: bound(0, 0),
        }],
        params: vec![Ty::ByteView(bound(0, 0)), Ty::TextView(bound(1, 2))],
        result: Ty::Parameter(parameter), // simultaneous, not recursive
    });
    let mut contract = PointerContract::closed(
        vec![Ty::Parameter(parameter)],
        nested(vec![Ty::Parameter(parameter)], Ty::Parameter(parameter)),
    );
    contract.type_requirements = vec![
        TypeRequirement::Copy(Ty::Parameter(parameter)),
        TypeRequirement::Outlives {
            ty: Ty::Record(
                0,
                vec![
                    Argument::Type(Ty::Parameter(parameter)),
                    Argument::Origin(bound(0, 0)),
                ],
            ),
            origin: bound(0, 0),
        },
    ];
    contract.origin_count = 1;
    let ty = pointer(contract);
    let mapped = ty.substitute_parameters(&|origin| origin, &|p| {
        assert_eq!(p, parameter);
        replacement.clone()
    });
    let Ty::FunctionPointer(contract) = mapped else {
        panic!("outer pointer")
    };
    let shifted_once = replacement.shift_bound_origins(1);
    let shifted_twice = replacement.shift_bound_origins(2);
    assert_eq!(contract.params, vec![shifted_once.clone()]);
    let Ty::FunctionPointer(inner) = &contract.result else {
        panic!("inner pointer")
    };
    assert_eq!(inner.params, vec![shifted_twice.clone()]);
    assert_eq!(inner.result, shifted_twice);
    assert_eq!(
        contract.type_requirements,
        vec![
            TypeRequirement::Copy(shifted_once.clone()),
            TypeRequirement::Outlives {
                ty: Ty::Record(
                    0,
                    vec![Argument::Type(shifted_once), Argument::Origin(bound(0, 0))]
                ),
                origin: bound(0, 0),
            },
        ]
    );
    let Ty::FunctionPointer(inserted) = &contract.params[0] else {
        panic!("inserted pointer")
    };
    assert_eq!(
        inserted.params,
        vec![Ty::ByteView(bound(0, 0)), Ty::TextView(bound(2, 2))]
    );
    assert!(inserted.bounds.outlives(bound(2, 2), bound(0, 0)));
    assert_eq!(inserted.result, Ty::Parameter(parameter));
}

#[test]
fn component_replacements_use_the_same_capture_avoidance_as_type_parameters() {
    let site = Span {
        source: 0,
        start: 0,
        end: 1,
    };
    let variable = TypeVariable::Expression(site);
    let mut contract = PointerContract::closed(
        vec![nested(
            vec![Ty::TypeVariable(variable)],
            Ty::ByteView(bound(0, 0)),
        )],
        Ty::TypeVariable(variable),
    );
    contract.type_requirements = vec![TypeRequirement::Copy(Ty::TypeVariable(variable))];
    let mapped = pointer(contract).substitute_type_variables(&|v| {
        assert_eq!(v, variable);
        Ty::TextView(bound(0, 0))
    });
    let Ty::FunctionPointer(contract) = mapped else {
        panic!("outer pointer")
    };
    assert_eq!(contract.result, Ty::TextView(bound(1, 0)));
    assert_eq!(
        contract.type_requirements,
        vec![TypeRequirement::Copy(Ty::TextView(bound(1, 0)))]
    );
    let Ty::FunctionPointer(inner) = &contract.params[0] else {
        panic!("inner pointer")
    };
    assert_eq!(inner.params, vec![Ty::TextView(bound(2, 0))]);
    assert_eq!(inner.result, Ty::ByteView(bound(0, 0)));
}

#[test]
fn shifting_preserves_local_scopes_including_zero_slot_pointers() {
    let fixed = parameter(Owner::Alias(3), 0);
    let ty = Ty::Result(
        Box::new(Ty::ByteView(bound(0, 0))),
        Box::new(nested(
            vec![Ty::ByteView(bound(0, 0)), Ty::TextView(bound(1, 1))],
            pointer(PointerContract::closed(
                vec![Ty::TextView(bound(1, 0)), Ty::TextView(bound(2, 1))],
                Ty::Record(
                    0,
                    vec![Argument::Origin(fixed), Argument::Origin(Origin::Static)],
                ),
            )),
        )),
    );
    assert_eq!(ty.shift_bound_origins(0), ty);
    let expected = Ty::Result(
        Box::new(Ty::ByteView(bound(3, 0))),
        Box::new(nested(
            vec![Ty::ByteView(bound(0, 0)), Ty::TextView(bound(4, 1))],
            pointer(PointerContract::closed(
                vec![Ty::TextView(bound(1, 0)), Ty::TextView(bound(5, 1))],
                Ty::Record(
                    0,
                    vec![Argument::Origin(fixed), Argument::Origin(Origin::Static)],
                ),
            )),
        )),
    );
    assert_eq!(ty.shift_bound_origins(3), expected);
}

#[test]
fn domain_terms_participate_in_type_queries_and_numeric_resolution() {
    let site = Span {
        source: 0,
        start: 0,
        end: 1,
    };
    let variable = TypeVariable::Expression(site);
    let mut contract = PointerContract::closed(vec![], Ty::Unit);
    contract.type_requirements = vec![
        TypeRequirement::Copy(Ty::TypeVariable(variable)),
        TypeRequirement::Copy(Ty::Parameter(TypeParameter {
            owner: Owner::Function(0),
            index: 0,
        })),
        TypeRequirement::Copy(Ty::NumericVariable(site)),
    ];
    let ty = pointer(contract);
    assert!(ty.has_variables());
    assert!(ty.has_parameters());
    assert!(ty.is_open());
    assert_eq!(ty.terms().count(), 4);
    let mapped = ty.substitute_numeric_variables(&|s| {
        assert_eq!(s, site);
        Ty::Bool
    });
    let Ty::FunctionPointer(contract) = mapped else {
        panic!("pointer")
    };
    assert_eq!(
        contract.type_requirements[2],
        TypeRequirement::Copy(Ty::Bool)
    );
}

#[test]
fn opening_rejects_unclosed_parameters_in_every_interface_component() {
    let temporary = parameter(invocation(12), 0);
    let mut domain = Bounds::default();
    domain.require(temporary, Origin::Static);
    let cases = [
        PointerContract::closed(vec![Ty::ByteView(temporary)], Ty::Unit),
        PointerContract {
            bounds: domain,
            ..PointerContract::closed(vec![], Ty::Unit)
        },
        PointerContract {
            type_requirements: vec![TypeRequirement::Outlives {
                ty: Ty::Bool,
                origin: temporary,
            }],
            ..PointerContract::closed(vec![], Ty::Unit)
        },
        PointerContract {
            type_requirements: vec![TypeRequirement::Sized(Ty::ByteView(temporary))],
            ..PointerContract::closed(vec![], Ty::Unit)
        },
        PointerContract::closed(vec![nested(vec![], Ty::ByteView(temporary))], Ty::Unit),
        PointerContract::closed(vec![], Ty::Record(0, vec![Argument::Origin(temporary)])),
    ];
    for contract in cases {
        let failure = std::panic::catch_unwind(|| contract.open(&[]))
            .expect_err("opening accepted a temporary invocation parameter");
        let message = failure
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| failure.downcast_ref::<&str>().copied())
            .expect("panic message");
        assert!(
            message.contains("pointer opening requires closed invocation scopes"),
            "{message}"
        );
    }
}

#[test]
fn physical_keys_erase_binder_and_entire_domain_but_retain_runtime_shape() {
    let fixed = parameter(Owner::Function(0), 0);
    let make = |origin, count| {
        let mut bounds = Bounds::default();
        bounds.require(origin, fixed);
        pointer(PointerContract {
            origin_count: count,
            bounds,
            // A domain-only type parameter must not enter a native key.
            type_requirements: vec![TypeRequirement::Outlives {
                ty: Ty::Parameter(TypeParameter {
                    owner: Owner::Function(9),
                    index: 0,
                }),
                origin,
            }],
            params: vec![nested(
                vec![Ty::ByteView(bound(0, 0))],
                Ty::TextView(origin),
            )],
            result: Ty::Reference {
                origin,
                access: super::super::loans::Access::Exclusive,
                referent: Box::new(Ty::ByteView(fixed)),
            },
        })
    };
    let a = make(bound(0, 0), 1);
    let b = make(fixed, 0);
    assert_ne!(a, b);
    let expected = pointer(PointerContract::closed(
        vec![pointer(PointerContract::closed(
            vec![Ty::ByteView(Origin::Static)],
            Ty::TextView(Origin::Static),
        ))],
        Ty::Reference {
            origin: Origin::Static,
            access: super::super::loans::Access::Exclusive,
            referent: Box::new(Ty::ByteView(Origin::Static)),
        },
    ));
    assert_eq!(a.physical(), expected);
    assert_eq!(b.physical(), expected);
    assert_eq!(expected.physical(), expected);
    assert!(!a.physical().has_parameters());
    assert!(a.has_parameters()); // erasure never mutates semantic contracts
    assert_eq!(BTreeSet::from([a.physical(), b.physical()]).len(), 1);
    let other_shape = pointer(PointerContract::closed(vec![], Ty::Bool));
    assert_ne!(expected, other_shape.physical());
}
