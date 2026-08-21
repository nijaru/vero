from kero.resolver import ModuleSource
from kero.runtime import RuntimeValue, execute_runtime, runtime_string
from kero.source import SourceId
from std.testing import assert_equal, assert_true


def main() raises:
    var sources: List[ModuleSource] = []
    sources.append(
        ModuleSource(
            String("compiler/test.kero"),
            SourceId(9001),
            String(
                "fn add(x: Str) -> Str:\n"
                "    var result = \"a\"\n"
                "    for item in x.codepoint_slices():\n"
                "        if item == \"b\":\n"
                "            continue\n"
                "        result += String(item)\n"
                "    result\n"
                "\n"
                "fn let_binding() -> Int:\n"
                "    let base = 40\n"
                "    let increment = 2\n"
                "    base + increment\n"
                "\n"
                "fn var_rebinding() -> Int:\n"
                "    var total = 40\n"
                "    total = 42\n"
                "    total\n"
                "\n"
                "fn explicit_return() -> Int:\n"
                "    return 42\n"
                "\n"
                "fn division() -> Int:\n"
                "    20 / 5 % 3\n"
                "\n"
                "fn zero_division() -> Int:\n"
                "    1 / 0\n"
                "\n"
                "fn balanced(text: Str) -> Bool:\n"
                "    var depth = 0\n"
                "    for item in text.codepoint_slices():\n"
                "        if item == \"(\":\n"
                "            depth += 1\n"
                "        elif item == \")\":\n"
                "            if depth == 0:\n"
                "                return false\n"
                "            depth -= 1\n"
                "    depth == 0\n"
                "\n"
                "\n"
                "fn choose(item: Str) -> Int:\n"
                "    if item == \"(\":\n"
                "        return 1\n"
                "    elif item == \")\":\n"
                "        return 2\n"
                "    return 3\n"
                "\n"
                "fn list_ops(seed: Str) -> Str:\n"
                "    var values = List.from([\"a\", \"b\"])\n"
                "    values.append(seed)\n"
                "    values.pop()\n"
                "    var selected = values[1]\n"
                "    selected\n"
                "\n"
                "fn list_total() -> Int:\n"
                "    var values = [\"1\", \"2\"]\n"
                "    var total = 0\n"
                "    for item in values:\n"
                "        if item == \"2\":\n"
                "            total += 1\n"
                "    total\n"
                "\n"
                "fn range_total() -> Int:\n"
                "    var total = 0\n"
                "    for item in range(3):\n"
                "        total += 1\n"
                "    total\n"
                "\n"
                "fn while_total() -> Int:\n"
                "    var remaining = 3\n"
                "    var total = 0\n"
                "    while remaining > 0:\n"
                "        total += 1\n"
                "        remaining -= 1\n"
                "    total\n"
                "\n"
                "fn discard_pop() -> Int:\n"
                "    var values = List.from([\"a\", \"b\"])\n"
                "    _ = values.pop()\n"
                "    len(values)\n"
                "\n"
                "fn int_list() -> Int:\n"
                "    var values = [40, 2]\n"
                "    values[0] + values[1]\n"
                "\n"
                "fn int_list_mutation() -> Int:\n"
                "    var values = [40, 1]\n"
                "    values[1] = 2\n"
                "    values[0] + values[1]\n"
                "\n"
                "fn growable_total() -> Int:\n"
                "    var values = List.new()\n"
                "    values.append(40)\n"
                "    values.append(2)\n"
                "    var fixed = [40, 2]\n"
                "    len(values) + len(fixed)\n"
                "\n"
                "fn result_success() -> Int!Int:\n"
                "    let value = Ok(40)?\n"
                "    Ok(value)\n"
                "\n"
                "fn result_error() -> Int!Int:\n"
                "    let value = Err(7)?\n"
                "    Ok(value)\n"
                "\n"
                "fn result_call_success() -> Int!Int:\n"
                "    let value = make_result(40)?\n"
                "    Ok(value)\n"
                "\n"
                "fn result_call_error() -> Int!Int:\n"
                "    let value = make_error(7)?\n"
                "    Ok(value)\n"
                "\n"
                "fn make_result(value: Int) -> Int!Int:\n"
                "    Ok(value)\n"
                "\n"
                "fn make_error(value: Int) -> Int!Int:\n"
                "    Err(value)\n"
            ),
        )
    )
    var args: List[RuntimeValue] = [runtime_string(String("abc"))]
    var report = execute_runtime(sources, String("add"), args)
    assert_true(report.is_valid())
    assert_equal(report.value.text, String("aac"))
    var let_binding = execute_runtime(sources, String("let_binding"), [])
    assert_true(let_binding.is_valid())
    assert_equal(let_binding.value.int_value, 42)
    var var_rebinding = execute_runtime(sources, String("var_rebinding"), [])
    assert_true(var_rebinding.is_valid())
    assert_equal(var_rebinding.value.int_value, 42)
    var explicit_return = execute_runtime(sources, String("explicit_return"), [])
    assert_true(explicit_return.is_valid())
    assert_equal(explicit_return.value.int_value, 42)
    var division = execute_runtime(sources, String("division"), [])
    assert_true(division.is_valid())
    assert_equal(division.value.int_value, 1)
    var zero_division = execute_runtime(sources, String("zero_division"), [])
    assert_true(not zero_division.is_valid())
    assert_true(
        zero_division.diagnostics.records[0].message.find(
            "division by zero"
        ) >= 0
    )
    var balanced_args: List[RuntimeValue] = [runtime_string(String("fn main():\n    40 + 2\n"))]
    var balanced = execute_runtime(sources, String("balanced"), balanced_args)
    assert_true(balanced.is_valid())
    assert_true(balanced.value.bool_value)
    var choose_args: List[RuntimeValue] = [runtime_string(String(")"))]
    var choose = execute_runtime(sources, String("choose"), choose_args)
    assert_true(choose.is_valid())
    assert_equal(choose.value.int_value, 2)
    var list_args: List[RuntimeValue] = [runtime_string(String("c"))]
    var list_ops = execute_runtime(sources, String("list_ops"), list_args)
    assert_true(list_ops.is_valid())
    assert_equal(list_ops.value.text, String("b"))
    var list_total = execute_runtime(sources, String("list_total"), [])
    assert_true(list_total.is_valid())
    assert_equal(list_total.value.int_value, 1)
    var range_total = execute_runtime(sources, String("range_total"), [])
    assert_true(range_total.is_valid())
    assert_equal(range_total.value.int_value, 3)
    var while_total = execute_runtime(sources, String("while_total"), [])
    assert_true(while_total.is_valid())
    assert_equal(while_total.value.int_value, 3)
    var int_list = execute_runtime(sources, String("int_list"), [])
    assert_true(int_list.is_valid())
    assert_equal(int_list.value.int_value, 42)
    var int_list_mutation = execute_runtime(sources, String("int_list_mutation"), [])
    assert_true(int_list_mutation.is_valid())
    var growable_total = execute_runtime(sources, String("growable_total"), [])
    assert_true(growable_total.is_valid())
    assert_equal(growable_total.value.int_value, 4)
    assert_equal(int_list_mutation.value.int_value, 42)
    var result_success = execute_runtime(sources, String("result_success"), [])
    assert_true(result_success.is_valid())
    assert_true(result_success.value.kind == "result")
    assert_true(result_success.value.result_ok)
    assert_equal(result_success.value.result_value, 40)
    var result_error = execute_runtime(sources, String("result_error"), [])
    assert_true(result_error.is_valid())
    assert_true(result_error.value.kind == "result")
    assert_true(not result_error.value.result_ok)
    assert_equal(result_error.value.result_error, 7)

    var result_call_success = execute_runtime(sources, String("result_call_success"), [])
    assert_true(result_call_success.is_valid())
    assert_true(result_call_success.value.result_ok)
    assert_equal(result_call_success.value.result_value, 40)
    var result_call_error = execute_runtime(sources, String("result_call_error"), [])
    assert_true(result_call_error.is_valid())
    assert_true(not result_call_error.value.result_ok)
    assert_equal(result_call_error.value.result_error, 7)

    var discard_pop = execute_runtime(sources, String("discard_pop"), [])
    if not discard_pop.is_valid():
        print(discard_pop.explain())
    assert_true(discard_pop.is_valid())
    assert_equal(discard_pop.value.int_value, 1)
    print("runtime tests passed")
