#[path = "core_model/slots.rs"]
mod slots;
#[path = "core_model/state.rs"]
mod state;

use state::{Error, Event, Form, Permission, Place, State, Value};

fn destroyed(state: &State, name: &str) -> usize {
    state
        .events
        .iter()
        .filter(|event| matches!(event, Event::Destroy(actual) if *actual == name))
        .count()
}

#[test]
fn owned_fields_preserve_exact_holes_and_drop_boundaries() {
    let mut state = State::new();
    let pair = state.bind(
        Value::record(
            "pair",
            vec![
                Value::record("left", vec![Value::affine("token")]),
                Value::affine("right"),
            ],
        ),
        true,
    );
    let whole = Place::root(pair);
    let left = whole.field(0);
    let extracted = state.acquire(&left).unwrap();
    assert_eq!(state.read(&whole, None), Err(Error::Uninitialized));
    assert!(state.read(&whole.field(1), None).is_ok());
    assert_eq!(state.acquire(&left), Err(Error::Uninitialized));
    let rhs = state.bind(Value::affine("new token"), false);
    assert_eq!(
        state.replace(&left.field(0), rhs),
        Err(Error::Uninitialized)
    );
    assert!(state.initialized(&Place::root(rhs))); // No rollback/discard of RHS.
    state.replace(&left, extracted).unwrap();
    assert!(state.initialized(&whole));
    let moved = state.acquire(&whole).unwrap();
    assert!(!state.initialized(&whole));
    assert_eq!(state.replace(&left, rhs), Err(Error::Uninitialized));
    state.destroy(moved).unwrap();

    let empty = state.bind(Value::record("empty", vec![]), false);
    state.acquire(&Place::root(empty)).unwrap();
    assert!(!state.initialized(&Place::root(empty)));

    let n = state.bind(Value::scalar("n"), true);
    let reference = state
        .borrow("exclusive", Place::root(n), Permission::Exclusive, None)
        .unwrap();
    let guard = state.wrap("guard", &[reference], Form::DropRecord).unwrap();
    assert_eq!(
        state.acquire(&Place::root(guard).field(0)),
        Err(Error::DropAncestor)
    );
    let container = state.wrap("container", &[guard], Form::Record).unwrap();
    let leaf = state.acquire(&Place::root(container).field(0)).unwrap();
    assert!(state.owning_input(leaf).is_ok()); // A whole Drop-bearing leaf can move.
    let opaque = state.wrap("unknown T", &[leaf], Form::Opaque).unwrap();
    assert_eq!(
        state.acquire(&Place::root(opaque).field(0)),
        Err(Error::NotOwnedField)
    );
}

#[test]
fn conditional_presence_and_bounded_backedges_keep_path_specific_cleanup() {
    let mut entry = State::new();
    let pair = entry.bind(
        Value::record("pair", vec![Value::affine("left"), Value::affine("right")]),
        true,
    );
    let left = Place::root(pair).field(0);
    let mut paths = [entry.clone(), entry];
    paths[0].acquire(&left).unwrap();
    assert!(
        !paths
            .iter()
            .all(|path| path.initialized(&Place::root(pair)))
    );
    for (extracted, path) in paths.iter_mut().enumerate() {
        let replacement = path.bind(Value::affine("replacement"), false);
        path.replace(&left, replacement).unwrap();
        assert_eq!(destroyed(path, "left"), extracted); // Absent is not conditional presence.
        assert!(path.initialized(&Place::root(pair)));
        for _ in 0..3 {
            let value = path.acquire(&left).unwrap();
            assert_eq!(path.acquire(&left), Err(Error::Uninitialized));
            path.replace(&left, value).unwrap();
        }
        path.unwind_to(0, &[]).unwrap();
        assert_eq!(destroyed(path, "left"), 1);
        assert_eq!(destroyed(path, "right"), 1);
    }
}

