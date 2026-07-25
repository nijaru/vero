from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.parser import parse_source
from kero.resolver import ModuleSource
from kero.runners import discover_runner_cases, make_runner_plan
from kero.runtime import execute_runtime
from kero.source import SourceFile, SourceSpan
from kero.syntax import SyntaxTree


struct TestExecutionRecord(Movable):
    var name: String
    var status: String
    var message: String
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var status: String,
        var message: String,
        var span: SourceSpan,
    ):
        self.name = name^
        self.status = status^
        self.message = message^
        self.span = span^


struct TestExecutionReport(Movable):
    var records: List[TestExecutionRecord]
    var passed: Int
    var failed: Int
    var unsupported: Int
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.records = []
        self.passed = 0
        self.failed = 0
        self.unsupported = 0
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return (
            self.failed == 0
            and self.unsupported == 0
            and len(self.diagnostics.records) == 0
        )

    def explain(self) -> String:
        var result = String("test: Kero seed runtime\n")
        result += "tests=" + String(len(self.records)) + "\n"
        result += "passed=" + String(self.passed) + "\n"
        result += "failed=" + String(self.failed) + "\n"
        result += "unsupported=" + String(self.unsupported) + "\n"
        for index in range(len(self.records)):
            result += "test=" + self.records[index].name
            result += " status=" + self.records[index].status
            result += " " + self.records[index].message + "\n"
        for index in range(len(self.diagnostics.records)):
            result += "diagnostic=" + self.diagnostics.records[index].code
            result += "@" + String(self.diagnostics.records[index].span.source.raw)
            result += ":" + String(self.diagnostics.records[index].span.start)
            result += ":" + String(self.diagnostics.records[index].span.end)
            result += " " + self.diagnostics.records[index].message + "\n"
        return result^


def execute_test_sources(sources: List[ModuleSource]) -> TestExecutionReport:
    var report = TestExecutionReport()
    for source_index in range(len(sources)):
        var source = SourceFile(
            sources[source_index].id.copy(),
            sources[source_index].text.copy(),
        )
        var tree = parse_source(source)
        var cases = discover_runner_cases(tree, sources[source_index].path.copy())
        var plan = make_runner_plan(
            sources[source_index].path.copy(),
            String("debug"),
            cases^
        )
        append_diagnostics(report.diagnostics, plan.diagnostics)
        if not plan.is_valid():
            report.failed += len(plan.diagnostics.records)
            continue
        for case_index in range(len(plan.cases)):
            var node_index = find_test_node(tree, plan.cases[case_index].span.start)
            if node_index < 0:
                add_test_diagnostic(
                    report,
                    String("T7001"),
                    plan.cases[case_index].span.copy(),
                    String("test declaration could not be located for execution"),
                )
                report.failed += 1
                continue
            if not supported_test_header(tree, node_index):
                add_test_diagnostic(
                    report,
                    String("T7002"),
                    tree.nodes[node_index].span.copy(),
                    String("preview test runner supports only bare test \"name\": headers"),
                )
                report.records.append(
                    TestExecutionRecord(
                        plan.cases[case_index].name.copy(),
                        String("unsupported"),
                        String("header is outside the preview test subset"),
                        tree.nodes[node_index].span.copy(),
                    )
                )
                report.unsupported += 1
                continue
            var entry = String("__kero_test_main_") + String(case_index)
            var transformed = transform_test_source(
                source.text.copy(),
                tree,
                node_index,
                entry.copy(),
            )
            var runtime_sources = copy_sources(sources)
            runtime_sources[source_index] = ModuleSource(
                sources[source_index].path.copy(),
                sources[source_index].id.copy(),
                transformed^
            )
            var execution = execute_runtime(runtime_sources^, entry.copy(), [])
            if execution.is_valid():
                report.passed += 1
                report.records.append(
                    TestExecutionRecord(
                        plan.cases[case_index].name.copy(),
                        String("passed"),
                        String("seed runtime"),
                        tree.nodes[node_index].span.copy(),
                    )
                )
            else:
                report.failed += 1
                append_diagnostics(report.diagnostics, execution.diagnostics)
                report.records.append(
                    TestExecutionRecord(
                        plan.cases[case_index].name.copy(),
                        String("failed"),
                        String("seed runtime diagnostics"),
                        tree.nodes[node_index].span.copy(),
                    )
                )
    return report^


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


def find_test_node(tree: SyntaxTree, start: Int) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "test_decl" and tree.nodes[index].span.start == start:
            return index
    return -1


def supported_test_header(tree: SyntaxTree, node_index: Int) -> Bool:
    var saw_test = False
    var saw_name = False
    for index in range(
        tree.nodes[node_index].first_token,
        tree.nodes[node_index].last_token + 1,
    ):
        if tree.lexed.tokens[index].kind == "NEWLINE":
            break
        if (
            tree.lexed.tokens[index].kind == "WHITESPACE"
            or tree.lexed.tokens[index].kind == "COMMENT"
        ):
            continue
        if tree.lexed.tokens[index].text == "test" and not saw_test:
            saw_test = True
        elif (
            tree.lexed.tokens[index].kind == "STRING"
            and saw_test
            and not saw_name
        ):
            saw_name = True
        elif tree.lexed.tokens[index].text == ":" and saw_name:
            return saw_test
        else:
            return False
    return False


def transform_test_source(
    source: String,
    tree: SyntaxTree,
    node_index: Int,
    entry: String,
) -> String:
    var start = line_start(source, tree.nodes[node_index].span.start)
    var header_end = tree.nodes[node_index].span.start
    while header_end < source.byte_length() and String(source[byte=header_end]) != "\n":
        header_end += 1
    var result = String(source[byte=0 : start])
    result += "fn " + entry + "():"
    result += String(source[byte=header_end :])
    return result^


def line_start(source: String, offset: Int) -> Int:
    var result = offset
    while result > 0 and String(source[byte=result - 1]) != "\n":
        result -= 1
    return result


def add_test_diagnostic(
    mut report: TestExecutionReport,
    code: String,
    span: SourceSpan,
    message: String,
):
    report.diagnostics.add(Diagnostic(code.copy(), span.copy(), message.copy()))


def append_diagnostics(mut target: DiagnosticBag, source: DiagnosticBag):
    for index in range(len(source.records)):
        target.add(
            Diagnostic(
                source.records[index].code.copy(),
                source.records[index].span.copy(),
                source.records[index].message.copy(),
            )
        )
