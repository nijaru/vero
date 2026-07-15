from kero.build_graph import BuildDependency, PackageManifest
from kero.compiler_host import (
    CompilerWorkspace,
    DeterministicMap,
    ProcessRequest,
    ProcessResponse,
    SourceWrite,
    make_compiler_workspace,
    plan_process,
    read_source_file,
    validate_process_response,
)
from kero.source import SourceId
from std.testing import assert_equal, assert_true


def main() raises:
    var source = read_source_file(
        String("tests/conformance/syntax/pass/functions.kero"),
        SourceId(2600),
    )
    assert_true(source.text.find("fn") >= 0)
    var write = SourceWrite(String(".kero-build/compiler-host-test.kero"), source.text.copy())
    assert_equal(write.path, String(".kero-build/compiler-host-test.kero"))

    var first = DeterministicMap()
    first.insert(String("zeta"), String("2"))
    first.insert(String("alpha"), String("1"))
    var second = DeterministicMap()
    second.insert(String("alpha"), String("1"))
    second.insert(String("zeta"), String("2"))
    assert_equal(first.canonical(), second.canonical())
    assert_equal(first.get(String("alpha")), String("1"))

    var request = ProcessRequest(String("kero"), String("."))
    request.add_argument(String("check"))
    request.set_environment(String("KERO_TARGET"), String("declared-target"))
    var plan = plan_process(request)
    assert_true(plan.is_valid())
    assert_true(plan.request.find("arg=check") >= 0)
    var response = ProcessResponse(0, String("ok\n"), String(""), True)
    assert_equal(len(validate_process_response(plan, response).records), 0)

    var invalid_request = ProcessRequest(String(""), String(""))
    var invalid_plan = plan_process(invalid_request)
    assert_true(not invalid_plan.is_valid())
    var incomplete = ProcessResponse(0, String(""), String(""), False)
    assert_true(len(validate_process_response(invalid_plan, incomplete).records) >= 1)

    var manifest = PackageManifest(
        String("compiler"),
        String("0.1.0"),
        String("0"),
        String("aarch64-apple-darwin"),
        String("mojo-mlir-v0"),
        String("mojo==1.0.0b2"),
        String("debug"),
    )
    manifest.add_dependency(BuildDependency(String("syntax"), String("1"), String("path")))
    var workspace: CompilerWorkspace = make_compiler_workspace(
        manifest,
        [String("src/kero/parser.mojo"), String("src/kero/source.mojo")],
        SourceId(2601),
    )
    assert_true(workspace.is_valid())
    assert_equal(workspace.graph.modules[0].path, String("src/kero/parser.mojo"))
    assert_equal(workspace.arena.allocate(), 0)
    assert_equal(workspace.interner.intern(String("Syntax")), 0)
    assert_true(workspace.explain().find("interned=1") >= 0)
    print("compiler host tests passed")
