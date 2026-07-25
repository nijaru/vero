from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.resolver import ModuleSource, normalized_module_path
from kero.runtime import (
    RuntimeExecutionReport,
    RuntimeValue,
    execute_runtime,
    runtime_string,
)
from kero.source import SourceId, SourceSpan


struct SelfHostPass(Copyable, Movable):
    var name: String
    var source_module: String
    var input_schema: String
    var output_schema: String
    var preserves_ids: Bool
    var preserves_diagnostics: Bool
    var preserves_origins: Bool

    def __init__(
        out self,
        var name: String,
        var source_module: String,
        var input_schema: String,
        var output_schema: String,
        preserves_ids: Bool,
        preserves_diagnostics: Bool,
        preserves_origins: Bool,
    ):
        self.name = name^
        self.source_module = source_module^
        self.input_schema = input_schema^
        self.output_schema = output_schema^
        self.preserves_ids = preserves_ids
        self.preserves_diagnostics = preserves_diagnostics
        self.preserves_origins = preserves_origins


struct SelfHostManifest(Movable):
    var schema: String
    var seed_id: String
    var toolchain: String
    var conformance_manifest: String
    var cache_schema: String
    var source_modules: List[String]
    var stdlib_modules: List[String]
    var passes: List[SelfHostPass]

    def __init__(
        out self,
        var schema: String,
        var seed_id: String,
        var toolchain: String,
        var conformance_manifest: String,
        var cache_schema: String,
    ):
        self.schema = schema^
        self.seed_id = seed_id^
        self.toolchain = toolchain^
        self.conformance_manifest = conformance_manifest^
        self.cache_schema = cache_schema^
        self.source_modules = []
        self.stdlib_modules = []
        self.passes = []

    def add_source_module(mut self, var path: String):
        self.source_modules.append(path^)

    def add_stdlib_module(mut self, var name: String):
        self.stdlib_modules.append(name^)

    def add_pass(mut self, var compiler_pass: SelfHostPass):
        self.passes.append(compiler_pass^)

    def canonical(self) -> String:
        var result = "schema=" + self.schema + "\n"
        result += "seed=" + self.seed_id + "\n"
        result += "toolchain=" + self.toolchain + "\n"
        result += "conformance=" + self.conformance_manifest + "\n"
        result += "cache=" + self.cache_schema + "\n"
        var sources = sorted_strings(self.source_modules)
        for index in range(len(sources)):
            result += "source=" + sources[index] + "\n"
        var stdlib = sorted_strings(self.stdlib_modules)
        for index in range(len(stdlib)):
            result += "stdlib=" + stdlib[index] + "\n"
        for index in range(len(self.passes)):
            result += "pass=" + self.passes[index].name
            result += "@" + self.passes[index].source_module
            result += ":" + self.passes[index].input_schema
            result += "->" + self.passes[index].output_schema + "\n"
        return result


struct SelfHostReport(Movable):
    var diagnostics: DiagnosticBag
    var source_paths: List[String]
    var semantic_valid: Bool

    def __init__(out self):
        self.diagnostics = DiagnosticBag()
        self.source_paths = []
        self.semantic_valid = False

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "sources=" + String(len(self.source_paths)) + "\n"
        result += "semantic=" + ("valid" if self.semantic_valid else "invalid") + "\n"
        for index in range(len(self.source_paths)):
            result += "source=" + self.source_paths[index] + "\n"
        result += "diagnostics=" + String(len(self.diagnostics.records)) + "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "@" + String(self.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.diagnostics.records[index].span.start)
            result += ":" + String(self.diagnostics.records[index].span.end)
            result += " " + self.diagnostics.records[index].message + "\n"
        return result

    def canonical(self) -> String:
        var result = String("schema=kero.selfhost.check.v0\n")
        result += "semantic=" + ("valid" if self.semantic_valid else "invalid") + "\n"
        var paths = sorted_strings(self.source_paths)
        for index in range(len(paths)):
            result += "source=" + paths[index] + "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "@" + String(self.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.diagnostics.records[index].span.start)
            result += ":" + String(self.diagnostics.records[index].span.end) + "\n"
        return result


struct SelfHostExecutionReport(Movable):
    var entry: String
    var result: Int
    var functions: Int
    var diagnostics: DiagnosticBag

    def __init__(out self, var entry: String):
        self.entry = entry^
        self.result = 0
        self.functions = 0
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "entry=" + self.entry + "\n"
        result += "functions=" + String(self.functions) + "\n"
        result += "result=" + String(self.result) + "\n"
        result += "diagnostics=" + String(len(self.diagnostics.records)) + "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "@" + String(self.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.diagnostics.records[index].span.start)
            result += ":" + String(self.diagnostics.records[index].span.end)
            result += " " + self.diagnostics.records[index].message + "\n"
        return result

    def canonical(self) -> String:
        var result = String("schema=kero.selfhost.execution.v0\n")
        result += "entry=" + self.entry + "\n"
        result += "functions=" + String(self.functions) + "\n"
        result += "result=" + String(self.result) + "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "@" + String(self.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.diagnostics.records[index].span.start)
            result += ":" + String(self.diagnostics.records[index].span.end) + "\n"
        return result

