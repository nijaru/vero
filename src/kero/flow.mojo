from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree
from kero.types import TypeChecker
from kero.arena import TypeId
from kero.diagnostics import Diagnostic


struct FlowFact(Movable):
    var node: Int
    var type: TypeId
    var terminates: Bool
    var order: Int
    var origin: SourceSpan

    def __init__(
        out self,
        node: Int,
        var type: TypeId,
        terminates: Bool,
        order: Int,
        var origin: SourceSpan,
    ):
        self.node = node
        self.type = type^
        self.terminates = terminates
        self.order = order
        self.origin = origin^


struct FlowChecker(Movable):
    var types: TypeChecker
    var facts: List[FlowFact]
    var node_types: List[TypeId]
    var order: Int

    def __init__(out self):
        self.types = TypeChecker()
        self.facts = []
        self.node_types = []
        self.order = 0

    def check_tree(mut self, tree: SyntaxTree):
        self.node_types = []
        for _ in range(len(tree.nodes)):
            self.node_types.append(TypeId(-1))

        for node_index in range(1, len(tree.nodes)):
            var type = self.infer_node(
                tree.lexed.tokens,
                tree.nodes[node_index].kind,
                tree.nodes[node_index].first_token,
                tree.nodes[node_index].last_token,
                tree.nodes[node_index].span.copy(),
            )
            self.node_types[node_index] = type.copy()
            if type.raw >= 0:
                self.facts.append(
                    FlowFact(
                        node_index,
                        type.copy(),
                        self.is_never(type),
                        self.order,
                        tree.nodes[node_index].span.copy(),
                    )
                )
                self.order += 1

        for node_index in range(1, len(tree.nodes)):
            if (
                tree.nodes[node_index].kind == "if_expression"
                or tree.nodes[node_index].kind == "match_expression"
                or tree.nodes[node_index].kind == "try_expression"
            ):
                self.check_branch_node(tree, node_index)

    def infer_node(
        mut self,
        tokens: List[SyntaxToken],
        kind: String,
        start: Int,
        end: Int,
        var origin: SourceSpan,
    ) -> TypeId:
        if (
            kind == "return_stmt"
            or kind == "break_stmt"
            or kind == "continue_stmt"
        ):
            return self.never(origin.copy())
        if (
            kind == "let_stmt"
            or kind == "let_else_stmt"
            or kind == "async_let_stmt"
            or kind == "var_stmt"
        ):
            var equals = find_assignment(tokens, start, end)
            if equals >= 0:
                return self.infer_tokens(tokens, equals + 1, end, origin.copy())
            return self.unit(origin.copy())
        if kind == "assignment":
            var equals = find_assignment(tokens, start, end)
            if equals >= 0:
                return self.infer_tokens(tokens, equals + 1, end, origin.copy())
            return self.unit(origin.copy())
        if kind == "match_arm":
            var arrow = find_arrow(tokens, start, end)
            if arrow >= 0:
                return self.infer_tokens(tokens, arrow + 2, end, origin.copy())
        if (
            kind == "defer_stmt"
            or kind == "errdefer_stmt"
            or kind == "assert_stmt"
            or kind == "for_stmt"
            or kind == "while_stmt"
            or kind == "region_stmt"
            or kind == "unsafe_stmt"
            or kind == "with_stmt"
            or kind == "async_with_stmt"
            or kind == "nosuspend_stmt"
            or kind == "comptime_stmt"
        ):
            return self.unit(origin.copy())
        if kind == "if_expression" or kind == "match_expression" or kind == "try_expression":
            return self.unknown(origin.copy())
        if kind == "else_clause" or kind == "catch_clause" or kind == "nobreak_clause":
            return self.unknown(origin.copy())
        if kind == "suite":
            return self.unit(origin.copy())
        if kind == "expression" or kind == "return_stmt":
            return self.infer_tokens(tokens, start, end, origin.copy())
        return TypeId(-1)

    def infer_tokens(
        mut self,
        tokens: List[SyntaxToken],
        start: Int,
        end: Int,
        var origin: SourceSpan,
    ) -> TypeId:
        var first = start
        while first <= end and is_trivia(tokens[first]):
            first += 1
        var last = end
        while last >= first and is_trivia(tokens[last]):
            last -= 1
        if first > last:
            return self.unit(origin.copy())
        if tokens[first].text == "return" or tokens[first].text == "break" or tokens[first].text == "continue":
            return self.never(origin.copy())
        if tokens[first].kind == "STRING":
            return self.simple(String("nominal"), String("Str"), origin.copy())
        if tokens[first].text == "true" or tokens[first].text == "false":
            return self.simple(String("nominal"), String("Bool"), origin.copy())
        if tokens[first].text == "None":
            return self.simple(String("optional"), String("Optional"), origin.copy())
        if tokens[first].text == "Ok" or tokens[first].text == "Err":
            return self.simple(String("result"), String("Result"), origin.copy())
        if is_numeric(tokens[first].text):
            if has_float_marker(tokens[first].text):
                return self.simple(String("nominal"), String("F64"), origin.copy())
            return self.simple(String("nominal"), String("Int"), origin.copy())
        if has_boolean_operator(tokens, first, last):
            return self.simple(String("nominal"), String("Bool"), origin.copy())
        if has_range_operator(tokens, first, last):
            return self.simple(String("nominal"), String("Range"), origin.copy())
        if has_arithmetic_operator(tokens, first, last):
            return self.simple(String("nominal"), String("Int"), origin.copy())
        return self.unknown(origin.copy())

    def check_branch_node(mut self, tree: SyntaxTree, node_index: Int):
        var branch_types: List[TypeId] = []
        var suite_count = 0
        var has_else_branch = False
        for child in range(1, len(tree.nodes)):
            if (
                tree.nodes[child].kind == "suite"
                and tree.nodes[child].parent == node_index
            ):
                suite_count += 1
                var final_type = self.final_child_type(tree, child)
                if final_type.raw >= 0:
                    branch_types.append(final_type.copy())
            if (
                tree.nodes[child].kind == "else_clause"
                and tree.nodes[child].parent == node_index
            ):
                has_else_branch = True
                for clause_child in range(1, len(tree.nodes)):
                    if (
                        tree.nodes[clause_child].kind == "suite"
                        and tree.nodes[clause_child].parent == child
                    ):
                        suite_count += 1
                        var final_type = self.final_child_type(tree, clause_child)
                        if final_type.raw >= 0:
                            branch_types.append(final_type.copy())
            if (
                tree.nodes[child].kind == "match_arm"
                and tree.nodes[child].parent >= 0
                and tree.nodes[tree.nodes[child].parent].parent == node_index
                and self.node_types[child].raw >= 0
            ):
                branch_types.append(self.node_types[child].copy())

        if len(branch_types) == 0:
            return
        var combined = branch_types[0].copy()
        for index in range(1, len(branch_types)):
            combined = self.types.unify(
                combined.copy(),
                branch_types[index].copy(),
                tree.nodes[node_index].span.copy(),
            )
            if combined.raw < 0:
                return
        self.node_types[node_index] = combined.copy()
        if (
            tree.nodes[node_index].kind == "if_expression"
            and not has_else_branch
            and self.is_value_branch(tree, node_index)
            and not self.is_unit(combined)
            and not self.is_never(combined)
        ):
            self.types.diagnostics.add(
                Diagnostic(
                    "T2002",
                    tree.nodes[node_index].span.copy(),
                    "value-producing if expression requires an else branch",
                )
            )

    def is_value_branch(self, tree: SyntaxTree, node_index: Int) -> Bool:
        """Only nested `if` nodes can be value-producing expressions.

        The parser represents a statement-level conditional as an
        `if_expression` item directly under a suite. Treating that node as a
        value expression caused ordinary control flow to emit T2002. Nested
        conditional nodes retain the expression context needed for the
        missing-else check as the parser grows richer expression structure.
        """
        var parent = tree.nodes[node_index].parent
        return parent >= 0 and tree.nodes[parent].kind != "suite"

    def final_child_type(self, tree: SyntaxTree, suite: Int) -> TypeId:
        var selected = TypeId(-1)
        var selected_start = -1
        for child in range(1, len(tree.nodes)):
            if tree.nodes[child].parent != suite:
                continue
            if self.node_types[child].raw < 0:
                continue
            if tree.nodes[child].span.start >= selected_start:
                selected_start = tree.nodes[child].span.start
                selected = self.node_types[child].copy()
        return selected.copy()

    def simple(mut self, var kind: String, var name: String, var origin: SourceSpan) -> TypeId:
        var args: List[TypeId] = []
        return self.types.interner.intern(kind^, name^, args^, origin.copy())

    def unit(mut self, var origin: SourceSpan) -> TypeId:
        return self.simple(String("unit"), String("Unit"), origin.copy())

    def never(mut self, var origin: SourceSpan) -> TypeId:
        return self.simple(String("never"), String("Never"), origin.copy())

    def unknown(mut self, var origin: SourceSpan) -> TypeId:
        return self.simple(String("unknown"), String(""), origin.copy())

    def is_unit(self, type_id: TypeId) -> Bool:
        return type_id.raw >= 0 and self.types.interner.records[type_id.raw].kind == "unit"

    def is_never(self, type_id: TypeId) -> Bool:
        return type_id.raw >= 0 and self.types.interner.records[type_id.raw].kind == "never"