#[test]
fn interrupted_preparation_retains_acquired_owners_and_ordered_cleanup() {
    let mut state = State::new();
    let first = state.bind(Value::affine("first"), false);
    let later = state.bind(Value::affine("later"), false);
    let held = state.hold_result(&Place::root(later)).unwrap();
    assert_eq!(
        state.wrap("unfinished", &[first, later], Form::Record),
        Err(Error::Uninitialized)
    );
    assert!(!state.initialized(&Place::root(first)));
    state.unwind_to(0, &[]).unwrap();
    assert_eq!(destroyed(&state, "first"), 1);
    assert_eq!(destroyed(&state, "later"), 0);
    state.destroy(held).unwrap();
    assert_eq!(destroyed(&state, "later"), 1);

    let mut state = State::new();
    let one = state.bind(Value::affine("one"), false);
    let two = state.bind(Value::affine("two"), false);
    let first = state.wrap("first hook", &[one], Form::DropRecord).unwrap();
    let second = state.wrap("second hook", &[two], Form::DropRecord).unwrap();
    state
        .wrap("record", &[first, second], Form::Record)
        .unwrap();
    let late = state.bind(Value::affine("late"), false);
    state.wrap("late hook", &[late], Form::Opaque).unwrap();
    state.unwind_to(0, &[]).unwrap();
    let hooks: Vec<_> = state
        .events
        .iter()
        .filter(|event| matches!(event, Event::Hook(_)))
        .collect();
    assert_eq!(
        hooks,
        [
            &Event::Hook("late hook"),
            &Event::Hook("first hook"),
            &Event::Hook("second hook")
        ]
    );
    let hook = state
        .events
        .iter()
        .position(|event| *event == Event::Hook("first hook"))
        .unwrap();
    let field = state
        .events
        .iter()
        .position(|event| *event == Event::Destroy("one"))
        .unwrap();
    assert!(hook < field);
}

#[test]
fn replacement_rejects_an_unusable_rhs_before_displaced_cleanup() {
    let mut state = State::new();
    let a = state.bind(Value::scalar("a"), true);
    let b = state.bind(Value::scalar("b"), true);
    let original = state
        .borrow("old", Place::root(a), Permission::Shared, None)
        .unwrap();
    let target = state.var(&Place::root(original)).unwrap();
    let incoming = state
        .borrow("incoming", Place::root(b), Permission::Shared, None)
        .unwrap();
    let rhs = state.var(&Place::root(incoming)).unwrap();
    let storage_loan = state
        .borrow("rhs storage", Place::root(rhs), Permission::Exclusive, None)
        .unwrap();
    let before = state.events.clone();
    assert_eq!(
        state.replace(&Place::root(target), rhs),
        Err(Error::Conflict)
    );
    assert!(state.initialized(&Place::root(target)));
    assert_eq!(state.events, before);
    state.destroy(storage_loan).unwrap();
    state.replace(&Place::root(target), rhs).unwrap();
    assert_eq!(state.target(state.descriptor(target)), &Place::root(b));
}

#[test]
fn partial_extraction_keeps_sibling_destructor_obligations() {
    let mut state = State::new();
    let n = state.bind(Value::scalar("n"), true);
    state.enter_region();
    let parent = state
        .borrow("parent", Place::root(n), Permission::Exclusive, None)
        .unwrap();
    let loan = state.descriptor(parent);
    let guard = state
        .wrap("sibling guard", &[parent], Form::DropRecord)
        .unwrap();
    let empty = state.bind(Value::record("empty", vec![]), false);
    let pair = state.wrap("pair", &[empty, guard], Form::Record).unwrap();
    let pair = state.var(&Place::root(pair)).unwrap();
    let child = state
        .borrow("view", Place::root(n), Permission::Shared, Some(loan))
        .unwrap();
    let view = state.wrap("owned view", &[child], Form::Record).unwrap();
    state.destroy(child).unwrap();
    // A narrow installation is legal while the sibling guard is suspended;
    // acquiring that guard or the whole pair would not be.
    state.replace(&Place::root(pair).field(0), view).unwrap();
    let result = state.hold_result(&Place::root(pair).field(0)).unwrap();
    assert_eq!(state.unwind_to(1, &[]), Err(Error::Conflict));
    assert!(!state.events.contains(&Event::Hook("sibling guard")));
    state.destroy(result).unwrap();
    state.unwind_to(1, &[]).unwrap();
    assert!(state.read(&Place::root(n), None).is_ok());

    let mut local = State::new();
    let owner = local.bind(Value::scalar("local"), true);
    let reference = local
        .borrow("escaping", Place::root(owner), Permission::Shared, None)
        .unwrap();
    let result = local.hold_result(&Place::root(reference)).unwrap();
    local.destroy(reference).unwrap();
    assert_eq!(local.unwind_to(0, &[]), Err(Error::Conflict));
    local.destroy(result).unwrap();
}

