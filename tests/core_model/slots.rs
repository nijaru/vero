use super::state::{Error, Event, Form, Permission, Place, Root, State, Value};

fn slot(state: &mut State, data: Root, inner: Permission, outer: Permission) -> (Root, Root) {
    let descriptor = state
        .borrow("inner", Place::root(data), inner, None)
        .unwrap();
    let slot = state.var(&Place::root(descriptor)).unwrap();
    state.destroy(descriptor).unwrap(); // Completed initializer temporary.
    let outer = state
        .borrow("outer", Place::root(slot), outer, None)
        .unwrap();
    (slot, outer)
}

#[test]
fn a_lent_result_retains_the_slot_not_just_external_data() {
    let mut state = State::new();
    let data = state.bind(Value::scalar("external data"), true);
    state.enter_region();
    let (slot, outer) = slot(
        &mut state,
        data,
        Permission::Exclusive,
        Permission::Exclusive,
    );
    let loan = state.descriptor(outer);
    let child = state
        .lend_from_slot(
            "child",
            loan,
            Place::root(slot),
            Place::root(data),
            Permission::Shared,
        )
        .unwrap();
    let held = state.hold_result(&Place::root(child)).unwrap();
    state.destroy(child).unwrap();
    state.destroy(outer).unwrap();
    assert!(state.live(loan));
    assert_eq!(
        state.read(&Place::root(slot), Some(loan)),
        Err(Error::Uninitialized)
    );
    assert_eq!(state.destroy(slot), Err(Error::Conflict));
    assert_eq!(state.unwind_to(1, &[]), Err(Error::Conflict));
    assert!(state.owning_input(held).is_ok());
    state.destroy(held).unwrap();
    state.unwind_to(1, &[]).unwrap();
    assert!(!state.live(loan));
    assert!(state.read(&Place::root(data), None).is_ok());
}

#[test]
fn a_copied_shared_descriptor_can_leave_its_current_slot() {
    for permission in [Permission::Shared, Permission::Exclusive] {
        let mut state = State::new();
        let data = state.bind(Value::scalar("external data"), true);
        state.enter_region();
        let (slot, outer) = slot(&mut state, data, Permission::Shared, permission);
        let copied = state
            .copy_from_slot(state.descriptor(outer), &Place::root(slot))
            .unwrap();
        let result = state.hold_result(&Place::root(copied)).unwrap();
        state.unwind_to(1, &[]).unwrap();
        assert!(state.owning_input(result).is_ok());
        assert_eq!(state.target(state.descriptor(result)), &Place::root(data));
        assert_eq!(state.destroy(data), Err(Error::Conflict));
        state.destroy(result).unwrap();
        state.destroy(data).unwrap();
    }
}

#[test]
fn nested_lending_and_later_copying_preserve_inherited_storage_dependencies() {
    let mut state = State::new();
    let data = state.bind(Value::scalar("data"), true);
    let (inner_slot, first_outer) = slot(
        &mut state,
        data,
        Permission::Exclusive,
        Permission::Exclusive,
    );
    let outer_slot = state.var(&Place::root(first_outer)).unwrap();
    let top = state
        .borrow("top", Place::root(outer_slot), Permission::Exclusive, None)
        .unwrap();
    let top_loan = state.descriptor(top);
    let intermediate = state
        .lend_from_slot(
            "intermediate",
            top_loan,
            Place::root(outer_slot),
            Place::root(inner_slot),
            Permission::Exclusive,
        )
        .unwrap();
    let intermediate_loan = state.descriptor(intermediate);
    let child = state
        .lend_from_slot(
            "child",
            intermediate_loan,
            Place::root(inner_slot),
            Place::root(data),
            Permission::Shared,
        )
        .unwrap();
    let copy_slot = state.var(&Place::root(child)).unwrap();
    state.destroy(child).unwrap();
    let copy_outer = state
        .borrow(
            "copy outer",
            Place::root(copy_slot),
            Permission::Shared,
            None,
        )
        .unwrap();
    let copy = state
        .copy_from_slot(state.descriptor(copy_outer), &Place::root(copy_slot))
        .unwrap();
    state.destroy(copy_outer).unwrap();
    state.destroy(copy_slot).unwrap(); // Copy adds no dependency on THIS slot.
    state.destroy(intermediate).unwrap();
    state.destroy(top).unwrap();
    assert!(state.live(top_loan) && state.live(intermediate_loan));
    assert_eq!(state.destroy(outer_slot), Err(Error::Conflict));
    assert_eq!(state.destroy(inner_slot), Err(Error::Conflict));
    assert!(state.owning_input(copy).is_ok());
    state.destroy(copy).unwrap();
    state.destroy(outer_slot).unwrap();
    state.destroy(inner_slot).unwrap();
    assert!(state.read(&Place::root(data), None).is_ok());
}

