use super::*;
use crate::ir::{
    Place, PlaceRoot,
    borrowing::Component,
    loans::{Access, Target},
};

fn position(id: usize) -> Position {
    Position::Local(id, vec![])
}
fn value(id: usize) -> Value {
    let place = Place {
        root: PlaceRoot::Local(id),
        fields: vec![],
    };
    Value {
        supply: Supply::real(),
        access: Access::Exclusive,
        places: [place.clone()].into(),
        address: Address::Exact,
        opaque: Opaque::None,
        loans: BTreeSet::new(),
        validity: Validity::target(Target::Storage(place)),
        derived: Proof::yes(),
    }
}
fn rows(base: usize) -> Vec<Vec<Position>> {
    (0..3)
        .map(|i| {
            (0..2)
                .map(|field| Position::Local(base + i, vec![Component::Field(field)]))
                .collect()
        })
        .collect()
}
fn possible(current: &Current, assignments: &[(Position, usize)]) -> bool {
    let mut arena = current.arena.borrow_mut();
    let assignments: Vec<_> = assignments
        .iter()
        .map(|(position, id)| {
            let case = arena.case(Case {
                value: value(*id),
                retired: false,
                roles: None,
            });
            (position, case)
        })
        .collect();
    current.layouts.iter().any(|layout| {
        let mut root = layout.root;
        for (position, case) in &assignments {
            root = layout.bindings[*position].select(&mut arena, root, *case);
        }
        root != 0
    })
}

#[test]
fn discriminants_select_current_observations_without_replaying_writes() {
    let tag = Position::Discriminant(position(1).into());
    let saved = Position::Discriminant(position(2).into());
    let member = position(0);
    let mut success = Current::default();
    success.insert(member.clone(), value(10));
    success.set_discriminant(tag.clone(), 0);
    let mut refusal = Current::default();
    refusal.insert(member.clone(), value(20));
    refusal.set_discriminant(tag.clone(), 1);
    let mut current = Current::join(&[&success, &refusal], |_, _| false);
    assert!(current.copy_discriminant(saved.clone(), &tag));
    current.forget(&[tag.clone()].into());
    current.set_discriminant(tag, 0); // separate value now occupies the old slot
    current.insert(position(3), value(30)); // write after saving the result
    assert!(current.restrict_discriminant(&saved, |tag| tag == 1));
    assert_eq!(current.get(&member), Some(&value(20)));
    assert_eq!(current.get(&position(3)), Some(&value(30)));
    assert!(!current.restrict_discriminant(&saved, |tag| tag == 0));
    assert_eq!(current.get(&member), Some(&value(20)));

    let mut unknown = Current::default();
    unknown.insert(member.clone(), value(40));
    let mut partial = Current::join(&[&success, &unknown], |_, _| false);
    let tag = Position::Discriminant(position(1).into());
    assert!(partial.restrict_discriminant(&tag, |tag| tag == 1));
    assert_eq!(partial.get(&member), Some(&value(40)));
}

#[test]
fn member_overlay_reuses_a_binary_outcome_without_multiplying_choices() {
    let tag = Position::Discriminant(position(0).into());
    let member = position(1);
    let incoming = position(2);
    let mut inserted = Current::default();
    inserted.insert(member.clone(), value(10));
    inserted.set_discriminant(tag.clone(), 0);
    let mut refused = inserted.clone();
    refused.insert(member.clone(), value(20));
    refused.set_discriminant(tag.clone(), 1);
    let mut pending = Current::join(&[&inserted, &refused], |_, _| false);
    pending.insert(incoming.clone(), value(30));
    pending.insert(position(3), value(40));
    let mut uncertain = pending.clone();
    uncertain.transport(
        &[vec![incoming.clone()], vec![position(3)]],
        &[vec![position(4)], vec![position(5)]],
    );
    let before = uncertain.clone();
    assert!(!uncertain.overlay_pending_member(&member, &position(4)));
    assert_eq!(uncertain, before);

    assert!(pending.overlay_pending_member(&member, &incoming));
    for (selected, old) in [(0, 10), (1, 20)] {
        let mut branch = pending.clone();
        assert!(branch.restrict_discriminant(&tag, |tag| tag == selected));
        assert_eq!(
            branch.get(&member),
            Some(&Value::supplied(&[&value(old), &value(30)]))
        );
    }
}