#[test]
fn reservations_are_internal_and_activation_is_simultaneous() {
    let mut state = State::new();
    let a = state.bind(Value::affine("a"), true);
    let b = state.bind(Value::affine("b"), true);
    let call = state.begin_call();
    state.reserve(call, Place::root(a), None).unwrap();
    assert_eq!(
        state.materialize_operand(call, 0),
        Err(Error::EscapingReservation)
    );
    assert!(state.read(&Place::root(a), None).is_ok());
    assert_eq!(state.acquire(&Place::root(a)), Err(Error::Conflict));
    assert_eq!(state.destroy(a), Err(Error::Conflict));
    let rhs = state.bind(Value::affine("rhs"), false);
    assert_eq!(state.replace(&Place::root(a), rhs), Err(Error::Conflict));
    assert_eq!(
        state.reserve(call, Place::root(a), None),
        Err(Error::Conflict)
    );
    state.reserve(call, Place::root(b), None).unwrap();
    let shared = state
        .borrow("shared", Place::root(b), Permission::Shared, None)
        .unwrap();
    let loan = state.descriptor(shared);
    state.prepare_owned(call, &Place::root(shared)).unwrap(); // Descriptor copy.
    state.destroy(shared).unwrap();
    assert!(state.live(loan));
    let loans_before = state.loan_count();
    assert_eq!(state.activate(call), Err(Error::Conflict));
    assert_eq!(state.loan_count(), loans_before); // No first reservation activated.
    assert!(!state.events.contains(&Event::Activate(call)));
    let retained = state.materialize_operand(call, 2).unwrap();
    assert_eq!(state.destroy(retained), Err(Error::Conflict));
    state.unwind_to(1, &[call]).unwrap();
    state.destroy(retained).unwrap();
    // Cancellation retains the acquired operand; only its actual cleanup ends
    // the shared loan, allowing a later disjoint activation.
    let call = state.begin_call();
    state.reserve(call, Place::root(a), None).unwrap();
    state.reserve(call, Place::root(b), None).unwrap();
    let arguments = state.activate(call).unwrap();
    assert_eq!(arguments.len(), 2);
    for argument in arguments {
        state.destroy(argument).unwrap();
    }
    assert!(state.read(&Place::root(a), None).is_ok());

    let pair = state.bind(
        Value::record("pair", vec![Value::affine("left"), Value::affine("right")]),
        true,
    );
    let call = state.begin_call();
    state
        .reserve(call, Place::root(pair).field(0), None)
        .unwrap();
    state
        .reserve(call, Place::root(pair).field(1), None)
        .unwrap();
    let arguments = state.activate(call).unwrap();
    assert_eq!(state.read(&Place::root(pair), None), Err(Error::Conflict));
    for argument in arguments {
        state.destroy(argument).unwrap();
    }
    assert!(state.read(&Place::root(pair), None).is_ok());
}

#[test]
fn shared_read_liveness_controls_activation_in_all_bounded_schedules() {
    // Exhaust the orderings of one temporary shared read and activation around
    // a reserved target. The independent oracle is the retained-read interval,
    // not the model's computed loan graph.
    for start in 0..3 {
        for end in start + 1..4 {
            for activation in 0..4 {
                if activation == start || activation == end {
                    continue;
                }
                let mut state = State::new();
                let n = state.bind(Value::scalar("n"), true);
                let call = state.begin_call();
                state.reserve(call, Place::root(n), None).unwrap();
                let mut shared = None;
                let mut exclusive = None;
                for step in 0..4 {
                    if step == start {
                        let result = state.borrow("read", Place::root(n), Permission::Shared, None);
                        if activation < start {
                            assert_eq!(result, Err(Error::Conflict));
                            break;
                        }
                        shared = Some(result.unwrap());
                    } else if step == end {
                        state.destroy(shared.take().unwrap()).unwrap();
                    } else if step == activation {
                        let result = state.activate(call);
                        if start < activation && activation < end {
                            assert_eq!(result, Err(Error::Conflict));
                        } else {
                            exclusive = Some(result.unwrap()[0]);
                        }
                    }
                }
                if let Some(exclusive) = exclusive {
                    state.destroy(exclusive).unwrap();
                }
            }
        }
    }
}

