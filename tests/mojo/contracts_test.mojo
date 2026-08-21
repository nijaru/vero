from kero.contracts import ContractChecker
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(checker: ContractChecker, code: String) -> Bool:
    for index in range(len(checker.diagnostics.records)):
        if checker.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var functions = SourceFile(
        SourceId(1000),
        open("tests/conformance/syntax/pass/functions.kero", "r").read(),
    )
    var checker = ContractChecker(String("functions"))
    checker.check_module(parse_source(functions))
    assert_equal(len(checker.summary.functions), 4)
    assert_equal(len(checker.diagnostics.records), 0)
    var serialized = checker.summary.serialize()
    assert_true(serialized.byte_length() > 0)
    assert_true(serialized.find("let value") < 0)
    var fingerprint = checker.summary.fingerprint()
    assert_true(fingerprint.find("fn=") < 0)
    assert_true(len(checker.summary.functions[2].defaults) == 1)

    # Async effects are prototype-superset: parsed for recovery, rejected by
    # the profile gate, and still tracked by the contract checker.
    var effects = SourceFile(
        SourceId(1004),
        String(
            "fn deferred(value: Int = 1) async -> Int:\n"
            "    value\n"
        ),
    )
    var effects_checker = ContractChecker(String("effects"))
    effects_checker.check_module(parse_source(effects))
    assert_true(len(effects_checker.summary.functions[0].defaults) == 1)
    assert_true(effects_checker.summary.functions[0].async_fn)

    var public_api = SourceFile(
        SourceId(1003),
        String(
            "pub fn exposed(value: Int = 1) -> Int:\n"
            "    value\n"
            "fn hidden():\n"
            "    return\n"
        ),
    )
    var public_checker = ContractChecker(String("public_api"))
    public_checker.check_module(parse_source(public_api))
    var public_fingerprint = public_checker.summary.fingerprint()
    assert_true(public_fingerprint.find("exposed") >= 0)
    assert_true(public_fingerprint.find("hidden") < 0)

    var tests = SourceFile(
        SourceId(1001),
        open("tests/conformance/syntax/pass/tests.kero", "r").read(),
    )
    var test_checker = ContractChecker(String("tests"))
    test_checker.check_module(parse_source(tests))
    assert_equal(len(test_checker.summary.tests), 3)
    assert_true(test_checker.summary.tests[1].fallible)

    var async_tests = SourceFile(
        SourceId(1005),
        String(
            "test \"tick\" async:\n"
            "    Ok(())\n"
        ),
    )
    var async_test_checker = ContractChecker(String("async_tests"))
    async_test_checker.check_module(parse_source(async_tests))
    assert_true(async_test_checker.summary.tests[0].async_test)

    var bad = SourceFile(
        SourceId(1002),
        String(
            "fn plain():\n"
            "    let value = fallible()?\n"
            "    value\n"
        ),
    )
    var bad_checker = ContractChecker(String("bad"))
    bad_checker.check_module(parse_source(bad))
    assert_true(has_code(bad_checker, String("E1003")))
    print("contract tests passed")
