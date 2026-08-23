from kero.cli import command_is_implemented, kero_version, parse_cli, render_cli
from kero.diagnostics import Diagnostic
from kero.compiler_host import read_source_file, SourceWrite, write_source_file
from kero.formatter import format_source
from kero.kir import execute_kir, kir_module_from_canonical
from kero.kir_artifact import (
    kir_canonical_from_envelope,
    kir_envelope_digest,
    kir_envelope_from_source,
    kir_envelope_from_sources,
    kir_extract_artifact_json,
    kir_verify_envelope,
)
from kero.lowering import LoweringTarget, analyze_lowering
from kero.mlir import MlirToolchain, lower_scalar_module, make_mlir_plan
from kero.parser import parse_source
from kero.resolver import ModuleSource, normalized_module_path
from kero.runtime import RuntimeValue, execute_runtime
from kero.seed import compile_seed, write_seed_report
from kero.selfhost import (
    canonical_self_host_check,
    default_self_host_manifest,
    default_self_host_sources,
    execute_self_host_compiler,
    execute_self_host_sources,
    validate_self_host_sources,
)
from kero.stage2 import generate_stage2_probe
from kero.test_runner import execute_test_sources
from kero.source import SourceFile, SourceId, SourceSpan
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

    if request.command == "version":
        print("kero " + kero_version() + " (unstable developer preview)")
        return

    if not command_is_implemented(request.command):
        print("C5007: " + request.command + " is planned but not implemented")
        exit(2)

    if request.command == "fmt":
        if request.backend.byte_length() > 0:
            print("C5006: kero fmt does not use a backend")
            exit(2)
        if len(request.positionals) != 1:
            print("C5003: fmt requires exactly one source path in the preview")
            exit(2)
        var input_path = request.positionals[0].copy()
        var source = read_source_file(input_path, SourceId(0))
        var formatted = format_source(source)
        if request.output.byte_length() > 0:
            write_source_file(
                SourceWrite(request.output.copy(), formatted.copy())
            )
            print(
                "fmt: Kero source formatter\n"
                + "input=" + input_path + "\n"
                + "output=" + request.output
            )
        else:
            print(formatted)
        return

    if request.command == "selfhost":
        var paths = request.positionals.copy()
        if request.runtime:
            if len(paths) != 1:
                print("C5003: selfhost --runtime requires exactly one input source path")
                exit(2)
            var input_path = paths[0].copy()
            var compiler_sources = default_self_host_sources()
            var seed = compile_seed(
                String("selfhost"),
                request.package.copy(),
                request.target.copy(),
                request.edition.copy(),
                request.profile.copy(),
                compiler_sources,
            )
            var manifest = default_self_host_manifest()
            var source_gate = validate_self_host_sources(
                manifest,
                seed.sources,
                seed.is_valid(),
            )
            var input_text = open(input_path, "r").read()
            var execution = execute_self_host_compiler(seed.sources, input_text)
            var output = request.output.copy()
            if output.byte_length() == 0:
                output = String(".kero-build/kero-selfhost.runtime")
            var facts_output = output + ".seed.json"
            write_seed_report(seed, facts_output.copy())
            if execution.is_valid():
                write_source_file(
                    SourceWrite(output.copy(), execution.value.text.copy())
                )
            print(
                "selfhost: Kero runtime compiler\nartifact=" + output
                + "\nfacts=" + facts_output
                + "\ninput=" + input_path
                + "\n" + source_gate.explain()
                + execution.explain()
            )
            if (
                not seed.is_valid()
                or not source_gate.is_valid()
                or not execution.is_valid()
            ):
                exit(1)
            return
        if len(paths) == 0:
            paths = default_self_host_sources()
        var seed = compile_seed(
            String("selfhost"),
            request.package.copy(),
            request.target.copy(),
            request.edition.copy(),
            request.profile.copy(),
            paths,
        )
        var manifest = default_self_host_manifest()
        var source_gate = validate_self_host_sources(
            manifest,
            seed.sources,
            seed.is_valid(),
        )
        if request.stage2:
            var probe = generate_stage2_probe(seed.sources)
            var output = request.output.copy()
            if output.byte_length() == 0:
                output = String(".kero-build/kero-stage2.mojo")
            var facts_output = output + ".seed.json"
            write_seed_report(seed, facts_output.copy())
            if probe.is_valid():
                write_source_file(SourceWrite(output.copy(), probe.text.copy()))
            print(
                "selfhost: seed-built stage2 probe\nartifact=" + output
                + "\nfacts=" + facts_output
                + "\n" + source_gate.explain()
                + probe.explain()
            )
            if (
                not seed.is_valid()
                or not source_gate.is_valid()
                or not probe.is_valid()
            ):
                exit(1)
            return
        var execution = execute_self_host_sources(seed.sources, String("stage"))
        var output = request.output.copy()
        if output.byte_length() == 0:
            output = String(".kero-build/kero-selfhost.check")
        var facts_output = output + ".seed.json"
        write_seed_report(seed, facts_output.copy())
        write_source_file(
            SourceWrite(
                output.copy(),
                canonical_self_host_check(manifest, source_gate)
                + execution.canonical(),
            )
        )
        print(
            "selfhost: seed source gate\nartifact=" + output
            + "\nfacts=" + facts_output
            + "\n" + source_gate.explain()
            + execution.explain()
        )
        if (
            not seed.is_valid()
            or not source_gate.is_valid()
            or not execution.is_valid()
        ):
            exit(1)
        return

    if request.command == "run":
        if request.backend == "kir":
            # Serialized-consumer path: lower, envelope, verify, revalidate,
            # execute — the source never reaches the executor.
            if len(request.positionals) == 0:
                print("C5003: run requires at least one source path")
                exit(2)
            var envelope = String("")
            if len(request.positionals) == 1:
                var kir_text = open(request.positionals[0], "r").read()
                envelope = kir_envelope_from_source(
                    kir_text.copy(),
                    String("main"),
                    request.package.copy()
                        if request.package.byte_length() > 0 else String("main"),
                    request.profile.copy()
                        if request.profile.byte_length() > 0 else String("general-v0"),
                    request.target.copy()
                        if request.target.byte_length() > 0 else String("arm64-apple-macosx"),
                    String("kero-") + kero_version(),
                )
            else:
                var module_keys: List[String] = []
                var module_texts: List[String] = []
                for source_index in range(len(request.positionals)):
                    module_keys.append(
                        normalized_module_path(request.positionals[source_index].copy())
                    )
                    module_texts.append(open(request.positionals[source_index], "r").read())
                envelope = kir_envelope_from_sources(
                    module_keys^,
                    module_texts^,
                    normalized_module_path(request.positionals[0].copy()),
                    String("main"),
                    request.package.copy()
                        if request.package.byte_length() > 0 else String("main"),
                    request.profile.copy()
                        if request.profile.byte_length() > 0 else String("general-v0"),
                    request.target.copy()
                        if request.target.byte_length() > 0 else String("arm64-apple-macosx"),
                    String("kero-") + kero_version(),
                )
            if envelope.byte_length() == 0:
                print("C5008: program does not lower to canonical KIR")
                exit(1)
            if not kir_verify_envelope(envelope):
                print("C5009: KIR envelope verification failed")
                exit(1)
            var artifact = kir_extract_artifact_json(envelope)
            var digest = kir_envelope_digest(artifact)
            var executed_module = kir_module_from_canonical(
                kir_canonical_from_envelope(envelope)
            )
            if not executed_module.is_valid():
                print("C5009: KIR artifact revalidation failed")
                exit(1)
            var kir_arguments: List[RuntimeValue] = []
            _ = kir_arguments
            var kir_execution = execute_kir(executed_module)
            if not kir_execution.is_valid():
                for index in range(len(kir_execution.diagnostics.records)):
                    print(
                        kir_execution.diagnostics.records[index].code + ": "
                        + kir_execution.diagnostics.records[index].message
                    )
                exit(1)
            print(
                "run: Kero canonical KIR\n"
                + "backend=kir\n"
                + "digest=" + digest + "\n"
                + "result-status="
                + ("ok" if kir_execution.success else "error") + "\n"
                + "result=" + String(kir_execution.value)
            )
            if not kir_execution.success:
                exit(7)
            return
        if request.backend.byte_length() > 0:
            print("C5006: kero run uses the seed runtime or --backend=kir; direct MLIR execution uses tools/direct_mlir.sh")
            exit(2)
        if len(request.positionals) == 0:
            print("C5003: run requires at least one source path")
            exit(2)
        var report = compile_seed(
            String("run"),
            request.package.copy(),
            request.target.copy(),
            request.edition.copy(),
            request.profile.copy(),
            request.positionals,
        )
        if not report.is_valid():
            print(report.summary())
            exit(1)
        var runtime_sources: List[ModuleSource] = []
        for index in range(len(report.sources)):
            runtime_sources.append(
                ModuleSource(
                    report.sources[index].path.copy(),
                    report.sources[index].id.copy(),
                    report.sources[index].text.copy(),
                )
            )
        var runtime_arguments: List[RuntimeValue] = []
        var execution = execute_runtime(
            runtime_sources^,
            String("main"),
            runtime_arguments^,
        )
        print(
            "run: Kero seed runtime\n"
            + "modules=" + String(len(report.sources)) + "\n"
            + execution.explain()
        )
        if not execution.is_valid():
            exit(1)
        return

    if request.command == "test":
        if request.backend.byte_length() > 0:
            print(
                "C5006: kero test currently uses the seed runtime; "
                + "direct MLIR execution uses tools/direct_mlir.sh"
            )
            exit(2)
        if len(request.positionals) == 0:
            print("C5003: test requires at least one source path")
            exit(2)
        var report = compile_seed(
            String("test"),
            request.package.copy(),
            request.target.copy(),
            request.edition.copy(),
            request.profile.copy(),
            request.positionals,
        )
        if not report.is_valid():
            print(report.summary())
            exit(1)
        var execution = execute_test_sources(report.sources)
        print(
            "modules=" + String(len(report.sources)) + "\n"
            + execution.explain()
        )
        if not execution.is_valid():
            exit(1)
        return

    if request.command == "check" or request.command == "build":
        if request.backend == "mlir" and request.command != "build":
            request.diagnostics.add(
                Diagnostic(
                    "C5006",
                    SourceSpan(SourceId(0), 0, 0),
                    "the direct MLIR backend is available only for build",
                )
            )
            print(render_cli(request))
            exit(2)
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
        if request.backend == "mlir":
            if not report.is_valid():
                print(report.summary())
                exit(1)
            if len(report.sources) != 1:
                print("M9010: direct MLIR v0 requires exactly one source module")
                exit(1)
            var source = SourceFile(
                report.sources[0].id.copy(),
                report.sources[0].text.copy(),
            )
            var target = MlirToolchain(
                String("mlir-opt"),
                String("mlir-translate"),
                String("clang"),
                request.target.copy(),
                String("."),
            )
            var tree = parse_source(source)
            var preservation = analyze_lowering(
                tree,
                LoweringTarget(
                    String("direct-mlir-v0"),
                    True,
                    True,
                    False,
                    False,
                    False,
                    True,
                    False,
                ),
            )
            if not preservation.is_valid():
                for index in range(len(preservation.diagnostics.records)):
                    print(
                        preservation.diagnostics.records[index].code
                        + ": "
                        + preservation.diagnostics.records[index].message
                    )
                exit(1)
            var module = lower_scalar_module(tree, target)
            if not module.is_valid():
                for index in range(len(module.diagnostics.records)):
                    print(
                        module.diagnostics.records[index].code
                        + ": "
                        + module.diagnostics.records[index].message
                    )
                exit(1)
            var plan = make_mlir_plan(module, target)
            if not plan.is_valid():
                for index in range(len(plan.diagnostics.records)):
                    print(
                        plan.diagnostics.records[index].code
                        + ": "
                        + plan.diagnostics.records[index].message
                    )
                exit(1)
            var output = request.output.copy()
            if output.byte_length() == 0:
                output = String(".kero-build/") + report.package + ".mlir"
            var facts_output = output + ".seed.json"
            write_seed_report(report, facts_output.copy())
            write_source_file(SourceWrite(output.copy(), module.text.copy()))
            print(
                "mlir: KIR frontend\nartifact=" + output
                + "\nfacts=" + facts_output
            )
            return
        if request.command == "build":
            var output = request.output.copy()
            if output.byte_length() == 0:
                output = String(".kero-build/") + report.package + ".seed.json"
            write_seed_report(report, output.copy())
            # Canonical KIR envelope: emitted only for modules that lower
            # cleanly; a failed or recovered compilation never emits one.
            if len(report.sources) > 0 and report.is_valid():
                var kir_target = request.target.copy()
                if kir_target.byte_length() == 0:
                    kir_target = String("arm64-apple-macosx")
                var envelope = String("")
                if len(report.sources) == 1:
                    envelope = kir_envelope_from_source(
                        report.sources[0].text.copy(),
                        String("main"),
                        report.package.copy(),
                        request.profile.copy()
                            if request.profile.byte_length() > 0 else String("general-v0"),
                        kir_target,
                        String("kero-") + kero_version(),
                    )
                else:
                    var module_keys: List[String] = []
                    var module_texts: List[String] = []
                    for source_index in range(len(report.sources)):
                        module_keys.append(
                            normalized_module_path(report.sources[source_index].path.copy())
                        )
                        module_texts.append(report.sources[source_index].text.copy())
                    envelope = kir_envelope_from_sources(
                        module_keys^,
                        module_texts^,
                        normalized_module_path(request.positionals[0].copy()),
                        String("main"),
                        report.package.copy(),
                        request.profile.copy()
                            if request.profile.byte_length() > 0 else String("general-v0"),
                        kir_target,
                        String("kero-") + kero_version(),
                    )
                if envelope.byte_length() > 0:
                    var kir_path = output + ".kir.json"
                    write_source_file(SourceWrite(kir_path.copy(), envelope))
                    print("kir=" + kir_path)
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