#[test]
fn cancellation_precedes_crossed_cleanup_without_erasing_actual_results() {
    let mut state = State::new();
    let n = state.bind(Value::scalar("n"), true);
    state.enter_region();
    let parent = state
        .borrow("parent", Place::root(n), Permission::Exclusive, None)
        .unwrap();
    let parent_loan = state.descriptor(parent);
    let guard = state.wrap("guard", &[parent], Form::DropRecord).unwrap();
    let call = state.begin_call();
    state
        .reserve(call, Place::root(n), Some(parent_loan))
        .unwrap();
    assert_eq!(state.destroy(guard), Err(Error::Conflict)); // Continuing preparation.
    let mut with_result = state.clone();
    let child = with_result
        .borrow(
            "result",
            Place::root(n),
            Permission::Shared,
            Some(parent_loan),
        )
        .unwrap();
    let held = with_result.hold_result(&Place::root(child)).unwrap();
    with_result.destroy(child).unwrap();
    assert_eq!(with_result.unwind_to(1, &[call]), Err(Error::Conflict));
    assert!(with_result.initialized(&Place::root(held)));
    assert!(with_result.live(with_result.descriptor(held)));
    assert!(with_result.events.contains(&Event::Cancel(call)));
    assert!(!with_result.events.contains(&Event::Hook("guard")));
    with_result.destroy(held).unwrap();
    with_result.unwind_to(1, &[]).unwrap();

    state.unwind_to(1, &[call]).unwrap();
    assert!(state.read(&Place::root(n), None).is_ok());
    assert!(
        state
            .events
            .iter()
            .position(|event| *event == Event::Cancel(call))
            .unwrap()
            < state
                .events
                .iter()
                .position(|event| *event == Event::Hook("guard"))
                .unwrap()
    );
    assert!(!state.events.contains(&Event::Activate(call)));
}

#[test]
fn inner_cancellation_preserves_a_continuable_outer_reservation() {
    let mut state = State::new();
    let a = state.bind(Value::scalar("a"), true);
    let b = state.bind(Value::scalar("b"), true);
    let pa = state
        .borrow("pa", Place::root(a), Permission::Exclusive, None)
        .unwrap();
    let la = state.descriptor(pa);
    let guard_a = state.wrap("guard a", &[pa], Form::DropRecord).unwrap();
    let outer = state.begin_call();
    state.reserve(outer, Place::root(a), Some(la)).unwrap();
    state.enter_region();
    let pb = state
        .borrow("pb", Place::root(b), Permission::Exclusive, None)
        .unwrap();
    let lb = state.descriptor(pb);
    state.wrap("guard b", &[pb], Form::DropRecord).unwrap();
    let inner = state.begin_call();
    state.reserve(inner, Place::root(b), Some(lb)).unwrap();
    state.unwind_to(1, &[inner]).unwrap();
    assert_eq!(
        state.materialize_operand(outer, 0),
        Err(Error::EscapingReservation)
    );
    assert_eq!(state.destroy(guard_a), Err(Error::Conflict));
    assert!(state.events.contains(&Event::Hook("guard b")));
    let child = state.activate(outer).unwrap()[0];
    state.destroy(child).unwrap();
    state.destroy(guard_a).unwrap();
}