#[test]
fn typed_absence_removes_data_footprints_but_keeps_frozen_dependencies() {
    for supply in [Supply::absent(), Supply::lifetime()] {
        let absent = supply.is_absent();
        let mut original = value(10);
        original.loans.insert(0);
        original.validity.retain_storage(value(20).places);
        let mut current = Current::default();
        current.insert(position(0), original.clone());
        current.set_roles(&position(0), [position(99)].into());
        current.transform(&position(0), |value| value.supply = supply.clone());
        let observed = current.get(&position(0)).unwrap();
        assert_eq!(observed.places.is_empty(), absent);
        assert_eq!(observed.loans, original.loans);
        assert_eq!(observed.validity, original.validity);
        if absent {
            assert!(current.roles(&position(0)).is_none());
        }
    }
}

#[test]
fn supplied_images_reduce_independent_permutations_and_preserve_expiration() {
    let mut current = Current::default();
    current.insert(position(0), value(10));
    current.insert(position(1), value(20));
    let mut sources = vec![];
    for pair in 0..8 {
        let outputs = vec![vec![position(10 + pair * 2)], vec![position(11 + pair * 2)]];
        current.transport(&[vec![position(0)], vec![position(1)]], &outputs);
        sources.extend(outputs.into_iter().flatten());
    }
    let mut expected = current.clone();
    expected.insert(position(99), Value::supplied(&[&value(10), &value(20)]));
    current.supplied(position(99), &sources);
    assert_eq!(
        current, expected,
        "independent permutations have one common inventory, retaining E"
    );
    // Include conditional expiration and typed vacancy: a fold must keep the
    // same validity and retirement semantics as one simultaneous aggregation.
    current.insert(position(2), value(30));
    let other = current.clone();
    current = Current::join(&[&current, &other], |path, p| {
        path == 1 && *p == position(2)
    });
    current.insert(position(3), value(40));
    current.transform(&position(3), |value| value.supply = Supply::absent());
    let sources = vec![position(10), position(11), position(2), position(3)];
    let mut expected = current.clone();
    expected.choose(position(100), &sources[0], &sources, false, |_| {
        (0..sources.len()).collect()
    });
    current.supplied(position(100), &sources);
    assert_eq!(current, expected);
}

#[test]
fn image_frontiers_skip_unobserved_choices_without_losing_joint_constraints() {
    let mut base = Current::default();
    for id in 0..3 {
        base.insert(position(id), value(id));
    }
    let inputs = (0..3).map(|id| vec![position(id)]).collect::<Vec<_>>();
    let outputs = (10..13).map(|id| vec![position(id)]).collect::<Vec<_>>();
    for observed in [[10, 12], [11, 12]] {
        let mut actual = base.clone();
        actual.transport(&inputs, &outputs);
        actual.supplied(position(99), &observed.map(position));
        let mut worlds = vec![];
        for a in 0..3 {
            for b in 0..3 {
                for c in 0..3 {
                    if a == b || a == c || b == c {
                        continue;
                    }
                    let assignment = [a, b, c];
                    let mut world = base.clone();
                    for (output, id) in outputs.iter().zip(assignment) {
                        world.insert(output[0].clone(), value(id));
                    }
                    let values = observed.map(|id| value(assignment[id - 10]));
                    world.insert(position(99), Value::supplied(&[&values[0], &values[1]]));
                    worlds.push(world);
                }
            }
        }
        let expected = Current::join(&worlds.iter().collect::<Vec<_>>(), |_, _| false);
        assert_eq!(
            actual, expected,
            "skipping a prefix or middle coordinate retains every feasible suffix and its external correlation"
        );
    }
}

