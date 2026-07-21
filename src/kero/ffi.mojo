from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct FfiDecl(Movable):
    var name: String
    var abi: String
    var signature: String
    var access: String
    var no_capture: Bool
    var c_abi_valid: Bool
    var no_unwind: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var abi: String,
        var signature: String,
        var access: String,
        no_capture: Bool,
        c_abi_valid: Bool,
        no_unwind: Bool,
        var span: SourceSpan,
    ):
        self.name = name^
        self.abi = abi^
        self.signature = signature^
        self.access = access^
        self.no_capture = no_capture
        self.c_abi_valid = c_abi_valid
        self.no_unwind = no_unwind
        self.span = span^


struct UnsafeFact(Movable):
    var function: String
    var operation: String
    var kind: String
    var unsafe_context: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var operation: String,
        var kind: String,
        unsafe_context: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.operation = operation^
        self.kind = kind^
        self.unsafe_context = unsafe_context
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


def matching(tokens: List[SyntaxToken], open: Int, end: Int) -> Int:
    var depth = 0
    for index in range(open, end + 1):
        if tokens[index].text == "(":
            depth += 1
        elif tokens[index].text == ")":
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


def header_end(tree: SyntaxTree, node: Int) -> Int:
    for index in range(tree.nodes[node].first_token, tree.nodes[node].last_token + 1):
        if tree.lexed.tokens[index].kind == "NEWLINE":
            return index - 1
    return tree.nodes[node].last_token


def declaration_name(tree: SyntaxTree, node: Int) -> String:
    var fn_index = find_text(
        tree.lexed.tokens,
        tree.nodes[node].first_token,
        header_end(tree, node),
        "fn",
    )
    if fn_index >= 0:
        var name = next_word(tree.lexed.tokens, fn_index + 1, header_end(tree, node))
        if name >= 0:
            return tree.lexed.tokens[name].text.copy()
    return String("")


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