#[test]
fn prepared_operands_retain_dependencies_not_caller_authority() {
    let mut state = State::new();
    let n = state.bind(Value::scalar("n"), true);
    let parent = state
        .borrow("parent", Place::root(n), Permission::Exclusive, None)
        .unwrap();
    let loan = state.descriptor(parent);
    let call = state.begin_call();
    state.prepare_owned(call, &Place::root(parent)).unwrap();
    let retained = state.materialize_operand(call, 0).unwrap();
    assert_eq!(state.owning_input(retained), Err(Error::Conflict));
    assert_eq!(
        state.borrow(
            "invented child",
            Place::root(n),
            Permission::Shared,
            Some(loan)
        ),
        Err(Error::Uninitialized)
    );
    assert_eq!(
        state.read(&Place::root(n), Some(loan)),
        Err(Error::Uninitialized)
    );
    assert!(state.live(loan));
    let input = state.activate(call).unwrap()[0];
    assert!(state.owning_input(input).is_ok());
    state.destroy(input).unwrap();
    assert!(state.read(&Place::root(n), None).is_ok());

    let shared = state
        .borrow("shared", Place::root(n), Permission::Shared, None)
        .unwrap();
    let loan = state.descriptor(shared);
    let call = state.begin_call();
    state.prepare_owned(call, &Place::root(shared)).unwrap();
    let child = state
        .borrow(
            "independent copy",
            Place::root(n),
            Permission::Shared,
            Some(loan),
        )
        .unwrap();
    state.destroy(child).unwrap();
    state.destroy(shared).unwrap();
    assert_eq!(
        state.borrow(
            "no accessible holder",
            Place::root(n),
            Permission::Shared,
            Some(loan)
        ),
        Err(Error::Uninitialized)
    );
    let input = state.activate(call).unwrap()[0];
    state.destroy(input).unwrap();

    let parent = state
        .borrow("parent", Place::root(n), Permission::Exclusive, None)
        .unwrap();
    let loan = state.descriptor(parent);
    let call = state.begin_call();
    state.reserve(call, Place::root(n), Some(loan)).unwrap();
    // The pending child reservation suspends its parent even before activation;
    // call preparation cannot transport that parent as another owned operand.
    assert_eq!(
        state.prepare_owned(call, &Place::root(parent)),
        Err(Error::Conflict)
    );
    assert!(state.initialized(&Place::root(parent)));
}

#[test]
fn suspended_carriers_reject_acquisition_but_plain_cleanup_preserves_children() {
    for form in [Form::Record, Form::DropRecord, Form::Opaque] {
        let mut state = State::new();
        let n = state.bind(Value::scalar("n"), true);
        let parent = state
            .borrow("parent", Place::root(n), Permission::Exclusive, None)
            .unwrap();
        let parent_loan = state.descriptor(parent);
        let value = state.wrap("unknown owned value", &[parent], form).unwrap();
        let child = state
            .borrow(
                "child",
                Place::root(n),
                Permission::Shared,
                Some(parent_loan),
            )
            .unwrap();
        assert_eq!(state.acquire(&Place::root(value)), Err(Error::Conflict));
        assert_eq!(state.owning_input(value), Err(Error::Conflict));
        if matches!(form, Form::Record) {
            state.destroy(value).unwrap(); // Plain descriptor cleanup never dereferences.
            assert!(
                state
                    .read(&Place::root(n), Some(state.descriptor(child)))
                    .is_ok()
            );
        } else {
            assert_eq!(state.destroy(value), Err(Error::Conflict));
            state.destroy(child).unwrap();
            state.destroy(value).unwrap();
            assert!(state.events.contains(&Event::Hook("unknown owned value")));
        }
    }
}

#[test]
fn descriptor_release_preserves_descendants_but_does_not_recreate_parent_rights() {
    let mut state = State::new();
    let n = state.bind(Value::scalar("n"), true);
    let parent = state
        .borrow("parent", Place::root(n), Permission::Exclusive, None)
        .unwrap();
    let lp = state.descriptor(parent);
    let child = state
        .borrow("child", Place::root(n), Permission::Shared, Some(lp))
        .unwrap();
    let lc = state.descriptor(child);
    let grandchild = state
        .borrow("grandchild", Place::root(n), Permission::Shared, Some(lc))
        .unwrap();
    state.destroy(parent).unwrap();
    state.destroy(child).unwrap();
    assert!(state.live(lp) && state.live(lc));
    assert_eq!(
        state.borrow("invented", Place::root(n), Permission::Exclusive, Some(lp)),
        Err(Error::Uninitialized)
    );
    assert_eq!(state.destroy(n), Err(Error::Conflict));
    assert!(
        state
            .read(&Place::root(n), Some(state.descriptor(grandchild)))
            .is_ok()
    );
    state.destroy(grandchild).unwrap();
    assert!(!state.live(lp) && !state.live(lc));
    state.destroy(n).unwrap();
}