#[test]
fn incremental_marginals_match_full_projection_after_composed_updates() {
    fn verify(current: &Current) {
        let mut rebuilt = current.clone();
        rebuilt.refresh(None);
        assert_eq!(current.projection, rebuilt.projection);
        for position in current
            .role_projection
            .keys()
            .chain(rebuilt.role_projection.keys())
        {
            assert_eq!(current.roles(position), rebuilt.roles(position));
            assert_eq!(
                current.role_sources(position),
                rebuilt.role_sources(position)
            );
        }
    }
    let mut current = Current::default();
    for id in 0..4 {
        current.insert(position(id), value(10 + id));
        verify(&current);
    }
    current.set_roles(&position(0), [position(0)].into());
    verify(&current);
    let mut other = current.clone();
    other.insert(position(0), value(20));
    current = Current::join(&[&current, &other], |path, p| {
        path == 1 && *p == position(3)
    });
    verify(&current);
    current.copy(position(4), &position(0));
    verify(&current);
    current.derive(
        position(5),
        &position(0),
        &[position(1)],
        |value, sources| {
            value
                .validity
                .retain_storage(sources[0].places.iter().cloned());
        },
    );
    current.set_roles(&position(5), [position(0)].into());
    current.observe_roles(&position(4), &[position(5)]);
    verify(&current);
    current.invalidate_roles_when(&position(0), &position(0), &|v| v == &value(20));
    verify(&current);
    current.transport(
        &[vec![position(4), position(5)]],
        &[vec![position(6), position(7)]],
    );
    verify(&current);
    current.transport(
        &[vec![position(0)], vec![position(1)]],
        &[vec![position(20)], vec![position(21)]],
    );
    verify(&current);
    other = current.clone();
    other.insert(position(1), value(40));
    current = Current::join(&[&current, &other], |_, _| false);
    verify(&current);
    current.transport(
        &[
            vec![position(0), position(1)],
            vec![position(4), position(5)],
        ],
        &[
            vec![position(10), position(11)],
            vec![position(12), position(13)],
        ],
    );
    verify(&current);
    current.forget(&[position(0), position(1), position(4)].into());
    verify(&current);
    current.invalidate_roles(&[position(0)].into());
    verify(&current);
    current.forget(&current.keys().cloned().collect());
    verify(&current);
}

#[test]
fn compound_transport_preserves_internal_choices_and_joint_external_facts() {
    let inputs = vec![
        vec![position(0), position(1)],
        vec![position(2), position(3)],
    ];
    let outputs = vec![
        vec![position(4), position(5)],
        vec![position(6), position(7)],
    ];
    let mut current = Current::default();
    for i in 0..4 {
        current.insert(position(i), value(10 + 10 * (i % 2)));
    }
    for i in 0..4 {
        let mut other = current.clone();
        other.insert(position(i), value(11 + 10 * (i % 2)));
        current = Current::join(&[&current, &other], |_, _| false);
    }
    current.transport(&inputs, &outputs);
    let mut worlds = vec![];
    for bits in 0..16 {
        let ids = (0..4)
            .map(|i| 10 + 10 * (i % 2) + ((bits >> i) & 1))
            .collect::<Vec<_>>();
        for swapped in [false, true] {
            let mut state = Current::default();
            for (i, &id) in ids.iter().enumerate() {
                state.insert(position(i), value(id));
            }
            for (row, output) in outputs.iter().enumerate() {
                for (field, position) in output.iter().enumerate() {
                    let source = if swapped { 1 - row } else { row };
                    state.insert(position.clone(), value(ids[source * 2 + field]));
                }
            }
            worlds.push(state);
        }
    }
    let explicit = Current::join(&worlds.iter().collect::<Vec<_>>(), |_, _| false);
    assert_eq!(
        current, explicit,
        "select whole rows without splicing their fields or forgetting E"
    );
    assert!(
        possible(&current, &[(position(4), 10), (position(6), 10)]),
        "distinct input occurrences may have equal facts; selectors grant no separation"
    );
}

