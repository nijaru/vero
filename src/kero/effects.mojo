from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct AllocationFact(Movable):
    var function: String
    var call: String
    var binding: String
    var fallible: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var call: String,
        var binding: String,
        fallible: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.call = call^
        self.binding = binding^
        self.fallible = fallible
        self.span = span^


struct EffectCall(Movable):
    var caller: String
    var callee: String
    var binding: String
    var span: SourceSpan

    def __init__(
        out self,
        var caller: String,
        var callee: String,
        var binding: String,
        var span: SourceSpan,
    ):
        self.caller = caller^
        self.callee = callee^
        self.binding = binding^
        self.span = span^


struct EffectSummary(Movable):
    var name: String
    var may_allocate: Bool
    var verified_no_alloc: Bool
    var assumed_no_alloc: Bool
    var unsafe: Bool
    var requires_unsafe: Bool
    var fallible_allocations: Int
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        may_allocate: Bool,
        verified_no_alloc: Bool,
        assumed_no_alloc: Bool,
        unsafe: Bool,
        requires_unsafe: Bool,
        fallible_allocations: Int,
        var span: SourceSpan,
    ):
        self.name = name^
        self.may_allocate = may_allocate
        self.verified_no_alloc = verified_no_alloc
        self.assumed_no_alloc = assumed_no_alloc
        self.unsafe = unsafe
        self.requires_unsafe = requires_unsafe
        self.fallible_allocations = fallible_allocations
        self.span = span^


def find_text(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    text: String,
) -> Int:
    var current = start
    while current <= end:
        if tokens[current].text == text:
            return current
        current += 1
    return -1