#[test]
fn frozen_references_survive_descriptor_slot_replacement() {
    let mut state = State::new();
    let a = state.bind(Value::scalar("a"), true);
    let b = state.bind(Value::scalar("b"), true);
    let parent = state
        .borrow("old parent", Place::root(a), Permission::Exclusive, None)
        .unwrap();
    let old = state.descriptor(parent);
    let holder = state.var(&Place::root(parent)).unwrap();
    let child = state
        .borrow("returned", Place::root(a), Permission::Shared, Some(old))
        .unwrap();
    let call = state.begin_call();
    state.reserve(call, Place::root(a), Some(old)).unwrap();
    let replacement = state
        .borrow("replacement", Place::root(b), Permission::Exclusive, None)
        .unwrap();
    state.replace(&Place::root(holder), replacement).unwrap();
    assert_eq!(state.target(state.descriptor(child)), &Place::root(a));
    assert_eq!(state.activate(call), Err(Error::Conflict));
    state.destroy(child).unwrap();
    let activated = state.activate(call).unwrap()[0];
    assert_eq!(state.target(state.descriptor(activated)), &Place::root(a));
    state.destroy(activated).unwrap();
    assert!(state.read(&Place::root(a), None).is_ok());
    assert_eq!(state.read(&Place::root(b), None), Err(Error::Conflict));
}

#[test]
fn declared_return_candidates_remain_correlated_with_every_cleanup_path() {
    let mut state = State::new();
    let a = state.bind(Value::scalar("a"), true);
    let b = state.bind(Value::scalar("b"), true);
    state.enter_region();
    let pa = state
        .borrow("pa", Place::root(a), Permission::Exclusive, None)
        .unwrap();
    let la = state.descriptor(pa);
    let pb = state
        .borrow("pb", Place::root(b), Permission::Exclusive, None)
        .unwrap();
    let lb = state.descriptor(pb);
    state
        .wrap("unreturned generic owner", &[pa], Form::Opaque)
        .unwrap();
    // An interface permits either input origin. A known private chooser body
    // cannot erase the conflicting candidate; both continuing states matter.
    let mut outcomes = Vec::new();
    for candidate in [la, lb] {
        let mut path = state.clone();
        let descriptor = path
            .borrow(
                "candidate",
                path.target(candidate).clone(),
                Permission::Shared,
                Some(candidate),
            )
            .unwrap();
        let result = path.hold_result(&Place::root(descriptor)).unwrap();
        path.destroy(descriptor).unwrap();
        outcomes.push((path.unwind_to(1, &[]), path, result));
    }
    assert_eq!(outcomes[0].0, Err(Error::Conflict));
    assert_eq!(outcomes[1].0, Ok(()));
    for (_, path, result) in outcomes {
        assert!(path.live(path.descriptor(result)));
    }
}

#[test]
fn drop_publication_returns_a_ready_borrowed_resource_and_keeps_its_loan() {
    let mut state = State::new();
    let n = state.bind(Value::scalar("n"), true);
    let pool = state.bind(
        Value::record("pool", vec![Value::record("free", vec![])]),
        true,
    );
    let free = Place::root(pool).field(0);
    let buffer = state
        .borrow("buffer", Place::root(n), Permission::Exclusive, None)
        .unwrap();
    let loan = state.descriptor(buffer);
    let pool_ref = state
        .borrow("pool ref", Place::root(pool), Permission::Exclusive, None)
        .unwrap();
    let lease = state
        .wrap("lease", &[pool_ref, buffer], Form::DropRecord)
        .unwrap();
    let source = Place::root(lease).field(1);
    state.destroy_publishing(lease, &source, &free).unwrap();
    assert!(state.events.contains(&Event::Publish("buffer")));
    assert_eq!(state.descriptor_at(&free), Ok(loan));
    assert_eq!(state.target(loan), &Place::root(n));
    assert!(state.live(loan));
    assert!(!state.initialized(&Place::root(lease)));
    assert!(!state.initialized(&source));
    state.destroy(pool).unwrap();
    assert!(!state.live(loan));
    assert!(state.read(&Place::root(n), None).is_ok());
}

