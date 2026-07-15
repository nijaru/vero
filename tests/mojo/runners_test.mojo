from kero.parser import parse_source
from kero.runners import (
    RunnerCase,
    discover_runner_cases,
    make_runner_plan,
    plan_results,
)
from kero.source import SourceFile, SourceId, SourceSpan
from std.testing import assert_equal, assert_true


def main() raises:
    var source = SourceFile(
        SourceId(2300),
        String(
            "test \"zeta\":\n"
            "    1\n"
            "test \"alpha\":\n"
            "    1\n"
        ),
    )
    var discovered = discover_runner_cases(parse_source(source), String("tests.kero"))
    assert_equal(len(discovered), 2)
    var benchmark = RunnerCase(
        String("bench"),
        String("benchmark"),
        String("bench.kero"),
        String("aarch64-apple-darwin"),
        String("42"),
        True,
        SourceSpan(SourceId(2300), 0, 1),
    )
    discovered.append(benchmark^)
    var plan = make_runner_plan(String("aarch64-apple-darwin"), String("release"), discovered^)
    assert_true(plan.is_valid())
    assert_equal(plan.cases[0].name, String("\"alpha\""))
    assert_equal(plan.cases[1].kind, String("unit"))
    assert_equal(plan.cases[2].kind, String("benchmark"))
    assert_true(plan.explain().find("benchmark:bench seed=42") >= 0)
    var results = plan_results(plan)
    assert_equal(len(results), 3)
    assert_equal(results[2].status, String("planned"))
    print("runner tests passed")
