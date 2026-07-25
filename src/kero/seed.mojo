from kero.cli import kero_version
from kero.build_graph import (
    BuildGraph,
    PackageManifest,
    normalize_path,
    normalized_paths,
    resolve_build_graph,
)
from kero.compiler_host import SourceWrite, read_source_file, write_source_file
from kero.resolver import ModuleSource, normalized_module_path
from kero.semantic import StaticSemanticReport, check_complete_sources
from kero.source import SourceId


struct SeedCompilerReport(Movable):
    """Deterministic source-only frontend output.

    This is intentionally a seed artifact, not a native object or final facts
    schema. It records the exact frontend boundary that the Mojo-hosted stage
    can prove today: source ingest, resolution, parsing, flow, protocols, and
    contracts, ownership, borrows, effects, closures, cleanup, tasks, channels,
    synchronization, and FFI facts.
    """

    var command: String
    var package: String
    var graph: BuildGraph
    var sources: List[ModuleSource]
    var semantic: StaticSemanticReport

    def __init__(
        out self,
        var command: String,
        var package: String,
        var graph: BuildGraph,
        var sources: List[ModuleSource],
        var semantic: StaticSemanticReport,
    ):
        self.command = command^
        self.package = package^
        self.graph = graph^
        self.sources = sources^
        self.semantic = semantic^

    def is_valid(self) -> Bool:
        return self.semantic.is_valid()

    def summary(self) -> String:
        var result = self.command + ": seed frontend\n"
        result += "package=" + self.package + "\n"
        result += "modules=" + String(len(self.sources)) + "\n"
        result += "diagnostics=" + String(len(self.semantic.diagnostics.records)) + "\n"
        if self.is_valid():
            result += "status=valid\n"
        else:
            result += "status=invalid\n"
        for index in range(len(self.semantic.diagnostics.records)):
            result += self.semantic.diagnostics.records[index].code
            result += ":" + String(self.semantic.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.semantic.diagnostics.records[index].span.start)
            result += ": " + self.semantic.diagnostics.records[index].message + "\n"
        return result^

    def canonical(self) -> String:
        var result = String("{\n")
        result += "  \"schema\": \"kero.seed.v0\",\n"
        result += "  \"command\": " + json_string(self.command) + ",\n"
        result += "  \"manifest\": " + json_string(self.graph.manifest) + ",\n"
        result += "  \"package\": " + json_string(self.package) + ",\n"
        result += "  \"cache_key\": " + json_string(self.graph.cache_key) + ",\n"
        result += "  \"frontend_scope\": [\n"
        result += "    \"source\",\n"
        result += "    \"layout\",\n"
        result += "    \"parse\",\n"
        result += "    \"resolve\",\n"
        result += "    \"flow\",\n"
        result += "    \"protocols\",\n"
        result += "    \"contracts\",\n"
        result += "    \"expansion\",\n"
        result += "    \"ownership\",\n"
        result += "    \"borrows\",\n"
        result += "    \"effects\",\n"
        result += "    \"closures\",\n"
        result += "    \"cleanup\",\n"
        result += "    \"tasks\",\n"
        result += "    \"channels\",\n"
        result += "    \"sync\",\n"
        result += "    \"ffi\"\n"
        result += "  ],\n"
        result += "  \"modules\": [\n"
        for index in range(len(self.sources)):
            if index > 0:
                result += ",\n"
            var report_index = semantic_module_index(
                self.semantic,
                self.sources[index].path,
            )
            result += "    {\n"
            result += "      \"path\": " + json_string(self.sources[index].path) + ",\n"
            result += "      \"source_id\": " + String(self.sources[index].id.raw) + ",\n"
            result += "      \"bytes\": " + String(self.sources[index].text.byte_length()) + ",\n"
            if report_index >= 0:
                result += "      \"flow_facts\": "
                result += String(self.semantic.modules[report_index].flow_facts) + ",\n"
                result += "      \"protocols\": "
                result += String(self.semantic.modules[report_index].protocols) + ",\n"
                result += "      \"functions\": "
                result += String(self.semantic.modules[report_index].functions) + ",\n"
                result += "      \"tests\": "
                result += String(self.semantic.modules[report_index].tests) + ",\n"
                result += "      \"api_summary\": "
                result += json_string(self.semantic.modules[report_index].api_summary) + ",\n"
                result += "      \"api_fingerprint\": "
                result += json_string(self.semantic.modules[report_index].api_fingerprint) + ",\n"
                result += "      \"fact_counts\": "
                result += json_string_list(self.semantic.modules[report_index].fact_counts) + "\n"
            else:
                result += "      \"flow_facts\": 0,\n"
                result += "      \"protocols\": 0,\n"
                result += "      \"functions\": 0,\n"
                result += "      \"tests\": 0,\n"
                result += "      \"api_summary\": \"\",\n"
                result += "      \"api_fingerprint\": \"\",\n"
                result += "      \"fact_counts\": []\n"
            result += "    }"
        result += "\n  ],\n"
        result += "  \"diagnostics\": [\n"
        for index in range(len(self.semantic.diagnostics.records)):
            if index > 0:
                result += ",\n"
            result += "    {\"code\": "
            result += json_string(self.semantic.diagnostics.records[index].code)
            result += ", \"source_id\": "
            result += String(self.semantic.diagnostics.records[index].span.source.raw)
            result += ", \"start\": "
            result += String(self.semantic.diagnostics.records[index].span.start)
            result += ", \"end\": "
            result += String(self.semantic.diagnostics.records[index].span.end)
            result += ", \"message\": "
            result += json_string(self.semantic.diagnostics.records[index].message) + "}"
        result += "\n  ],\n"
        if self.is_valid():
            result += "  \"valid\": true\n"
        else:
            result += "  \"valid\": false\n"
        result += "}\n"
        return result^


