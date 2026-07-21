from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct MutexFact(Movable):
    var function: String
    var binding: String
    var value_type: String
    var send: Bool
    var sync: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var binding: String,
        var value_type: String,
        send: Bool,
        sync: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.binding = binding^
        self.value_type = value_type^
        self.send = send
        self.sync = sync
        self.span = span^


struct AtomicFact(Movable):
    var function: String
    var binding: String
    var operation: String
    var order: String
    var valid: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var binding: String,
        var operation: String,
        var order: String,
        valid: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.binding = binding^
        self.operation = operation^
        self.order = order^
        self.valid = valid
        self.span = span^


struct MutexCall(Movable):
    var function: String
    var mutex: String
    var suspends: Bool
    var escapes: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var mutex: String,
        suspends: Bool,
        escapes: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.mutex = mutex^
        self.suspends = suspends
        self.escapes = escapes
        self.span = span^


struct SyncReport(Movable):
    var mutexes: List[MutexFact]
    var locks: List[MutexCall]
    var atomics: List[AtomicFact]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.mutexes = []
        self.locks = []
        self.atomics = []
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
            var start = tree.nodes[suite].first_token
            var end = tree.nodes[suite].last_token
            var index = start
            while index <= end:
                var line_start = line_start_index(tree.lexed.tokens, index, start)
                var line_end = line_end_index(tree.lexed.tokens, index, end)
                if index != line_start:
                    index = line_end + 1
                    continue
                if find_word(tree.lexed.tokens, line_start, line_end, "with_lock") >= 0:
                    line_end = extend_suite_end(tree.lexed.tokens, line_end, end)
                self.check_mutex(tree, function.copy(), line_start, line_end)
                self.check_atomics(tree, function.copy(), line_start, line_end)
                index = line_end + 1

    def check_mutex(
        mut self,
        tree: SyntaxTree,
        function: String,
        start: Int,
        end: Int,
    ):
        var mutex_type = find_word(tree.lexed.tokens, start, end, "Mutex")
        if mutex_type >= 0:
            var binding = binding_before_type(tree.lexed.tokens, start, mutex_type)
            var value_type = type_argument(tree.lexed.tokens, mutex_type, end)
            var send = send_type(value_type)
            var sync = send
            self.mutexes.append(
                MutexFact(
                    function.copy(),
                    binding^,
                    value_type^,
                    send,
                    sync,
                    tree.lexed.tokens[mutex_type].span.copy(),
                )
            )
            if not sync:
                self.diagnostics.add(
                    Diagnostic(
                        "S3003",
                        tree.lexed.tokens[mutex_type].span.copy(),
                        "Mutex is Sync only when its value is Send",
                    )
                )

        var lock = find_word(tree.lexed.tokens, start, end, "with_lock")
        if lock < 0:
            return
        var dot = previous_nontrivia(tree.lexed.tokens, lock - 1, start)
        var owner = String("")
        if dot >= start and tree.lexed.tokens[dot].text == ".":
            var owner_index = previous_nontrivia(tree.lexed.tokens, dot - 1, start)
            if owner_index >= start:
                owner = tree.lexed.tokens[owner_index].text.copy()
        var suspends = has_word(tree.lexed.tokens, lock + 1, end, "await")
        var escapes = returned_binding(tree.lexed.tokens, lock + 1, end, "view")
        self.locks.append(
            MutexCall(
                function.copy(),
                owner^,
                suspends,
                escapes,
                tree.lexed.tokens[lock].span.copy(),
            )
        )
        if suspends:
            self.diagnostics.add(
                Diagnostic(
                    "S3001",
                    tree.lexed.tokens[lock].span.copy(),
                    "Mutex.with_lock callback cannot suspend while holding the lock",
                )
            )
        if escapes:
            self.diagnostics.add(
                Diagnostic(
                    "S3002",
                    tree.lexed.tokens[lock].span.copy(),
                    "mutable lock view cannot escape its with_lock callback",
                )
            )

    def check_atomics(
        mut self,
        tree: SyntaxTree,
        function: String,
        start: Int,
        end: Int,
    ):
        var operations = [
            String("load"),
            String("store"),
            String("fetch_add"),
            String("fetch_sub"),
            String("swap"),
            String("compare_exchange"),
            String("fence"),
        ]
        for operation_index in range(len(operations)):
            var operation = operations[operation_index].copy()
            var op = find_word(tree.lexed.tokens, start, end, operation)
            if op < 0:
                continue
            var dot = previous_nontrivia(tree.lexed.tokens, op - 1, start)
            var binding = String("")
            if dot >= start and tree.lexed.tokens[dot].text == ".":
                var binding_index = previous_nontrivia(tree.lexed.tokens, dot - 1, start)
                if binding_index >= start:
                    binding = tree.lexed.tokens[binding_index].text.copy()
            var valid = True
            var order = String("")
            var order_index = find_word(tree.lexed.tokens, op + 1, end, "order")
            if operation == "compare_exchange":
                var success = find_word(tree.lexed.tokens, op + 1, end, "success")
                var failure = find_word(tree.lexed.tokens, op + 1, end, "failure")
                if success < 0 or failure < 0:
                    valid = False
                    self.diagnostics.add(
                        Diagnostic(
                            "A3001",
                            tree.lexed.tokens[op].span.copy(),
                            "compare_exchange requires success and failure orderings",
                        )
                    )
                else:
                    var success_order = next_word(tree.lexed.tokens, success + 1, end)
                    var failure_order = next_word(tree.lexed.tokens, failure + 1, end)
                    if success_order < 0 or failure_order < 0:
                        valid = False
                    else:
                        order = tree.lexed.tokens[success_order].text.copy()
                        if not valid_order(order) or not valid_order(
                            tree.lexed.tokens[failure_order].text
                        ):
                            valid = False
                        if not failure_not_stronger(
                            order,
                            tree.lexed.tokens[failure_order].text,
                        ):
                            valid = False
                            self.diagnostics.add(
                                Diagnostic(
                                    "A3003",
                                    tree.lexed.tokens[failure_order].span.copy(),
                                    "compare_exchange failure order cannot exceed success order",
                                )
                            )
                order_index = -1
            if operation != "compare_exchange":
                if order_index < 0:
                    valid = False
                    self.diagnostics.add(
                        Diagnostic(
                            "A3001",
                            tree.lexed.tokens[op].span.copy(),
                            "atomic operation must name a memory order",
                        )
                    )
                else:
                    var order_word = next_word(tree.lexed.tokens, order_index + 1, end)
                    if order_word < 0:
                        valid = False
                    else:
                        order = tree.lexed.tokens[order_word].text.copy()
                        if not valid_order(order) or not valid_operation_order(operation, order):
                            valid = False
                            self.diagnostics.add(
                                Diagnostic(
                                    "A3002",
                                    tree.lexed.tokens[order_word].span.copy(),
                                    "memory order is invalid for this atomic operation",
                                )
                            )
            self.atomics.append(
                AtomicFact(
                    function.copy(),
                    binding^,
                    operation^,
                    order^,
                    valid,
                    tree.lexed.tokens[op].span.copy(),
                )
            )


