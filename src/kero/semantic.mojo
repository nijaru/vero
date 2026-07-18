from kero.borrow import analyze_borrows
from kero.channels import analyze_channels
from kero.closures import analyze_closures
from kero.cleanup import analyze_cleanup
from kero.arena import ModuleId
from kero.contracts import ContractChecker
from kero.effects import analyze_effects
from kero.expansion import expand_source
from kero.ffi import analyze_ffi
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.flow import FlowChecker
from kero.ownership import analyze_ownership
from kero.parser import parse_source
from kero.protocols import ProtocolChecker
from kero.resolver import ModuleSource, Resolution, normalized_module_path, resolve_modules
from kero.source import SourceFile
from kero.sync import analyze_sync
from kero.tasks import analyze_tasks


struct SemanticModuleReport(Movable):
    var path: String
    var module: ModuleId
    var flow_facts: Int
    var protocols: Int
    var functions: Int
    var tests: Int
    var api_summary: String
    var api_fingerprint: String
    var fact_counts: List[String]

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
        var fact_counts: List[String],
    ):
        self.path = path^
        self.module = module.copy()
        self.flow_facts = flow_facts
        self.protocols = protocols
        self.functions = functions
        self.tests = tests
        self.api_summary = api_summary^
        self.api_fingerprint = api_fingerprint^
        self.fact_counts = fact_counts^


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
                [],
            )
        )

    return report^


def check_complete_sources(sources: List[ModuleSource]) -> StaticSemanticReport:
    """Run every committed source-level semantic analyzer in pass order.

    `check_sources` remains the compatibility-facing static report. This
    stronger entry point is used by the seed compiler and is the boundary that
    the eventual Kero self-host must reproduce.
    """
    var report = check_sources(sources)
    for module_index in range(len(report.resolution.modules)):
        var path = report.resolution.modules[module_index].path.copy()
        var source_index = find_source_index(sources, path.copy())
        if source_index < 0:
            continue
        var source = SourceFile(
            sources[source_index].id.copy(),
            sources[source_index].text.copy(),
        )
        var tree = parse_source(source)
        var expansion = expand_source(source)
        var counts: List[String] = []
        counts.append(String("expansion.origins=") + String(len(expansion.origins)))

        var ownership = analyze_ownership(tree)
        append_diagnostics(report.diagnostics, ownership.diagnostics)
        counts.append(String("ownership.places=") + String(len(ownership.places)))
        counts.append(String("ownership.events=") + String(len(ownership.events)))
        counts.append(String("ownership.failures=") + String(len(ownership.failures)))

        var borrows = analyze_borrows(tree)
        append_diagnostics(report.diagnostics, borrows.diagnostics)
        counts.append(String("borrow.borrows=") + String(len(borrows.borrows)))
        counts.append(String("borrow.returns=") + String(len(borrows.returns)))
        counts.append(String("borrow.signatures=") + String(len(borrows.signatures)))

        var effects = analyze_effects(tree)
        append_diagnostics(report.diagnostics, effects.diagnostics)
        counts.append(String("effects.summaries=") + String(len(effects.summaries)))
        counts.append(String("effects.calls=") + String(len(effects.calls)))
        counts.append(String("effects.allocations=") + String(len(effects.allocations)))
        counts.append(String("effects.regions=") + String(len(effects.regions)))

        var closures = analyze_closures(tree)
        append_diagnostics(report.diagnostics, closures.diagnostics)
        counts.append(String("closures.callables=") + String(len(closures.closures)))
        counts.append(String("closures.captures=") + String(len(closures.captures)))
        counts.append(String("closures.calls=") + String(len(closures.calls)))

        var cleanup = analyze_cleanup(tree)
        append_diagnostics(report.diagnostics, cleanup.diagnostics)
        counts.append(String("cleanup.actions=") + String(len(cleanup.actions)))
        counts.append(String("cleanup.drops=") + String(len(cleanup.drops)))
        counts.append(String("cleanup.exits=") + String(len(cleanup.exits)))

        var tasks = analyze_tasks(tree)
        append_diagnostics(report.diagnostics, tasks.diagnostics)
        counts.append(String("tasks.tasks=") + String(len(tasks.tasks)))
        counts.append(String("tasks.captures=") + String(len(tasks.captures)))

        var channels = analyze_channels(tree)
        append_diagnostics(report.diagnostics, channels.diagnostics)
        counts.append(String("channels.channels=") + String(len(channels.channels)))
        counts.append(String("channels.operations=") + String(len(channels.operations)))
        counts.append(String("channels.cancellations=") + String(len(channels.cancellations)))

        var synchronization = analyze_sync(tree)
        append_diagnostics(report.diagnostics, synchronization.diagnostics)
        counts.append(String("sync.mutexes=") + String(len(synchronization.mutexes)))
        counts.append(String("sync.locks=") + String(len(synchronization.locks)))
        counts.append(String("sync.atomics=") + String(len(synchronization.atomics)))

        var ffi = analyze_ffi(tree)
        append_diagnostics(report.diagnostics, ffi.diagnostics)
        counts.append(String("ffi.declarations=") + String(len(ffi.declarations)))
        counts.append(String("ffi.facts=") + String(len(ffi.facts)))
        report.modules[module_index].fact_counts = counts^
    return report^


def find_source_index(sources: List[ModuleSource], path: String) -> Int:
    for index in range(len(sources)):
        if normalized_module_path(sources[index].path.copy()) == path:
            return index
    return -1
