from kero.cli import parse_cli, render_cli
from kero.diagnostics import Diagnostic
from kero.seed import compile_seed, write_seed_report
from kero.source import SourceId, SourceSpan
from std.sys import argv, exit


def main() raises:
    var raw = argv()
    var arguments: List[String] = []
    for index in range(1, len(raw)):
        arguments.append(raw[index].copy())

    var request = parse_cli(arguments)
    if not request.is_valid():
        print(render_cli(request))
        exit(2)

    if request.command == "check" or request.command == "build":
        if len(request.positionals) == 0:
            request.diagnostics.add(
                Diagnostic(
                    "C5003",
                    SourceSpan(SourceId(0), 0, 0),
                    request.command + " requires at least one source path",
                )
            )
            print(render_cli(request))
            exit(2)

        var report = compile_seed(
            request.command.copy(),
            request.package.copy(),
            request.target.copy(),
            request.edition.copy(),
            request.profile.copy(),
            request.positionals,
        )
        if request.command == "build":
            var output = request.output.copy()
            if output.byte_length() == 0:
                output = String(".kero-build/") + report.package + ".seed.json"
            write_seed_report(report, output.copy())
            if request.machine:
                print(report.canonical())
            else:
                print(report.summary() + "artifact=" + output)
        elif request.machine:
            print(report.canonical())
        else:
            print(report.summary())
        if not report.is_valid():
            exit(1)
        return

    print(render_cli(request))
