from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree
from kero.formatter import format_line


struct TokenRange(Copyable, Equatable):
    var start: Int
    var end: Int

    def __init__(out self, start: Int, end: Int):
        self.start = start
        self.end = end


struct FunctionContract(Movable):
    var name: String
    var signature: String
    var return_type: String
    var fallible: Bool
    var async_fn: Bool
    var public: Bool
    var capabilities: List[String]
    var defaults: List[String]
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var signature: String,
        var return_type: String,
        fallible: Bool,
        async_fn: Bool,
        public: Bool,
        var capabilities: List[String],
        var defaults: List[String],
        var span: SourceSpan,
    ):
        self.name = name^
        self.signature = signature^
        self.return_type = return_type^
        self.fallible = fallible
        self.async_fn = async_fn
        self.public = public
        self.capabilities = capabilities^
        self.defaults = defaults^
        self.span = span^


struct TestContract(Movable):
    var name: String
    var fallible: Bool
    var async_test: Bool
    var error_type: String
    var capabilities: List[String]
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        fallible: Bool,
        async_test: Bool,
        var error_type: String,
        var capabilities: List[String],
        var span: SourceSpan,
    ):
        self.name = name^
        self.fallible = fallible
        self.async_test = async_test
        self.error_type = error_type^
        self.capabilities = capabilities^
        self.span = span^


struct ApiSummary(Movable):
    var module: String
    var functions: List[FunctionContract]
    var tests: List[TestContract]

    def __init__(out self, var module: String):
        self.module = module^
        self.functions = []
        self.tests = []

    def serialize(self) -> String:
        var result = String("kero.api.v0\nmodule=") + self.module + "\n"
        for index in range(len(self.functions)):
            result += "fn=" + self.functions[index].signature + "\n"
        for index in range(len(self.tests)):
            result += "test=" + self.tests[index].name
            if self.tests[index].fallible:
                result += "!" + self.tests[index].error_type
            if self.tests[index].async_test:
                result += " async"
            result += "\n"
        return result

    def fingerprint(self) -> String:
        var result = String("kero.api.fingerprint.v0\nmodule=") + self.module + "\n"
        for index in range(len(self.functions)):
            if self.functions[index].public:
                result += "fn=" + self.functions[index].signature + "\n"
        return result


struct ContractChecker(Movable):
    var summary: ApiSummary
    var diagnostics: DiagnosticBag

    def __init__(out self, var module: String):
        self.summary = ApiSummary(module^)
        self.diagnostics = DiagnosticBag()

    def check_module(mut self, tree: SyntaxTree):
        for node_index in range(1, len(tree.nodes)):
            if tree.nodes[node_index].kind == "function_decl":
                var contract = self.parse_function(tree, node_index)
                self.check_propagation(tree, node_index, contract.fallible)
                self.summary.functions.append(contract^)
            elif tree.nodes[node_index].kind == "test_decl":
                var contract = self.parse_test(tree, node_index)
                self.check_propagation(tree, node_index, contract.fallible)
                self.summary.tests.append(contract^)

    def parse_function(mut self, tree: SyntaxTree, node_index: Int) -> FunctionContract:
        var node = copy_node(tree, node_index)
        var header_end = declaration_header_end(tree, node)
        var tokens = significant_tokens(tree.lexed.tokens, node.first_token, header_end)
        var fn_keyword = first_text(tokens, 0, len(tokens) - 1, "fn")
        var name_index = next_word(tokens, fn_keyword + 1, len(tokens) - 1)
        var name = String("")
        if name_index >= 0:
            name = tokens[name_index].text.copy()
        var open = first_text(tokens, fn_keyword + 1, len(tokens) - 1, "(")
        var close = matching(tokens, open, len(tokens) - 1, "(", ")")
        var return_type = String("()")
        var fallible = False
        var async_fn = False
        var capabilities: List[String] = []
        if close >= 0:
            async_fn = has_text(tokens, close + 1, len(tokens) - 1, "async")
            var arrow = find_arrow(tokens, close + 1, len(tokens) - 1)
            if arrow >= 0:
                var return_end = len(tokens) - 1
                var using = first_text(tokens, arrow + 2, len(tokens) - 1, "using")
                if using >= 0:
                    return_end = using - 1
                return_type = join_tokens(tokens, arrow + 2, return_end)
                fallible = first_text(tokens, arrow + 2, return_end, "!") >= 0
            var using = first_text(tokens, close + 1, len(tokens) - 1, "using")
            if using >= 0:
                var capability = next_word(tokens, using + 1, len(tokens) - 1)
                if capability >= 0:
                    capabilities.append(tokens[capability].text.copy())

        var defaults: List[String] = []
        if open >= 0 and close >= 0:
            var parameters = split_ranges(tokens, open + 1, close - 1, ",")
            for index in range(len(parameters)):
                var equals = first_text(tokens, parameters[index].start, parameters[index].end, "=")
                if equals >= 0:
                    var value = join_tokens(tokens, equals + 1, parameters[index].end)
                    defaults.append(value^)
                    if not is_const_default(tokens, equals + 1, parameters[index].end):
                        self.diagnostics.add(
                            Diagnostic(
                                "E1002",
                                node.span.copy(),
                                "default argument must be a const expression",
                            )
                        )

        var signature = format_line(tokens)
        return FunctionContract(
            name^,
            signature^,
            return_type^,
            fallible,
            async_fn,
            len(tokens) > 0 and tokens[0].text == "pub",
            capabilities^,
            defaults^,
            node.span.copy(),
        )

    def parse_test(mut self, tree: SyntaxTree, node_index: Int) -> TestContract:
        var node = copy_node(tree, node_index)
        var header_end = declaration_header_end(tree, node)
        var tokens = significant_tokens(tree.lexed.tokens, node.first_token, header_end)
        var test = first_text(tokens, 0, len(tokens) - 1, "test")
        var name_index = test + 1
        var name = String("")
        if name_index < len(tokens):
            name = tokens[name_index].text.copy()
        var async_test = has_text(tokens, test + 1, len(tokens) - 1, "async")
        var fallible = False
        var error_type = String("")
        var arrow = find_arrow(tokens, test + 1, len(tokens) - 1)
        if arrow >= 0:
            var return_end = first_text(tokens, arrow + 2, len(tokens) - 1, "using")
            if return_end < 0:
                return_end = len(tokens)
            var bang = first_text(tokens, arrow + 2, return_end - 1, "!")
            if bang >= 0:
                fallible = True
                error_type = join_tokens(tokens, bang + 1, return_end - 1)
        var capabilities: List[String] = []
        var using = first_text(tokens, test + 1, len(tokens) - 1, "using")
        if using >= 0:
            var capability = next_word(tokens, using + 1, len(tokens) - 1)
            if capability >= 0:
                capabilities.append(tokens[capability].text.copy())
        return TestContract(
            name^,
            fallible,
            async_test,
            error_type^,
            capabilities^,
            node.span.copy(),
        )

    def check_propagation(
        mut self,
        tree: SyntaxTree,
        node_index: Int,
        fallible: Bool,
    ):
        var header_end = tree.nodes[node_index].first_token
        while (
            header_end <= tree.nodes[node_index].last_token
            and tree.lexed.tokens[header_end].kind != "NEWLINE"
        ):
            header_end += 1
        for index in range(
            header_end + 1,
            tree.nodes[node_index].last_token + 1,
        ):
            if tree.lexed.tokens[index].text == "?":
                if (
                    index + 1 <= tree.nodes[node_index].last_token
                    and tree.lexed.tokens[index + 1].text == "."
                ):
                    continue
                if not fallible:
                    self.diagnostics.add(
                        Diagnostic(
                            "E1003",
                            tree.lexed.tokens[index].span.copy(),
                            "postfix '?' requires a fallible function or test",
                        )
                    )


