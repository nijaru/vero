from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct BorrowFact(Movable):
    var owner: Int
    var binding: String
    var anchor: String
    var kind: String
    var projection: String
    var disjoint: Bool
    var span: SourceSpan

    def __init__(
        out self,
        owner: Int,
        var binding: String,
        var anchor: String,
        var kind: String,
        var projection: String,
        disjoint: Bool,
        var span: SourceSpan,
    ):
        self.owner = owner
        self.binding = binding^
        self.anchor = anchor^
        self.kind = kind^
        self.projection = projection^
        self.disjoint = disjoint
        self.span = span^


struct BorrowReturn(Movable):
    var function: String
    var anchor: String
    var valid: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var function: String,
        var anchor: String,
        valid: Bool,
        var span: SourceSpan,
    ):
        self.function = function^
        self.anchor = anchor^
        self.valid = valid
        self.span = span^


struct BorrowSignature(Movable):
    var name: String
    var parameters: List[String]
    var modes: List[String]
    var return_borrow: Bool

    def __init__(
        out self,
        var name: String,
        var parameters: List[String],
        var modes: List[String],
        return_borrow: Bool,
    ):
        self.name = name^
        self.parameters = parameters^
        self.modes = modes^
        self.return_borrow = return_borrow


struct LocalBinding(Movable):
    var owner: Int
    var name: String
    var mutable: Bool
    var input: Bool

    def __init__(
        out self,
        owner: Int,
        var name: String,
        mutable: Bool,
        input: Bool,
    ):
        self.owner = owner
        self.name = name^
        self.mutable = mutable
        self.input = input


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


def previous_nontrivia(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    if start < end:
        return -1
    for index in range(start, end - 1, -1):
        if tokens[index].kind != "WHITESPACE" and tokens[index].kind != "COMMENT":
            return index
    return -1


def previous_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    if start < end:
        return -1
    for index in range(start, end - 1, -1):
        if tokens[index].kind == "WORD":
            return index
    return -1


def matching_close(tokens: List[SyntaxToken], open: Int, end: Int) -> Int:
    var depth = 0
    for index in range(open, end + 1):
        if tokens[index].text == "(":
            depth += 1
        elif tokens[index].text == ")":
            depth -= 1
            if depth == 0:
                return index
    return -1


def find_child(tree: SyntaxTree, parent: Int, kind: String) -> Int:
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].parent == parent and tree.nodes[index].kind == kind:
            return index
    return -1