def next_nontrivia(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    var current = start
    while current <= end:
        if (
            tokens[current].kind != "WHITESPACE"
            and tokens[current].kind != "COMMENT"
            and tokens[current].kind != "NEWLINE"
            and tokens[current].kind != "INDENT"
            and tokens[current].kind != "DEDENT"
        ):
            return current
        current += 1
    return -1


def next_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    var current = start
    while current <= end:
        if tokens[current].kind == "WORD":
            return current
        current += 1
    return -1


def matching_close(tokens: List[SyntaxToken], open: Int, end: Int) -> Int:
    var depth = 0
    var current = open
    while current <= end:
        if tokens[current].text == "(":
            depth += 1
        elif tokens[current].text == ")":
            depth -= 1
            if depth == 0:
                return current
        current += 1
    return -1


def declaration_name(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var fn_keyword = find_text(tokens, start, end, "fn")
    if fn_keyword < 0:
        return String("")
    var name = next_word(tokens, fn_keyword + 1, end)
    if name < 0:
        return String("")
    return tokens[name].text.copy()


def header_end(tree: SyntaxTree, node: Int) -> Int:
    var current = tree.nodes[node].first_token
    while current <= tree.nodes[node].last_token:
        if (
            tree.lexed.tokens[current].kind == "NEWLINE"
            or tree.lexed.tokens[current].kind == "INDENT"
        ):
            return current - 1
        current += 1
    return tree.nodes[node].last_token


def find_child(tree: SyntaxTree, parent: Int, kind: String) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def has_preceding_attribute(tree: SyntaxTree, function: Int, text: String) -> Bool:
    var previous = function - 1
    while previous > 0:
        if tree.nodes[previous].kind != "attribute":
            return False
        var attribute_text = find_text(
            tree.lexed.tokens,
            tree.nodes[previous].first_token,
            tree.nodes[previous].last_token,
            text,
        )
        if attribute_text >= 0:
            return True
        previous -= 1
    return False


def is_call_keyword(text: String) -> Bool:
    return (
        text == "if"
        or text == "for"
        or text == "while"
        or text == "match"
        or text == "return"
        or text == "let"
        or text == "var"
        or text == "unsafe"
    )


def is_allocator_call(text: String) -> Bool:
    return (
        text == "new"
        or text == "try_new"
        or text == "with_capacity"
        or text == "try_with_capacity"
        or text == "reserve"
        or text == "try_reserve"
        or text == "clone"
    )


def is_fallible_allocator(text: String) -> Bool:
    return (
        text == "try_new"
        or text == "try_with_capacity"
        or text == "try_reserve"
    )


def binding_name(tree: SyntaxTree, node: Int) -> String:
    var keyword = next_word(
        tree.lexed.tokens,
        tree.nodes[node].first_token,
        tree.nodes[node].last_token,
    )
    if keyword < 0:
        return String("")
    var equals = find_text(
        tree.lexed.tokens,
        keyword + 1,
        tree.nodes[node].last_token,
        "=",
    )
    if equals < 0:
        return String("")
    var name = next_word(tree.lexed.tokens, keyword + 1, equals - 1)
    if name < 0:
        return String("")
    return tree.lexed.tokens[name].text.copy()


struct EffectReport(Movable):
    var summaries: List[EffectSummary]
    var calls: List[EffectCall]
    var allocations: List[AllocationFact]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.summaries = []
        self.calls = []
        self.allocations = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def find_summary(self, name: String) -> Int:
        for index in range(len(self.summaries)):
            if self.summaries[index].name == name:
                return index
        return -1

    def check_tree(mut self, tree: SyntaxTree):
        self.collect_summaries(tree)
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var name = declaration_name(
                tree.lexed.tokens,
                tree.nodes[node].first_token,
                tree.nodes[node].last_token,
            )
            var function = self.find_summary(name)
            if function < 0:
                continue
            var suite = find_child(tree, node, "suite")
            if suite >= 0:
                self.scan_suite(tree, suite, function)
        self.propagate_calls()
        self.validate_calls()

    def collect_summaries(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var start = tree.nodes[node].first_token
            var end = header_end(tree, node)
            var name = declaration_name(tree.lexed.tokens, start, end)
            if name == "":
                continue
            var verified_no_alloc = has_preceding_attribute(tree, node, "no_alloc")
            var assumed_no_alloc = has_preceding_attribute(
                tree,
                node,
                "assume_no_alloc",
            )
            self.summaries.append(
                EffectSummary(
                    name^,
                    False,
                    verified_no_alloc,
                    assumed_no_alloc,
                    False,
                    False,
                    0,
                    tree.nodes[node].span.copy(),
                )
            )

    def scan_suite(mut self, tree: SyntaxTree, suite: Int, function: Int):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].parent != suite:
                continue
            var binding = String("")
            if (
                tree.nodes[node].kind == "let_stmt"
                or tree.nodes[node].kind == "let_else_stmt"
                or tree.nodes[node].kind == "var_stmt"
            ):
                binding = binding_name(tree, node)
            self.scan_node(tree, node, function, binding.copy())
            var nested_suite = find_child(tree, node, "suite")
            if nested_suite >= 0:
                self.scan_suite(tree, nested_suite, function)

    def scan_node(
        mut self,
        tree: SyntaxTree,
        node: Int,
        function: Int,
        binding: String,
    ):
        var start = tree.nodes[node].first_token
        var end = tree.nodes[node].last_token
        for index in range(start, end + 1):
            var text = tree.lexed.tokens[index].text
            if text == "unsafe":
                self.summaries[function].unsafe = True
            if tree.lexed.tokens[index].kind != "WORD" or is_call_keyword(text):
                continue
            var open = next_nontrivia(tree.lexed.tokens, index + 1, end)
            if open < 0 or tree.lexed.tokens[open].text != "(":
                continue
            self.calls.append(
                EffectCall(
                    self.summaries[function].name.copy(),
                    text.copy(),
                    binding.copy(),
                    tree.lexed.tokens[index].span.copy(),
                )
            )
            if is_allocator_call(text):
                var fallible = is_fallible_allocator(text)
                self.summaries[function].may_allocate = True
                if fallible:
                    self.summaries[function].fallible_allocations += 1
                self.allocations.append(
                    AllocationFact(
                        self.summaries[function].name.copy(),
                        text.copy(),
                        binding.copy(),
                        fallible,
                        tree.lexed.tokens[index].span.copy(),
                    )
                )

    def propagate_calls(mut self):
        for _ in range(len(self.summaries) + 1):
            var changed = False
            for call_index in range(len(self.calls)):
                var caller = self.find_summary(self.calls[call_index].caller)
                var callee = self.find_summary(self.calls[call_index].callee)
                if caller < 0 or callee < 0:
                    continue
                if self.summaries[callee].may_allocate and not self.summaries[caller].may_allocate:
                    self.summaries[caller].may_allocate = True
                    changed = True
            if not changed:
                return

    def validate_calls(mut self):
        for call_index in range(len(self.calls)):
            var caller = self.find_summary(self.calls[call_index].caller)
            var callee = self.find_summary(self.calls[call_index].callee)
            if caller < 0:
                continue
            if callee < 0:
                if (
                    self.summaries[caller].verified_no_alloc
                    and not is_allocator_call(self.calls[call_index].callee)
                ):
                    self.diagnostics.add(
                        Diagnostic(
                            "E1105",
                            self.calls[call_index].span.copy(),
                            "unknown call has unverified effects in @no_alloc code",
                        )
                    )
                continue
            if self.summaries[caller].verified_no_alloc and self.summaries[callee].may_allocate:
                self.diagnostics.add(
                    Diagnostic(
                        "E1101",
                        self.calls[call_index].span.copy(),
                        "allocation is forbidden in @no_alloc code",
                    )
                )
            if self.summaries[callee].assumed_no_alloc:
                self.summaries[caller].requires_unsafe = True
                if not self.summaries[caller].unsafe:
                    self.diagnostics.add(
                        Diagnostic(
                            "E1106",
                            self.calls[call_index].span.copy(),
                            "@assume_no_alloc calls require an unsafe boundary",
                        )
                    )

        for allocation_index in range(len(self.allocations)):
            var caller = self.find_summary(self.allocations[allocation_index].function)
            if caller >= 0 and self.summaries[caller].verified_no_alloc:
                self.diagnostics.add(
                    Diagnostic(
                        "E1101",
                        self.allocations[allocation_index].span.copy(),
                        "allocation is forbidden in @no_alloc code",
                    )
                )


def analyze_effects(tree: SyntaxTree) -> EffectReport:
    var report = EffectReport()
    report.check_tree(tree)
    return report^
