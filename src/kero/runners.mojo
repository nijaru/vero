from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceId, SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct RunnerCase(Movable):
    var name: String
    var kind: String
    var source: String
    var target: String
    var seed: String
    var correctness: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var kind: String,
        var source: String,
        var target: String,
        var seed: String,
        correctness: Bool,
        var span: SourceSpan,
    ):
        self.name = name^
        self.kind = kind^
        self.source = source^
        self.target = target^
        self.seed = seed^
        self.correctness = correctness
        self.span = span^


struct RunnerResult(Movable):
    var name: String
    var kind: String
    var status: String
    var message: String
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var kind: String,
        var status: String,
        var message: String,
        var span: SourceSpan,
    ):
        self.name = name^
        self.kind = kind^
        self.status = status^
        self.message = message^
        self.span = span^


struct RunnerPlan(Movable):
    var target: String
    var profile: String
    var cases: List[RunnerCase]
    var diagnostics: DiagnosticBag

    def __init__(out self, var target: String, var profile: String):
        self.target = target^
        self.profile = profile^
        self.cases = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "target=" + self.target + " profile=" + self.profile + "\n"
        for index in range(len(self.cases)):
            result += self.cases[index].kind + ":" + self.cases[index].name
            result += " seed=" + self.cases[index].seed + "\n"
        return result


def discover_runner_cases(tree: SyntaxTree, source_name: String) -> List[RunnerCase]:
    var cases: List[RunnerCase] = []
    for node in range(1, len(tree.nodes)):
        if tree.nodes[node].kind != "test_decl":
            continue
        var start = tree.nodes[node].first_token
        var end = tree.nodes[node].last_token
        var name = first_string(tree.lexed.tokens, start, end)
        if name == "":
            name = "test@" + String(start)
        cases.append(
            RunnerCase(
                name.copy(),
                String("unit"),
                source_name.copy(),
                String(""),
                String("0"),
                True,
                tree.nodes[node].span.copy(),
            )
        )
    return cases^


def make_runner_plan(
    target: String,
    profile: String,
    var cases: List[RunnerCase],
) -> RunnerPlan:
    var plan = RunnerPlan(target.copy(), profile.copy())
    sort_cases(cases)
    for index in range(len(cases)):
        if index > 0 and cases[index].name == cases[index - 1].name:
            plan.diagnostics.add(
                Diagnostic(
                    "R5001",
                    cases[index].span.copy(),
                    "duplicate runner case name",
                )
            )
        var item = copy_case(cases[index])
        if item.kind == "benchmark":
            item.correctness = False
        plan.cases.append(item^)
    return plan^


def plan_results(plan: RunnerPlan) -> List[RunnerResult]:
    var results: List[RunnerResult] = []
    for index in range(len(plan.cases)):
        var status = String("planned")
        var message = String("execution delegated to the configured runner")
        if plan.cases[index].kind == "benchmark":
            message = String("benchmark is measured separately from correctness")
        results.append(
            RunnerResult(
                plan.cases[index].name.copy(),
                plan.cases[index].kind.copy(),
                status^,
                message^,
                plan.cases[index].span.copy(),
            )
        )
    return results^


def sort_cases(mut cases: List[RunnerCase]):
    for index in range(len(cases)):
        var smallest = index
        for candidate in range(index + 1, len(cases)):
            if cases[candidate].name < cases[smallest].name:
                smallest = candidate
        if smallest != index:
            var value = copy_case(cases[index])
            cases[index] = copy_case(cases[smallest])
            cases[smallest] = value^


def copy_case(item: RunnerCase) -> RunnerCase:
    return RunnerCase(
        item.name.copy(),
        item.kind.copy(),
        item.source.copy(),
        item.target.copy(),
        item.seed.copy(),
        item.correctness,
        item.span.copy(),
    )


def first_string(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    for index in range(start, end + 1):
        if tokens[index].kind == "STRING":
            return tokens[index].text.copy()
    return String("")