#[test]
fn nested_exclusive_inputs_preserve_the_complete_access_route() {
    for suspended in [false, true] {
        let mut state = State::new();
        let data = state.bind(Value::scalar("data"), true);
        let first = state
            .borrow("first", Place::root(data), Permission::Exclusive, None)
            .unwrap();
        let first_slot = state.var(&Place::root(first)).unwrap();
        let second = state
            .borrow(
                "second",
                Place::root(first_slot),
                Permission::Exclusive,
                None,
            )
            .unwrap();
        let second_slot = state.var(&Place::root(second)).unwrap();
        let outer = state
            .borrow(
                "outer",
                Place::root(second_slot),
                Permission::Exclusive,
                None,
            )
            .unwrap();
        if suspended {
            let intermediate = state
                .lend_from_slot(
                    "intermediate",
                    state.descriptor(outer),
                    Place::root(second_slot),
                    Place::root(first_slot),
                    Permission::Exclusive,
                )
                .unwrap();
            let child = state
                .lend_from_slot(
                    "nested child",
                    state.descriptor(intermediate),
                    Place::root(first_slot),
                    Place::root(data),
                    Permission::Shared,
                )
                .unwrap();
            state.destroy(intermediate).unwrap();
            assert_eq!(state.owning_input(outer), Err(Error::Conflict));
            let call = state.begin_call();
            assert_eq!(
                state.prepare_owned(call, &Place::root(outer)),
                Err(Error::Conflict)
            );
            assert!(state.initialized(&Place::root(outer)));
            state.destroy(child).unwrap();
            state.prepare_owned(call, &Place::root(outer)).unwrap();
            let input = state.activate(call).unwrap()[0];
            assert!(state.owning_input(input).is_ok());
        } else {
            assert!(state.owning_input(outer).is_ok());
            state.destroy(outer).unwrap();
            let call = state.begin_call();
            state.reserve(call, Place::root(second_slot), None).unwrap();
            let input = state.activate(call).unwrap()[0];
            assert!(state.owning_input(input).is_ok());
        }
    }
}

#[test]
fn shared_exposure_never_regains_exclusive_access() {
    let mut state = State::new();
    let data = state.bind(Value::scalar("data"), true);
    let (inner_slot, shared_outer) =
        slot(&mut state, data, Permission::Exclusive, Permission::Shared);
    let inner_loan = state.descriptor(inner_slot);
    let independent = state
        .borrow(
            "independent child",
            Place::root(data),
            Permission::Shared,
            Some(inner_loan),
        )
        .unwrap();
    assert!(state.owning_input(shared_outer).is_ok()); // Not permission to exercise inner &mut.
    assert_eq!(
        state.lend_from_slot(
            "forbidden",
            state.descriptor(shared_outer),
            Place::root(inner_slot),
            Place::root(data),
            Permission::Shared
        ),
        Err(Error::ReadOnly)
    );
    assert_eq!(
        state.copy_from_slot(state.descriptor(shared_outer), &Place::root(inner_slot)),
        Err(Error::BorrowedMove)
    );
    let shared_slot = state.var(&Place::root(shared_outer)).unwrap();
    let exclusive_outer = state
        .borrow(
            "exclusive outer",
            Place::root(shared_slot),
            Permission::Exclusive,
            None,
        )
        .unwrap();
    // &mut -> shared descriptor -> exclusive descriptor: the shared edge clamps
    // all later access. Conservative input checks must not demand inner writes.
    assert!(state.owning_input(exclusive_outer).is_ok());
    let middle = state
        .lend_from_slot(
            "middle shared",
            state.descriptor(exclusive_outer),
            Place::root(shared_slot),
            Place::root(inner_slot),
            Permission::Shared,
        )
        .unwrap();
    assert_eq!(
        state.lend_from_slot(
            "still forbidden",
            state.descriptor(middle),
            Place::root(inner_slot),
            Place::root(data),
            Permission::Shared
        ),
        Err(Error::ReadOnly)
    );
    assert!(state.owning_input(middle).is_ok());
    state.destroy(independent).unwrap();
}

