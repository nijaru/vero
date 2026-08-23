from kero.kir import execute_kir
from kero.kir_general import build_general_kir, build_general_kir_program
from kero.parser import parse_source
from kero.resolver import ModuleSource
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

    # Unit values erase to the existing zero-width integer payload while
    # preserving the Result tag/error contract.
    var unit_source = SourceFile(
        SourceId(730),
        String(
            "fn main() -> ()!I32:\n"
            "    Ok(())\n"
        ),
    )
    var unit_module = build_general_kir(parse_source(unit_source), String("main"))
    assert_true(unit_module.is_valid())
    var unit_result = execute_kir(unit_module)
    assert_true(unit_result.is_valid())
    assert_true(unit_result.success)
    assert_equal(unit_result.value, 0)

    var unit_error_source = SourceFile(
        SourceId(731),
        String(
            "fn main() -> ()!I32:\n"
            "    Err(())\n"
        ),
    )
    var unit_error_module = build_general_kir(
        parse_source(unit_error_source),
        String("main"),
    )
    assert_true(unit_error_module.is_valid())
    var unit_error_result = execute_kir(unit_error_module)
    assert_true(unit_error_result.is_valid())
    assert_true(not unit_error_result.success)
    assert_equal(unit_error_result.error, 0)

    # Explicit F32 literals participate in typed calls, arithmetic, and
    # fixed-array storage without being widened to the F64 domain.
    var f32_source = SourceFile(
        SourceId(732),
        String(
            "fn scale(value: F32) -> F32:\n"
            "    value * 2.0F32\n"
            "\n"
            "fn main() -> I32:\n"
            "    var values = [1.0F32, 2.0F32]\n"
            "    if scale(values[0] + values[1]) > 5.0F32:\n"
            "        1\n"
            "    else:\n"
            "        0\n"
        ),
    )
    var f32_module = build_general_kir(parse_source(f32_source), String("main"))
    assert_true(f32_module.is_valid())
    var f32_result = execute_kir(f32_module)
    assert_true(f32_result.is_valid())
    assert_equal(f32_result.value, 1)
    assert_equal(lowered_value("examples/scalar_f32_array.kero", 733), 1)

    # From-import functions are qualified in one combined KIR module; the
    # resolver supplies visibility and target identity before lowering.
    var module_sources: List[ModuleSource] = []
    module_sources.append(
        ModuleSource(
            String("app/main.kero"),
            SourceId(734),
            String(
                "from app.core import add\n"
                "fn main() -> I32:\n"
                "    add(40, 2)\n"
            ),
        )
    )
    module_sources.append(
        ModuleSource(
            String("app/core.kero"),
            SourceId(735),
            String(
                "pub fn add(left: I32, right: I32) -> I32:\n"
                "    left + right\n"
            ),
        )
    )
    var program_module = build_general_kir_program(
        module_sources,
        String("app.main"),
        String("main"),
    )
    assert_true(program_module.is_valid())
    assert_equal(len(program_module.functions), 2)
    assert_true(program_module.canonical().find("function=app.core::add") >= 0)
    assert_true(program_module.canonical().find("literal=app.core::add") >= 0)
    var program_result = execute_kir(program_module)
    assert_true(program_result.is_valid())
    assert_equal(program_result.value, 42)

    var private_module_sources: List[ModuleSource] = []
    private_module_sources.append(
        ModuleSource(
            String("app/main.kero"),
            SourceId(736),
            String(
                "from app.core import hidden\n"
                "fn main() -> I32:\n"
                "    hidden()\n"
            ),
        )
    )
    private_module_sources.append(
        ModuleSource(
            String("app/core.kero"),
            SourceId(737),
            String("fn hidden() -> I32:\n    7\n"),
        )
    )
    var private_module = build_general_kir_program(
        private_module_sources,
        String("app.main"),
        String("main"),
    )
    assert_true(not private_module.is_valid())
    var private_diagnostic = False
    for diagnostic_index in range(len(private_module.diagnostics.records)):
        if private_module.diagnostics.records[diagnostic_index].code == "N1003":
            private_diagnostic = True
    assert_true(private_diagnostic)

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

    # Review-fix regressions: equality, handle namespaces, typed calls,
    # dynamic index expressions, nested control flow, match ownership.
    var fix_probes: List[String] = [
        "fn main() -> I32:\n"
        "    if 1 == 1:\n"
        "        5\n"
        "    else:\n"
        "        6\n",
        "fn main() -> I32:\n"
        "    var ints = [1, 2]\n"
        "    var floats = [9.0]\n"
        "    ints.len\n",
        "fn mix(a: Int, b: F64) -> F64:\n"
        "    b * 2.0\n"
        "fn main() -> I32:\n"
        "    var x = mix(1, 2.5)\n"
        "    if x > 4.0:\n"
        "        1\n"
        "    else:\n"
        "        0\n",
        "fn main() -> I32:\n"
        "    var items = [10, 20, 30]\n"
        "    var offset = 1\n"
        "    items[offset + 1]\n",
        "fn main() -> I32:\n"
        "    var items = [10, 20, 30]\n"
        "    var total = 0\n"
        "    if items.len == 3:\n"
        "        for index in 0..items.len:\n"
        "            total = total + items[index]\n"
        "    total\n",
        "enum Mode:\n"
        "    Fast\n"
        "    Slow\n"
        "fn main() -> I32:\n"
        "    var items = [5, 6]\n"
        "    var mode = Mode.Slow\n"
        "    match mode:\n"
        "        Mode.Fast => items[0]\n"
        "        Mode.Slow => items[1]\n",
    ]
    var fix_expected: List[Int] = [5, 2, 1, 30, 60, 6]
    for probe_index in range(len(fix_probes)):
        var probe_tree = parse_source(
            SourceFile(SourceId(740 + probe_index), fix_probes[probe_index])
        )
        var probe_module = build_general_kir(probe_tree, String("main"))
        assert_true(probe_module.is_valid())
        var probe_execution = execute_kir(probe_module)
        assert_true(probe_execution.is_valid())
        assert_equal(probe_execution.value, fix_expected[probe_index])

    # Mixed numeric domains are a lowering diagnostic, not silent breakage.
    var mixed_tree = parse_source(
        SourceFile(
            SourceId(750),
            String("fn main() -> I32:\n    1.5 + 2\n"),
        )
    )
    var mixed_module = build_general_kir(mixed_tree, String("main"))
    assert_true(len(mixed_module.diagnostics.records) > 0)

    print("general KIR tests passed")
