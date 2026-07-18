from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct LoweringTarget(Movable):
    var name: String
    var preserve_origin: Bool
    var preserve_ownership: Bool
    var preserve_aliasing: Bool
    var preserve_effects: Bool
    var preserve_tasks: Bool
    var preserve_numeric: Bool
    var preserve_c_layout: Bool

    def __init__(
        out self,
        var name: String,
        preserve_origin: Bool,
        preserve_ownership: Bool,
        preserve_aliasing: Bool,
        preserve_effects: Bool,
        preserve_tasks: Bool,
        preserve_numeric: Bool,
        preserve_c_layout: Bool,
    ):
        self.name = name^
        self.preserve_origin = preserve_origin
        self.preserve_ownership = preserve_ownership
        self.preserve_aliasing = preserve_aliasing
        self.preserve_effects = preserve_effects
        self.preserve_tasks = preserve_tasks
        self.preserve_numeric = preserve_numeric
        self.preserve_c_layout = preserve_c_layout


struct LoweringRequirement(Movable):
    var operation: String
    var category: String
    var preserved: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var operation: String,
        var category: String,
        preserved: Bool,
        var span: SourceSpan,
    ):
        self.operation = operation^
        self.category = category^
        self.preserved = preserved
        self.span = span^


struct LoweringReport(Movable):
    var target: String
    var requirements: List[LoweringRequirement]
    var diagnostics: DiagnosticBag

    def __init__(out self, var target: String):
        self.target = target^
        self.requirements = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "target=" + self.target + "\n"
        for index in range(len(self.requirements)):
            result += self.requirements[index].operation
            result += "="
            if self.requirements[index].preserved:
                result += "preserved\n"
            else:
                result += "rejected\n"
        return result

    def check_tree(mut self, tree: SyntaxTree, target: LoweringTarget):
        var source_span = tree.nodes[0].span.copy()
        self.require(
            String("origin.anchor"),
            String("origins"),
            True,
            target.preserve_origin,
            source_span.copy(),
        )
        var has_ownership = has_any(tree.lexed.tokens, "consume", "owned", "mut", "MaybeUninit")
        var has_regions = has_any(tree.lexed.tokens, "region", "MaybeUninit")
        var has_drops = has_any(tree.lexed.tokens, "defer", "errdefer", "Drop", "MaybeUninit")
        var has_aliasing = has_any(tree.lexed.tokens, "Span", "borrow", "split_at_mut")
        var has_effects = has_any(tree.lexed.tokens, "async", "unsafe", "extern", "no_alloc")
        var has_tasks = has_any(tree.lexed.tokens, "TaskGroup", "spawn", "async", "Channel")
        var has_channels = has_any(tree.lexed.tokens, "Channel", "send", "recv")
        var has_foreign = has_any(tree.lexed.tokens, "extern", "export")
        var has_numeric = has_any(tree.lexed.tokens, "cast", "try_cast", "strict")
        var has_c_layout = has_any(tree.lexed.tokens, "c_layout", "extern", "export")

        if has_ownership:
            self.require(
                String("region.enter"),
                String("ownership"),
                has_regions,
                target.preserve_ownership,
                source_span.copy(),
            )
        if has_drops:
            self.require(
                String("drop"),
                String("ownership"),
                True,
                target.preserve_ownership,
                source_span.copy(),
            )
        if has_aliasing:
            self.require(
                String("aliasing.contract"),
                String("aliasing"),
                True,
                target.preserve_aliasing,
                source_span.copy(),
            )
        if has_effects:
            self.require(
                String("effect.require"),
                String("effects"),
                True,
                target.preserve_effects,
                source_span.copy(),
            )
        if has_tasks:
            self.require(
                String("task.transfer"),
                String("tasks"),
                True,
                target.preserve_tasks,
                source_span.copy(),
            )
            self.require(
                String("task.join"),
                String("tasks"),
                has_any(tree.lexed.tokens, "join", "await"),
                target.preserve_tasks,
                source_span.copy(),
            )
        if has_channels:
            self.require(
                String("channel.commit"),
                String("channels"),
                True,
                target.preserve_tasks,
                source_span.copy(),
            )
        if has_numeric:
            self.require(
                String("numeric.strict"),
                String("numeric"),
                True,
                target.preserve_numeric,
                source_span.copy(),
            )
        if has_foreign:
            self.require(
                String("foreign.call"),
                String("foreign"),
                True,
                target.preserve_c_layout and target.preserve_origin,
                source_span.copy(),
            )
        if has_c_layout:
            self.require(
                String("c.layout"),
                String("foreign"),
                True,
                target.preserve_c_layout,
                source_span.copy(),
            )

    def require(
        mut self,
        var operation: String,
        var category: String,
        required: Bool,
        preserved: Bool,
        var span: SourceSpan,
    ):
        if not required:
            return
        self.requirements.append(
            LoweringRequirement(operation^, category^, preserved, span.copy())
        )
        if not preserved:
            self.diagnostics.add(
                Diagnostic(
                    "B4001",
                    span^,
                    "selected lowering target cannot preserve a required Kero fact",
                )
            )


def has_any(tokens: List[SyntaxToken], first: String, second: String, third: String = "", fourth: String = "") -> Bool:
    return (
        has_token(tokens, first)
        or has_token(tokens, second)
        or has_token(tokens, third)
        or has_token(tokens, fourth)
    )


def has_token(tokens: List[SyntaxToken], text: String) -> Bool:
    if text.byte_length() == 0:
        return False
    for index in range(len(tokens)):
        if tokens[index].text == text:
            return True
    return False


def analyze_lowering(tree: SyntaxTree, target: LoweringTarget) -> LoweringReport:
    var report = LoweringReport(target.name.copy())
    report.check_tree(tree, target)
    return report^
