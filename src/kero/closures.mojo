from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct CaptureFact(Movable):
    var closure: Int
    var owner: String
    var binding: String
    var mode: String
    var implicit: Bool
    var span: SourceSpan

    def __init__(
        out self,
        closure: Int,
        var owner: String,
        var binding: String,
        var mode: String,
        implicit: Bool,
        var span: SourceSpan,
    ):
        self.closure = closure
        self.owner = owner^
        self.binding = binding^
        self.mode = mode^
        self.implicit = implicit
        self.span = span^


struct CallableFact(Movable):
    var closure: Int
    var owner: String
    var binding: String
    var arity: Int
    var async_fn: Bool
    var mode: String
    var escaping: Bool
    var stored: Bool
    var valid: Bool
    var span: SourceSpan

    def __init__(
        out self,
        closure: Int,
        var owner: String,
        var binding: String,
        arity: Int,
        async_fn: Bool,
        var mode: String,
        escaping: Bool,
        stored: Bool,
        valid: Bool,
        var span: SourceSpan,
    ):
        self.closure = closure
        self.owner = owner^
        self.binding = binding^
        self.arity = arity
        self.async_fn = async_fn
        self.mode = mode^
        self.escaping = escaping
        self.stored = stored
        self.valid = valid
        self.span = span^


struct ClosureCall(Movable):
    var closure: Int
    var owner: String
    var binding: String
    var mode: String
    var arguments: Int
    var span: SourceSpan

    def __init__(
        out self,
        closure: Int,
        var owner: String,
        var binding: String,
        var mode: String,
        arguments: Int,
        var span: SourceSpan,
    ):
        self.closure = closure
        self.owner = owner^
        self.binding = binding^
        self.mode = mode^
        self.arguments = arguments
        self.span = span^


struct ClosureLocal(Movable):
    var owner: String
    var binding: String
    var mutable: Bool
    var copyable: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var owner: String,
        var binding: String,
        mutable: Bool,
        copyable: Bool,
        var span: SourceSpan,
    ):
        self.owner = owner^
        self.binding = binding^
        self.mutable = mutable
        self.copyable = copyable
        self.span = span^


