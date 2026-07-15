from kero.arena import ModuleId
from kero.contracts import ContractChecker
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.flow import FlowChecker
from kero.parser import parse_source
from kero.protocols import ProtocolChecker
from kero.resolver import ModuleSource, Resolution, normalized_module_path, resolve_modules
from kero.source import SourceFile


struct SemanticModuleReport(Movable):
    var path: String
    var module: ModuleId
    var flow_facts: Int
    var protocols: Int
    var functions: Int
    var tests: Int
    var api_summary: String
    var api_fingerprint: String

    def __init__(
        out self,
        var path: String,
        var module: ModuleId,
        flow_facts: Int,
        protocols: Int,
        functions: Int,
        tests: Int,
        var api_summary: String,
        var api_fingerprint: String,
    ):
        self.path = path^
        self.module = module.copy()
        self.flow_facts = flow_facts
        self.protocols = protocols
        self.functions = functions
        self.tests = tests
        self.api_summary = api_summary^
        self.api_fingerprint = api_fingerprint^


struct StaticSemanticReport(Movable):
    var resolution: Resolution
    var modules: List[SemanticModuleReport]
    var diagnostics: DiagnosticBag

    def __init__(out self, var resolution: Resolution):
        self.resolution = resolution^
        self.modules = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0


def append_diagnostics(mut target: DiagnosticBag, source: DiagnosticBag):
    for index in range(len(source.records)):
        target.add(
            Diagnostic(
                source.records[index].code.copy(),
                source.records[index].span.copy(),
                source.records[index].message.copy(),
            )
        )


def check_sources(sources: List[ModuleSource]) -> StaticSemanticReport:
    var resolution = resolve_modules(sources)
    var report = StaticSemanticReport(resolution^)
    append_diagnostics(report.diagnostics, report.resolution.diagnostics)

    for module_index in range(len(report.resolution.modules)):
        var path = report.resolution.modules[module_index].path.copy()
        var source_index = -1
        for index in range(len(sources)):
            if normalized_module_path(sources[index].path.copy()) == path:
                source_index = index
                break
        if source_index < 0:
            continue

        var tree = parse_source(
            SourceFile(
                sources[source_index].id.copy(),
                sources[source_index].text.copy(),
            )
        )
        append_diagnostics(report.diagnostics, tree.lexed.layout.diagnostics)

        var flow = FlowChecker()
        flow.check_tree(tree)
        append_diagnostics(report.diagnostics, flow.types.diagnostics)

        var protocols = ProtocolChecker()
        protocols.check_module(
            tree,
            ModuleId(module_index),
            report.resolution,
        )
        append_diagnostics(report.diagnostics, protocols.diagnostics)

        var contracts = ContractChecker(path.copy())
        contracts.check_module(tree)
        append_diagnostics(report.diagnostics, contracts.diagnostics)

        report.modules.append(
            SemanticModuleReport(
                path^,
                ModuleId(module_index),
                len(flow.facts),
                len(protocols.protocols),
                len(contracts.summary.functions),
                len(contracts.summary.tests),
                contracts.summary.serialize(),
                contracts.summary.fingerprint(),
            )
        )

    return report^