#[test]
fn initialized_exchange_returns_the_old_descriptor_without_laundering_suspension() {
    let mut state = State::new();
    let old_data = state.bind(Value::scalar("old data"), true);
    let new_data = state.bind(Value::scalar("new data"), true);
    let inner = state
        .borrow("inner", Place::root(old_data), Permission::Exclusive, None)
        .unwrap();
    let inner_loan = state.descriptor(inner);
    let slot = state.var(&Place::root(inner)).unwrap();
    let independent = state
        .borrow(
            "independent",
            Place::root(old_data),
            Permission::Shared,
            Some(inner_loan),
        )
        .unwrap();
    let outer = state
        .borrow("outer", Place::root(slot), Permission::Exclusive, None)
        .unwrap();
    assert_eq!(state.owning_input(outer), Err(Error::Conflict)); // Ordinary interface can exercise inner.
    let rhs = state
        .borrow("new", Place::root(new_data), Permission::Exclusive, None)
        .unwrap();
    assert_eq!(
        state.exchange_slot(state.descriptor(outer), &Place::root(slot), rhs),
        Err(Error::Conflict)
    );
    assert_eq!(state.descriptor(slot), inner_loan);
    assert!(state.initialized(&Place::root(rhs)));
    state.destroy(independent).unwrap();
    let old = state
        .exchange_slot(state.descriptor(outer), &Place::root(slot), rhs)
        .unwrap();
    assert_eq!(state.descriptor(old), inner_loan);
    let child = state
        .borrow(
            "displaced child",
            Place::root(old_data),
            Permission::Shared,
            Some(inner_loan),
        )
        .unwrap();
    assert_eq!(
        state.target(state.descriptor(child)),
        &Place::root(old_data)
    );
    assert_eq!(state.target(state.descriptor(slot)), &Place::root(new_data));
    assert_eq!(state.owning_input(old), Err(Error::Conflict));
    state.destroy(old).unwrap(); // Plain descriptor cleanup does not dereference.
    state.destroy(outer).unwrap();
    state.destroy(slot).unwrap();
    assert!(state.read(&Place::root(new_data), None).is_ok());
    assert_eq!(state.destroy(old_data), Err(Error::Conflict));
    state.destroy(child).unwrap();
    state.destroy(old_data).unwrap();
}

#[test]
fn displaced_child_publication_preserves_current_receiver_readiness() {
    for drop_before_install in [false, true] {
        let mut state = State::new();
        let old_data = state.bind(
            Value::record("old node", vec![Value::scalar("old value")]),
            true,
        );
        let new_data = state.bind(
            Value::record("new node", vec![Value::scalar("new value")]),
            true,
        );
        let spare_data = state.bind(Value::scalar("spare child"), true);
        let parent = state
            .borrow("parent", Place::root(old_data), Permission::Exclusive, None)
            .unwrap();
        let parent_loan = state.descriptor(parent);
        let spare = state
            .borrow(
                "spare",
                Place::root(spare_data),
                Permission::Exclusive,
                None,
            )
            .unwrap();
        // Both fields stay initialized and keep the same descriptor shape.
        // This does not model None/Some or infer their type/origin obligations.
        let current = state
            .wrap("current", &[parent, spare], Form::Record)
            .unwrap();
        let current = state.var(&Place::root(current)).unwrap();
        let current_place = Place::root(current);
        let outer = state
            .borrow(
                "receiver",
                current_place.clone(),
                Permission::Exclusive,
                None,
            )
            .unwrap();
        let replacement = state
            .borrow(
                "replacement",
                Place::root(new_data),
                Permission::Exclusive,
                None,
            )
            .unwrap();
        let displaced = state
            .exchange_slot(
                state.descriptor(outer),
                &current_place.field(0),
                replacement,
            )
            .unwrap();
        state.destroy(outer).unwrap();
        let child = state
            .borrow(
                "detached child",
                Place::root(old_data).field(0),
                Permission::Exclusive,
                Some(parent_loan),
            )
            .unwrap();

        let replacement_loan = state.descriptor_at(&current_place.field(0)).unwrap();
        let before = state.events.clone();
        assert_eq!(
            state.replace(&current_place.field(0), displaced),
            Err(Error::Conflict)
        );
        assert!(state.initialized(&Place::root(displaced)));
        assert_eq!(state.events, before); // Rejection precedes displaced-field cleanup.
        assert_eq!(
            state.descriptor_at(&current_place.field(0)).unwrap(),
            replacement_loan
        );

        if drop_before_install {
            state.destroy(displaced).unwrap();
        }
        state.replace(&current_place.field(1), child).unwrap();
        if !drop_before_install {
            state.destroy(displaced).unwrap();
        }
        assert!(state.live(parent_loan));
        assert!(state.read(&Place::root(spare_data), None).is_ok());
        assert_eq!(state.destroy(old_data), Err(Error::Conflict));
        assert_eq!(state.target(replacement_loan), &Place::root(new_data));
        let child_loan = state.descriptor_at(&current_place.field(1)).unwrap();
        assert_eq!(state.target(child_loan), &Place::root(old_data).field(0));

        // Old backing is still borrowed, but neither descriptor depends on the
        // former receiver lease. A fresh receiver can exercise both current fields.
        assert!(state.owning_input(current).is_ok());
        let next = state
            .borrow("next receiver", current_place, Permission::Exclusive, None)
            .unwrap();
        assert!(state.owning_input(next).is_ok());
        state.destroy(next).unwrap();
        state.destroy(current).unwrap();
        assert!(!state.live(parent_loan));
        state.destroy(old_data).unwrap();
        state.destroy(new_data).unwrap();
        state.destroy(spare_data).unwrap();
    }
}