def make_seed_manifest(
    package: String,
    target: String,
    edition: String,
    profile: String,
) -> PackageManifest:
    var actual_package = package.copy()
    if actual_package.byte_length() == 0:
        actual_package = String("main")
    var actual_target = target.copy()
    if actual_target.byte_length() == 0:
        actual_target = String("declared-target")
    var actual_edition = edition.copy()
    if actual_edition.byte_length() == 0:
        actual_edition = String("0")
    var actual_profile = profile.copy()
    if actual_profile.byte_length() == 0:
        actual_profile = String("debug")
    return PackageManifest(
        actual_package^,
        kero_version(),
        actual_edition^,
        actual_target^,
        String("mojo-source-only-v0"),
        String("mojo==1.0.0b2"),
        actual_profile^,
    )


def compile_seed(
    command: String,
    package: String,
    target: String,
    edition: String,
    profile: String,
    paths: List[String],
) raises -> SeedCompilerReport:
    var manifest = make_seed_manifest(package, target, edition, profile)
    var package_name = manifest.name.copy()
    var ordered_paths = normalized_paths(paths)
    var sources: List[ModuleSource] = []
    for index in range(len(ordered_paths)):
        var path = ordered_paths[index].copy()
        var source = read_source_file(
            input_path_for(paths, path.copy()),
            SourceId(index),
        )
        var text = source.text.copy()
        sources.append(ModuleSource(path^, SourceId(index), text^))
    var graph = resolve_build_graph(manifest^, ordered_paths, SourceId(0))
    var semantic = check_complete_sources(copy_sources(sources))
    return SeedCompilerReport(command.copy(), package_name^, graph^, sources^, semantic^)


def write_seed_report(report: SeedCompilerReport, path: String) raises:
    write_source_file(SourceWrite(path.copy(), report.canonical()))


def copy_sources(sources: List[ModuleSource]) -> List[ModuleSource]:
    var result: List[ModuleSource] = []
    for index in range(len(sources)):
        result.append(
            ModuleSource(
                sources[index].path.copy(),
                sources[index].id.copy(),
                sources[index].text.copy(),
            )
        )
    return result^


def input_path_for(paths: List[String], normalized: String) -> String:
    for index in range(len(paths)):
        if normalize_path(paths[index]) == normalized:
            return paths[index].copy()
    return normalized.copy()


def semantic_module_index(report: StaticSemanticReport, path: String) -> Int:
    var normalized = normalized_module_path(path.copy())
    for index in range(len(report.modules)):
        if report.modules[index].path == normalized:
            return index
    return -1


def json_string(value: String) -> String:
    var result = String("\"")
    for codepoint in value.codepoint_slices():
        if codepoint == "\\":
            result += "\\\\"
        elif codepoint == "\"":
            result += "\\\""
        elif codepoint == "\n":
            result += "\\n"
        elif codepoint == "\r":
            result += "\\r"
        elif codepoint == "\t":
            result += "\\t"
        else:
            result += String(codepoint)
    result += "\""
    return result^


def json_string_list(values: List[String]) -> String:
    var result = String("[")
    for index in range(len(values)):
        if index > 0:
            result += ", "
        result += json_string(values[index])
    result += "]"
    return result^
