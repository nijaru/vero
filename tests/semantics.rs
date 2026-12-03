#[path = "semantics/capture_borrowing.rs"]
mod capture_borrowing;
#[path = "semantics/capture_exclusive.rs"]
mod capture_exclusive;
#[path = "semantics/capture_lexical.rs"]
mod capture_lexical;
#[path = "semantics/capture_snapshots.rs"]
mod capture_snapshots;
#[path = "semantics/decimal_write.rs"]
mod decimal_write;
#[path = "semantics/fixed_arrays.rs"]
mod fixed_arrays;
#[path = "semantics/formatting.rs"]
mod formatting;
#[path = "semantics/generic_trait_methods.rs"]
mod generic_trait_methods;
#[path = "semantics/indexed_refusal.rs"]
mod indexed_refusal;
#[path = "semantics/indexing.rs"]
mod indexing;
#[path = "semantics/list_clear.rs"]
mod list_clear;
#[path = "semantics/list_pop.rs"]
mod list_pop;
#[path = "semantics/list_remove.rs"]
mod list_remove;
#[path = "semantics/mutable_callable_bounds.rs"]
mod mutable_callable_bounds;
#[path = "semantics/option.rs"]
mod option;
#[path = "semantics/option_ok_or.rs"]
mod option_ok_or;
#[path = "semantics/option_propagation.rs"]
mod option_propagation;
#[path = "semantics/option_resources.rs"]
mod option_resources;
#[path = "semantics/owned_list_iteration.rs"]
mod owned_list_iteration;
#[path = "semantics/preconditions.rs"]
mod preconditions;
#[path = "semantics/projected_write.rs"]
mod projected_write;
#[path = "semantics/shared_callable_bounds.rs"]
mod shared_callable_bounds;
#[path = "semantics/shared_search.rs"]
mod shared_search;
mod support;
#[path = "semantics/temporary_identity.rs"]
mod temporary_identity;
#[path = "semantics/traits.rs"]
mod traits;
#[path = "semantics/tuples.rs"]
mod tuples;
#[path = "semantics/void.rs"]
mod void;
#[path = "semantics/writable_bound.rs"]
mod writable_bound;

#[path = "semantics/nested_displacement.rs"]
mod nested_displacement;
#[path = "semantics/slice_lookup.rs"]
mod slice_lookup;
#[path = "semantics/slices.rs"]
mod slices;
#[path = "semantics/split_at_mut.rs"]
mod split_at_mut;

