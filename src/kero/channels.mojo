from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct ChannelFact(Movable):
    var function: String
    var binding: String
    var element_type: String
    var capacity: String
    var send: Bool
    var valid: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var binding: String,
        var element_type: String,
        var capacity: String,
        send: Bool,
        valid: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.binding = binding^
        self.element_type = element_type^
        self.capacity = capacity^
        self.send = send
        self.valid = valid
        self.span = span^


struct ChannelOpFact(Movable):
    var function: String
    var endpoint: String
    var operation: String
    var value: String
    var commit: String
    var on_cancel: String
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var endpoint: String,
        var operation: String,
        var value: String,
        var commit: String,
        var on_cancel: String,
        var span: SourceSpan,
    ):
        self.function = function^
        self.endpoint = endpoint^
        self.operation = operation^
        self.value = value^
        self.commit = commit^
        self.on_cancel = on_cancel^
        self.span = span^


struct CancellationFact(Movable):
    var function: String
    var token: String
    var operation: String
    var linked_to: String
    var causal: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var token: String,
        var operation: String,
        var linked_to: String,
        causal: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.token = token^
        self.operation = operation^
        self.linked_to = linked_to^
        self.causal = causal
        self.span = span^


struct ChannelReport(Movable):
    var channels: List[ChannelFact]
    var operations: List[ChannelOpFact]
    var cancellations: List[CancellationFact]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.channels = []
        self.operations = []
        self.cancellations = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def check_tree(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var suite = find_child(tree, node, "suite")
            if suite < 0:
                continue
            var function = function_name(tree, node)
            var header_start = tree.nodes[node].first_token
            var header_end_index = header_end(tree, node)
            var cancel_declared = has_token(
                tree.lexed.tokens,
                header_start,
                header_end_index,
                "cancel",
            ) and has_token(
                tree.lexed.tokens,
                header_start,
                header_end_index,
                "Cancellation",
            )
            self.check_function(
                tree,
                function^,
                tree.nodes[suite].first_token,
                tree.nodes[suite].last_token,
                cancel_declared,
            )

    def check_function(
        mut self,
        tree: SyntaxTree,
        function: String,
        start: Int,
        end: Int,
        cancel_declared: Bool,
    ):
        var index = start
        while index <= end:
            var line_start = line_start_index(tree.lexed.tokens, index, start)
            var line_end = line_end_index(tree.lexed.tokens, index, end)
            if index != line_start:
                index = line_end + 1
                continue
            self.check_channel_creation(tree, function.copy(), line_start, line_end)
            self.check_channel_operation(tree, function.copy(), line_start, line_end)
            self.check_cancellation(
                tree,
                function.copy(),
                line_start,
                line_end,
                cancel_declared,
            )
            index = line_end + 1

    def check_channel_creation(
        mut self,
        tree: SyntaxTree,
        function: String,
        start: Int,
        end: Int,
    ):
        var channel = find_word(tree.lexed.tokens, start, end, "Channel")
        if channel < 0:
            return
        var open = next_nontrivia(tree.lexed.tokens, channel + 1, end)
        if open < 0 or tree.lexed.tokens[open].text != "[":
            return
        var element = next_word(tree.lexed.tokens, open + 1, end)
        if element < 0:
            return
        var new_index = find_word(tree.lexed.tokens, open + 1, end, "new")
        var try_new = find_word(tree.lexed.tokens, open + 1, end, "try_new")
        if new_index < 0 and try_new < 0:
            return
        var binding = binding_before_equals(tree.lexed.tokens, start, channel)
        var capacity = String("")
        var capacity_index = find_word(tree.lexed.tokens, channel + 1, end, "capacity")
        if capacity_index >= 0:
            var capacity_value = next_nontrivia(tree.lexed.tokens, capacity_index + 1, end)
            if capacity_value >= 0 and tree.lexed.tokens[capacity_value].text == ":":
                capacity_value = next_nontrivia(tree.lexed.tokens, capacity_value + 1, end)
            if capacity_value >= 0:
                capacity = tree.lexed.tokens[capacity_value].text.copy()
        var element_type = tree.lexed.tokens[element].text.copy()
        var send = channel_send_type(element_type)
        var valid = send
        self.channels.append(
            ChannelFact(
                function.copy(),
                binding^,
                element_type^,
                capacity^,
                send,
                valid,
                tree.lexed.tokens[channel].span.copy(),
            )
        )
        if not send:
            self.diagnostics.add(
                Diagnostic(
                    "H3001",
                    tree.lexed.tokens[channel].span.copy(),
                    "channel elements must be Send and cannot carry borrows or raw handles",
                )
            )

    def check_channel_operation(
        mut self,
        tree: SyntaxTree,
        function: String,
        start: Int,
        end: Int,
    ):
        var operations = [
            String("send"),
            String("try_send"),
            String("recv"),
            String("clone"),
            String("close"),
        ]
        for operation_index in range(len(operations)):
            var operation = operations[operation_index].copy()
            var op = find_word(tree.lexed.tokens, start, end, operation)
            if op < 0:
                continue
            var dot = previous_nontrivia(tree.lexed.tokens, op - 1, start)
            var endpoint = String("")
            if dot >= start and tree.lexed.tokens[dot].text == ".":
                var owner = previous_nontrivia(tree.lexed.tokens, dot - 1, start)
                if owner >= start:
                    endpoint = tree.lexed.tokens[owner].text.copy()
            var value = String("")
            var open = next_nontrivia(tree.lexed.tokens, op + 1, end)
            if open >= 0 and tree.lexed.tokens[open].text == "(":
                var value_word = next_word(tree.lexed.tokens, open + 1, end)
                if value_word >= 0:
                    value = tree.lexed.tokens[value_word].text.copy()
            var commit = String("none")
            var on_cancel = String("none")
            if operation == "send" or operation == "try_send":
                commit = String("send")
                on_cancel = String("return_value")
                if has_word(tree.lexed.tokens, start, op, "borrow") or has_word(
                    tree.lexed.tokens,
                    start,
                    op,
                    "Span",
                ):
                    self.diagnostics.add(
                        Diagnostic(
                            "H3004",
                            tree.lexed.tokens[op].span.copy(),
                            "channel sends cannot transfer a borrowed value",
                        )
                    )
            elif operation == "recv":
                commit = String("receive")
                on_cancel = String("leave_queued")
            elif operation == "close":
                commit = String("shutdown")
                on_cancel = String("drain")
            self.operations.append(
                ChannelOpFact(
                    function.copy(),
                    endpoint^,
                    operation^,
                    value^,
                    commit^,
                    on_cancel^,
                    tree.lexed.tokens[op].span.copy(),
                )
            )

    def check_cancellation(
        mut self,
        tree: SyntaxTree,
        function: String,
        start: Int,
        end: Int,
        declared: Bool,
    ):
        var operations = [String("link"), String("request"), String("check")]
        for operation_index in range(len(operations)):
            var operation = operations[operation_index].copy()
            var op = find_word(tree.lexed.tokens, start, end, operation)
            if op < 0:
                continue
            var dot = previous_nontrivia(tree.lexed.tokens, op - 1, start)
            var token = String("")
            if dot >= start and tree.lexed.tokens[dot].text == ".":
                var owner = previous_nontrivia(tree.lexed.tokens, dot - 1, start)
                if owner >= start:
                    token = tree.lexed.tokens[owner].text.copy()
            if token == "":
                continue
            var is_check = operation == "check"
            var linked_to = String("")
            if operation == "link":
                var open = next_nontrivia(tree.lexed.tokens, op + 1, end)
                if open >= 0 and tree.lexed.tokens[open].text == "(":
                    var parent = next_word(tree.lexed.tokens, open + 1, end)
                    if parent >= 0:
                        linked_to = tree.lexed.tokens[parent].text.copy()
            var causal = has_word(tree.lexed.tokens, start, end, "join")
            self.cancellations.append(
                CancellationFact(
                    function.copy(),
                    token^,
                    operation^,
                    linked_to^,
                    causal,
                    tree.lexed.tokens[op].span.copy(),
                )
            )
            if not declared:
                self.diagnostics.add(
                    Diagnostic(
                        "H3002",
                        tree.lexed.tokens[op].span.copy(),
                        "cancellation operations require a declared Cancellation provider",
                    )
                )
            if is_check and not has_token(tree.lexed.tokens, op, end, "?"):
                self.diagnostics.add(
                    Diagnostic(
                        "H3003",
                        tree.lexed.tokens[op].span.copy(),
                        "cancellation observation must propagate or handle Cancelled",
                    )
                )


def find_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def has_token(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return find_text(tokens, start, end, text) >= 0


def find_word(tokens: List[SyntaxToken], start: Int, end: Int, word: String) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD" and tokens[index].text == word:
            return index
    return -1


def has_word(tokens: List[SyntaxToken], start: Int, end: Int, word: String) -> Bool:
    return find_word(tokens, start, end, word) >= 0


def next_nontrivia(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind != "WHITESPACE" and tokens[index].kind != "COMMENT":
            return index
    return -1


def previous_nontrivia(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    if start < end:
        return -1
    for index in range(start, end - 1, -1):
        if tokens[index].kind != "WHITESPACE" and tokens[index].kind != "COMMENT":
            return index
    return -1


def next_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD":
            return index
    return -1


def line_start_index(tokens: List[SyntaxToken], index: Int, floor: Int) -> Int:
    var cursor = index
    while cursor > floor:
        if tokens[cursor - 1].kind == "NEWLINE":
            break
        cursor -= 1
    return cursor


def line_end_index(tokens: List[SyntaxToken], index: Int, ceiling: Int) -> Int:
    var cursor = index
    while cursor < ceiling:
        if tokens[cursor].kind == "NEWLINE":
            return cursor
        cursor += 1
    return ceiling


def binding_before_equals(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var equals = find_text(tokens, start, end, "=")
    if equals < 0:
        return String("")
    var binding = previous_nontrivia(tokens, equals - 1, start)
    if binding >= start:
        return tokens[binding].text.copy()
    return String("")


def function_name(tree: SyntaxTree, node: Int) -> String:
    var start = tree.nodes[node].first_token
    var end = header_end(tree, node)
    var fn_index = find_word(tree.lexed.tokens, start, end, "fn")
    if fn_index >= 0:
        var name = next_word(tree.lexed.tokens, fn_index + 1, end)
        if name >= 0:
            return tree.lexed.tokens[name].text.copy()
    return String("")


def header_end(tree: SyntaxTree, node: Int) -> Int:
    for index in range(tree.nodes[node].first_token, tree.nodes[node].last_token + 1):
        if tree.lexed.tokens[index].kind == "NEWLINE":
            return index - 1
    return tree.nodes[node].last_token


def find_child(tree: SyntaxTree, parent: Int, kind: String) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def type_argument(tokens: List[SyntaxToken], type_index: Int, end: Int) -> String:
    var open = next_nontrivia(tokens, type_index + 1, end)
    if open < 0 or tokens[open].text != "[":
        return String("")
    var element = next_word(tokens, open + 1, end)
    if element >= 0:
        return tokens[element].text.copy()
    return String("")


def channel_send_type(element_type: String) -> Bool:
    return (
        element_type != "RawPtr"
        and element_type != "Span"
        and element_type != "Region"
        and element_type != "Weak"
        and element_type != "ForeignHandle"
    )


def analyze_channels(tree: SyntaxTree) -> ChannelReport:
    var report = ChannelReport()
    report.check_tree(tree)
    return report^
