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
            ),
        )
    )
    var args: List[RuntimeValue] = [runtime_string(String("abc"))]
    var report = execute_runtime(sources, String("add"), args)
    assert_true(report.is_valid())
    assert_equal(report.value.text, String("aac"))
    print("runtime tests passed")