#[test]
fn composed_views_freeze_joint_dependencies_without_allocating_choices() {
    let p = position(0);
    let q = position(1);
    let child = position(2);
    let mut current = Current::default();
    current.insert(p.clone(), value(10));
    current.insert(q.clone(), value(20));
    let mut other = current.clone();
    other.insert(p.clone(), value(11));
    current = Current::join(&[&current, &other], |_, _| false);
    other = current.clone();
    other.insert(q.clone(), value(21));
    current = Current::join(&[&current, &other], |_, _| false);
    let columns = current.arena.borrow().columns;
    current.derive(
        child.clone(),
        &p,
        std::slice::from_ref(&q),
        |value, sources| {
            value
                .validity
                .retain_storage(sources[0].places.iter().cloned());
        },
    );
    assert_eq!(current.arena.borrow().columns, columns);
    let worlds = (10..=11)
        .flat_map(|x| (20..=21).map(move |y| (x, y)))
        .map(|(x, y)| {
            let mut state = Current::default();
            state.insert(p.clone(), value(x));
            state.insert(q.clone(), value(y));
            let mut held = value(x);
            held.validity.retain_storage(value(y).places);
            state.insert(child.clone(), held);
            state
        })
        .collect::<Vec<_>>();
    let explicit = Current::join(&worlds.iter().collect::<Vec<_>>(), |_, _| false);
    assert_eq!(
        current, explicit,
        "functional views describe exactly the joint worlds"
    );
    let output = position(3);
    let columns = current.arena.borrow().columns;
    current.transport(&[vec![child.clone()]], &[vec![output.clone()]]);
    assert_eq!(
        current.arena.borrow().columns,
        columns,
        "one whole value keeps its component functions"
    );
    assert_eq!(
        current.conjunction(&child, &output, |a, b| if a == b {
            Proof::yes()
        } else {
            Proof::no()
        }),
        Proof::yes()
    );
    current.insert(q.clone(), value(99));
    assert_eq!(
        current.conjunction(&child, &q, |a, b| {
            if a.validity.guards.is_disjoint(&b.places) {
                Proof::yes()
            } else {
                Proof::no()
            }
        }),
        Proof::yes(),
        "a later source change cannot retarget a frozen guard"
    );
}

#[test]
fn whole_tuple_images_keep_multiplicity_joint_residuals_and_stable_states() {
    let inputs = rows(0);
    let outputs = rows(10);
    let external = position(99);
    let bags = [
        vec![vec![1, 2], vec![1, 2], vec![3, 4]],
        vec![vec![1, 2], vec![3, 4], vec![5, 6]],
    ];
    let paths: Vec<_> = bags
        .iter()
        .enumerate()
        .map(|(index, bag)| {
            let mut current = Current::default();
            current.insert(external.clone(), value(20 + index));
            for (row, tuple) in inputs.iter().zip(bag) {
                for (position, &id) in row.iter().zip(tuple) {
                    current.insert(position.clone(), value(id));
                }
            }
            current
        })
        .collect();
    let mut current = Current::join(&paths.iter().collect::<Vec<_>>(), |_, _| false);
    current.transport(&inputs, &outputs);
    let tuples: Vec<Vec<_>> = [1, 3, 5]
        .into_iter()
        .flat_map(|a| [2, 4, 6].into_iter().map(move |b| vec![a, b]))
        .collect();
    for a in &tuples {
        for b in &tuples {
            for c in &tuples {
                let chosen = vec![a.clone(), b.clone(), c.clone()];
                let mut sorted = chosen.clone();
                sorted.sort();
                for (index, expected) in bags.iter().enumerate() {
                    let mut assignments = vec![(external.clone(), 20 + index)];
                    assignments.extend(
                        outputs.iter().zip(&chosen).flat_map(|(row, tuple)| {
                            row.iter().cloned().zip(tuple.iter().copied())
                        }),
                    );
                    assert_eq!(
                        possible(&current, &assignments),
                        &sorted == expected,
                        "whole bag with joint external case"
                    );
                }
            }
        }
    }
    let next = rows(20);
    current.transport(&outputs, &next);
    let before = current.clone();
    current.transport(&next, &outputs);
    assert_eq!(
        before, current,
        "semantic equality ignores temporary choice names and ordering"
    );
    current.transport(&vec![vec![]; 3], &vec![vec![]; 3]);
    assert_eq!(before, current);
}

