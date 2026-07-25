from kero.cli import (
    CliRequest,
    cli_exit_code,
    command_is_implemented,
    command_plan,
    kero_version,
    parse_cli,
    render_cli,
)
from std.testing import assert_equal, assert_true


def main() raises:
    var request = parse_cli(
        [
            String("build"),
            String("--target=aarch64-apple-darwin"),
            String("--edition=0"),
            String("--profile=release"),
            String("--backend=mlir"),
            String("--out=.kero-build/demo.seed.json"),
            String("--message-format=json"),
        ]
    )
    assert_true(request.is_valid())
    assert_equal(request.target, String("aarch64-apple-darwin"))
    assert_equal(request.edition, String("0"))
    assert_equal(request.profile, String("release"))
    assert_equal(request.backend, String("mlir"))
    assert_equal(request.output, String(".kero-build/demo.seed.json"))
    assert_equal(len(command_plan(request)), 5)
    assert_true(render_cli(request).find("\"command\":\"build\"") >= 0)
    assert_equal(cli_exit_code(request), 0)

    var invalid = parse_cli([String("check"), String("--bad")])
    assert_true(not invalid.is_valid())
    assert_equal(cli_exit_code(invalid), 2)
    assert_true(render_cli(invalid).find("C5002") >= 0)

    var unsupported_backend = parse_cli(
        [String("build"), String("--backend=unknown")]
    )
    assert_true(not unsupported_backend.is_valid())
    assert_true(render_cli(unsupported_backend).find("C5005") >= 0)

    var selfhost = parse_cli([String("selfhost")])
    assert_true(selfhost.is_valid())
    assert_equal(len(command_plan(selfhost)), 5)
    assert_true(render_cli(selfhost).find("source-gate") >= 0)

    var run = parse_cli(
        [String("run"), String("examples/scalar_add.kero")]
    )
    assert_true(run.is_valid())
    assert_equal(len(command_plan(run)), 2)
    assert_true(render_cli(run).find("run") >= 0)

    var fmt = parse_cli(
        [String("fmt"), String("examples/scalar_add.kero")]
    )
    assert_true(fmt.is_valid())
    assert_equal(len(command_plan(fmt)), 2)
    assert_true(command_is_implemented(String("fmt")))
    assert_true(render_cli(fmt).find("format") >= 0)

    var stage2 = parse_cli([String("selfhost"), String("--stage2")])
    assert_true(stage2.is_valid())
    assert_true(stage2.stage2)
    assert_true(command_plan(stage2)[4] == String("stage2-probe"))

    var runtime = parse_cli([String("selfhost"), String("--runtime")])
    assert_true(runtime.is_valid())
    assert_true(runtime.runtime)
    assert_true(command_plan(runtime)[4] == String("runtime-execute"))

    var conflicting = parse_cli(
        [String("selfhost"), String("--stage2"), String("--runtime")]
    )
    assert_true(not conflicting.is_valid())
    assert_true(render_cli(conflicting).find("C5002") >= 0)

    var version = parse_cli([String("version")])
    assert_true(version.is_valid())
    assert_equal(kero_version(), String("0.0.1"))
    assert_equal(len(command_plan(version)), 1)
    assert_true(render_cli(version).find("report") >= 0)

    var version_flag = parse_cli([String("--version")])
    assert_true(version_flag.is_valid())
    assert_equal(version_flag.command, String("version"))

    var version_arguments = parse_cli([String("--version"), String("extra")])
    assert_true(not version_arguments.is_valid())
    assert_true(render_cli(version_arguments).find("C5002") >= 0)

    assert_true(command_is_implemented(String("check")))
    assert_true(command_is_implemented(String("run")))
    assert_true(command_is_implemented(String("test")))

    var bad_stage2 = parse_cli([String("check"), String("--stage2")])
    assert_true(not bad_stage2.is_valid())
    assert_true(render_cli(bad_stage2).find("C5002") >= 0)
    print("cli tests passed")
