from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct CleanupAction(Movable):
    var function: String
    var scope: Int
    var depth: Int
    var kind: String
    var expression: String
    var order: Int
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        scope: Int,
        depth: Int,
        var kind: String,
        var expression: String,
        order: Int,
        var span: SourceSpan,
    ):
        self.function = function^
        self.scope = scope
        self.depth = depth
        self.kind = kind^
        self.expression = expression^
        self.order = order
        self.span = span^


struct CleanupDrop(Movable):
    var function: String
    var scope: Int
    var depth: Int
    var binding: String
    var order: Int
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        scope: Int,
        depth: Int,
        var binding: String,
        order: Int,
        var span: SourceSpan,
    ):
        self.function = function^
        self.scope = scope
        self.depth = depth
        self.binding = binding^
        self.order = order
        self.span = span^


struct CleanupPlace(Movable):
    var function: String
    var scope: Int
    var depth: Int
    var binding: String
    var type_name: String
    var needs_drop: Bool
    var initialized: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        scope: Int,
        depth: Int,
        var binding: String,
        var type_name: String,
        needs_drop: Bool,
        initialized: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.scope = scope
        self.depth = depth
        self.binding = binding^
        self.type_name = type_name^
        self.needs_drop = needs_drop
        self.initialized = initialized
        self.span = span^


struct CleanupExit(Movable):
    var function: String
    var path: String
    var guaranteed: Bool
    var events: List[String]
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var path: String,
        guaranteed: Bool,
        var events: List[String],
        var span: SourceSpan,
    ):
        self.function = function^
        self.path = path^
        self.guaranteed = guaranteed
        self.events = events^
        self.span = span^


def find_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def next_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD":
            return index
    return -1