#[test]
fn interleaved_tuple_fragments_preserve_reassociation_and_old_observers() {
    let inputs = rows(0);
    let old = rows(10);
    let new = rows(20);
    let tuples = [vec![1, 2], vec![3, 4], vec![5, 6]];
    let mut current = Current::default();
    for (row, tuple) in inputs.iter().zip(&tuples) {
        for (position, &id) in row.iter().zip(tuple) {
            current.insert(position.clone(), value(id));
        }
    }
    current.transport(&inputs, &old);
    let reassociated = (0..3)
        .map(|i| vec![old[i][0].clone(), old[(i + 1) % 3][1].clone()])
        .collect::<Vec<_>>();
    current.transport(&reassociated, &new);
    let candidates = [1, 3, 5]
        .into_iter()
        .flat_map(|a| [2, 4, 6].into_iter().map(move |b| vec![a, b]))
        .collect::<Vec<_>>();
    for order in [[0, 1, 2], [2, 0, 1]] {
        let observer = old
            .iter()
            .zip(order)
            .flat_map(|(row, i)| row.iter().cloned().zip(tuples[i].iter().copied()))
            .collect::<Vec<_>>();
        let mut expected = (0..3)
            .map(|i| vec![tuples[order[i]][0], tuples[order[(i + 1) % 3]][1]])
            .collect::<Vec<_>>();
        expected.sort();
        for a in &candidates {
            for b in &candidates {
                for c in &candidates {
                    let chosen = [a, b, c];
                    let mut sorted = chosen.into_iter().cloned().collect::<Vec<_>>();
                    sorted.sort();
                    let mut assignments = observer.clone();
                    assignments.extend(
                        new.iter().zip(chosen).flat_map(|(row, tuple)| {
                            row.iter().cloned().zip(tuple.iter().copied())
                        }),
                    );
                    assert_eq!(possible(&current, &assignments), sorted == expected);
                }
            }
        }
    }
}

#[test]
fn copied_views_survive_replacement_and_noninjective_changes_without_new_columns() {
    let x = position(0);
    let y = position(1);
    let copy = position(2);
    let mut a = Current::default();
    a.insert(x.clone(), value(10));
    a.insert(y.clone(), value(20));
    let mut b = a.clone();
    b.insert(x.clone(), value(11));
    b.insert(y.clone(), value(21));
    let mut current = Current::join(&[&a, &b], |_, _| false);
    let columns = current.arena.borrow().columns;
    current.copy(copy.clone(), &x);
    current.transform(&x, |v| *v = value(99));
    current.forget(&[x].into());
    assert_eq!(
        current.arena.borrow().columns,
        columns,
        "copies and unary views allocate no choices"
    );
    assert!(possible(&current, &[(copy.clone(), 10), (y.clone(), 20)]));
    assert!(!possible(&current, &[(copy.clone(), 10), (y.clone(), 21)]));
    current.insert(copy.clone(), value(88));
    assert!(possible(&current, &[(copy, 88), (y, 21)]));
}

#[test]
fn reversed_whole_tuple_bindings_have_equal_observable_assignments() {
    let inputs = (0..8).map(|id| vec![position(id)]).collect::<Vec<_>>();
    let outputs = (20..28).map(|id| vec![position(id)]).collect::<Vec<_>>();
    let mut current = Current::default();
    for (index, row) in inputs.iter().enumerate() {
        current.insert(row[0].clone(), value(index));
    }
    current.transport(&inputs, &outputs);
    let mut reversed = current.clone();
    let temporaries = (100..108).map(position).collect::<Vec<_>>();
    for (temporary, row) in temporaries.iter().zip(&outputs) {
        reversed.copy(temporary.clone(), &row[0]);
    }
    for (row, temporary) in outputs.iter().zip(temporaries.iter().rev()) {
        reversed.copy(row[0].clone(), temporary);
    }
    reversed.forget(&temporaries.into_iter().collect());
    assert_eq!(
        current, reversed,
        "a reversed permutation bag has the same worlds"
    );
}

