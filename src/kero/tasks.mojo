from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct TaskFact(Movable):
    var function: String
    var binding: String
    var kind: String
    var domain: String
    var started: Bool
    var completed: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var binding: String,
        var kind: String,
        var domain: String,
        started: Bool,
        completed: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.binding = binding^
        self.kind = kind^
        self.domain = domain^
        self.started = started
        self.completed = completed
        self.span = span^


struct TaskCaptureFact(Movable):
    var function: String
    var task: String
    var binding: String
    var mode: String
    var domain: String
    var transferable: Bool
    var valid: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var task: String,
        var binding: String,
        var mode: String,
        var domain: String,
        transferable: Bool,
        valid: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.task = task^
        self.binding = binding^
        self.mode = mode^
        self.domain = domain^
        self.transferable = transferable
        self.valid = valid
        self.span = span^


struct TaskGroupState(Movable):
    var function: String
    var name: String
    var spawns: Int
    var joins: Int
    var closed: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var name: String,
        var span: SourceSpan,
    ):
        self.function = function^
        self.name = name^
        self.spawns = 0
        self.joins = 0
        self.closed = False
        self.span = span^


struct TaskReport(Movable):
    var tasks: List[TaskFact]
    var captures: List[TaskCaptureFact]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.tasks = []
        self.captures = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def check_tree(mut self, tree: SyntaxTree):
        var async_functions: List[String] = []
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var end = header_end(tree, node)
            if has_token(tree.lexed.tokens, tree.nodes[node].first_token, end, "async"):
                var name = function_name(tree, node)
                async_functions.append(name^)

        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            self.check_function(tree, node, async_functions)

    def check_function(
        mut self,
        tree: SyntaxTree,
        node: Int,
        async_functions: List[String],
    ):
        var suite = find_child(tree, node, "suite")
        if suite < 0:
            return
        var function = function_name(tree, node)
        var groups: List[TaskGroupState] = []
        var start = tree.nodes[suite].first_token
        var end = tree.nodes[suite].last_token
        var index = start
        while index <= end:
            if tree.lexed.tokens[index].kind == "NEWLINE":
                index += 1
                continue

            var line_start = line_start_index(tree.lexed.tokens, index, start)
            var line_end = line_end_index(tree.lexed.tokens, index, end)
            if index != line_start:
                index = line_end + 1
                continue

            var group_name = task_group_name(tree.lexed.tokens, line_start, line_end)
            if group_name != "":
                groups.append(
                    TaskGroupState(
                        function.copy(),
                        group_name^,
                        tree.lexed.tokens[line_start].span.copy(),
                    )
                )

            var async_let = find_async_let(tree.lexed.tokens, line_start, line_end)
            if async_let >= 0:
                var let_index = next_word_after(
                    tree.lexed.tokens,
                    async_let + 1,
                    line_end,
                    "let",
                )
                if let_index >= 0:
                    var binding = next_word(tree.lexed.tokens, let_index + 1, line_end)
                    if binding >= 0:
                        self.tasks.append(
                            TaskFact(
                                function.copy(),
                                tree.lexed.tokens[binding].text.copy(),
                                String("async_let"),
                                String("local"),
                                True,
                                False,
                                tree.lexed.tokens[async_let].span.copy(),
                            )
                        )
                        self.record_captures(
                            tree,
                            function.copy(),
                            tree.lexed.tokens[binding].text.copy(),
                            String("local"),
                            line_start,
                            line_end,
                        )

            var spawn = find_word(tree.lexed.tokens, line_start, line_end, "spawn")
            if spawn >= 0:
                var dot = previous_nontrivia(tree.lexed.tokens, spawn - 1, line_start)
                var group = ""
                if dot >= line_start and tree.lexed.tokens[dot].text == ".":
                    var owner = previous_nontrivia(tree.lexed.tokens, dot - 1, line_start)
                    if owner >= line_start:
                        group = tree.lexed.tokens[owner].text.copy()
                var group_index = self.find_group(groups, function, group)
                if group_index < 0:
                    groups.append(
                        TaskGroupState(
                            function.copy(),
                            group.copy(),
                            tree.lexed.tokens[spawn].span.copy(),
                        )
                    )
                    group_index = len(groups) - 1
                if groups[group_index].closed:
                    self.diagnostics.add(
                        Diagnostic(
                            "T3004",
                            tree.lexed.tokens[spawn].span.copy(),
                            "cannot spawn after a task group has joined",
                        )
                    )
                groups[group_index].spawns += 1
                var task_name = group + "#" + String(groups[group_index].spawns)
                var capture_task_name = task_name.copy()
                self.tasks.append(
                    TaskFact(
                        function.copy(),
                        task_name^,
                        String("spawn"),
                        String("transfer"),
                        True,
                        False,
                        tree.lexed.tokens[spawn].span.copy(),
                    )
                )
                self.record_captures(
                    tree,
                    function.copy(),
                    capture_task_name^,
                    String("transfer"),
                    line_start,
                    line_end,
                )

            var join = find_word(tree.lexed.tokens, line_start, line_end, "join")
            if join >= 0:
                var dot = previous_nontrivia(tree.lexed.tokens, join - 1, line_start)
                var group = ""
                if dot >= line_start and tree.lexed.tokens[dot].text == ".":
                    var owner = previous_nontrivia(tree.lexed.tokens, dot - 1, line_start)
                    if owner >= line_start:
                        group = tree.lexed.tokens[owner].text.copy()
                var group_index = self.find_group(groups, function, group)
                if group_index < 0 or groups[group_index].closed:
                    self.diagnostics.add(
                        Diagnostic(
                            "T3004",
                            tree.lexed.tokens[join].span.copy(),
                            "task group join is not open",
                        )
                    )
                else:
                    groups[group_index].joins += 1
                    groups[group_index].closed = True
                    self.complete_group(function, group)
                    self.tasks.append(
                        TaskFact(
                            function.copy(),
                            group.copy(),
                            String("join"),
                            String("transfer"),
                            True,
                            True,
                            tree.lexed.tokens[join].span.copy(),
                        )
                    )

            var await_index = find_word(tree.lexed.tokens, line_start, line_end, "await")
            if await_index >= 0:
                var awaited = next_word(tree.lexed.tokens, await_index + 1, line_end)
                if awaited >= 0:
                    self.complete_task(function, tree.lexed.tokens[awaited].text)
                    self.tasks.append(
                        TaskFact(
                            function.copy(),
                            tree.lexed.tokens[awaited].text.copy(),
                            String("await"),
                            String("local"),
                            True,
                            True,
                            tree.lexed.tokens[await_index].span.copy(),
                        )
                    )

            var return_index = find_word(tree.lexed.tokens, line_start, line_end, "return")
            if return_index >= 0:
                var returned = next_word(tree.lexed.tokens, return_index + 1, line_end)
                if returned >= 0:
                    self.complete_task(function, tree.lexed.tokens[returned].text)
            var consume_index = find_word(tree.lexed.tokens, line_start, line_end, "consume")
            if consume_index >= 0:
                var consumed = next_word(tree.lexed.tokens, consume_index + 1, line_end)
                if consumed >= 0:
                    self.complete_task(function, tree.lexed.tokens[consumed].text)

            self.find_cold_calls(
                tree,
                function.copy(),
                async_functions,
                line_start,
                line_end,
                async_let >= 0,
                spawn >= 0,
            )
            index = line_end + 1

        for group_index in range(len(groups)):
            if groups[group_index].spawns > groups[group_index].joins:
                self.diagnostics.add(
                    Diagnostic(
                        "T3001",
                        groups[group_index].span.copy(),
                        "task group with started children must join before scope exit",
                    )
                )
        self.check_pending_tasks(function)

    def find_group(
        self,
        groups: List[TaskGroupState],
        function: String,
        name: String,
    ) -> Int:
        for index in range(len(groups)):
            if groups[index].function == function and groups[index].name == name:
                return index
        return -1

    def complete_group(mut self, function: String, group: String):
        var prefix = group + "#"
        for index in range(len(self.tasks)):
            if (
                self.tasks[index].function == function
                and self.tasks[index].kind == "spawn"
                and starts_with(self.tasks[index].binding, prefix)
            ):
                self.tasks[index].completed = True

    def complete_task(mut self, function: String, binding: String):
        for index in range(len(self.tasks)):
            if (
                self.tasks[index].function == function
                and self.tasks[index].binding == binding
                and (
                    self.tasks[index].kind == "async_let"
                    or self.tasks[index].kind == "cold"
                )
                and not self.tasks[index].completed
            ):
                self.tasks[index].completed = True
                return

    def check_pending_tasks(mut self, function: String):
        for index in range(len(self.tasks)):
            if self.tasks[index].function != function or self.tasks[index].completed:
                continue
            if self.tasks[index].kind == "async_let" or self.tasks[index].kind == "cold":
                self.diagnostics.add(
                    Diagnostic(
                        "T3001",
                        self.tasks[index].span.copy(),
                        "cold or scoped task must be awaited or consumed",
                    )
                )

    def find_cold_calls(
        mut self,
        tree: SyntaxTree,
        function: String,
        async_functions: List[String],
        start: Int,
        end: Int,
        async_let: Bool,
        spawn: Bool,
    ):
        for index in range(start, end + 1):
            if tree.lexed.tokens[index].kind != "WORD":
                continue
            var name = tree.lexed.tokens[index].text.copy()
            if not contains_string(async_functions, name):
                continue
            var open = next_nontrivia(tree.lexed.tokens, index + 1, end)
            if open < 0 or tree.lexed.tokens[open].text != "(":
                continue
            if index > start and tree.lexed.tokens[index - 1].text == "fn":
                continue
            if (
                async_let
                or spawn
                or has_word(tree.lexed.tokens, start, index - 1, "await")
                or has_word(tree.lexed.tokens, start, index - 1, "consume")
            ):
                continue
            var binding = binding_before_call(tree.lexed.tokens, start, index)
            var completed = False
            if has_word(tree.lexed.tokens, start, index - 1, "return"):
                completed = True
            var missing_binding = binding == ""
            self.tasks.append(
                TaskFact(
                    function.copy(),
                    binding^,
                    String("cold"),
                    String("local"),
                    False,
                    completed,
                    tree.lexed.tokens[index].span.copy(),
                )
            )
            if missing_binding and not completed:
                self.diagnostics.add(
                    Diagnostic(
                        "T3001",
                        tree.lexed.tokens[index].span.copy(),
                        "cold async call must be awaited or consumed",
                    )
                )

    def record_captures(
        mut self,
        tree: SyntaxTree,
        function: String,
        task: String,
        domain: String,
        start: Int,
        end: Int,
    ):
        var closure = find_word(tree.lexed.tokens, start, end, "fn")
        if closure < 0:
            return
        var open = next_nontrivia(tree.lexed.tokens, closure + 1, end)
        if open < 0 or tree.lexed.tokens[open].text != "[":
            return
        var close = matching_square(tree.lexed.tokens, open, end)
        if close < 0:
            return
        var ranges = split_ranges(tree.lexed.tokens, open + 1, close - 1)
        for range_index in range(len(ranges)):
            var capture_start = ranges[range_index][0]
            var capture_end = ranges[range_index][1]
            var binding = next_word(tree.lexed.tokens, capture_start, capture_end)
            if binding < 0:
                continue
            var mode = String("copy")
            var first = tree.lexed.tokens[binding].text
            if first == "borrow" or first == "owned" or first == "mut":
                mode = first.copy()
                binding = next_word(tree.lexed.tokens, binding + 1, capture_end)
            if binding < 0:
                continue
            var valid = True
            var transferable = mode == "copy" or mode == "borrow" or mode == "owned"
            if domain == "transfer" and mode == "mut":
                valid = False
                self.diagnostics.add(
                    Diagnostic(
                        "T3002",
                        tree.lexed.tokens[binding].span.copy(),
                        "task-group children cannot capture a mutable borrow",
                    )
                )
            if domain == "transfer" and tree.lexed.tokens[binding].text == task:
                valid = False
                self.diagnostics.add(
                    Diagnostic(
                        "T3003",
                        tree.lexed.tokens[binding].span.copy(),
                        "task-group closure cannot capture its group owner",
                    )
                )
            self.captures.append(
                TaskCaptureFact(
                    function.copy(),
                    task.copy(),
                    tree.lexed.tokens[binding].text.copy(),
                    mode^,
                    domain.copy(),
                    transferable,
                    valid,
                    tree.lexed.tokens[binding].span.copy(),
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


def has_word(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD" and tokens[index].text == text:
            return True
    return False


def contains_string(values: List[String], value: String) -> Bool:
    for index in range(len(values)):
        if values[index] == value:
            return True
    return False


def starts_with(value: String, prefix: String) -> Bool:
    if value.byte_length() < prefix.byte_length():
        return False
    return value[byte=0 : prefix.byte_length()] == prefix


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


def next_word_after(tokens: List[SyntaxToken], start: Int, end: Int, word: String) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD" and tokens[index].text == word:
            return index
    return -1


def find_word(tokens: List[SyntaxToken], start: Int, end: Int, word: String) -> Int:
    return next_word_after(tokens, start, end, word)


def find_async_let(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind != "WORD" or tokens[index].text != "async":
            continue
        var next = next_nontrivia(tokens, index + 1, end)
        if next >= 0 and tokens[next].kind == "WORD" and tokens[next].text == "let":
            return index
    return -1


def matching_square(tokens: List[SyntaxToken], open: Int, end: Int) -> Int:
    var depth = 0
    for index in range(open, end + 1):
        if tokens[index].text == "[":
            depth += 1
        elif tokens[index].text == "]":
            depth -= 1
            if depth == 0:
                return index
    return -1


def split_ranges(tokens: List[SyntaxToken], start: Int, end: Int) -> List[List[Int]]:
    var result: List[List[Int]] = []
    if start > end:
        return result^
    var depth = 0
    var current = start
    for index in range(start, end + 1):
        if tokens[index].text == "[" or tokens[index].text == "(":
            depth += 1
        elif tokens[index].text == "]" or tokens[index].text == ")":
            depth -= 1
        elif tokens[index].text == "," and depth == 0:
            result.append([current, index - 1])
            current = index + 1
    result.append([current, end])
    return result^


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


def header_end(tree: SyntaxTree, node: Int) -> Int:
    for index in range(tree.nodes[node].first_token, tree.nodes[node].last_token + 1):
        if tree.lexed.tokens[index].kind == "NEWLINE":
            return index - 1
    return tree.nodes[node].last_token


def function_name(tree: SyntaxTree, node: Int) -> String:
    var start = tree.nodes[node].first_token
    var end = header_end(tree, node)
    var fn_index = find_text(tree.lexed.tokens, start, end, "fn")
    if fn_index >= 0:
        var name = next_word(tree.lexed.tokens, fn_index + 1, end)
        if name >= 0:
            return tree.lexed.tokens[name].text.copy()
    return String("")


def find_child(tree: SyntaxTree, parent: Int, kind: String) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def binding_before_call(tokens: List[SyntaxToken], start: Int, call: Int) -> String:
    var equals = find_text(tokens, start, call - 1, "=")
    if equals < 0:
        return String("")
    var name = previous_nontrivia(tokens, equals - 1, start)
    if name >= start and tokens[name].kind == "WORD":
        return tokens[name].text.copy()
    return String("")


def task_group_name(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    if not has_word(tokens, start, end, "TaskGroup"):
        return String("")
    var as_index = find_text(tokens, start, end, "as")
    if as_index >= 0:
        var name = next_word(tokens, as_index + 1, end)
        if name >= 0:
            return tokens[name].text.copy()
    return String("")


def analyze_tasks(tree: SyntaxTree) -> TaskReport:
    var report = TaskReport()
    report.check_tree(tree)
    return report^