def declaration_name(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var seen = False
    for index in range(start, end + 1):
        if tokens[index].kind != "WORD":
            continue
        if seen:
            return tokens[index].text.copy()
        if tokens[index].text == "fn":
            seen = True
    return String("")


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


def has_word(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return find_text(tokens, start, end, text) >= 0


def is_call_keyword(text: String) -> Bool:
    return (
        text == "if"
        or text == "for"
        or text == "while"
        or text == "match"
        or text == "return"
        or text == "let"
        or text == "var"
    )


def binding_names(
    tokens: List[SyntaxToken], keyword: Int, equals: Int
) -> List[String]:
    var names: List[String] = []
    var first = next_nontrivia(tokens, keyword + 1, equals - 1)
    if first < 0:
        return names^
    if tokens[first].text == "(":
        var close = matching_close(tokens, first, equals - 1)
        if close >= 0:
            var ranges = split_ranges(tokens, first + 1, close - 1)
            for range in ranges:
                var name = next_word(tokens, range[0], range[1])
                if name >= 0:
                    names.append(tokens[name].text.copy())
            return names^
    var name = next_word(tokens, keyword + 1, equals - 1)
    if name >= 0:
        names.append(tokens[name].text.copy())
    return names^


struct BorrowReport(Movable):
    var borrows: List[BorrowFact]
    var returns: List[BorrowReturn]
    var signatures: List[BorrowSignature]
    var locals: List[LocalBinding]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.borrows = []
        self.returns = []
        self.signatures = []
        self.locals = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def check_tree(mut self, tree: SyntaxTree):
        self.collect_signatures(tree)
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var suite = find_child(tree, node, "suite")
            if suite < 0:
                continue
            self.check_function(tree, node, suite)

    def collect_signatures(mut self, tree: SyntaxTree):
        for node in range(1, len(tree.nodes)):
            if tree.nodes[node].kind != "function_decl":
                continue
            var start = tree.nodes[node].first_token
            var end = tree.nodes[node].last_token
            var name = declaration_name(tree.lexed.tokens, start, end)
            var open = find_text(tree.lexed.tokens, start, end, "(")
            if name == "" or open < 0:
                continue
            var close = matching_close(tree.lexed.tokens, open, end)
            if close < 0:
                continue
            var parameters: List[String] = []
            var modes: List[String] = []
            var ranges = split_ranges(tree.lexed.tokens, open + 1, close - 1)
            for range in ranges:
                var parameter = next_word(
                    tree.lexed.tokens,
                    range[0],
                    range[1],
                )
                if parameter < 0:
                    continue
                var colon = find_text(
                    tree.lexed.tokens,
                    parameter + 1,
                    range[1],
                    ":",
                )
                var mode = String("shared")
                if colon >= 0:
                    var modifier = next_word(
                        tree.lexed.tokens,
                        colon + 1,
                        range[1],
                    )
                    if modifier >= 0 and tree.lexed.tokens[modifier].text == "mut":
                        mode = String("exclusive")
                    elif modifier >= 0 and tree.lexed.tokens[modifier].text == "owned":
                        mode = String("owned")
                parameters.append(tree.lexed.tokens[parameter].text.copy())
                modes.append(mode^)
            var arrow = find_text(tree.lexed.tokens, start, end, "-")
            var return_borrow = False
            if arrow >= 0 and arrow + 2 <= end:
                return_borrow = has_word(
                    tree.lexed.tokens,
                    arrow + 2,
                    end,
                    "borrow",
                )
            if return_borrow:
                var borrowed = 0
                var anchor = String("")
                for parameter_index in range(len(modes)):
                    if modes[parameter_index] != "owned":
                        borrowed += 1
                        anchor = parameters[parameter_index].copy()
                var valid = borrowed == 1
                if not valid:
                    self.diagnostics.add(
                        Diagnostic(
                            "O4103",
                            tree.nodes[node].span.copy(),
                            "borrowed return must anchor to exactly one input",
                        )
                    )
                self.returns.append(
                    BorrowReturn(
                        name.copy(),
                        anchor^,
                        valid,
                        tree.nodes[node].span.copy(),
                    )
                )
            self.signatures.append(
                BorrowSignature(name^, parameters^, modes^, return_borrow)
            )

    def check_function(mut self, tree: SyntaxTree, function: Int, suite: Int):
        var signature = self.find_signature(
            declaration_name(
                tree.lexed.tokens,
                tree.nodes[function].first_token,
                tree.nodes[function].last_token,
            )
        )
        if signature >= 0:
            for parameter in range(len(self.signatures[signature].parameters)):
                var mode = self.signatures[signature].modes[parameter]
                self.locals.append(
                    LocalBinding(
                        function,
                        self.signatures[signature].parameters[parameter].copy(),
                        mode == "exclusive",
                        True,
                    )
                )
        for child in range(1, len(tree.nodes)):
            if tree.nodes[child].parent != suite:
                continue
            if (
                tree.nodes[child].kind == "let_stmt"
                or tree.nodes[child].kind == "let_else_stmt"
                or tree.nodes[child].kind == "async_let_stmt"
                or tree.nodes[child].kind == "var_stmt"
            ):
                self.process_binding(tree, function, child)
            else:
                self.process_statement(tree, function, child)

    def process_binding(mut self, tree: SyntaxTree, owner: Int, node: Int):
        var keyword = next_word(
            tree.lexed.tokens,
            tree.nodes[node].first_token,
            tree.nodes[node].last_token,
        )
        if keyword < 0:
            return
        if tree.lexed.tokens[keyword].text == "async":
            keyword = next_word(
                tree.lexed.tokens,
                keyword + 1,
                tree.nodes[node].last_token,
            )
            if keyword < 0:
                return
        var equals = find_text(
            tree.lexed.tokens,
            keyword + 1,
            tree.nodes[node].last_token,
            "=",
        )
        if equals < 0:
            return
        var names = binding_names(tree.lexed.tokens, keyword, equals)
        if len(names) == 0:
            return
        for name in names:
            self.locals.append(
                LocalBinding(
                    owner,
                    name.copy(),
                    tree.lexed.tokens[keyword].text == "var",
                    False,
                )
            )
        var split = find_text(
            tree.lexed.tokens,
            equals + 1,
            tree.nodes[node].last_token,
            "split_at_mut",
        )
        if split >= 0:
            var anchor_index = previous_word(tree.lexed.tokens, split - 1, equals + 1)
            if anchor_index >= equals and tree.lexed.tokens[anchor_index].kind == "WORD":
                var anchor = tree.lexed.tokens[anchor_index].text.copy()
                for name_index in range(len(names)):
                    var projection = String("part")
                    if name_index == 0:
                        projection = String("left")
                    elif name_index == 1:
                        projection = String("right")
                    self.add_borrow(
                        owner,
                        names[name_index].copy(),
                        anchor.copy(),
                        String("exclusive"),
                        projection^,
                        True,
                        tree.lexed.tokens[anchor_index].span.copy(),
                    )
            return
        if len(names) != 1:
            return
        var name = names[0].copy()
        var dot = find_text(tree.lexed.tokens, equals + 1, tree.nodes[node].last_token, ".")
        if dot > equals + 1:
            var method = next_word(tree.lexed.tokens, dot + 1, tree.nodes[node].last_token)
            var anchor_index = previous_word(tree.lexed.tokens, dot - 1, equals + 1)
            if anchor_index < 0:
                return
            var anchor = tree.lexed.tokens[anchor_index].text.copy()
            if method >= 0 and (
                tree.lexed.tokens[method].text == "get"
                or tree.lexed.tokens[method].text == "as_str"
                or tree.lexed.tokens[method].text == "as_span"
            ):
                self.add_borrow(
                    owner,
                    name.copy(),
                    anchor^,
                    String("shared"),
                    String(""),
                    False,
                    tree.nodes[node].span.copy(),
                )
        self.process_call(tree, owner, node)

    def process_statement(mut self, tree: SyntaxTree, owner: Int, node: Int):
        if tree.nodes[node].kind == "return_stmt":
            var value = next_word(
                tree.lexed.tokens,
                tree.nodes[node].first_token + 1,
                tree.nodes[node].last_token,
            )
            if value >= 0:
                var borrow = self.find_borrow(owner, tree.lexed.tokens[value].text)
                if borrow >= 0:
                    if not self.is_input(owner, self.borrows[borrow].anchor):
                        self.diagnostics.add(
                            Diagnostic(
                                "O4102",
                                tree.lexed.tokens[value].span.copy(),
                                "borrowed view escapes its local owner",
                            )
                        )
        self.process_call(tree, owner, node)

    def process_call(mut self, tree: SyntaxTree, owner: Int, node: Int):
        var start = tree.nodes[node].first_token
        var end = tree.nodes[node].last_token
        for index in range(start, end + 1):
            if tree.lexed.tokens[index].kind != "WORD":
                continue
            if is_call_keyword(tree.lexed.tokens[index].text):
                continue
            var open = next_nontrivia(tree.lexed.tokens, index + 1, end)
            if open < 0 or tree.lexed.tokens[open].text != "(":
                continue
            var signature = self.find_signature(tree.lexed.tokens[index].text)
            if signature < 0:
                continue
            var close = matching_close(tree.lexed.tokens, open, end)
            if close < 0:
                continue
            var ranges = split_ranges(tree.lexed.tokens, open + 1, close - 1)
            for argument in range(len(ranges)):
                if argument >= len(self.signatures[signature].modes):
                    continue
                var word = next_word(
                    tree.lexed.tokens,
                    ranges[argument][0],
                    ranges[argument][1],
                )
                if word < 0:
                    continue
                var name = tree.lexed.tokens[word].text.copy()
                var local = self.find_local(owner, name)
                if local < 0:
                    continue
                var mode = self.signatures[signature].modes[argument]
                if mode == "owned":
                    continue
                if mode == "exclusive" and not self.locals[local].mutable:
                    self.diagnostics.add(
                        Diagnostic(
                            "O4104",
                            tree.lexed.tokens[word].span.copy(),
                            "exclusive borrow requires a mutable place",
                        )
                    )
                self.check_overlap(
                    owner,
                    name,
                    mode,
                    tree.lexed.tokens[word].span.copy(),
                )

    def check_overlap(mut self, owner: Int, anchor: String, mode: String, span: SourceSpan):
        var requested = self.find_borrow(owner, anchor)
        var requested_anchor = anchor.copy()
        var requested_projection = String("")
        if requested >= 0:
            requested_anchor = self.borrows[requested].anchor.copy()
            requested_projection = self.borrows[requested].projection.copy()
        for index in range(len(self.borrows)):
            if self.borrows[index].owner != owner or self.borrows[index].anchor != requested_anchor:
                continue
            if requested >= 0 and index == requested:
                continue
            var existing_projection = self.borrows[index].projection.copy()
            var disjoint_projections = (
                self.borrows[index].disjoint
                and requested >= 0
                and existing_projection.byte_length() > 0
                and requested_projection.byte_length() > 0
                and existing_projection != requested_projection
            )
            if disjoint_projections:
                continue
            if mode == "exclusive" or self.borrows[index].kind == "exclusive":
                self.diagnostics.add(
                    Diagnostic(
                        "O4101",
                        span.copy(),
                        "shared and exclusive borrows overlap",
                    )
                )

    def add_borrow(
        mut self,
        owner: Int,
        binding: String,
        anchor: String,
        kind: String,
        projection: String,
        disjoint: Bool,
        span: SourceSpan,
    ):
        self.borrows.append(
            BorrowFact(
                owner,
                binding.copy(),
                anchor.copy(),
                kind.copy(),
                projection.copy(),
                disjoint,
                span.copy(),
            )
        )

    def find_signature(self, name: String) -> Int:
        for index in range(len(self.signatures)):
            if self.signatures[index].name == name:
                return index
        return -1

    def find_local(self, owner: Int, name: String) -> Int:
        for index in range(len(self.locals) - 1, -1, -1):
            if self.locals[index].owner == owner and self.locals[index].name == name:
                return index
        return -1

    def find_borrow(self, owner: Int, binding: String) -> Int:
        for index in range(len(self.borrows) - 1, -1, -1):
            if self.borrows[index].owner == owner and self.borrows[index].binding == binding:
                return index
        return -1

    def is_input(self, owner: Int, name: String) -> Bool:
        var local = self.find_local(owner, name)
        return local >= 0 and self.locals[local].input


def analyze_borrows(tree: SyntaxTree) -> BorrowReport:
    var report = BorrowReport()
    report.check_tree(tree)
    return report^