#[test]
fn constant_row_factoring_removes_unobserved_choice_support() {
    let p = position(0);
    let mut selected = Current::default();
    {
        let mut arena = selected.arena.borrow_mut();
        let a = arena.case(Case {
            value: value(10),
            retired: false,
            roles: None,
        });
        let b = arena.case(Case {
            value: value(20),
            retired: false,
            roles: None,
        });
        let x = arena.tuple(vec![a]);
        let y = arena.tuple(vec![b]);
        let column = arena.column();
        selected.layouts = vec![Rc::new(Layout {
            root: arena.diagram.literal(column, x),
            bindings: [(p.clone(), View::mapped(column, [(x, a), (y, b)].into()))].into(),
        })];
    }
    selected.refresh(None);
    let mut constant = Current::default();
    constant.insert(p, value(10));
    let joined = Current::join(&[&selected, &constant], |_, _| false);
    assert!(joined.layouts.iter().all(|layout| {
        joined
            .arena
            .borrow()
            .diagram
            .domains(layout.root)
            .is_empty()
    }));
    assert_eq!(
        constant, joined,
        "independent arena import needs only observable support"
    );
}

#[test]
fn independent_ternary_joins_factor_choices_instead_of_predecessor_layouts() {
    let mut current = Current::default();
    for id in 0..8 {
        let paths = (0..3)
            .map(|alternative| {
                let mut path = current.clone();
                path.insert(position(id), value(10 * id + alternative));
                path
            })
            .collect::<Vec<_>>();
        current = Current::join(&paths.iter().collect::<Vec<_>>(), |_, _| false);
        assert_eq!(
            current.layouts.len(),
            1,
            "independent choices share one layout"
        );
        assert!(possible(&current, &[(position(id), 10 * id + 2)]));
    }
    assert!(possible(&current, &[(position(0), 1), (position(7), 72)]));
}

#[test]
fn joins_and_equality_match_conditional_alias_layouts_not_only_marginals() {
    let x = position(0);
    let y = position(1);
    let p = position(2);
    let q = position(3);
    let mut a = Current::default();
    a.insert(x.clone(), value(10));
    a.insert(y.clone(), value(20));
    let mut b = a.clone();
    b.insert(x.clone(), value(20));
    b.insert(y.clone(), value(10));
    let base = Current::join(&[&a, &b], |_, _| false);
    let mut left = base.clone();
    left.copy(p.clone(), &x);
    left.copy(q.clone(), &x);
    let mut right = base.clone();
    right.copy(p.clone(), &x);
    right.copy(q.clone(), &y);
    let joined = Current::join(&[&left, &right], |_, _| false);
    assert!(possible(
        &joined,
        &[(x.clone(), 10), (p.clone(), 10), (q.clone(), 10)]
    ));
    assert!(possible(
        &joined,
        &[(x.clone(), 10), (p.clone(), 10), (q.clone(), 20)]
    ));
    assert!(!possible(&joined, &[(x.clone(), 10), (p.clone(), 20)]));
    let mut explicit = vec![];
    for (a, b) in [(10, 20), (20, 10)] {
        for result in [a, b] {
            let mut path = Current::default();
            for (position, id) in [(&x, a), (&y, b), (&p, a), (&q, result)] {
                path.insert(position.clone(), value(id));
            }
            explicit.push(path);
        }
    }
    let expected = Current::join(&explicit.iter().collect::<Vec<_>>(), |_, _| false);
    assert_eq!(
        joined, expected,
        "different layouts can denote the same observable relation"
    );
    assert_ne!(
        joined, left,
        "matching marginal domains do not establish joint equality"
    );
    let repeated = Current::join(&[&joined, &expected], |_, _| false);
    assert_eq!(joined, repeated, "equivalent join histories converge");
}

#[test]
fn initialization_and_data_share_worlds_across_imports_and_restrictions() {
    let branch = |initialized, data| {
        let mut current = Current::default();
        current.set_initialized(0, initialized);
        current.set_initialized(1, !initialized);
        current.insert(position(2), value(data));
        current
    };
    let a = branch(true, 10);
    let b = branch(false, 20);
    let joined = Current::join(&[&a, &b], |_, _| false);
    assert_eq!(joined.initialization(0), Initialization::Conditional);
    assert_eq!(joined.initialization(1), Initialization::Conditional);
    let opposite = Current::join(&[&branch(false, 10), &branch(true, 20)], |_, _| false);
    assert_ne!(
        joined, opposite,
        "matching marginals do not establish ownership correlation"
    );
    let repeated = Current::join(
        &[&joined, &Current::join(&[&a, &b], |_, _| false)],
        |_, _| false,
    );
    assert_eq!(
        joined, repeated,
        "ownership observations survive independent arena imports"
    );

    let mut present = joined.clone();
    assert!(present.restrict_node_initialized(&crate::ir::Place::binding(0), true));
    assert_eq!(present, a);
    assert_eq!(present.initialization(1), Initialization::Uninitialized);
    let mut absent = joined;
    assert!(absent.restrict(&position(2), |observed| observed.places == value(20).places));
    assert_eq!(absent, b, "address selection also restricts ownership");
}

