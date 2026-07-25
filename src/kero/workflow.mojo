from kero.cli import command_plan, parse_cli, render_cli
from kero.compat import MigrationRule, plan_migration
from kero.lowering import LoweringTarget, analyze_lowering
from kero.parser import parse_source
from kero.resolver import ModuleSource
from kero.service import SemanticService
from kero.source import SourceFile, SourceId
from kero.test_runner import execute_test_sources


struct WorkflowStep(Movable):
    var name: String
    var status: String
    var detail: String

    def __init__(out self, var name: String, var status: String, var detail: String):
        self.name = name^
        self.status = status^
        self.detail = detail^


struct WorkflowReport(Movable):
    var steps: List[WorkflowStep]
    var parity: Bool
    var diagnostics: Int

    def __init__(out self):
        self.steps = []
        self.parity = True
        self.diagnostics = 0

    def is_valid(self) -> Bool:
        return self.parity and self.diagnostics == 0

    def explain(self) -> String:
        var result = String("")
        for index in range(len(self.steps)):
            result += self.steps[index].name + "=" + self.steps[index].status
            result += " " + self.steps[index].detail + "\n"
        result += "parity=" + String(self.parity) + " diagnostics=" + String(self.diagnostics)
        return result


def run_workflow(source_text: String) -> WorkflowReport:
    var report = WorkflowReport()
    var source = SourceFile(SourceId(2500), source_text.copy())
    var request = parse_cli([String("new"), String("--target=aarch64-apple-darwin")])
    add_step(report, String("new"), request.is_valid(), render_cli(request))

    var service = SemanticService()
    service.open_document(String("file:///workflow.kero"), source.text.copy(), 1)
    var checked = service.check(String("file:///workflow.kero"), 1)
    report.diagnostics += len(checked.diagnostics.records)
    add_step(report, String("check"), checked.is_valid(), checked.data.copy())
    var formatted = service.format(String("file:///workflow.kero"), 1)
    report.diagnostics += len(formatted.diagnostics.records)
    add_step(report, String("fmt"), formatted.is_valid(), String("batch formatter"))

    var test_sources: List[ModuleSource] = []
    test_sources.append(
        ModuleSource(String("workflow.kero"), SourceId(2500), source.text.copy())
    )
    var tests = execute_test_sources(test_sources^)
    report.diagnostics += len(tests.diagnostics.records)
    add_step(report, String("test"), tests.is_valid(), String(tests.passed) + " executed")

    var tree = parse_source(source)
    var target = LoweringTarget(
        String("mojo-mlir-v0"),
        True,
        True,
        True,
        True,
        True,
        True,
        True,
    )
    var lower = analyze_lowering(tree, target)
    report.diagnostics += len(lower.diagnostics.records)
    add_step(report, String("build"), lower.is_valid(), lower.explain())

    var build_request = parse_cli([String("build"), String("--message-format=json")])
    var human_request = parse_cli([String("build")])
    report.parity = build_request.is_valid() and human_request.is_valid()
    report.parity = report.parity and command_plan(build_request)[0] == command_plan(human_request)[0]
    add_step(report, String("run"), report.parity, String("CLI/LSP parity"))

    var rules: List[MigrationRule] = []
    var migration = plan_migration(source, String("0"), String("0"), rules)
    add_step(report, String("upgrade"), migration.is_valid(), String("no migration required"))
    return report^


def add_step(mut report: WorkflowReport, var name: String, valid: Bool, var detail: String):
    report.steps.append(
        WorkflowStep(name^, String("ok") if valid else String("error"), detail^)
    )