#[path = "semantics/acquisition.rs"]
mod acquisition;
#[path = "semantics/allocation.rs"]
mod allocation;
#[path = "semantics/alternative_patterns.rs"]
mod alternative_patterns;
#[path = "semantics/assignment.rs"]
mod assignment;
#[path = "semantics/bool_regions.rs"]
mod bool_regions;
#[path = "semantics/borrowed_drop.rs"]
mod borrowed_drop;
#[path = "semantics/borrowed_lease_affine_alternates.rs"]
mod borrowed_lease_affine_alternates;
#[path = "semantics/borrowed_lease_choices.rs"]
mod borrowed_lease_choices;
#[path = "semantics/borrowed_lease_collections.rs"]
mod borrowed_lease_collections;
#[path = "semantics/borrowed_lease_controls.rs"]
mod borrowed_lease_controls;
#[path = "semantics/borrowed_lease_diagnostics.rs"]
mod borrowed_lease_diagnostics;
#[path = "semantics/borrowed_lease_lending.rs"]
mod borrowed_lease_lending;
#[path = "semantics/borrowed_lease_mutable_diagnostics.rs"]
mod borrowed_lease_mutable_diagnostics;
#[path = "semantics/borrowed_lease_optional.rs"]
mod borrowed_lease_optional;
#[path = "semantics/borrowed_lease_optional_choices.rs"]
mod borrowed_lease_optional_choices;
#[path = "semantics/borrowed_lease_optional_inputs.rs"]
mod borrowed_lease_optional_inputs;
#[path = "semantics/borrowed_lease_recovery.rs"]
mod borrowed_lease_recovery;
#[path = "semantics/borrowed_lease_resource_diagnostics.rs"]
mod borrowed_lease_resource_diagnostics;
#[path = "semantics/borrowed_lease_slots.rs"]
mod borrowed_lease_slots;
#[path = "semantics/borrowed_lease_wrapped_optional.rs"]
mod borrowed_lease_wrapped_optional;
#[path = "semantics/borrowed_lease_writable_messages.rs"]
mod borrowed_lease_writable_messages;
#[path = "semantics/borrowed_parameters.rs"]
mod borrowed_parameters;
#[path = "semantics/borrowing_function_values.rs"]
mod borrowing_function_values;
#[path = "semantics/branching.rs"]
mod branching;
#[path = "semantics/byte_literals.rs"]
mod byte_literals;
#[path = "semantics/checking.rs"]
mod checking;
#[path = "semantics/collections.rs"]
mod collections;
#[path = "semantics/concrete_factories.rs"]
mod concrete_factories;
#[path = "semantics/constructor_patterns.rs"]
mod constructor_patterns;
#[path = "semantics/contextual_constructors.rs"]
mod contextual_constructors;
#[path = "semantics/contextual_patterns.rs"]
mod contextual_patterns;
#[path = "semantics/declaration_alternatives.rs"]
mod declaration_alternatives;
#[path = "semantics/default_arguments.rs"]
mod default_arguments;
#[path = "semantics/diagnostics.rs"]
mod diagnostics;
#[path = "semantics/drop.rs"]
mod drop;
#[path = "semantics/drop_patterns.rs"]
mod drop_patterns;
#[path = "semantics/early_declarations.rs"]
mod early_declarations;
#[path = "semantics/entry.rs"]
mod entry;
#[path = "semantics/exchange.rs"]
mod exchange;
#[path = "semantics/exclusive_drop.rs"]
mod exclusive_drop;
#[path = "semantics/exclusive_payloads.rs"]
mod exclusive_payloads;
#[path = "semantics/fallible_shared_callable.rs"]
mod fallible_shared_callable;
#[path = "semantics/family_collections.rs"]
mod family_collections;
#[path = "semantics/family_contracts.rs"]
mod family_contracts;
#[path = "semantics/family_effects.rs"]
mod family_effects;
#[path = "semantics/family_vacancies.rs"]
mod family_vacancies;
#[path = "semantics/family_variants.rs"]
mod family_variants;
#[path = "semantics/field_transfers.rs"]
mod field_transfers;
#[path = "semantics/float_conversions.rs"]
mod float_conversions;
#[path = "semantics/floats.rs"]
mod floats;
#[path = "semantics/format.rs"]
mod format;
#[path = "semantics/function_values.rs"]
mod function_values;
#[path = "semantics/generic_aliases.rs"]
mod generic_aliases;
#[path = "semantics/generic_arguments.rs"]
mod generic_arguments;
#[path = "semantics/generic_cleanup.rs"]
mod generic_cleanup;
#[path = "semantics/generic_data.rs"]
mod generic_data;
#[path = "semantics/generic_drop.rs"]
mod generic_drop;
#[path = "semantics/generic_drop_headers.rs"]
mod generic_drop_headers;
#[path = "semantics/generic_functions.rs"]
mod generic_functions;
#[path = "semantics/generic_impls.rs"]
mod generic_impls;
#[path = "semantics/hidden_descriptors.rs"]
mod hidden_descriptors;
#[path = "semantics/infallible_extraction.rs"]
mod infallible_extraction;
#[path = "semantics/inference.rs"]
mod inference;
#[path = "semantics/integer_patterns.rs"]
mod integer_patterns;
#[path = "semantics/integers.rs"]
mod integers;
#[path = "semantics/io.rs"]
mod io;
#[path = "semantics/match_guards.rs"]
mod match_guards;
#[path = "semantics/match_temporaries.rs"]
mod match_temporaries;
#[path = "semantics/matching.rs"]
mod matching;
#[path = "semantics/member_cleanup.rs"]
mod member_cleanup;
#[path = "semantics/methods.rs"]
mod methods;
#[path = "semantics/modular_calls.rs"]
mod modular_calls;
#[path = "semantics/named_variants.rs"]
mod named_variants;
#[path = "semantics/native_integers.rs"]
mod native_integers;
#[path = "semantics/nested_references.rs"]
mod nested_references;
#[path = "semantics/origin_elision.rs"]
mod origin_elision;
#[path = "semantics/origin_methods.rs"]
mod origin_methods;
#[path = "semantics/owned_headers.rs"]
mod owned_headers;
#[path = "semantics/pattern_writability.rs"]
mod pattern_writability;
#[path = "semantics/patterns.rs"]
mod patterns;
#[path = "semantics/payload_patterns.rs"]
mod payload_patterns;
#[path = "semantics/pgm.rs"]
mod pgm;
#[path = "semantics/pipes.rs"]
mod pipes;
#[path = "semantics/range_bindings.rs"]
mod range_bindings;
#[path = "semantics/readiness.rs"]
mod readiness;
#[path = "semantics/record_match.rs"]
mod record_match;
#[path = "semantics/record_payload_patterns.rs"]
mod record_payload_patterns;
#[path = "semantics/records.rs"]
mod records;
#[path = "semantics/recursive.rs"]
mod recursive;
#[path = "semantics/reference_patterns.rs"]
mod reference_patterns;
#[path = "semantics/referenced_payloads.rs"]
mod referenced_payloads;
#[path = "semantics/referent_populations.rs"]
mod referent_populations;
#[path = "semantics/reservations.rs"]
mod reservations;
#[path = "semantics/resources_example.rs"]
mod resources_example;
#[path = "semantics/result_envelopes.rs"]
mod result_envelopes;
#[path = "semantics/result_recovery.rs"]
mod result_recovery;
#[path = "semantics/route_query.rs"]
mod route_query;
#[path = "semantics/sized.rs"]
mod sized;
#[path = "semantics/sizes.rs"]
mod sizes;
#[path = "semantics/slicing.rs"]
mod slicing;
#[path = "semantics/static_views.rs"]
mod static_views;
#[path = "semantics/storage_validity.rs"]
mod storage_validity;
#[path = "semantics/text.rs"]
mod text;
#[path = "semantics/text_validation.rs"]
mod text_validation;
#[path = "semantics/traps.rs"]
mod traps;

#[track_caller]
fn rejected_at(source: &str, code: &str, message: &str, operation: &str) {
    // Rejections stay checker-only, even if a regression accepts the program.
    let error = vero::check_source(source)
        .err()
        .unwrap_or_else(|| panic!("accepted intended-negative source: {source}"));
    assert_eq!(error.code, code, "{source}\n{error:?}");
    assert!(error.message.contains(message), "{source}\n{error:?}");
    let mut matches = source.match_indices(operation);
    let (start, _) = matches.next().expect("expected operation in source");
    assert!(matches.next().is_none(), "ambiguous operation: {operation}");
    // Allow a diagnostic on the offending operand within the named operation,
    // without accepting an unrelated failure elsewhere in the setup or cleanup.
    assert!(
        error.span.source == 0
            && start <= error.span.start
            && error.span.start < error.span.end
            && error.span.end <= start + operation.len(),
        "expected rejection within {operation:?}, got {error:?}\n{source}"
    );
}