#[test]
fn drop_publication_rejects_unusable_destinations_and_non_drop_carriers() {
    let setup = || {
        let mut state = State::new();
        let n = state.bind(Value::scalar("n"), true);
        let pool = state.bind(
            Value::record("pool", vec![Value::record("free", vec![])]),
            true,
        );
        let free = Place::root(pool).field(0);
        let buffer = state
            .borrow("buffer", Place::root(n), Permission::Exclusive, None)
            .unwrap();
        let loan = state.descriptor(buffer);
        (state, n, pool, free, buffer, loan)
    };

    let (mut state, _, pool, free, buffer, loan) = setup();
    let shared = state
        .borrow(
            "shared pool ref",
            Place::root(pool),
            Permission::Shared,
            None,
        )
        .unwrap();
    let lease = state
        .wrap("lease", &[shared, buffer], Form::DropRecord)
        .unwrap();
    let source = Place::root(lease).field(1);
    assert_eq!(
        state.destroy_publishing(lease, &source, &free),
        Err(Error::Uninitialized)
    );
    assert!(state.initialized(&Place::root(lease)));
    assert!(state.initialized(&free));
    assert!(state.live(loan));

    let (mut state, _, pool, free, buffer, _) = setup();
    let occupied = state.bind(Value::affine("old"), false);
    state.replace(&free, occupied).unwrap();
    let pool_ref = state
        .borrow("pool ref", Place::root(pool), Permission::Exclusive, None)
        .unwrap();
    let lease = state
        .wrap("lease", &[pool_ref, buffer], Form::DropRecord)
        .unwrap();
    let source = Place::root(lease).field(1);
    assert_eq!(
        state.destroy_publishing(lease, &source, &free),
        Err(Error::Conflict)
    );
    assert!(state.initialized(&Place::root(lease)));
    assert!(state.initialized(&free));

    let (mut state, _, pool, free, buffer, loan) = setup();
    let plain = state
        .wrap("plain carrier", &[pool, buffer], Form::Record)
        .unwrap();
    let source = Place::root(plain).field(1);
    assert_eq!(
        state.destroy_publishing(plain, &source, &free),
        Err(Error::Conflict)
    );
    assert!(state.initialized(&Place::root(plain)));
    assert!(state.live(loan));
    assert!(!state.initialized(&free));
}

#[test]
fn owned_entry_points_share_the_same_ready_acquisition_check() {
    type Entry = fn(&mut State, state::Root, state::Root) -> Result<(), Error>;
    let entries: [(&str, Entry); 6] = [
        ("binding", |s, value, _| {
            s.acquire(&Place::root(value)).map(|_| ())
        }),
        ("writable binding", |s, value, _| {
            s.var(&Place::root(value)).map(|_| ())
        }),
        ("result", |s, value, _| {
            s.hold_result(&Place::root(value)).map(|_| ())
        }),
        ("aggregate", |s, value, _| {
            s.wrap("aggregate", &[value], Form::Record).map(|_| ())
        }),
        ("call", |s, value, _| {
            let call = s.begin_call();
            s.prepare_owned(call, &Place::root(value))
        }),
        ("replacement", |s, value, target| {
            s.replace(&Place::root(target), value)
        }),
    ];
    let mut missing = State::new();
    let hole = missing.bind(Value::affine("hole"), false);
    missing.acquire(&Place::root(hole)).unwrap();

    let mut suspended = State::new();
    let data = suspended.bind(Value::scalar("data"), true);
    let parent = suspended
        .borrow("parent", Place::root(data), Permission::Exclusive, None)
        .unwrap();
    suspended
        .borrow(
            "child",
            Place::root(data),
            Permission::Shared,
            Some(suspended.descriptor(parent)),
        )
        .unwrap();

    for (state, value, expected) in [
        (missing, hole, Error::Uninitialized),
        (suspended, parent, Error::Conflict),
    ] {
        for (name, entry) in entries {
            let mut path = state.clone();
            let target = path.bind(Value::affine("target"), true);
            assert_eq!(entry(&mut path, value, target), Err(expected), "{name}");
            assert_eq!(
                path.initialized(&Place::root(value)),
                expected != Error::Uninitialized,
                "{name} acquired its rejected operand"
            );
            assert!(path.initialized(&Place::root(target)), "{name}");
            assert_eq!(
                destroyed(&path, "target"),
                0,
                "{name} destroyed its target before validating the input"
            );
        }
    }
}