def has_token(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return find_text(tokens, start, end, text) >= 0


def abi_stable(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    var forbidden = [
        String("Int"),
        String("UInt"),
        String("String"),
        String("List"),
        String("Box"),
        String("Shared"),
        String("Weak"),
        String("Task"),
        String("Result"),
        String("Optional"),
        String("dyn"),
        String("I128"),
        String("U128"),
    ]
    for index in range(start, end + 1):
        if tokens[index].kind != "WORD":
            continue
        for forbidden_index in range(len(forbidden)):
            if tokens[index].text == forbidden[forbidden_index]:
                return False
    return True


def borrowed_export_return(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    var arrow = find_text(tokens, start, end, "-")
    if arrow < 0:
        return False
    var greater = next_nontrivia(tokens, arrow + 1, end)
    if greater < 0 or tokens[greater].text != ">":
        return False
    for index in range(greater + 1, end + 1):
        if tokens[index].kind != "WORD":
            continue
        if tokens[index].text == "Span" or tokens[index].text == "Str":
            return True
    return False


def unsafe_ancestor(tree: SyntaxTree, node: Int) -> Bool:
    var parent = node
    while parent > 0:
        if tree.nodes[parent].kind == "unsafe_stmt":
            return True
        parent = tree.nodes[parent].parent
    return False


def is_raw_operation(text: String) -> Bool:
    return (
        text == "read_volatile"
        or text == "write_volatile"
        or text == "slice_unchecked"
        or text == "transmute"
        or text == "asm"
        or text == "deref_raw"
    )


struct FfiReport(Movable):
    var declarations: List[FfiDecl]
    var facts: List[UnsafeFact]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.declarations = []
        self.facts = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def check_tree(mut self, tree: SyntaxTree):
        self.collect_declarations(tree)
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            self.check_function(tree, node)
        self.check_exports(tree)

    def collect_declarations(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "foreign_decl":
                continue
            var start = tree.nodes[node].first_token
            var end = header_end(tree, node)
            var abi = String("")
            if has_token(tree.lexed.tokens, start, end, "\"C\""):
                abi = String("C")
            elif has_token(tree.lexed.tokens, start, end, "\"mojo\""):
                abi = String("mojo")
            var name = declaration_name(tree, node)
            var access = String("none")
            var no_capture = True
            if has_token(tree.lexed.tokens, start, end, "Span"):
                if has_token(tree.lexed.tokens, start, end, "mut"):
                    access = String("write")
                else:
                    access = String("read")
            if has_token(tree.lexed.tokens, start, end, "RawPtr"):
                no_capture = False
            var valid = True
            if abi == "C":
                valid = abi_stable(tree.lexed.tokens, start, end)
                if not valid:
                    self.diagnostics.add(
                        Diagnostic(
                            "F1002",
                            tree.nodes[node].span.copy(),
                            "extern C declaration uses a non-ABI-stable type",
                        )
                    )
            self.declarations.append(
                FfiDecl(
                    name^,
                    abi^,
                    String("foreign"),
                    access^,
                    no_capture,
                    valid,
                    abi == "C",
                    tree.nodes[node].span.copy(),
                )
            )

    def find_declaration(self, name: String) -> Int:
        for index in range(len(self.declarations)):
            if self.declarations[index].name == name:
                return index
        return -1

    def check_function(mut self, tree: SyntaxTree, node: Int):
        var suite = find_child(tree, node, "suite")
        if suite < 0:
            return
        var function = declaration_name(tree, node)
        self.scan_suite(tree, suite, function^)

    def scan_suite(mut self, tree: SyntaxTree, suite: Int, function: String):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].parent != suite:
                continue
            var nested = find_child(tree, node, "suite")
            var end = tree.nodes[node].last_token
            if nested >= 0:
                end = tree.nodes[nested].first_token - 1
            self.scan_node(tree, node, function.copy(), end)
            if nested >= 0:
                self.scan_suite(tree, nested, function.copy())

    def scan_node(mut self, tree: SyntaxTree, node: Int, function: String, end: Int):
        var start = tree.nodes[node].first_token
        if start > end:
            return
        var in_unsafe = unsafe_ancestor(tree, node)
        for index in range(start, end + 1):
            var text = tree.lexed.tokens[index].text
            if tree.lexed.tokens[index].kind == "WORD" and is_raw_operation(text):
                self.facts.append(
                    UnsafeFact(
                        function.copy(),
                        text.copy(),
                        String("raw"),
                        in_unsafe,
                        tree.lexed.tokens[index].span.copy(),
                    )
                )
                if not in_unsafe:
                    self.diagnostics.add(
                        Diagnostic(
                            "F1001",
                            tree.lexed.tokens[index].span.copy(),
                            "raw operation requires an unsafe block",
                        )
                    )
            if tree.lexed.tokens[index].kind != "WORD":
                continue
            var declaration = self.find_declaration(text)
            if declaration < 0:
                continue
            var open = next_nontrivia(tree.lexed.tokens, index + 1, end)
            if open < 0 or tree.lexed.tokens[open].text != "(":
                continue
            self.facts.append(
                UnsafeFact(
                    function.copy(),
                    text.copy(),
                    String("foreign"),
                    in_unsafe,
                    tree.lexed.tokens[index].span.copy(),
                )
            )
            if not in_unsafe:
                self.diagnostics.add(
                    Diagnostic(
                        "F1003",
                        tree.lexed.tokens[index].span.copy(),
                        "foreign call requires an unsafe block or checked wrapper",
                    )
                )

    def check_exports(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if (
                tree.nodes[node].kind != "function_decl"
                and tree.nodes[node].kind != "export_decl"
            ):
                continue
            var start = tree.nodes[node].first_token
            var end = header_end(tree, node)
            if not has_token(tree.lexed.tokens, start, end, "export"):
                continue
            var invalid = not abi_stable(tree.lexed.tokens, start, end)
            if has_token(tree.lexed.tokens, start, end, "async") or has_token(
                tree.lexed.tokens,
                start,
                end,
                "using",
            ) or has_token(tree.lexed.tokens, start, end, "!"):
                invalid = True
            if borrowed_export_return(tree.lexed.tokens, start, end):
                invalid = True
            if invalid:
                self.diagnostics.add(
                    Diagnostic(
                        "F1005",
                        tree.nodes[node].span.copy(),
                        "C export violates its synchronous ABI contract",
                    )
                )


def analyze_ffi(tree: SyntaxTree) -> FfiReport:
    var report = FfiReport()
    report.check_tree(tree)
    return report^