def significant_tokens(tokens: List[SyntaxToken], start: Int, end: Int) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    for index in range(start, end + 1):
        if (
            tokens[index].kind != "WHITESPACE"
            and tokens[index].kind != "COMMENT"
            and tokens[index].kind != "NEWLINE"
            and tokens[index].kind != "INDENT"
            and tokens[index].kind != "DEDENT"
        ):
            result.append(
                SyntaxToken(
                    tokens[index].kind.copy(),
                    tokens[index].text.copy(),
                    tokens[index].span.copy(),
                )
            )
    return result^


def declaration_header_end(tree: SyntaxTree, node: SyntaxNode) -> Int:
    var index = node.first_token
    while index <= node.last_token:
        if tree.lexed.tokens[index].kind == "NEWLINE":
            return index - 1
        index += 1
    return node.last_token


def is_const_default(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    for index in range(start, end + 1):
        if tokens[index].text == "?" or tokens[index].text == "await" or tokens[index].text == "using":
            return False
        if tokens[index].text == "fn":
            return False
    return True


def first_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def copy_node(tree: SyntaxTree, index: Int) -> SyntaxNode:
    return SyntaxNode(
        tree.nodes[index].kind.copy(),
        tree.nodes[index].span.copy(),
        tree.nodes[index].parent,
        tree.nodes[index].first_token,
        tree.nodes[index].last_token,
    )


def next_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD":
            return index
    return -1


def has_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return first_text(tokens, start, end, text) >= 0


def find_arrow(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end):
        if tokens[index].text == "-" and tokens[index + 1].text == ">":
            return index
    return -1


def matching(tokens: List[SyntaxToken], open: Int, end: Int, left: String, right: String) -> Int:
    if open < 0:
        return -1
    var depth = 0
    for index in range(open, end + 1):
        if tokens[index].text == left:
            depth += 1
        elif tokens[index].text == right:
            depth -= 1
            if depth == 0:
                return index
    return -1


def split_ranges(tokens: List[SyntaxToken], start: Int, end: Int, separator: String) -> List[TokenRange]:
    var result: List[TokenRange] = []
    if start > end:
        return result^
    var depth = 0
    var current = start
    for index in range(start, end + 1):
        if tokens[index].text == "(" or tokens[index].text == "[" or tokens[index].text == "{":
            depth += 1
        elif tokens[index].text == ")" or tokens[index].text == "]" or tokens[index].text == "}":
            depth -= 1
        elif tokens[index].text == separator and depth == 0:
            result.append(TokenRange(current, index - 1))
            current = index + 1
    result.append(TokenRange(current, end))
    return result^


def join_tokens(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var result = String("")
    if start > end:
        return result
    for index in range(start, end + 1):
        if index > start:
            result += " "
        result += tokens[index].text
    return result