def find_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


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


def extend_suite_end(tokens: List[SyntaxToken], header_end: Int, ceiling: Int) -> Int:
    var cursor = header_end + 1
    if cursor <= ceiling and tokens[cursor].kind == "NEWLINE":
        cursor += 1
    while (
        cursor <= ceiling
        and (
            tokens[cursor].kind == "WHITESPACE"
            or tokens[cursor].kind == "COMMENT"
        )
    ):
        cursor += 1
    if cursor > ceiling or tokens[cursor].kind != "INDENT":
        return header_end
    var depth = 1
    cursor += 1
    while cursor <= ceiling:
        if tokens[cursor].kind == "INDENT":
            depth += 1
        elif tokens[cursor].kind == "DEDENT":
            depth -= 1
            if depth == 0:
                return cursor
        cursor += 1
    return ceiling


def binding_before_type(tokens: List[SyntaxToken], start: Int, type_index: Int) -> String:
    var colon = find_text(tokens, start, type_index - 1, ":")
    if colon >= start:
        var binding = previous_nontrivia(tokens, colon - 1, start)
        if binding >= start:
            return tokens[binding].text.copy()
    return String("")


def type_argument(tokens: List[SyntaxToken], type_index: Int, end: Int) -> String:
    var open = next_nontrivia(tokens, type_index + 1, end)
    if open < 0 or tokens[open].text != "[":
        return String("")
    var value = next_word(tokens, open + 1, end)
    if value >= 0:
        return tokens[value].text.copy()
    return String("")


def send_type(value_type: String) -> Bool:
    return (
        value_type != ""
        and value_type != "RawPtr"
        and value_type != "Task"
        and value_type != "ForeignHandle"
        and value_type != "Weak"
    )


def returned_binding(tokens: List[SyntaxToken], start: Int, end: Int, name: String) -> Bool:
    var return_index = find_word(tokens, start, end, "return")
    if return_index < 0:
        return False
    var value = next_word(tokens, return_index + 1, end)
    return value >= 0 and tokens[value].text == name


def valid_order(order: String) -> Bool:
    return (
        order == "Relaxed"
        or order == "Acquire"
        or order == "Release"
        or order == "AcqRel"
        or order == "SeqCst"
    )


def valid_operation_order(operation: String, order: String) -> Bool:
    if operation == "load":
        return order == "Relaxed" or order == "Acquire" or order == "SeqCst"
    if operation == "store":
        return order == "Relaxed" or order == "Release" or order == "SeqCst"
    if operation == "fence":
        return order != "Relaxed"
    return True


def order_rank(order: String) -> Int:
    if order == "Relaxed":
        return 0
    if order == "Acquire" or order == "Release":
        return 1
    if order == "AcqRel":
        return 2
    return 3


def failure_not_stronger(success: String, failure: String) -> Bool:
    if failure == "Release" or failure == "AcqRel":
        return False
    return order_rank(failure) <= order_rank(success)


def find_child(tree: SyntaxTree, parent: Int, kind: String) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def header_end(tree: SyntaxTree, node: Int) -> Int:
    for index in range(tree.nodes[node].first_token, tree.nodes[node].last_token + 1):
        if tree.lexed.tokens[index].kind == "NEWLINE":
            return index - 1
    return tree.nodes[node].last_token


def function_name(tree: SyntaxTree, node: Int) -> String:
    var start = tree.nodes[node].first_token
    var end = header_end(tree, node)
    var fn_index = find_word(tree.lexed.tokens, start, end, "fn")
    if fn_index >= 0:
        var name = next_word(tree.lexed.tokens, fn_index + 1, end)
        if name >= 0:
            return tree.lexed.tokens[name].text.copy()
    return String("")


def analyze_sync(tree: SyntaxTree) -> SyncReport:
    var report = SyncReport()
    report.check_tree(tree)
    return report^