#[test]
fn slot_lent_children_block_exchange_and_incoming_values_need_usable_capabilities() {
    let mut state = State::new();
    let a = state.bind(Value::scalar("a"), true);
    let b = state.bind(Value::scalar("b"), true);
    let (slot, outer) = slot(&mut state, a, Permission::Exclusive, Permission::Exclusive);
    let outer_loan = state.descriptor(outer);
    let child = state
        .lend_from_slot(
            "slot child",
            outer_loan,
            Place::root(slot),
            Place::root(a),
            Permission::Shared,
        )
        .unwrap();
    let rhs = state
        .borrow("incoming", Place::root(b), Permission::Exclusive, None)
        .unwrap();
    let original = state.descriptor(slot);
    assert_eq!(
        state.exchange_slot(outer_loan, &Place::root(slot), rhs),
        Err(Error::Conflict)
    );
    assert_eq!(state.descriptor(slot), original);
    assert!(state.initialized(&Place::root(rhs)));
    state.destroy(child).unwrap();
    let rhs_child = state
        .borrow(
            "rhs child",
            Place::root(b),
            Permission::Shared,
            Some(state.descriptor(rhs)),
        )
        .unwrap();
    let before = state.events.clone();
    assert_eq!(
        state.exchange_slot(outer_loan, &Place::root(slot), rhs),
        Err(Error::Conflict)
    );
    assert_eq!(state.events, before);
    assert_eq!(state.descriptor(slot), original);
    state.destroy(rhs_child).unwrap();
    let old = state
        .exchange_slot(outer_loan, &Place::root(slot), rhs)
        .unwrap();
    assert_eq!(state.descriptor(old), original);
    state.destroy(outer).unwrap();
    state.destroy(slot).unwrap();
    assert!(state.owning_input(old).is_ok()); // Old data origin, no new slot dependency.
}

#[test]
fn slot_reservations_freeze_both_routes_and_activate_disjoint_data_together() {
    let mut state = State::new();
    let data = state.bind(
        Value::record("pair", vec![Value::scalar("left"), Value::scalar("right")]),
        true,
    );
    let (slot, outer) = slot(
        &mut state,
        data,
        Permission::Exclusive,
        Permission::Exclusive,
    );
    let loan = state.descriptor(outer);
    let call = state.begin_call();
    state
        .reserve_from_slot(call, loan, Place::root(slot), Place::root(data).field(0))
        .unwrap();
    state
        .reserve_from_slot(call, loan, Place::root(slot), Place::root(data).field(1))
        .unwrap();
    assert_eq!(
        state.reserve(call, Place::root(slot), Some(loan)),
        Err(Error::Conflict)
    );
    assert!(state.read(&Place::root(slot), Some(loan)).is_ok());
    let mut sequential = state.clone();
    sequential.unwind_to(1, &[call]).unwrap();
    let left = sequential
        .lend_from_slot(
            "left",
            loan,
            Place::root(slot),
            Place::root(data).field(0),
            Permission::Exclusive,
        )
        .unwrap();
    let right = sequential
        .lend_from_slot(
            "right",
            loan,
            Place::root(slot),
            Place::root(data).field(1),
            Permission::Exclusive,
        )
        .unwrap();
    assert!(sequential.owning_input(left).is_ok() && sequential.owning_input(right).is_ok());

    let mut retained = state.clone();
    let child = retained
        .lend_from_slot(
            "held shared",
            loan,
            Place::root(slot),
            Place::root(data).field(0),
            Permission::Shared,
        )
        .unwrap();
    let before = retained.loan_count();
    assert_eq!(retained.activate(call), Err(Error::Conflict));
    assert_eq!(retained.loan_count(), before);
    retained.destroy(child).unwrap();
    let inputs = retained.activate(call).unwrap();
    for input in &inputs {
        assert!(retained.owning_input(*input).is_ok());
    }
    assert_eq!(retained.destroy(slot), Err(Error::Conflict));
    for input in inputs {
        retained.destroy(input).unwrap();
    }
    retained.destroy(outer).unwrap();
    retained.destroy(slot).unwrap();
    assert!(retained.read(&Place::root(data), None).is_ok());
}