def is_trivia(token: SyntaxToken) -> Bool:
    return token.kind == "WHITESPACE" or token.kind == "COMMENT" or token.kind == "NEWLINE"


def find_assignment(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].text == "=":
            if index + 1 <= end and tokens[index + 1].text == ">":
                continue
            if (
                index > start
                and (
                    tokens[index - 1].text == "="
                    or tokens[index - 1].text == "!"
                    or tokens[index - 1].text == "<"
                    or tokens[index - 1].text == ">"
                )
            ):
                continue
            return index
    return -1


def find_arrow(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end):
        if tokens[index].text == "=" and tokens[index + 1].text == ">":
            return index
    return -1


def is_numeric(text: String) -> Bool:
    if text == "":
        return False
    for codepoint in text.codepoint_slices():
        var value = String(codepoint)
        if not (
            value == "0" or value == "1" or value == "2" or value == "3"
            or value == "4" or value == "5" or value == "6" or value == "7"
            or value == "8" or value == "9" or value == "_" or value == "."
            or value == "e" or value == "E" or value == "x" or value == "b"
            or value == "u"
        ):
            return False
    return True


def has_float_marker(text: String) -> Bool:
    for codepoint in text.codepoint_slices():
        var value = String(codepoint)
        if value == "." or value == "e" or value == "E":
            return True
    return False