def validate_self_host(manifest: SelfHostManifest) -> SelfHostReport:
    var report = SelfHostReport()
    if (
        manifest.schema != "kero.selfhost.v0"
        or manifest.seed_id.byte_length() == 0
        or manifest.toolchain.find("==") <= 0
        or manifest.conformance_manifest.find(".toml") < 0
        or manifest.cache_schema != "kero.cache.v0"
    ):
        add_selfhost_diagnostic(
            report.diagnostics,
            "B8101",
            "self-host manifest provenance and cache inputs are incomplete",
        )

    if len(manifest.source_modules) == 0:
        add_selfhost_diagnostic(
            report.diagnostics,
            "B8103",
            "self-host manifest must name Kero compiler source modules",
        )
    for index in range(len(manifest.source_modules)):
        if not manifest.source_modules[index].endswith(".kero"):
            add_selfhost_diagnostic(
                report.diagnostics,
                "B8104",
                "self-host compiler sources must be Kero files",
            )

    var required_stdlib = [
        String("source"),
        String("arena"),
        String("interning"),
        String("collections"),
        String("diagnostics"),
        String("process"),
        String("build_graph"),
    ]
    for index in range(len(required_stdlib)):
        if not contains_string(manifest.stdlib_modules, required_stdlib[index]):
            add_selfhost_diagnostic(
                report.diagnostics,
                "B8103",
                "self-host manifest is missing a required compiler stdlib module",
            )

    var expected = [
        String("source"),
        String("layout"),
        String("parse"),
        String("expand"),
        String("resolve"),
        String("types"),
        String("flow"),
        String("protocols"),
        String("contracts"),
        String("semantic"),
        String("ownership"),
        String("borrow"),
        String("effects"),
        String("cleanup"),
    ]
    if len(manifest.passes) != len(expected):
        add_selfhost_diagnostic(
            report.diagnostics,
            "B8102",
            "self-host pass ledger must cover every stable frontend boundary",
        )
    var checked = len(manifest.passes)
    if checked > len(expected):
        checked = len(expected)
    for index in range(checked):
        if manifest.passes[index].name != expected[index]:
            add_selfhost_diagnostic(
                report.diagnostics,
                "B8102",
                "self-host passes must remain in the committed boundary order",
            )
        if not manifest.passes[index].source_module.endswith(".kero"):
            add_selfhost_diagnostic(
                report.diagnostics,
                "B8104",
                "self-host pass implementation must be written in Kero",
            )
        if (
            not manifest.passes[index].preserves_ids
            or not manifest.passes[index].preserves_diagnostics
            or not manifest.passes[index].preserves_origins
        ):
            add_selfhost_diagnostic(
                report.diagnostics,
                "B8105",
                "self-host pass must preserve IDs, diagnostics, and origins",
            )
    return report^


def default_self_host_manifest() -> SelfHostManifest:
    """The committed source boundary for the first Kero-authored frontend."""
    var manifest = SelfHostManifest(
        String("kero.selfhost.v0"),
        String("seed-2026-07-15"),
        String("mojo==1.0.0b2"),
        String("tests/conformance/manifest.toml"),
        String("kero.cache.v0"),
    )
    manifest.add_source_module(String("compiler/source.kero"))
    manifest.add_source_module(String("compiler/source_model.kero"))
    manifest.add_source_module(String("compiler/diagnostics.kero"))
    manifest.add_source_module(String("compiler/imports.kero"))
    manifest.add_source_module(String("compiler/names.kero"))
    manifest.add_source_module(String("compiler/bindings.kero"))
    manifest.add_source_module(String("compiler/scalar.kero"))
    manifest.add_source_module(String("compiler/syntax.kero"))
    manifest.add_source_module(String("compiler/passes.kero"))
    manifest.add_source_module(String("compiler/driver.kero"))
    manifest.add_stdlib_module(String("source"))
    manifest.add_stdlib_module(String("arena"))
    manifest.add_stdlib_module(String("interning"))
    manifest.add_stdlib_module(String("collections"))
    manifest.add_stdlib_module(String("diagnostics"))
    manifest.add_stdlib_module(String("process"))
    manifest.add_stdlib_module(String("build_graph"))

    var names = [
        String("source"), String("layout"), String("parse"), String("expand"),
        String("resolve"), String("types"), String("flow"), String("protocols"),
        String("contracts"), String("semantic"), String("ownership"), String("borrow"),
        String("effects"), String("cleanup"),
    ]
    for index in range(len(names)):
        var implementation = String("compiler/passes.kero")
        if index < 3:
            implementation = String("compiler/source.kero")
        manifest.add_pass(
            SelfHostPass(
                names[index].copy(),
                implementation^,
                String("kero.facts.v0"),
                String("kero.facts.v0"),
                True,
                True,
                True,
            )
        )
    return manifest^


