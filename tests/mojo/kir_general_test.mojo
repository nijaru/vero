from kero.kir import execute_kir
from kero.kir_general import build_general_kir
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def lowered_value(path: String, source_id: Int) raises -> Int:
    var text = open(path, "r").read()
    var tree = parse_source(SourceFile(SourceId(source_id), text))
    var module = build_general_kir(tree, String("main"))
    assert_true(module.is_valid(), path + ": KIR structural validation failed")
    assert_equal(len(module.diagnostics.records), 0)
    var result = execute_kir(module)
    assert_true(result.is_valid(), path + ": KIR execution failed")
    return result.value


def main() raises:
    # The full scalar workload family lowers from the lossless tree through
    # one general builder and executes to the gate-expected values.
    assert_equal(lowered_value("examples/scalar_add.kero", 700), 42)
    assert_equal(lowered_value("examples/scalar_sub.kero", 701), 38)
    assert_equal(lowered_value("examples/scalar_mul.kero", 702), 42)
    assert_equal(lowered_value("examples/scalar_precedence.kero", 703), 7)
    assert_equal(lowered_value("examples/scalar_bindings.kero", 704), 42)
    assert_equal(lowered_value("examples/scalar_computed_binding.kero", 705), 42)
    assert_equal(lowered_value("examples/scalar_unary.kero", 706), 1)
    assert_equal(lowered_value("examples/scalar_division.kero", 707), 6)
    assert_equal(lowered_value("examples/scalar_mutation.kero", 708), 42)
    assert_equal(lowered_value("examples/scalar_return.kero", 709), 42)
    assert_equal(lowered_value("examples/scalar_branch.kero", 710), 42)
    assert_equal(lowered_value("examples/scalar_branch_false.kero", 711), 38)
    assert_equal(lowered_value("examples/scalar_branch_binding.kero", 712), 38)
    assert_equal(lowered_value("examples/scalar_nested_branch.kero", 713), 41)
    assert_equal(lowered_value("examples/scalar_call.kero", 714), 42)
    assert_equal(lowered_value("examples/scalar_loop.kero", 715), 42)
    assert_equal(lowered_value("examples/scalar_loop_accumulator.kero", 716), 42)

    # Collections, results, propagation, and cleanup lower from the tree too.
    assert_equal(lowered_value("examples/scalar_owned_collection.kero", 720), 42)
    assert_equal(lowered_value("examples/scalar_owned_collection_mutation.kero", 721), 42)
    assert_equal(lowered_value("examples/scalar_owned_collection_branch.kero", 722), 42)
    assert_equal(lowered_value("examples/scalar_result.kero", 723), 40)
    assert_equal(lowered_value("examples/scalar_result_error.kero", 724), 0)
    assert_equal(lowered_value("examples/scalar_result_call.kero", 725), 40)
    assert_equal(lowered_value("examples/scalar_cleanup_result.kero", 728), 40)
    assert_equal(lowered_value("examples/scalar_cleanup_result_error.kero", 729), 0)

    # Cleanup actions run LIFO on success and typed-error paths.
    var actions_tree = parse_source(
        SourceFile(SourceId(726), open("examples/scalar_cleanup_actions.kero", "r").read())
    )
    var actions_module = build_general_kir(actions_tree, String("main"))
    assert_true(actions_module.is_valid())
    var actions = execute_kir(actions_module)
    assert_true(actions.is_valid())
    assert_equal(actions.value, 40)
    assert_equal(len(actions.cleanup_events), 2)
    assert_equal(actions.cleanup_events[0], "rollback")
    assert_equal(actions.cleanup_events[1], "drop")

    var actions_error_tree = parse_source(
        SourceFile(SourceId(727), open("examples/scalar_cleanup_actions_error.kero", "r").read())
    )
    var actions_error_module = build_general_kir(actions_error_tree, String("main"))
    assert_true(actions_error_module.is_valid())
    var actions_error = execute_kir(actions_error_module)
    assert_true(actions_error.is_valid())
    assert_true(not actions_error.success)
    assert_equal(actions_error.error, 7)
    assert_equal(len(actions_error.cleanup_events), 2)
    print("general KIR tests passed")