#[test]
fn borrow_free_initialization_is_retained_and_factored_without_descriptors() {
    let mut current = Current::default();
    for local in 0..8 {
        let mut initialized = current.clone();
        initialized.set_initialized(local, true);
        // A branch-local binding missing from another path has no owner there.
        current = Current::join(&[&initialized, &current], |_, _| false);
        assert_eq!(current.initialization(local), Initialization::Conditional);
        assert_eq!(
            current.layouts.len(),
            1,
            "independent ownership choices factor"
        );
        assert_eq!(
            current.keys().count(),
            0,
            "initialization grants no capability"
        );
    }
    current.forget(&[Position::Initialization(crate::ir::Place::binding(0))].into());
    assert!(
        !current
            .coordinates()
            .any(|position| position == Position::Initialization(crate::ir::Place::binding(0)))
    );
    assert!(current.restrict_node_initialized(&crate::ir::Place::binding(1), true));
    assert_eq!(current.initialization(2), Initialization::Conditional);
}

#[test]
fn sparse_child_defaults_keep_presence_data_correlation_across_schema_joins() {
    use crate::ir::{Place, borrowing::Component};
    let root = Place::binding(0);
    let left = Place {
        root: root.root.clone(),
        fields: vec![Component::Field(0)],
    };
    let right = Place {
        root: root.root.clone(),
        fields: vec![Component::Field(1)],
    };
    let deep = Place {
        root: root.root.clone(),
        fields: vec![Component::Field(0), Component::Field(0)],
    };
    let mut partial = Current::default();
    partial.set_initialized(0, true);
    partial.set_node_initialized(&left, false);
    partial.insert(position(1), value(10));
    let mut intact = Current::default();
    intact.set_initialized(0, true);
    intact.insert(position(1), value(20));
    let mut joined = Current::join(&[&partial, &intact], |_, _| false);
    assert_eq!(
        joined.node_initialization(&left),
        Initialization::Conditional
    );
    assert_eq!(
        joined.node_initialization(&root),
        Initialization::Initialized
    );
    joined.materialize_initialization(&right);
    assert_eq!(
        joined.node_initialization(&right),
        Initialization::Initialized,
        "a sibling inherits presence, not whole readiness"
    );
    joined.materialize_initialization(&deep);
    assert!(joined.restrict_node_initialized(&deep, true));
    assert_eq!(
        joined.get(&position(1)),
        intact.get(&position(1)),
        "late descendants must copy the choice view, not the marginal"
    );

    let mut absent = Current::default();
    absent.set_initialized(0, false);
    absent.insert(position(1), value(30));
    let mut joined = Current::join(&[&partial, &absent], |_, _| false);
    assert_eq!(
        joined.node_initialization(&left),
        Initialization::Uninitialized,
        "the missing coordinate inherits the absent root"
    );
    joined.materialize_initialization(&right);
    assert_eq!(
        joined.node_initialization(&right),
        Initialization::Conditional
    );
    assert!(joined.restrict_node_initialized(&right, true));
    assert_eq!(joined.get(&position(1)), partial.get(&position(1)));
}

#[test]
fn an_initialized_empty_payload_is_not_a_moved_owner() {
    let mut initialized = Current::default();
    let mut payload = value(10);
    payload.supply = Supply::absent();
    initialized.insert(position(0), payload);
    initialized.set_initialized(0, true);
    let mut moved = initialized.clone();
    moved.set_initialized(0, false);
    let mut joined = Current::join(&[&initialized, &moved], |_, _| false);
    assert!(joined.get(&position(0)).unwrap().supply.is_absent());
    assert!(joined.restrict_node_initialized(&crate::ir::Place::binding(0), true));
    assert_eq!(joined, initialized);
}