def default_self_host_sources() -> List[String]:
    return [
        String("compiler/source.kero"),
        String("compiler/source_model.kero"),
        String("compiler/diagnostics.kero"),
        String("compiler/imports.kero"),
        String("compiler/names.kero"),
        String("compiler/bindings.kero"),
        String("compiler/scalar.kero"),
        String("compiler/syntax.kero"),
        String("compiler/passes.kero"),
        String("compiler/driver.kero"),
    ]


def execute_self_host_sources(
    sources: List[ModuleSource],
    entry: String,
) -> SelfHostExecutionReport:
    """Execute a Kero entrypoint through the seed-owned Kero runtime."""
    var report = SelfHostExecutionReport(entry.copy())
    var arguments: List[RuntimeValue] = []
    var runtime = execute_runtime(sources, entry.copy(), arguments)
    report.functions = runtime.functions
    var value = runtime.value.copy()
    for index in range(len(runtime.diagnostics.records)):
        report.diagnostics.add(
            Diagnostic(
                runtime.diagnostics.records[index].code.copy(),
                runtime.diagnostics.records[index].span.copy(),
                runtime.diagnostics.records[index].message.copy(),
            )
        )
    if len(report.diagnostics.records) == 0:
        if value.kind == "int":
            report.result = value.int_value
        else:
            add_execution_diagnostic(
                report.diagnostics,
                "B8116",
                SourceSpan(SourceId(0), 0, 0),
                "self-host entry must return an Int for the execution report",
            )
    return report^


def execute_self_host_compiler(
    sources: List[ModuleSource],
    text: String,
) -> RuntimeExecutionReport:
    """Run the Kero-authored compile_source entrypoint in the seed runtime."""
    var arguments: List[RuntimeValue] = []
    arguments.append(runtime_string(text.copy()))
    return execute_runtime(sources, String("compile_source"), arguments^)


def validate_self_host_sources(
    manifest: SelfHostManifest,
    sources: List[ModuleSource],
    semantic_valid: Bool,
) -> SelfHostReport:
    """Bind the ledger to real Kero files without claiming stage-2 bootstrap.

    The seed owns execution at this stage. This gate proves that the committed
    Kero-authored source boundary exists, is semantically valid under the seed,
    and covers every declared pass implementation.
    """
    var report = validate_self_host(manifest)
    report.semantic_valid = semantic_valid
    for index in range(len(sources)):
        report.source_paths.append(normalized_module_path(sources[index].path.copy()))

    if not semantic_valid:
        add_selfhost_diagnostic(
            report.diagnostics,
            "B8106",
            "Kero-authored frontend sources failed the seed semantic gate",
        )

    for index in range(len(manifest.source_modules)):
        var expected = normalized_module_path(manifest.source_modules[index].copy())
        if not contains_normalized_source(sources, expected):
            add_selfhost_diagnostic(
                report.diagnostics,
                "B8106",
                "self-host manifest names a source module that was not compiled",
            )

    for index in range(len(manifest.passes)):
        var expected = normalized_module_path(manifest.passes[index].source_module.copy())
        if not contains_normalized_source(sources, expected):
            add_selfhost_diagnostic(
                report.diagnostics,
                "B8106",
                "self-host pass implementation is not present in the source set",
            )
    return report^


def canonical_self_host_check(
    manifest: SelfHostManifest,
    report: SelfHostReport,
) -> String:
    var result = String("schema=kero.selfhost.check.v0\n")
    result += "manifest=" + manifest.canonical()
    result += report.canonical()
    return result^


def add_selfhost_diagnostic(mut diagnostics: DiagnosticBag, code: String, message: String):
    diagnostics.add(
        Diagnostic(code.copy(), SourceSpan(SourceId(0), 0, 0), message.copy())
    )


def add_execution_diagnostic(
    mut diagnostics: DiagnosticBag,
    code: String,
    var span: SourceSpan,
    message: String,
):
    diagnostics.add(Diagnostic(code.copy(), span^, message.copy()))


def sorted_strings(values: List[String]) -> List[String]:
    var result: List[String] = []
    for index in range(len(values)):
        result.append(values[index].copy())
    for index in range(len(result)):
        var smallest = index
        for candidate in range(index + 1, len(result)):
            if result[candidate] < result[smallest]:
                smallest = candidate
        if smallest != index:
            var value = result[index].copy()
            result[index] = result[smallest].copy()
            result[smallest] = value^
    return result^


def contains_string(values: List[String], value: String) -> Bool:
    for index in range(len(values)):
        if values[index] == value:
            return True
    return False


def contains_normalized_source(sources: List[ModuleSource], path: String) -> Bool:
    for index in range(len(sources)):
        if normalized_module_path(sources[index].path.copy()) == path:
            return True
    return False
