from kero.diagnostics import Diagnostic, DiagnosticBag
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

    def __init__(out self):
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "diagnostics=" + String(len(self.diagnostics.records)) + "\n"
        for index in range(len(self.diagnostics.records)):
            result += self.diagnostics.records[index].code + "\n"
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


def add_selfhost_diagnostic(mut diagnostics: DiagnosticBag, code: String, message: String):
    diagnostics.add(
        Diagnostic(code.copy(), SourceSpan(SourceId(0), 0, 0), message.copy())
    )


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
