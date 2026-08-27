from kero.seed import SeedCompilerReport, compile_seed
from std.testing import assert_equal, assert_true


def main() raises:
    var first = compile_seed(
        String("check"),
        String("demo"),
        String("aarch64-apple-darwin"),
        String("0"),
        String("debug"),
        [
            String("tests/conformance/syntax/pass/tests.kero"),
            String("tests/conformance/syntax/pass/types-composite.kero"),
            String("tests/conformance/syntax/pass/tests.kero"),
        ],
    )
    var second = compile_seed(
        String("check"),
        String("demo"),
        String("aarch64-apple-darwin"),
        String("0"),
        String("debug"),
        [
            String("tests/conformance/syntax/pass/types-composite.kero"),
            String("tests/conformance/syntax/pass/tests.kero"),
        ],
    )
    assert_true(first.is_valid())
    assert_equal(first.canonical(), second.canonical())
    assert_equal(len(first.sources), 2)
    assert_true(first.canonical().find("kero.seed.v0") >= 0)
    assert_true(first.canonical().find("package.version=0.0.1") >= 0)
    assert_true(first.canonical().find("\"valid\": true") >= 0)
    assert_true(first.canonical().find("types-composite.kero") >= 0)
    assert_true(first.canonical().find("\"ownership\"") >= 0)
    assert_true(first.canonical().find("fact_counts") >= 0)
    assert_true(first.canonical().find("expansion.origins=") >= 0)

    var invalid = compile_seed(
        String("check"),
        String("demo"),
        String("aarch64-apple-darwin"),
        String("0"),
        String("debug"),
        [String("tests/conformance/syntax/pass/protocols.kero")],
    )
    assert_true(invalid.is_valid())
    assert_true(invalid.summary().find("diagnostics=0") >= 0)
    assert_true(invalid.canonical().find("\"valid\": true") >= 0)
    print("seed compiler tests passed")