#[test]
fn cancellation_releases_frozen_routes_but_not_a_lent_result_or_its_cleanup_obligations() {
    let mut state = State::new();
    let data = state.bind(Value::scalar("data"), true);
    state.enter_region();
    let (slot, outer) = slot(
        &mut state,
        data,
        Permission::Exclusive,
        Permission::Exclusive,
    );
    let loan = state.descriptor(outer);
    state.wrap("guard", &[outer], Form::DropRecord).unwrap();
    let call = state.begin_call();
    state
        .reserve_from_slot(call, loan, Place::root(slot), Place::root(data))
        .unwrap();
    let mut held_path = state.clone();
    let child = held_path
        .lend_from_slot(
            "result",
            loan,
            Place::root(slot),
            Place::root(data),
            Permission::Shared,
        )
        .unwrap();
    let result = held_path.hold_result(&Place::root(child)).unwrap();
    held_path.destroy(child).unwrap();
    assert_eq!(held_path.unwind_to(1, &[call]), Err(Error::Conflict));
    assert!(held_path.events.contains(&Event::Cancel(call)));
    assert!(!held_path.events.contains(&Event::Hook("guard")));
    assert!(held_path.initialized(&Place::root(result)));
    held_path.destroy(result).unwrap();
    held_path.unwind_to(1, &[]).unwrap();
    state.unwind_to(1, &[call]).unwrap();
    let cancel = state
        .events
        .iter()
        .position(|event| *event == Event::Cancel(call))
        .unwrap();
    let hook = state
        .events
        .iter()
        .position(|event| *event == Event::Hook("guard"))
        .unwrap();
    assert!(cancel < hook);
    assert!(state.read(&Place::root(data), None).is_ok());
}

#[test]
fn pending_descendant_reservations_keep_inherited_slot_guards() {
    let mut state = State::new();
    let data = state.bind(Value::scalar("data"), true);
    let (slot, outer) = slot(
        &mut state,
        data,
        Permission::Exclusive,
        Permission::Exclusive,
    );
    let outer_loan = state.descriptor(outer);
    let child = state
        .lend_from_slot(
            "child",
            outer_loan,
            Place::root(slot),
            Place::root(data),
            Permission::Exclusive,
        )
        .unwrap();
    let call = state.begin_call();
    state
        .reserve(call, Place::root(data), Some(state.descriptor(child)))
        .unwrap();
    state.destroy(child).unwrap();
    state.destroy(outer).unwrap();
    assert!(state.live(outer_loan));
    assert_eq!(state.destroy(slot), Err(Error::Conflict));
    let mut canceled = state.clone();
    canceled.unwind_to(1, &[call]).unwrap();
    canceled.destroy(slot).unwrap();
    let input = state.activate(call).unwrap()[0];
    assert_eq!(state.destroy(slot), Err(Error::Conflict));
    state.destroy(input).unwrap();
    state.destroy(slot).unwrap();
}

#[test]
fn prospective_exclusive_inputs_check_nested_capabilities_before_activation() {
    let mut state = State::new();
    let data = state.bind(Value::scalar("data"), true);
    let inner = state
        .borrow("inner", Place::root(data), Permission::Exclusive, None)
        .unwrap();
    let inner_loan = state.descriptor(inner);
    let slot = state.var(&Place::root(inner)).unwrap();
    let child = state
        .borrow(
            "independent child",
            Place::root(data),
            Permission::Shared,
            Some(inner_loan),
        )
        .unwrap();
    let call = state.begin_call();
    state.reserve(call, Place::root(slot), None).unwrap();
    let before = state.loan_count();
    assert_eq!(state.activate(call), Err(Error::Conflict));
    assert_eq!(state.loan_count(), before);
    state.destroy(child).unwrap();
    let mut sibling = state.clone();
    sibling
        .reserve(call, Place::root(data), Some(inner_loan))
        .unwrap();
    let before = sibling.loan_count();
    assert_eq!(sibling.activate(call), Err(Error::Conflict));
    assert_eq!(sibling.loan_count(), before);
    let input = state.activate(call).unwrap()[0];
    assert!(state.owning_input(input).is_ok());
}
