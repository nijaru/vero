from kero.kir import (
    execute_kir,
    KirBlock,
    KirFunction,
    KirModule,
    KirOperation,
)
from kero.kir_general import build_general_kir, build_general_kir_program
from kero.parser import parse_source
from kero.resolver import ModuleSource
from kero.source import SourceFile, SourceId, SourceSpan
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
        "struct Sample:\n"
        "    count: I32\n"
        "    ratio: F64\n"
        "    scale: F32\n"
        "fn main() -> I32:\n"
        "    var sample = Sample { count: 3, ratio: 2.5, scale: 1.5F32 }\n"
        "    sample.count = sample.count + 1\n"
        "    if sample.ratio > 2.0:\n"
        "        if sample.scale > 1.0F32:\n"
        "            sample.count\n"
        "        else:\n"
        "            0\n"
        "    else:\n"
        "        0\n",
        "struct Buffer:\n"
        "    weights: [F64; 3]\n"
        "    counters: [I32; 2]\n"
        "fn main() -> I32:\n"
        "    var buffer = Buffer { weights: [0.5, 1.5, 2.5], counters: [4, 5] }\n"
        "    buffer.counters[0] = buffer.counters[1] + 10\n"
        "    buffer.weights[2] = 3.5\n"
        "    var sum = 0.0\n"
        "    for index in 0..buffer.weights.len:\n"
        "        sum = sum + buffer.weights[index]\n"
        "    if sum > 5.0:\n"
        "        buffer.counters[0]\n"
        "    else:\n"
        "        0\n",
        "struct Counter:\n"
        "    count: I32\n"
        "extend Counter:\n"
        "    fn bumped(self) -> I32:\n"
        "        return self.count + 1\n"
        "fn main() -> I32:\n"
        "    var counter = Counter { count: 41 }\n"
        "    counter.bumped()\n",
        "struct Acc:\n"
        "    total: F64\n"
        "    ticks: I32\n"
        "extend Acc:\n"
        "    fn add(self, amount: F64) -> F64:\n"
        "        return self.total + amount\n"
        "    fn score(self, amount: F64) -> I32:\n"
        "        if self.add(amount) > 3.0:\n"
        "            return self.ticks + 10\n"
        "        return self.ticks\n"
        "fn main() -> I32:\n"
        "    var acc = Acc { total: 1.5, ticks: 2 }\n"
        "    acc.score(2.0)\n",
    ]
    var fix_expected: List[Int] = [5, 2, 1, 30, 60, 6, 4, 15, 42, 12]

    # Inequality conditions lower to cmp_ne (both int and float domains).
    var ne_probes: List[String] = [
        "fn main() -> I32:\n"
        "    var xs = [1, 2]\n"
        "    var ys = [1, 2, 3]\n"
        "    if xs.len != ys.len:\n"
        "        7\n"
        "    else:\n"
        "        8\n",
        "fn main() -> I32:\n"
        "    var xs = [1.0F32, 2.0F32]\n"
        "    if xs[0] != 1.0F32:\n"
        "        1\n"
        "    else:\n"
        "        2\n",
    ]
    var ne_expected: List[Int] = [7, 2]
    for probe_index in range(len(ne_probes)):
        var ne_tree = parse_source(
            SourceFile(SourceId(780 + probe_index), ne_probes[probe_index])
        )
        var ne_module = build_general_kir(ne_tree, String("main"))
        assert_true(ne_module.is_valid())
        var ne_execution = execute_kir(ne_module)
        assert_true(ne_execution.is_valid())
        assert_equal(ne_execution.value, ne_expected[probe_index])

    # Growable lists ride the integer domain as heap handles: List[T].new(),
    # push in both numeric domains, dynamic .len, indexed load/store, and
    # transport across call boundaries.
    var list_probes: List[String] = [
        "fn total(items: List[I32]) -> I32:\n"
        "    var sum = 0\n"
        "    for index in 0..items.len:\n"
        "        sum = sum + items[index]\n"
        "    sum\n"
        "fn main() -> I32:\n"
        "    var ys = List[I32].new()\n"
        "    ys.push(3)\n"
        "    ys.push(4)\n"
        "    ys.push(5)\n"
        "    ys[0] = 10\n"
        "    if ys.len != 3:\n"
        "        return 0\n"
        "    total(ys)\n",
        "fn main() -> I32:\n"
        "    var xs = List[F32].new()\n"
        "    xs.push(1.5F32)\n"
        "    xs.push(2.5F32)\n"
        "    if xs[0] + xs[1] != 4.0F32:\n"
        "        return 1\n"
        "    if xs.len != 2:\n"
        "        return 2\n"
        "    7\n",
    ]
    var list_expected: List[Int] = [19, 7]
    for probe_index in range(len(list_probes)):
        var list_tree = parse_source(
            SourceFile(SourceId(800 + probe_index), list_probes[probe_index])
        )
        var list_module = build_general_kir(list_tree, String("main"))
        assert_true(list_module.is_valid())
        assert_equal(len(list_module.diagnostics.records), 0)
        var list_run = execute_kir(list_module)
        assert_true(list_run.is_valid())
        assert_equal(list_run.value, list_expected[probe_index])

    # List-typed struct fields: construction, push through member access,
    # element stores, dynamic len, and cross-frame mutation via methods.
    var list_field_probes: List[String] = [
        "struct Bag:\n"
        "    marks: List[I32]\n"
        "    ratios: List[F32]\n"
        "fn main() -> I32:\n"
        "    var bag = Bag { marks: List[I32].new(), ratios: List[F32].new() }\n"
        "    bag.marks.push(4)\n"
        "    bag.marks.push(6)\n"
        "    bag.ratios.push(0.5F32)\n"
        "    bag.marks[1] = 40\n"
        "    if bag.marks.len != 2:\n"
        "        return 0\n"
        "    if bag.ratios[0] != 0.5F32:\n"
        "        return 1\n"
        "    if bag.marks[1] != 40:\n"
        "        return 2\n"
        "    bag.marks[0]\n",
        "struct Bag:\n"
        "    marks: List[I32]\n"
        "extend Bag:\n"
        "    fn fill(self, count: Int) -> I32:\n"
        "        for index in 0..count:\n"
        "            self.marks.push(index * 2)\n"
        "        return self.marks.len\n"
        "fn main() -> I32:\n"
        "    var bag = Bag { marks: List[I32].new() }\n"
        "    var size = bag.fill(3)\n"
        "    if bag.marks[2] != 4:\n"
        "        return 0\n"
        "    size\n",
    ]
    var list_field_expected: List[Int] = [4, 3]
    for probe_index in range(len(list_field_probes)):
        var lf_tree = parse_source(
            SourceFile(SourceId(820 + probe_index), list_field_probes[probe_index])
        )
        var lf_module = build_general_kir(lf_tree, String("main"))
        assert_true(lf_module.is_valid())
        assert_equal(len(lf_module.diagnostics.records), 0)
        var lf_run = execute_kir(lf_module)
        assert_true(lf_run.is_valid())
        assert_equal(lf_run.value, list_field_expected[probe_index])

    # Struct-valued returns: plain struct results keep their identity for
    # member access, and Result-of-struct propagates errors through ? while
    # the Ok payload crosses the merge edge typed as the struct.
    var struct_return_probes: List[String] = [
        "struct Vec:\n"
        "    x: I32\n"
        "    y: I32\n"
        "fn make(x: Int, y: Int) -> Vec:\n"
        "    Vec { x: x, y: y }\n"
        "fn main() -> I32:\n"
        "    var v = make(2, 3)\n"
        "    if v.y != 3:\n"
        "        return 0\n"
        "    v.x\n",
        "struct Vec:\n"
        "    x: I32\n"
        "enum MathError:\n"
        "    DimensionMismatch\n"
        "fn add(a: Vec, b: Vec) -> Vec!MathError:\n"
        "    if a.x > 100:\n"
        "        return Err(MathError.DimensionMismatch)\n"
        "    Vec { x: a.x + b.x }\n"
        "fn main() -> I32!MathError:\n"
        "    var w = add(Vec { x: 2 }, Vec { x: 3 })?\n"
        "    if w.x != 5:\n"
        "        return 0\n"
        "    w.x\n",
        "struct Vec:\n"
        "    x: I32\n"
        "enum MathError:\n"
        "    DimensionMismatch\n"
        "fn add(a: Vec, b: Vec) -> Vec!MathError:\n"
        "    if a.x > 100:\n"
        "        return Err(MathError.DimensionMismatch)\n"
        "    Vec { x: a.x + b.x }\n"
        "fn main() -> I32!MathError:\n"
        "    var w = add(Vec { x: 200 }, Vec { x: 3 })?\n"
        "    w.x\n",
    ]
    # Probe 3 propagates Err; execute_kir reports not-ok with error tag 0.
    var struct_return_expected: List[Int] = [2, 5]
    for probe_index in range(len(struct_return_probes)):
        var sr_tree = parse_source(
            SourceFile(SourceId(840 + probe_index), struct_return_probes[probe_index])
        )
        var sr_module = build_general_kir(sr_tree, String("main"))
        assert_true(sr_module.is_valid())
        assert_equal(len(sr_module.diagnostics.records), 0)
        var sr_run = execute_kir(sr_module)
        assert_true(sr_run.is_valid())
        if probe_index < len(struct_return_expected):
            assert_true(sr_run.success)
            assert_equal(sr_run.value, struct_return_expected[probe_index])
        else:
            assert_true(not sr_run.success)
            assert_equal(sr_run.error, 0)

    # Span transport at call boundaries: fixed-array arguments borrow as
    # call-scoped Span[T] views with no source creation syntax. The driver
    # mirrors the numeric_image workload shape end to end.
    var span_transport = String(
        "struct Image:\n"
        "    width: Int\n"
        "    height: Int\n"
        "    pixels: [F32; 4]\n"
        "enum MathError:\n"
        "    SizeMismatch\n"
        "    OutputSizeMismatch\n"
        "fn blend(left: Span[F32], right: Span[F32], mut output: Span[F32]) -> ()!MathError:\n"
        "    if left.len != right.len:\n"
        "        return Err(MathError.SizeMismatch)\n"
        "    if output.len != left.len:\n"
        "        return Err(MathError.OutputSizeMismatch)\n"
        "    for index in 0..left.len:\n"
        "        output[index] = (left[index] + right[index]) / 2.0F32\n"
        "    Ok(())\n"
        "fn main() -> I32!MathError:\n"
        "    var image = Image { width: 2, height: 2, pixels: [1.0F32, 3.0F32, 5.0F32, 7.0F32] }\n"
        "    var layer = Image { width: 2, height: 2, pixels: [1.0F32, 1.0F32, 1.0F32, 1.0F32] }\n"
        "    var blended = Image { width: 2, height: 2, pixels: [0.0F32, 0.0F32, 0.0F32, 0.0F32] }\n"
        "    blend(image.pixels, layer.pixels, blended.pixels)?\n"
        "    if blended.pixels[0] > 0.5F32:\n"
        "        Ok(7)\n"
        "    else:\n"
        "        Ok(0)\n"
    )
    var transport_tree = parse_source(SourceFile(SourceId(790), span_transport))
    var transport_module = build_general_kir(transport_tree, String("main"))
    assert_true(transport_module.is_valid())
    assert_equal(len(transport_module.diagnostics.records), 0)
    var transport_run = execute_kir(transport_module)
    assert_true(transport_run.is_valid())
    assert_true(transport_run.success)
    assert_equal(transport_run.value, 7)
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

    # Internal KIR Span views: compiler/test-internal construction only.
    # The view is non-owning (no drop), bounds-checks against the base, and
    # supports load/store/len through the same handles as arrays.
    var span_span = SourceSpan(SourceId(760), 0, 0)
    var span_module = KirModule(SourceId(760), String("main"))
    var span_block = KirBlock(0, span_span.copy())
    span_block.operations.append(
        KirOperation(
            String("alloc"),
            0,
            -1,
            -1,
            String("[I32; 3]"),
            String("3"),
            String(""),
            False,
            span_span.copy(),
        )
    )
    span_block.operations.append(
        KirOperation(
            String("span_view"),
            1,
            0,
            -1,
            String("Span[I32]"),
            String(""),
            String(""),
            False,
            span_span.copy(),
        )
    )
    var span_seven = KirOperation(
        String("const"),
        2,
        -1,
        -1,
        String("I32"),
        String("7"),
        String("7"),
        False,
        span_span.copy(),
    )
    span_block.operations.append(span_seven^)
    span_block.operations.append(
        KirOperation(
            String("store"),
            3,
            1,
            2,
            String("Unit"),
            String("2"),
            String(""),
            False,
            span_span.copy(),
        )
    )
    span_block.operations.append(
        KirOperation(
            String("load"),
            4,
            1,
            -1,
            String("I32"),
            String("2"),
            String(""),
            False,
            span_span.copy(),
        )
    )
    span_block.operations.append(
        KirOperation(
            String("drop"),
            5,
            0,
            -1,
            String("Unit"),
            String(""),
            String(""),
            False,
            span_span.copy(),
        )
    )
    span_block.terminator = String("return")
    span_block.return_value = 4
    var span_function = KirFunction(String("main"), 0, String("I32"), span_span.copy())
    span_function.blocks.append(span_block^)
    span_module.functions.append(span_function^)
    assert_true(span_module.is_valid())
    var span_result = execute_kir(span_module)
    assert_true(span_result.is_valid())
    assert_equal(span_result.value, 7)

    # A view is non-owning: dropping it is invalid KIR.
    var drop_view_module = KirModule(SourceId(761), String("main"))
    var drop_view_block = KirBlock(0, span_span.copy())
    drop_view_block.operations.append(
        KirOperation(
            String("alloc"),
            0,
            -1,
            -1,
            String("[I32; 1]"),
            String("1"),
            String(""),
            False,
            span_span.copy(),
        )
    )
    drop_view_block.operations.append(
        KirOperation(
            String("span_view"),
            1,
            0,
            -1,
            String("Span[I32]"),
            String(""),
            String(""),
            False,
            span_span.copy(),
        )
    )
    drop_view_block.operations.append(
        KirOperation(
            String("drop"),
            2,
            1,
            -1,
            String("Unit"),
            String(""),
            String(""),
            False,
            span_span.copy(),
        )
    )
    drop_view_block.terminator = String("return")
    drop_view_block.return_value = 0
    var drop_view_function = KirFunction(
        String("main"),
        0,
        String("I32"),
        span_span.copy(),
    )
    drop_view_function.blocks.append(drop_view_block^)
    drop_view_module.functions.append(drop_view_function^)
    assert_true(not drop_view_module.is_valid())

    print("general KIR tests passed")
