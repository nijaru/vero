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
        });
        let b = arena.case(Case {
            value: value(20),
            retired: false,
        });
        let x = arena.tuple(vec![a]);
        let y = arena.tuple(vec![b]);
        let column = arena.column();
        selected.layouts = vec![Rc::new(Layout {
            root: arena.diagram.literal(column, x),
            bindings: [(p.clone(), View::mapped(column, [(x, a), (y, b)].into()))].into(),
        })];
    }
    selected.refresh();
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