def has_boolean_operator(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    for index in range(start, end + 1):
        if (
            tokens[index].kind == "WORD"
            and (
                tokens[index].text == "and"
                or tokens[index].text == "or"
                or tokens[index].text == "not"
            )
        ):
            return True
        var next = next_nontrivia(tokens, index + 1, end)
        if tokens[index].text == "=" or tokens[index].text == "!":
            if next <= end and tokens[next].text == "=":
                return True
        if tokens[index].text == "<" or tokens[index].text == ">":
            if next <= end and tokens[next].text == tokens[index].text:
                continue
            return True
    return False


def has_range_operator(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    for index in range(start, end):
        if tokens[index].text == "." and tokens[index + 1].text == ".":
            return True
    return False


def next_nontrivia(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> Int:
    var index = start
    while index <= end and is_trivia(tokens[index]):
        index += 1
    return index


def has_arithmetic_operator(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    for index in range(start, end + 1):
        if (
            tokens[index].text == "+"
            or tokens[index].text == "-"
            or tokens[index].text == "*"
            or tokens[index].text == "/"
            or tokens[index].text == "%"
            or tokens[index].text == "~"
            or tokens[index].text == "&"
            or tokens[index].text == "|"
            or tokens[index].text == "^"
        ):
            return True
        if tokens[index].text == "<" or tokens[index].text == ">":
            var next = next_nontrivia(tokens, index + 1, end)
            if next <= end and tokens[next].text == tokens[index].text:
                return True
    return False