def next_nontrivia(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind != "WHITESPACE" and tokens[index].kind != "COMMENT":
            return index
    return -1


def declaration_name(tree: SyntaxTree, node: Int) -> String:
    var function_index = find_text(
        tree.lexed.tokens,
        tree.nodes[node].first_token,
        tree.nodes[node].last_token,
        "fn",
    )
    if function_index >= 0:
        var name = next_word(
            tree.lexed.tokens,
            function_index + 1,
            tree.nodes[node].last_token,
        )
        if name >= 0:
            return tree.lexed.tokens[name].text.copy()
    return String("")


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


def enclosing_function(tree: SyntaxTree, node: Int) -> Int:
    var parent = tree.nodes[node].parent
    while parent > 0:
        if tree.nodes[parent].kind == "function_decl":
            return parent
        parent = tree.nodes[parent].parent
    return -1


def binding_name(tree: SyntaxTree, node: Int) -> String:
    var keyword = next_word(
        tree.lexed.tokens,
        tree.nodes[node].first_token,
        tree.nodes[node].last_token,
    )
    if keyword < 0:
        return String("")
    if tree.lexed.tokens[keyword].text == "async":
        keyword = next_word(
            tree.lexed.tokens,
            keyword + 1,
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


def binding_type(tree: SyntaxTree, node: Int) -> String:
    var keyword = next_word(
        tree.lexed.tokens,
        tree.nodes[node].first_token,
        tree.nodes[node].last_token,
    )
    var equals = find_text(
        tree.lexed.tokens,
        keyword + 1,
        tree.nodes[node].last_token,
        "=",
    )
    var colon = find_text(tree.lexed.tokens, keyword + 1, equals - 1, ":")
    if colon < 0:
        return String("")
    var type = next_word(tree.lexed.tokens, colon + 1, equals - 1)
    if type < 0:
        return String("")
    return tree.lexed.tokens[type].text.copy()


def is_maybe_uninit(type_name: String) -> Bool:
    return type_name == "MaybeUninit"


def needs_drop_type(type_name: String) -> Bool:
    return (
        type_name == "Buffer"
        or type_name == "File"
        or type_name == "String"
        or type_name == "List"
        or type_name == "Box"
        or type_name == "Shared"
        or type_name == "Weak"
        or type_name == "Resource"
    )


def join_expression(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var result = String("")
    for index in range(start, end + 1):
        if (
            tokens[index].kind != "WHITESPACE"
            and tokens[index].kind != "COMMENT"
            and tokens[index].kind != "NEWLINE"
        ):
            result += tokens[index].text
    return result


def has_token(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return find_text(tokens, start, end, text) >= 0


def contains_text(value: String, needle: String) -> Bool:
    if needle.byte_length() == 0 or value.byte_length() < needle.byte_length():
        return False
    var last = value.byte_length() - needle.byte_length()
    for offset in range(last + 1):
        if value[byte=offset : offset + needle.byte_length()] == needle:
            return True
    return False


struct CleanupReport(Movable):
    var actions: List[CleanupAction]
    var drops: List[CleanupDrop]
    var places: List[CleanupPlace]
    var exits: List[CleanupExit]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.actions = []
        self.drops = []
        self.places = []
        self.exits = []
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
            var function = declaration_name(tree, node)
            self.scan_suite(tree, suite, function.copy(), 0)
            self.add_exit_plans(tree, node, function^)
        self.validate_actions()

    def scan_suite(mut self, tree: SyntaxTree, suite: Int, function: String, depth: Int):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].parent != suite:
                continue
            var nested = find_child(tree, node, "suite")
            var end = tree.nodes[node].last_token
            if nested >= 0:
                end = tree.nodes[nested].first_token - 1
            if (
                tree.nodes[node].kind == "let_stmt"
                or tree.nodes[node].kind == "let_else_stmt"
                or tree.nodes[node].kind == "async_let_stmt"
                or tree.nodes[node].kind == "var_stmt"
            ):
                self.add_place(tree, node, suite, depth, function.copy())
            elif (
                tree.nodes[node].kind == "defer_stmt"
                or tree.nodes[node].kind == "errdefer_stmt"
            ):
                self.add_action(tree, node, suite, depth, function.copy(), end)
            self.scan_transitions(tree, node, function.copy(), end)
            if nested >= 0:
                self.scan_suite(tree, nested, function.copy(), depth + 1)
        self.add_scope_drops(tree, suite, function, depth)

    def add_place(
        mut self,
        tree: SyntaxTree,
        node: Int,
        suite: Int,
        depth: Int,
        function: String,
    ):
        var binding = binding_name(tree, node)
        if binding == "":
            return
        var type_name = binding_type(tree, node)
        var initialized = not is_maybe_uninit(type_name)
        var equals = find_text(
            tree.lexed.tokens,
            tree.nodes[node].first_token,
            tree.nodes[node].last_token,
            "=",
        )
        if equals >= 0 and has_token(
            tree.lexed.tokens,
            equals + 1,
            tree.nodes[node].last_token,
            "assume_init",
        ):
            initialized = True
            type_name = String("Resource")
        self.places.append(
            CleanupPlace(
                function.copy(),
                suite,
                depth,
                binding.copy(),
                type_name.copy(),
                needs_drop_type(type_name),
                initialized,
                tree.nodes[node].span.copy(),
            )
        )

    def add_action(
        mut self,
        tree: SyntaxTree,
        node: Int,
        suite: Int,
        depth: Int,
        function: String,
        end: Int,
    ):
        var keyword = next_word(
            tree.lexed.tokens,
            tree.nodes[node].first_token,
            end,
        )
        if keyword < 0:
            return
        var expression = join_expression(
            tree.lexed.tokens,
            keyword + 1,
            end,
        )
        var kind = tree.lexed.tokens[keyword].text.copy()
        self.actions.append(
            CleanupAction(
                function.copy(),
                suite,
                depth,
                kind^,
                expression^,
                len(self.actions),
                tree.nodes[node].span.copy(),
            )
        )
        if has_token(tree.lexed.tokens, keyword + 1, end, "await") or has_token(
            tree.lexed.tokens,
            keyword + 1,
            end,
            "?",
        ) or has_token(tree.lexed.tokens, keyword + 1, end, "spawn"):
            self.diagnostics.add(
                Diagnostic(
                    "C2001",
                    tree.nodes[node].span.copy(),
                    "cleanup actions must be synchronous and non-fallible",
                )
            )

    def scan_transitions(mut self, tree: SyntaxTree, node: Int, function: String, end: Int):
        var start = tree.nodes[node].first_token
        if start > end:
            return
        var consume = find_text(tree.lexed.tokens, start, end, "consume")
        while consume >= 0:
            var value = next_word(tree.lexed.tokens, consume + 1, end)
            if value >= 0:
                self.mark_moved(function, tree.lexed.tokens[value].text)
            var next = value + 1
            if value < 0:
                next = consume + 1
            consume = find_text(tree.lexed.tokens, next, end, "consume")
        if tree.nodes[node].kind == "return_stmt":
            var value = next_word(tree.lexed.tokens, start + 1, end)
            if value >= 0 and tree.lexed.tokens[value].text != "Err" and tree.lexed.tokens[value].text != "None":
                self.mark_moved(function, tree.lexed.tokens[value].text)
        var write = find_text(tree.lexed.tokens, start, end, "write")
        if write >= 0:
            var target = next_word(tree.lexed.tokens, start, write - 1)
            if target >= 0:
                self.mark_initialized(function, tree.lexed.tokens[target].text)
        var assume = find_text(tree.lexed.tokens, start, end, "assume_init")
        if assume >= 0:
            var target = next_word(tree.lexed.tokens, start, assume - 1)
            if target >= 0:
                self.mark_moved(function, tree.lexed.tokens[target].text)

    def mark_moved(mut self, function: String, binding: String):
        for index in range(len(self.places) - 1, -1, -1):
            if self.places[index].function == function and self.places[index].binding == binding:
                self.places[index].initialized = False
                return

    def mark_initialized(mut self, function: String, binding: String):
        for index in range(len(self.places) - 1, -1, -1):
            if self.places[index].function == function and self.places[index].binding == binding:
                self.places[index].initialized = True
                return

    def add_scope_drops(
        mut self,
        tree: SyntaxTree,
        suite: Int,
        function: String,
        depth: Int,
    ):
        var order = 0
        for index in range(len(self.places) - 1, -1, -1):
            if (
                self.places[index].function == function
                and self.places[index].scope == suite
                and self.places[index].initialized
                and self.places[index].needs_drop
            ):
                self.drops.append(
                    CleanupDrop(
                        function.copy(),
                        suite,
                        depth,
                        self.places[index].binding.copy(),
                        order,
                        self.places[index].span.copy(),
                    )
                )
                order += 1

    def add_exit_plans(mut self, tree: SyntaxTree, node: Int, function: String):
        var start = tree.nodes[node].first_token
        var end = tree.nodes[node].last_token
        var fallible = has_token(tree.lexed.tokens, start, end, "!") or has_token(
            tree.lexed.tokens,
            start,
            end,
            "?",
        )
        var trap = has_token(tree.lexed.tokens, start, end, "assert") or has_token(
            tree.lexed.tokens,
            start,
            end,
            "cast",
        )
        self.add_exit(tree, function.copy(), "normal", True, node)
        if fallible:
            self.add_exit(tree, function.copy(), "error", True, node)
        if trap:
            self.add_exit(tree, function.copy(), "trap", False, node)

    def add_exit(
        mut self,
        tree: SyntaxTree,
        function: String,
        path: String,
        guaranteed: Bool,
        node: Int,
    ):
        var events: List[String] = []
        if path != "trap":
            var max_depth = 0
            for index in range(len(self.actions)):
                if self.actions[index].function == function and self.actions[index].depth > max_depth:
                    max_depth = self.actions[index].depth
            for depth in range(max_depth, -1, -1):
                for index in range(len(self.actions) - 1, -1, -1):
                    if (
                        self.actions[index].function == function
                        and self.actions[index].depth == depth
                        and (
                            self.actions[index].kind == "defer"
                            or path == "error"
                        )
                    ):
                        events.append(
                            self.actions[index].kind + ":" + self.actions[index].expression
                        )
                for index in range(len(self.drops) - 1, -1, -1):
                    if (
                        self.drops[index].function == function
                        and self.drops[index].depth == depth
                    ):
                        events.append("drop:" + self.drops[index].binding)
        self.exits.append(
            CleanupExit(
                function.copy(),
                path.copy(),
                guaranteed,
                events^,
                tree.nodes[node].span.copy(),
            )
        )

    def validate_actions(mut self):
        for action_index in range(len(self.actions)):
            for place_index in range(len(self.places)):
                if (
                    self.places[place_index].function == self.actions[action_index].function
                    and contains_text(
                        self.actions[action_index].expression,
                        self.places[place_index].binding,
                    )
                    and not self.places[place_index].initialized
                ):
                    self.diagnostics.add(
                        Diagnostic(
                            "C2002",
                            self.actions[action_index].span.copy(),
                            "cleanup action references a moved or uninitialized place",
                        )
                    )


def analyze_cleanup(tree: SyntaxTree) -> CleanupReport:
    var report = CleanupReport()
    report.check_tree(tree)
    return report^
