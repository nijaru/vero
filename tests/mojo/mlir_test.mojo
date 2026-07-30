from kero.mlir import (
    MlirRunResult,
    MlirToolchain,
    lower_scalar_module,
    make_mlir_plan,
    validate_mlir_result,
)
from kero.kir import (
    KirBlock,
    KirFunction,
    KirModule,
    build_loop_kir,
    build_accumulator_loop_kir,
    build_owned_collection_branch_kir,
    build_result_propagation_kir,
    build_cleanup_result_kir,
    execute_kir,
    execute_scalar_kir,
    kir_operation,
    kir_typed_operation,
)
from kero.parser import parse_source
from kero.source import SourceFile, SourceId, SourceSpan
from std.testing import assert_equal, assert_true


def main() raises:
    var source = SourceFile(
        SourceId(2700),
        String("fn main() -> I32:\n    1 + 2\n"),
    )
    var tools = MlirToolchain(
        String("mlir-opt"),
        String("mlir-translate"),
        String("clang"),
        String("aarch64-apple-darwin"),
        String("."),
    )
    var module = lower_scalar_module(parse_source(source), tools)
    assert_true(module.is_valid())
    assert_true(module.text.find("func.func @main") >= 0)
    assert_true(module.text.find("arith.addi") >= 0)
    assert_true(module.text.find("kero:2700:") >= 0)
    assert_equal(len(module.operations), 3)
    assert_true(module.kir.is_valid())
    assert_true(module.kir.canonical().find("schema=kero.kir.v0") >= 0)
    assert_true(module.kir.canonical().find("terminator=return") >= 0)
    var kir_result = execute_scalar_kir(module.kir)
    assert_true(kir_result.is_valid())
    assert_equal(kir_result.value, 3)

    var branch_source = SourceFile(
        SourceId(2720),
        String(
            "fn main() -> I32:\n"
            "    if 1 > 0:\n"
            "        return 42\n"
            "    else:\n"
            "        return 0\n"
        ),
    )
    var branch_module = lower_scalar_module(parse_source(branch_source), tools)
    assert_true(branch_module.is_valid())
    assert_true(branch_module.kir.is_valid())
    assert_equal(len(branch_module.kir.functions[0].blocks), 3)
    assert_true(branch_module.kir.canonical().find("terminator=branch") >= 0)
    var branch_result = execute_kir(branch_module.kir)
    assert_true(branch_result.is_valid())
    assert_equal(branch_result.value, 42)
    assert_true(branch_module.text.find("cf.cond_br") >= 0)
    assert_true(branch_module.text.find("arith.cmpi") >= 0)

    var false_branch_source = SourceFile(
        SourceId(2721),
        String(
            "fn main() -> I32:\n"
            "    if 0 > 1:\n"
            "        return 42\n"
            "    else:\n"
            "        return 38\n"
        ),
    )
    var false_branch_module = lower_scalar_module(
        parse_source(false_branch_source),
        tools,
    )
    var false_branch_result = execute_kir(false_branch_module.kir)
    assert_true(false_branch_module.is_valid())
    assert_true(false_branch_result.is_valid())
    assert_equal(false_branch_result.value, 38)

    var nested_branch_source = SourceFile(
        SourceId(2724),
        String(
            "fn main() -> I32:\n"
            "    if 1 > 0:\n"
            "        if 2 > 1:\n"
            "            return 42\n"
            "        else:\n"
            "            return 41\n"
            "    else:\n"
            "        return 38\n"
        ),
    )
    var nested_branch_module = lower_scalar_module(
        parse_source(nested_branch_source),
        tools,
    )
    assert_true(nested_branch_module.is_valid())
    assert_true(nested_branch_module.kir.is_valid())
    assert_equal(len(nested_branch_module.kir.functions[0].blocks), 5)
    assert_true(nested_branch_module.kir.canonical().find("block=4") >= 0)
    var nested_branch_result = execute_kir(nested_branch_module.kir)
    assert_true(nested_branch_result.is_valid())
    assert_equal(nested_branch_result.value, 42)
    assert_true(nested_branch_module.text.find("cf.cond_br") >= 0)

    var bad_nested_branch = SourceFile(
        SourceId(2725),
        String(
            "fn main() -> I32:\n"
            "    if 1 > 0:\n"
            "        if 0 > 1:\n"
            "            return 42\n"
            "        else:\n"
            "            return 41\n"
            "    else:\n"
            "        return 38\n"
        ),
    )
    var bad_nested_branch_module = lower_scalar_module(
        parse_source(bad_nested_branch),
        tools,
    )
    assert_true(bad_nested_branch_module.is_valid())
    var bad_nested_branch_result = execute_kir(bad_nested_branch_module.kir)
    assert_true(bad_nested_branch_result.is_valid())
    assert_equal(bad_nested_branch_result.value, 41)

    var bound_branch_source = SourceFile(
        SourceId(2722),
        String(
            "fn main() -> I32:\n"
            "    let threshold = 0\n"
            "    if threshold > 1:\n"
            "        return 42\n"
            "    else:\n"
            "        return 38\n"
        ),
    )
    var bound_branch_module = lower_scalar_module(
        parse_source(bound_branch_source),
        tools,
    )
    assert_true(bound_branch_module.is_valid())
    assert_true(bound_branch_module.kir.is_valid())
    assert_equal(len(bound_branch_module.kir.functions[0].blocks), 3)
    var bound_branch_result = execute_kir(bound_branch_module.kir)
    assert_true(bound_branch_result.is_valid())
    assert_equal(bound_branch_result.value, 38)
    assert_true(bound_branch_module.text.find("arith.constant 0") >= 0)
    assert_true(bound_branch_module.text.find("cf.cond_br") >= 0)

    var plan = make_mlir_plan(module, tools)
    assert_true(plan.is_valid())
    assert_true(not plan.invokes_mojo)
    assert_equal(len(plan.commands), 3)
    assert_true(plan.commands[0].find("convert-arith-to-llvm") >= 0)
    assert_true(plan.commands[0].find("convert-cf-to-llvm") >= 0)
    assert_true(plan.commands[1].find("mlir-to-llvmir") >= 0)
    assert_true(plan.commands[2].find("<llvm-ir>") >= 0)
    var success = MlirRunResult(0, String("cpu result"), String(""), True, False)
    assert_equal(len(validate_mlir_result(plan, success).records), 0)

    var mojo_tools = MlirToolchain(
        String("mojo-opt"),
        String("mlir-translate"),
        String("clang"),
        String("aarch64-apple-darwin"),
        String("."),
    )
    var rejected = make_mlir_plan(module, mojo_tools)
    assert_true(not rejected.is_valid())
    var invoked = MlirRunResult(0, String(""), String(""), True, True)
    assert_true(len(validate_mlir_result(plan, invoked).records) >= 1)

    var division = SourceFile(
        SourceId(2701),
        String("fn main() -> I32:\n    1 / 2\n"),
    )
    var division_module = lower_scalar_module(parse_source(division), tools)
    assert_true(division_module.is_valid())
    assert_true(division_module.text.find("arith.divsi") >= 0)

    var zero_division = SourceFile(
        SourceId(2713),
        String("fn main() -> I32:\n    1 / 0\n"),
    )
    var bad_zero_division = lower_scalar_module(parse_source(zero_division), tools)
    assert_true(not bad_zero_division.is_valid())
    assert_true(not bad_zero_division.kir.is_valid())
    assert_equal(bad_zero_division.diagnostics.records[0].code, String("M9011"))

    var zero_remainder = SourceFile(
        SourceId(2714),
        String("fn main() -> I32:\n    20 % 0\n"),
    )
    var bad_zero_remainder = lower_scalar_module(parse_source(zero_remainder), tools)
    assert_true(not bad_zero_remainder.is_valid())
    assert_equal(bad_zero_remainder.diagnostics.records[0].code, String("M9011"))

    var computed_zero_division = SourceFile(
        SourceId(2715),
        String("fn main() -> I32:\n    10 / (2 - 2)\n"),
    )
    var bad_computed_zero = lower_scalar_module(
        parse_source(computed_zero_division),
        tools,
    )
    assert_true(not bad_computed_zero.is_valid())
    assert_equal(bad_computed_zero.diagnostics.records[0].code, String("M9011"))

    var remainder = SourceFile(
        SourceId(2706),
        String("fn main() -> I32:\n    20 % 6\n"),
    )
    var remainder_module = lower_scalar_module(parse_source(remainder), tools)
    assert_true(remainder_module.is_valid())
    assert_true(remainder_module.text.find("arith.remsi") >= 0)

    var binding = SourceFile(
        SourceId(2705),
        String(
            "fn main() -> I32:\n"
            "    let base = 40\n"
            "    var increment = 2\n"
            "    base + increment\n",
        ),
    )
    var binding_module = lower_scalar_module(parse_source(binding), tools)
    assert_true(binding_module.is_valid())
    assert_true(binding_module.text.find("arith.addi") >= 0)
    assert_true(binding_module.text.find("kero:2705:") >= 0)

    var computed_binding = SourceFile(
        SourceId(2723),
        String(
            "fn main() -> I32:\n"
            "    let base = 40\n"
            "    let increment = 1 + 1\n"
            "    let total = base + increment\n"
            "    total\n",
        ),
    )
    var computed_binding_module = lower_scalar_module(
        parse_source(computed_binding),
        tools,
    )
    assert_true(computed_binding_module.is_valid())
    assert_true(computed_binding_module.kir.is_valid())
    assert_equal(len(computed_binding_module.kir.functions[0].blocks[0].operations), 5)
    var computed_binding_result = execute_kir(computed_binding_module.kir)
    assert_true(computed_binding_result.is_valid())
    assert_equal(computed_binding_result.value, 42)
    assert_true(computed_binding_module.text.find("arith.addi") >= 0)

    var mutation = SourceFile(
        SourceId(2716),
        String(
            "fn main() -> I32:\n"
            "    var total = 40\n"
            "    total = 42\n"
            "    total\n",
        ),
    )
    var mutation_module = lower_scalar_module(parse_source(mutation), tools)
    assert_true(mutation_module.is_valid())
    assert_true(mutation_module.text.find("arith.constant 42") >= 0)

    var explicit_return = SourceFile(
        SourceId(2718),
        String("fn main() -> I32:\n    return 42\n"),
    )
    var explicit_return_module = lower_scalar_module(
        parse_source(explicit_return),
        tools,
    )
    assert_true(explicit_return_module.is_valid())
    assert_true(explicit_return_module.text.find("arith.constant 42") >= 0)

    var empty_return = SourceFile(
        SourceId(2719),
        String("fn main() -> I32:\n    return\n"),
    )
    var bad_empty_return = lower_scalar_module(parse_source(empty_return), tools)
    assert_true(not bad_empty_return.is_valid())
    assert_equal(bad_empty_return.diagnostics.records[0].code, String("M9003"))

    var let_mutation = SourceFile(
        SourceId(2717),
        String(
            "fn main() -> I32:\n"
            "    let total = 40\n"
            "    total = 42\n"
            "    total\n",
        ),
    )
    var bad_let_mutation = lower_scalar_module(parse_source(let_mutation), tools)
    assert_true(not bad_let_mutation.is_valid())
    assert_equal(bad_let_mutation.diagnostics.records[0].code, String("M9003"))

    var typed_binding = SourceFile(
        SourceId(2708),
        String("fn main() -> I32:\n    let value: I32 = 40\n    value + 2\n"),
    )
    var bad_typed_binding = lower_scalar_module(parse_source(typed_binding), tools)
    assert_true(not bad_typed_binding.is_valid())
    assert_equal(bad_typed_binding.diagnostics.records[0].code, String("M9003"))

    var missing_binding = SourceFile(
        SourceId(2709),
        String("fn main() -> I32:\n    missing + 2\n"),
    )
    var bad_missing_binding = lower_scalar_module(parse_source(missing_binding), tools)
    assert_true(not bad_missing_binding.is_valid())
    assert_equal(bad_missing_binding.diagnostics.records[0].code, String("M9003"))

    var late_binding = SourceFile(
        SourceId(2710),
        String("fn main() -> I32:\n    40 + 2\n    let value = 1\n"),
    )
    var bad_late_binding = lower_scalar_module(parse_source(late_binding), tools)
    assert_true(not bad_late_binding.is_valid())
    assert_equal(bad_late_binding.diagnostics.records[0].code, String("M9003"))

    var subtraction = SourceFile(
        SourceId(2702),
        String("fn main() -> I32:\n    40 - 2\n"),
    )
    var subtraction_module = lower_scalar_module(parse_source(subtraction), tools)
    assert_true(subtraction_module.is_valid())
    assert_true(subtraction_module.text.find("arith.subi") >= 0)
    assert_true(subtraction_module.text.find("kero:2702:") >= 0)

    var multiplication = SourceFile(
        SourceId(2703),
        String("fn main() -> I32:\n    6 * 7\n"),
    )
    var multiplication_module = lower_scalar_module(parse_source(multiplication), tools)
    assert_true(multiplication_module.is_valid())
    assert_true(multiplication_module.text.find("arith.muli") >= 0)

    var mixed = SourceFile(
        SourceId(2704),
        String("fn main() -> I32:\n    1 + 2 * 3\n"),
    )
    var mixed_module = lower_scalar_module(parse_source(mixed), tools)
    assert_true(mixed_module.is_valid())
    assert_true(mixed_module.text.find("arith.muli") < mixed_module.text.find("arith.addi"))
    assert_equal(len(mixed_module.operations), 5)

    var parenthesized = SourceFile(
        SourceId(2706),
        String("fn main() -> I32:\n    (1 + 2) * 3\n"),
    )
    var parenthesized_module = lower_scalar_module(parse_source(parenthesized), tools)
    assert_true(parenthesized_module.is_valid())
    assert_true(parenthesized_module.text.find("arith.addi") < parenthesized_module.text.find("arith.muli"))

    var unary = SourceFile(
        SourceId(2707),
        String("fn main() -> I32:\n    -1\n"),
    )
    var unary_module = lower_scalar_module(parse_source(unary), tools)
    assert_true(unary_module.is_valid())
    assert_true(unary_module.text.find("arith.constant -1") >= 0)

    var unary_binding = SourceFile(
        SourceId(2711),
        String("fn main() -> I32:\n    let value = 40\n    -value + 42\n"),
    )
    var unary_binding_module = lower_scalar_module(parse_source(unary_binding), tools)
    assert_true(unary_binding_module.is_valid())
    assert_true(unary_binding_module.text.find("arith.constant -40") >= 0)
    assert_true(unary_binding_module.text.find("arith.addi") >= 0)

    var unary_plus = SourceFile(
        SourceId(2712),
        String("fn main() -> I32:\n    +1\n"),
    )
    var bad_unary_plus = lower_scalar_module(parse_source(unary_plus), tools)
    assert_true(not bad_unary_plus.is_valid())
    assert_equal(bad_unary_plus.diagnostics.records[0].code, String("M9003"))

    var call_source = SourceFile(
        SourceId(2724),
        String(
            "fn increment(value: I32) -> I32:\n"
            "    value + 1\n"
            "\n"
            "fn main() -> I32:\n"
            "    increment(41)\n",
        ),
    )
    var call_module = lower_scalar_module(parse_source(call_source), tools)
    assert_true(call_module.is_valid())
    assert_true(call_module.kir.is_valid())
    assert_equal(len(call_module.kir.functions), 2)
    assert_true(call_module.kir.canonical().find("op=call") >= 0)
    var call_result = execute_kir(call_module.kir)
    assert_true(call_result.is_valid())
    assert_equal(call_result.value, 42)
    assert_true(call_module.text.find("func.call @increment") >= 0)
    assert_true(call_module.text.find("func.func @increment(%arg0: i32)") >= 0)

    var bad_signature_source = SourceFile(
        SourceId(2725),
        String(
            "fn increment(value: Bool) -> I32:\n"
            "    1\n"
            "\n"
            "fn main() -> I32:\n"
            "    increment(41)\n",
        ),
    )
    var bad_signature_module = lower_scalar_module(
        parse_source(bad_signature_source),
        tools,
    )
    assert_true(not bad_signature_module.is_valid())
    assert_equal(bad_signature_module.diagnostics.records[0].code, String("M9021"))

    var loop_source = SourceFile(
        SourceId(2727),
        String(
            "fn main() -> I32:\n"
            "    var total = 0\n"
            "    while total < 42:\n"
            "        total = total + 1\n"
            "    total\n",
        ),
    )
    var loop_module = lower_scalar_module(parse_source(loop_source), tools)
    assert_true(loop_module.is_valid())
    assert_true(loop_module.kir.is_valid())
    assert_equal(len(loop_module.kir.functions[0].blocks), 4)
    assert_true(loop_module.kir.canonical().find("op=cmp_lt") >= 0)
    assert_true(loop_module.kir.canonical().find("argument=0") >= 0)
    var loop_result = execute_kir(loop_module.kir)
    assert_true(loop_result.is_valid())
    assert_equal(loop_result.value, 42)
    assert_true(loop_module.text.find("arith.cmpi slt") >= 0)
    assert_true(loop_module.text.find("cf.br ^bb1(%k0 : i32)") >= 0)
    assert_true(loop_module.text.find("^bb1 (%bb1_arg0: i32):") >= 0)

    var accumulator_source = SourceFile(
        SourceId(2735),
        String(
            "fn main() -> I32:\n"
            "    var index = 0\n"
            "    var total = 0\n"
            "    while index < 42:\n"
            "        index = index + 1\n"
            "        total = total + 1\n"
            "    total\n",
        ),
    )
    var accumulator_module = lower_scalar_module(
        parse_source(accumulator_source),
        tools,
    )
    assert_true(accumulator_module.is_valid())
    assert_true(accumulator_module.kir.is_valid())
    assert_true(accumulator_module.kir.canonical().find("arguments=0,1") >= 0)
    var accumulator_result = execute_kir(accumulator_module.kir)
    assert_true(accumulator_result.is_valid())
    assert_equal(accumulator_result.value, 42)
    assert_true(accumulator_module.text.find("%bb1_arg1: i32") >= 0)
    assert_true(accumulator_module.text.find("cf.br ^bb1(%v8, %v9 : i32, i32)") >= 0)

    var accumulator_span = SourceSpan(SourceId(2736), 0, 0)
    var direct_accumulator = build_accumulator_loop_kir(
        SourceId(2736),
        String("main"),
        0,
        10,
        4,
        1,
        3,
        accumulator_span.copy(),
        accumulator_span.copy(),
        accumulator_span.copy(),
    )
    assert_true(direct_accumulator.is_valid())
    var malformed_accumulator = build_accumulator_loop_kir(
        SourceId(2737),
        String("main"),
        0,
        10,
        4,
        1,
        3,
        accumulator_span.copy(),
        accumulator_span.copy(),
        accumulator_span.copy(),
    )
    _ = malformed_accumulator.functions[0].blocks[0].target_values.pop()
    assert_true(not malformed_accumulator.is_valid())
    var direct_accumulator_result = execute_kir(direct_accumulator)
    assert_true(direct_accumulator_result.is_valid())
    assert_equal(direct_accumulator_result.value, 22)

    var collection_source = SourceFile(
        SourceId(2738),
        String(
            "fn main() -> I32:\n"
            "    var values = [40, 2]\n"
            "    values[0] + values[1]\n",
        ),
    )
    var collection_module = lower_scalar_module(
        parse_source(collection_source),
        tools,
    )
    assert_true(collection_module.is_valid())
    assert_true(collection_module.kir.is_valid())
    assert_equal(len(collection_module.kir.functions[0].blocks[0].operations), 9)
    assert_true(collection_module.kir.canonical().find("op=alloc") >= 0)
    assert_true(collection_module.kir.canonical().find("op=store") >= 0)
    assert_true(collection_module.kir.canonical().find("op=load") >= 0)
    assert_true(collection_module.kir.canonical().find("op=drop") >= 0)
    var collection_result = execute_kir(collection_module.kir)
    assert_true(collection_result.is_valid())
    assert_equal(collection_result.value, 42)
    assert_true(collection_module.text.find("memref.alloc") >= 0)
    assert_true(collection_module.text.find("affine.store") >= 0)
    assert_true(collection_module.text.find("affine.load") >= 0)
    assert_true(collection_module.text.find("memref.dealloc") >= 0)

    var mutation_collection_source = SourceFile(
        SourceId(2741),
        String(
            "fn main() -> I32:\n"
            "    var values = [40, 1]\n"
            "    values[1] = 2\n"
            "    values[0] + values[1]\n",
        ),
    )
    var mutation_collection_module = lower_scalar_module(
        parse_source(mutation_collection_source),
        tools,
    )
    assert_true(mutation_collection_module.is_valid())
    assert_true(mutation_collection_module.kir.is_valid())
    assert_equal(
        len(mutation_collection_module.kir.functions[0].blocks[0].operations),
        11,
    )
    var mutation_collection_result = execute_kir(mutation_collection_module.kir)
    assert_true(mutation_collection_result.is_valid())
    assert_equal(mutation_collection_result.value, 42)
    assert_true(mutation_collection_module.text.find("affine.store") >= 0)

    var branch_collection_source = SourceFile(
        SourceId(2750),
        String(
            "fn main() -> I32:\n"
            "    var values = [20, 22]\n"
            "    if 1 > 0:\n"
            "        values[0] = 20\n"
            "        return values[0] + values[1]\n"
            "    else:\n"
            "        values[0] = 18\n"
            "        return values[0] + values[1]\n"
        ),
    )
    var branch_collection_module = lower_scalar_module(
        parse_source(branch_collection_source),
        tools,
    )
    assert_true(branch_collection_module.is_valid())
    assert_true(branch_collection_module.kir.is_valid())
    assert_equal(len(branch_collection_module.kir.functions[0].blocks), 3)
    var branch_collection_result = execute_kir(branch_collection_module.kir)
    assert_true(branch_collection_result.is_valid())
    assert_equal(branch_collection_result.value, 42)
    assert_true(branch_collection_module.text.find("affine.load") >= 0)
    assert_true(branch_collection_module.text.find("memref.dealloc") >= 0)

    var false_branch_collection_source = SourceFile(
        SourceId(2751),
        String(
            "fn main() -> I32:\n"
            "    var values = [20, 22]\n"
            "    if 0 > 1:\n"
            "        values[0] = 20\n"
            "        return values[0] + values[1]\n"
            "    else:\n"
            "        values[0] = 18\n"
            "        return values[0] + values[1]\n"
        ),
    )
    var false_branch_collection_module = lower_scalar_module(
        parse_source(false_branch_collection_source),
        tools,
    )
    assert_true(false_branch_collection_module.is_valid())
    var false_branch_collection_result = execute_kir(
        false_branch_collection_module.kir,
    )
    assert_true(false_branch_collection_result.is_valid())
    assert_equal(false_branch_collection_result.value, 40)

    var branch_collection_span = SourceSpan(SourceId(2752), 0, 0)
    var branch_collection_kir = build_owned_collection_branch_kir(
        SourceId(2752),
        String("main"),
        [20, 22],
        1,
        0,
        0,
        20,
        0,
        18,
        0,
        1,
        0,
        1,
        branch_collection_span.copy(),
        branch_collection_span.copy(),
        branch_collection_span.copy(),
        branch_collection_span.copy(),
    )
    assert_true(branch_collection_kir.is_valid())
    var missing_branch_drop = build_owned_collection_branch_kir(
        SourceId(2753),
        String("main"),
        [20, 22],
        1,
        0,
        0,
        20,
        0,
        18,
        0,
        1,
        0,
        1,
        branch_collection_span.copy(),
        branch_collection_span.copy(),
        branch_collection_span.copy(),
        branch_collection_span.copy(),
    )
    missing_branch_drop.functions[0].blocks[2].operations[4].opcode = String("cleanup")
    missing_branch_drop.functions[0].blocks[2].operations[4].literal = String("missing-drop")
    assert_true(not missing_branch_drop.is_valid())

    var result_source = SourceFile(
        SourceId(2739),
        String(
            "fn main() -> I32!I32:\n"
            "    let value = Ok(40)?\n"
            "    Ok(value)\n",
        ),
    )
    var result_module = lower_scalar_module(parse_source(result_source), tools)
    assert_true(result_module.is_valid())
    assert_true(result_module.kir.is_valid())
    assert_true(result_module.kir.canonical().find("result_ok") >= 0)
    assert_true(result_module.kir.canonical().find("result_tag") >= 0)
    var result_execution = execute_kir(result_module.kir)
    assert_true(result_execution.is_valid())
    assert_true(result_execution.success)
    assert_equal(result_execution.value, 40)
    assert_true(result_module.text.find("-> (i32, i1)") >= 0)
    assert_true(result_module.text.find("cf.cond_br") >= 0)
    assert_true(result_module.text.find("return %k0, %r4_tag") >= 0)

    var error_source = SourceFile(
        SourceId(2740),
        String(
            "fn main() -> I32!I32:\n"
            "    let value = Err(7)?\n"
            "    Ok(value)\n",
        ),
    )
    var error_module = lower_scalar_module(parse_source(error_source), tools)
    assert_true(error_module.is_valid())
    var error_execution = execute_kir(error_module.kir)
    assert_true(error_execution.is_valid())
    assert_true(not error_execution.success)
    assert_equal(error_execution.error, 7)

    var cleanup_source = SourceFile(
        SourceId(2744),
        String(
            "fn main() -> I32!I32:\n"
            "    var values = [1, 2]\n"
            "    let value = Ok(40)?\n"
            "    Ok(value)\n",
        ),
    )
    var cleanup_module = lower_scalar_module(parse_source(cleanup_source), tools)
    assert_true(cleanup_module.is_valid())
    assert_true(cleanup_module.kir.is_valid())
    assert_equal(len(cleanup_module.kir.functions[0].blocks), 3)
    assert_true(cleanup_module.kir.canonical().find("op=drop") >= 0)
    var cleanup_execution = execute_kir(cleanup_module.kir)
    assert_true(cleanup_execution.is_valid())
    assert_true(cleanup_execution.success)
    assert_equal(cleanup_execution.value, 40)
    assert_true(cleanup_module.text.find("memref.dealloc") >= 0)
    assert_true(cleanup_module.text.find("-> (i32, i1)") >= 0)

    var cleanup_error_source = SourceFile(
        SourceId(2745),
        String(
            "fn main() -> I32!I32:\n"
            "    var values = [1, 2]\n"
            "    let value = Err(7)?\n"
            "    Ok(value)\n",
        ),
    )
    var cleanup_error_module = lower_scalar_module(
        parse_source(cleanup_error_source),
        tools,
    )
    assert_true(cleanup_error_module.is_valid())
    var cleanup_error_execution = execute_kir(cleanup_error_module.kir)
    assert_true(cleanup_error_execution.is_valid())
    assert_true(not cleanup_error_execution.success)
    assert_equal(cleanup_error_execution.error, 7)

    var cleanup_action_source = SourceFile(
        SourceId(2747),
        String(
            "fn main() -> I32!I32:\n"
            "    var values = [1, 2]\n"
            "    defer values.drop()\n"
            "    errdefer rollback()\n"
            "    let value = Ok(40)?\n"
            "    Ok(value)\n",
        ),
    )
    var cleanup_action_module = lower_scalar_module(
        parse_source(cleanup_action_source),
        tools,
    )
    assert_true(cleanup_action_module.is_valid())
    assert_true(cleanup_action_module.kir.is_valid())
    assert_true(cleanup_action_module.kir.canonical().find("op=cleanup") >= 0)
    var cleanup_action_execution = execute_kir(cleanup_action_module.kir)
    assert_true(cleanup_action_execution.is_valid())
    assert_true(cleanup_action_execution.success)
    assert_equal(cleanup_action_execution.value, 40)
    assert_equal(len(cleanup_action_execution.cleanup_events), 1)
    assert_equal(cleanup_action_execution.cleanup_events[0], String("drop"))
    assert_true(cleanup_action_module.text.find("func.call @kero_cleanup_") >= 0)

    var cleanup_action_error_source = SourceFile(
        SourceId(2748),
        String(
            "fn main() -> I32!I32:\n"
            "    var values = [1, 2]\n"
            "    defer values.drop()\n"
            "    errdefer rollback()\n"
            "    let value = Err(7)?\n"
            "    Ok(value)\n",
        ),
    )
    var cleanup_action_error_module = lower_scalar_module(
        parse_source(cleanup_action_error_source),
        tools,
    )
    assert_true(cleanup_action_error_module.is_valid())
    var cleanup_action_error_execution = execute_kir(
        cleanup_action_error_module.kir,
    )
    assert_true(cleanup_action_error_execution.is_valid())
    assert_true(not cleanup_action_error_execution.success)
    assert_equal(cleanup_action_error_execution.error, 7)
    assert_equal(len(cleanup_action_error_execution.cleanup_events), 2)
    assert_equal(
        cleanup_action_error_execution.cleanup_events[0],
        String("rollback()"),
    )
    assert_equal(
        cleanup_action_error_execution.cleanup_events[1],
        String("drop"),
    )

    var duplicate_cleanup = build_cleanup_result_kir(
        SourceId(2746),
        String("main"),
        [1, 2],
        40,
        True,
        SourceSpan(SourceId(2746), 0, 0),
        SourceSpan(SourceId(2746), 0, 0),
        SourceSpan(SourceId(2746), 0, 0),
    )
    duplicate_cleanup.functions[0].blocks[2].operations.append(
        kir_typed_operation(
            String("drop"),
            12,
            0,
            -1,
            String("Unit"),
            String(""),
            SourceSpan(SourceId(2746), 0, 0),
        )
    )
    assert_true(not duplicate_cleanup.is_valid())

    var result_call_source = SourceFile(
        SourceId(2742),
        String(
            "fn main() -> I32!I32:\n"
            "    let value = make_result(40)?\n"
            "    Ok(value)\n"
            "\n"
            "fn make_result(value: I32) -> I32!I32:\n"
            "    Ok(value)\n",
        ),
    )
    var result_call_module = lower_scalar_module(
        parse_source(result_call_source),
        tools,
    )
    assert_true(result_call_module.is_valid())
    assert_equal(len(result_call_module.kir.functions), 2)
    assert_true(result_call_module.kir.canonical().find("op=call") >= 0)
    var result_call_execution = execute_kir(result_call_module.kir)
    assert_true(result_call_execution.is_valid())
    assert_true(result_call_execution.success)
    assert_equal(result_call_execution.value, 40)
    assert_true(result_call_module.text.find("func.call @make_result") >= 0)

    var result_call_error_source = SourceFile(
        SourceId(2743),
        String(
            "fn main() -> I32!I32:\n"
            "    let value = make_result(7)?\n"
            "    Ok(value)\n"
            "\n"
            "fn make_result(value: I32) -> I32!I32:\n"
            "    Err(value)\n",
        ),
    )
    var result_call_error_module = lower_scalar_module(
        parse_source(result_call_error_source),
        tools,
    )
    assert_true(result_call_error_module.is_valid())
    var result_call_error_execution = execute_kir(result_call_error_module.kir)
    assert_true(result_call_error_execution.is_valid())
    assert_true(not result_call_error_execution.success)
    assert_equal(result_call_error_execution.error, 7)

    var negative_span = SourceSpan(SourceId(2731), 0, 0)
    var negative_loop = build_loop_kir(
        SourceId(2731),
        String("main"),
        -1,
        2,
        1,
        negative_span.copy(),
        negative_span.copy(),
        negative_span.copy(),
    )
    assert_true(negative_loop.is_valid())
    var negative_loop_result = execute_kir(negative_loop)
    assert_true(negative_loop_result.is_valid())
    assert_equal(negative_loop_result.value, 2)

    var bad_loop_body = SourceFile(
        SourceId(2732),
        String(
            "fn main() -> I32:\n"
            "    var total = 0\n"
            "    while total < 2:\n"
            "        break\n"
            "    total\n",
        ),
    )
    var bad_loop_body_module = lower_scalar_module(
        parse_source(bad_loop_body),
        tools,
    )
    assert_true(not bad_loop_body_module.is_valid())
    assert_equal(bad_loop_body_module.diagnostics.records[0].code, String("M9032"))

    var huge_loop_source = SourceFile(
        SourceId(2733),
        String(
            "fn main() -> I32:\n"
            "    var total = 0\n"
            "    while total < 18446744073709551616:\n"
            "        total = total + 1\n"
            "    total\n",
        ),
    )
    var huge_loop_module = lower_scalar_module(
        parse_source(huge_loop_source),
        tools,
    )
    assert_true(not huge_loop_module.is_valid())
    assert_equal(huge_loop_module.diagnostics.records[0].code, String("M9033"))

    var huge_literal_source = SourceFile(
        SourceId(2734),
        String("fn main() -> I32:\n    2147483648\n"),
    )
    var huge_literal_module = lower_scalar_module(
        parse_source(huge_literal_source),
        tools,
    )
    assert_true(not huge_literal_module.is_valid())
    assert_equal(
        huge_literal_module.diagnostics.records[0].code,
        String("M9012"),
    )

    var malformed_source = SourceId(2726)
    var malformed_span = SourceSpan(malformed_source.copy(), 0, 0)
    var malformed_kir = KirModule(malformed_source.copy(), String("main"))
    var malformed_block = KirBlock(0, malformed_span.copy())
    malformed_block.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String("1"),
            String("1"),
            False,
            malformed_span.copy(),
        )
    )
    malformed_block.terminator = String("return")
    malformed_block.return_value = 0
    var malformed_function = KirFunction(
        String("main"),
        1,
        String("I32"),
        malformed_span.copy(),
    )
    malformed_function.blocks.append(malformed_block^)
    malformed_kir.functions.append(malformed_function^)
    assert_true(not malformed_kir.is_valid())
    var malformed_result = execute_kir(malformed_kir)
    assert_true(not malformed_result.is_valid())

    var literal_source = SourceId(2728)
    var literal_span = SourceSpan(literal_source.copy(), 0, 0)
    var literal_kir = KirModule(literal_source.copy(), String("main"))
    var literal_block = KirBlock(0, literal_span.copy())
    literal_block.operations.append(
        kir_operation(
            String("const"),
            0,
            -1,
            -1,
            String("abc"),
            String("abc"),
            False,
            literal_span.copy(),
        )
    )
    literal_block.terminator = String("return")
    literal_block.return_value = 0
    var literal_function = KirFunction(
        String("main"),
        0,
        String("I32"),
        literal_span.copy(),
    )
    literal_function.blocks.append(literal_block^)
    literal_kir.functions.append(literal_function^)
    assert_true(not literal_kir.is_valid())

    var dominance_source = SourceId(2729)
    var dominance_span = SourceSpan(dominance_source.copy(), 0, 0)
    var dominance_kir = KirModule(dominance_source.copy(), String("main"))
    var dominance_entry = KirBlock(0, dominance_span.copy())
    dominance_entry.operations.append(
        kir_operation(String("const"), 0, -1, -1, String("1"), String("1"), False, dominance_span.copy())
    )
    dominance_entry.operations.append(
        kir_operation(String("const"), 1, -1, -1, String("0"), String("0"), True, dominance_span.copy())
    )
    dominance_entry.operations.append(
        kir_typed_operation(String("cmp_gt"), 2, 0, 1, String("Bool"), String(""), dominance_span.copy())
    )
    dominance_entry.terminator = String("branch")
    dominance_entry.condition = 2
    dominance_entry.true_block = 1
    dominance_entry.false_block = 2
    var dominance_true = KirBlock(1, dominance_span.copy())
    dominance_true.operations.append(
        kir_operation(String("const"), 3, -1, -1, String("7"), String("7"), False, dominance_span.copy())
    )
    dominance_true.terminator = String("return")
    dominance_true.return_value = 3
    var dominance_false = KirBlock(2, dominance_span.copy())
    dominance_false.operations.append(
        kir_operation(String("add"), 4, 3, 0, String(""), String(""), False, dominance_span.copy())
    )
    dominance_false.terminator = String("return")
    dominance_false.return_value = 4
    var dominance_function = KirFunction(
        String("main"),
        0,
        String("I32"),
        dominance_span.copy(),
    )
    dominance_function.blocks.append(dominance_entry^)
    dominance_function.blocks.append(dominance_true^)
    dominance_function.blocks.append(dominance_false^)
    dominance_kir.functions.append(dominance_function^)
    assert_true(not dominance_kir.is_valid())

    var budget_kir = build_loop_kir(
        SourceId(2730),
        String("main"),
        0,
        49999,
        1,
        literal_span.copy(),
        literal_span.copy(),
        literal_span.copy(),
    )
    assert_true(not budget_kir.is_valid())
    assert_equal(budget_kir.diagnostics.records[0].code, String("KIR1012"))
    print("mlir tests passed")