def find_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def next_nontrivia(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind != "WHITESPACE" and tokens[index].kind != "COMMENT":
            return index
    return -1


def next_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD":
            return index
    return -1


def matching(tokens: List[SyntaxToken], open: Int, end: Int, left: String, right: String) -> Int:
    var depth = 0
    for index in range(open, end + 1):
        if tokens[index].text == left:
            depth += 1
        elif tokens[index].text == right:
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
        if tokens[index].text == "(" or tokens[index].text == "[":
            depth += 1
        elif tokens[index].text == ")" or tokens[index].text == "]":
            depth -= 1
        elif tokens[index].text == "," and depth == 0:
            result.append([current, index - 1])
            current = index + 1
    result.append([current, end])
    return result^


def find_child(tree: SyntaxTree, parent: Int, kind: String) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def enclosing_function(tree: SyntaxTree, node: Int) -> Int:
    var parent = tree.nodes[node].parent
    while parent > 0:
        if tree.nodes[parent].kind == "function_decl":
            return parent
        parent = tree.nodes[parent].parent
    return -1


def declaration_name(tree: SyntaxTree, node: Int) -> String:
    var start = tree.nodes[node].first_token
    var end = tree.nodes[node].last_token
    var function_index = find_text(tree.lexed.tokens, start, end, "fn")
    if function_index >= 0:
        var name = next_word(tree.lexed.tokens, function_index + 1, end)
        if name >= 0:
            return tree.lexed.tokens[name].text.copy()
    return String("")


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


def is_copy_type(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    var type = next_word(tokens, start, end)
    if type < 0:
        return False
    var name = tokens[type].text
    return (
        name == "Int"
        or name == "I8"
        or name == "I16"
        or name == "I32"
        or name == "I64"
        or name == "U8"
        or name == "U16"
        or name == "U32"
        or name == "U64"
        or name == "F32"
        or name == "F64"
        or name == "Bool"
        or name == "Byte"
        or name == "Rune"
    )


def is_keyword(text: String) -> Bool:
    return (
        text == "if"
        or text == "for"
        or text == "while"
        or text == "match"
        or text == "return"
        or text == "let"
        or text == "var"
        or text == "fn"
        or text == "consume"
        or text == "Closure"
    )


struct ClosureReport(Movable):
    var closures: List[CallableFact]
    var captures: List[CaptureFact]
    var calls: List[ClosureCall]
    var locals: List[ClosureLocal]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.closures = []
        self.captures = []
        self.calls = []
        self.locals = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def check_tree(mut self, tree: SyntaxTree):
        self.collect_locals(tree)
        for node in range(1, len(tree.nodes)):
            if (
                tree.nodes[node].kind != "closure"
                and tree.nodes[node].kind != "let_stmt"
                and tree.nodes[node].kind != "let_else_stmt"
                and tree.nodes[node].kind != "async_let_stmt"
                and tree.nodes[node].kind != "var_stmt"
                and tree.nodes[node].kind != "expression"
                and tree.nodes[node].kind != "return_stmt"
            ):
                continue
            if find_text(
                tree.lexed.tokens,
                tree.nodes[node].first_token,
                tree.nodes[node].last_token,
                "fn",
            ) < 0:
                continue
            self.check_closure(tree, node)
        self.check_calls(tree)

    def collect_locals(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            var owner_node = enclosing_function(tree, node)
            if owner_node < 0:
                continue
            var owner = declaration_name(tree, owner_node)
            if (
                tree.nodes[node].kind == "let_stmt"
                or tree.nodes[node].kind == "let_else_stmt"
                or tree.nodes[node].kind == "async_let_stmt"
                or tree.nodes[node].kind == "var_stmt"
            ):
                var binding = binding_name(tree, node)
                if binding == "":
                    continue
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
                var colon = find_text(
                    tree.lexed.tokens,
                    keyword + 1,
                    equals - 1,
                    ":",
                )
                var copyable = False
                if colon >= 0:
                    copyable = is_copy_type(
                        tree.lexed.tokens,
                        colon + 1,
                        equals - 1,
                    )
                self.locals.append(
                    ClosureLocal(
                        owner^,
                        binding^,
                        tree.lexed.tokens[keyword].text == "var",
                        copyable,
                        tree.nodes[node].span.copy(),
                    )
                )

    def check_closure(mut self, tree: SyntaxTree, node: Int):
        var owner_node = enclosing_function(tree, node)
        var owner = String("")
        if owner_node >= 0:
            owner = declaration_name(tree, owner_node)
        var binding = String("")
        if (
            tree.nodes[node].kind == "let_stmt"
            or tree.nodes[node].kind == "let_else_stmt"
            or tree.nodes[node].kind == "async_let_stmt"
            or tree.nodes[node].kind == "var_stmt"
        ):
            binding = binding_name(tree, node)
        else:
            var parent = tree.nodes[node].parent
            if parent >= 0 and (
                tree.nodes[parent].kind == "let_stmt"
                or tree.nodes[parent].kind == "let_else_stmt"
                or tree.nodes[parent].kind == "async_let_stmt"
                or tree.nodes[parent].kind == "var_stmt"
            ):
                binding = binding_name(tree, parent)
        var start = tree.nodes[node].first_token
        var end = tree.nodes[node].last_token
        var function_index = find_text(tree.lexed.tokens, start, end, "fn")
        var parameter_open = next_nontrivia(
            tree.lexed.tokens,
            function_index + 1,
            end,
        )
        var capture_start = len(self.captures)
        var explicit_captures = False
        if parameter_open >= 0 and tree.lexed.tokens[parameter_open].text == "[":
            explicit_captures = True
            var capture_open = parameter_open
            var capture_close = matching(tree.lexed.tokens, capture_open, end, "[", "]")
            parameter_open = next_nontrivia(
                tree.lexed.tokens,
                capture_close + 1,
                end,
            )
            self.parse_captures(
                tree,
                node,
                owner,
                capture_open,
                capture_close,
            )
        var parameter_close = matching(
            tree.lexed.tokens,
            parameter_open,
            end,
            "(",
            ")",
        )
        if parameter_open < 0 or parameter_close < 0:
            return
        if not explicit_captures:
            self.infer_implicit_captures(
                tree,
                node,
                owner,
                parameter_close + 1,
                end,
            )
        var arity = 0
        var parameters = split_ranges(
            tree.lexed.tokens,
            parameter_open + 1,
            parameter_close - 1,
        )
        for range in parameters:
            if next_word(tree.lexed.tokens, range[0], range[1]) >= 0:
                arity += 1
        var async_fn = find_text(
            tree.lexed.tokens,
            parameter_close + 1,
            end,
            "async",
        ) >= 0
        var mode = String("shared")
        var capture_end = capture_start
        for index in range(capture_start, len(self.captures)):
            if self.captures[index].closure == len(self.closures):
                capture_end = index + 1
                if self.captures[index].mode == "owned":
                    mode = String("once")
                elif self.captures[index].mode == "mut":
                    mode = String("mutable")
        var stored = self.contains_closure_new(tree, node)
        var escaping = stored or self.returns_closure(tree, node)
        var valid = True
        if stored and async_fn:
            self.diagnostics.add(
                Diagnostic(
                    "C1004",
                    tree.nodes[node].span.copy(),
                    "Closure.new cannot store an async callable in v0",
                )
            )
            valid = False
        if escaping:
            for index in range(capture_start, capture_end):
                if self.captures[index].mode == "borrow" or self.captures[index].mode == "mut":
                    self.diagnostics.add(
                        Diagnostic(
                            "C1006",
                            self.captures[index].span.copy(),
                            "borrowed closure capture cannot escape its owner",
                        )
                    )
                    valid = False
        self.closures.append(
            CallableFact(
                len(self.closures),
                owner^,
                binding^,
                arity,
                async_fn,
                mode^,
                escaping,
                stored,
                valid,
                tree.nodes[node].span.copy(),
            )
        )

    def parse_captures(
        mut self,
        tree: SyntaxTree,
        node: Int,
        owner: String,
        open: Int,
        close: Int,
    ):
        var ranges = split_ranges(tree.lexed.tokens, open + 1, close - 1)
        for range in ranges:
            var first = next_word(tree.lexed.tokens, range[0], range[1])
            if first < 0:
                continue
            var mode = String("borrow")
            var binding = tree.lexed.tokens[first].text.copy()
            if (
                binding == "owned"
                or binding == "mut"
                or binding == "borrow"
                or binding == "copy"
            ):
                mode = binding.copy()
                var name = next_word(tree.lexed.tokens, first + 1, range[1])
                if name < 0:
                    continue
                binding = tree.lexed.tokens[name].text.copy()
            var local = self.find_local(owner, binding)
            if local < 0:
                self.capture_error(tree, node, binding, "unknown closure capture")
                continue
            if mode == "copy" and not self.locals[local].copyable:
                self.capture_error(tree, node, binding, "copy capture requires a Copy value")
            if mode == "mut" and not self.locals[local].mutable:
                self.capture_error(tree, node, binding, "mut capture requires a mutable place")
            self.captures.append(
                CaptureFact(
                    len(self.closures),
                    owner.copy(),
                    binding^,
                    mode^,
                    False,
                    tree.nodes[node].span.copy(),
                )
            )

    def capture_error(mut self, tree: SyntaxTree, node: Int, binding: String, message: String):
        self.diagnostics.add(
            Diagnostic("C1001", tree.nodes[node].span.copy(), message)
        )

    def infer_implicit_captures(
        mut self,
        tree: SyntaxTree,
        node: Int,
        owner: String,
        start: Int,
        end: Int,
    ):
        for index in range(len(self.locals)):
            if self.locals[index].owner != owner:
                continue
            if self.locals[index].span.start >= tree.nodes[node].span.start:
                continue
            var binding = self.locals[index].binding.copy()
            if find_text(tree.lexed.tokens, start, end, binding) < 0:
                continue
            var mode = String("copy")
            if self.locals[index].mutable:
                mode = String("mut")
                self.capture_error(
                    tree,
                    node,
                    binding.copy(),
                    "mutable capture requires an explicit capture mode",
                )
            elif not self.locals[index].copyable:
                mode = String("borrow")
                self.capture_error(
                    tree,
                    node,
                    binding.copy(),
                    "non-Copy capture requires an explicit capture mode",
                )
            self.captures.append(
                CaptureFact(
                    len(self.closures),
                    owner.copy(),
                    binding^,
                    mode^,
                    True,
                    tree.nodes[node].span.copy(),
                )
            )

    def contains_closure_new(self, tree: SyntaxTree, node: Int) -> Bool:
        var start = tree.nodes[node].first_token
        var end = tree.nodes[node].last_token
        var closure = find_text(tree.lexed.tokens, start, end, "Closure")
        if closure < 0:
            return False
        var dot = next_nontrivia(tree.lexed.tokens, closure + 1, end)
        if dot < 0 or tree.lexed.tokens[dot].text != ".":
            return False
        var new = next_word(tree.lexed.tokens, dot + 1, end)
        return new >= 0 and tree.lexed.tokens[new].text == "new"

    def returns_closure(self, tree: SyntaxTree, node: Int) -> Bool:
        if tree.nodes[node].kind == "return_stmt":
            return True
        var parent = tree.nodes[node].parent
        while parent > 0:
            if tree.nodes[parent].kind == "return_stmt":
                return True
            if tree.nodes[parent].kind == "function_decl":
                return False
            parent = tree.nodes[parent].parent
        return False

    def find_local(self, owner: String, binding: String) -> Int:
        for index in range(len(self.locals) - 1, -1, -1):
            if (
                self.locals[index].owner == owner
                and self.locals[index].binding == binding
            ):
                return index
        return -1

    def find_callable(self, owner: String, binding: String) -> Int:
        for index in range(len(self.closures) - 1, -1, -1):
            if (
                self.closures[index].owner == owner
                and self.closures[index].binding == binding
            ):
                return index
        return -1

    def check_calls(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var owner = declaration_name(tree, node)
            var start = tree.nodes[node].first_token
            var end = tree.nodes[node].last_token
            for index in range(start, end + 1):
                if tree.lexed.tokens[index].text != "Closure":
                    continue
                var dot = next_nontrivia(tree.lexed.tokens, index + 1, end)
                if dot < 0 or tree.lexed.tokens[dot].text != ".":
                    continue
                var new = next_word(tree.lexed.tokens, dot + 1, end)
                if new < 0 or tree.lexed.tokens[new].text != "new":
                    continue
                var open = next_nontrivia(tree.lexed.tokens, new + 1, end)
                if open < 0 or tree.lexed.tokens[open].text != "(":
                    continue
                var argument = next_word(tree.lexed.tokens, open + 1, end)
                if argument < 0:
                    continue
                var callable = self.find_callable(owner, tree.lexed.tokens[argument].text)
                if callable >= 0:
                    self.mark_stored(tree, callable, tree.lexed.tokens[new].span.copy())
            for index in range(start, end + 1):
                if tree.lexed.tokens[index].kind != "WORD":
                    continue
                var callable = self.find_callable(owner, tree.lexed.tokens[index].text)
                if callable < 0:
                    continue
                var open = next_nontrivia(tree.lexed.tokens, index + 1, end)
                if open < 0 or tree.lexed.tokens[open].text != "(":
                    continue
                var close = matching(tree.lexed.tokens, open, end, "(", ")")
                if close < 0:
                    continue
                var ranges = split_ranges(tree.lexed.tokens, open + 1, close - 1)
                var arguments = 0
                for range in ranges:
                    if next_word(tree.lexed.tokens, range[0], range[1]) >= 0:
                        arguments += 1
                var local = self.find_local(owner, tree.lexed.tokens[index].text)
                var call_mode = self.closures[callable].mode.copy()
                if local >= 0 and call_mode == "mutable" and not self.locals[local].mutable:
                    self.diagnostics.add(
                        Diagnostic(
                            "C1005",
                            tree.lexed.tokens[index].span.copy(),
                            "mutable callable requires a var binding",
                        )
                    )
                self.calls.append(
                    ClosureCall(
                        callable,
                        owner.copy(),
                        tree.lexed.tokens[index].text.copy(),
                        call_mode^,
                        arguments,
                        tree.lexed.tokens[index].span.copy(),
                    )
                )
                if arguments != self.closures[callable].arity:
                    self.diagnostics.add(
                        Diagnostic(
                            "C1003",
                            tree.lexed.tokens[index].span.copy(),
                            "callable arity does not match closure parameters",
                        )
                    )
            for return_node in range(1, len(tree.nodes)):
                if tree.nodes[return_node].kind != "return_stmt":
                    continue
                if enclosing_function(tree, return_node) != node:
                    continue
                var value = next_word(
                    tree.lexed.tokens,
                    tree.nodes[return_node].first_token + 1,
                    tree.nodes[return_node].last_token,
                )
                if value < 0 or tree.lexed.tokens[value].text == "fn":
                    continue
                var callable = self.find_callable(owner, tree.lexed.tokens[value].text)
                if callable >= 0:
                    self.mark_escape(
                        callable,
                        tree.lexed.tokens[value].span.copy(),
                    )
        for index in range(len(self.calls)):
            for previous in range(index):
                if (
                    self.calls[previous].closure == self.calls[index].closure
                    and self.calls[index].mode == "once"
                ):
                    self.diagnostics.add(
                        Diagnostic(
                            "C1005",
                            self.calls[index].span.copy(),
                            "CallableOnce value was called more than once",
                        )
                    )

    def mark_stored(mut self, tree: SyntaxTree, callable: Int, span: SourceSpan):
        var first_store = not self.closures[callable].stored
        self.closures[callable].stored = True
        if first_store and self.closures[callable].async_fn:
            self.diagnostics.add(
                Diagnostic(
                    "C1004",
                    span.copy(),
                    "Closure.new cannot store an async callable in v0",
                )
            )
            self.closures[callable].valid = False
        self.mark_escape(callable, span.copy())

    def mark_escape(mut self, callable: Int, span: SourceSpan):
        if self.closures[callable].escaping:
            return
        self.closures[callable].escaping = True
        for index in range(len(self.captures)):
            if self.captures[index].closure != callable:
                continue
            if self.captures[index].mode == "borrow" or self.captures[index].mode == "mut":
                self.diagnostics.add(
                    Diagnostic(
                        "C1006",
                        self.captures[index].span.copy(),
                        "borrowed closure capture cannot escape its owner",
                    )
                )
                self.closures[callable].valid = False


def analyze_closures(tree: SyntaxTree) -> ClosureReport:
    var report = ClosureReport()
    report.check_tree(tree)
    return report^
