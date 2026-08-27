from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken
from kero.arena import TypeId


struct TokenRange(Copyable, Equatable):
    var start: Int
    var end: Int

    def __init__(out self, start: Int, end: Int):
        self.start = start
        self.end = end


struct TypeRecord(Movable):
    var id: TypeId
    var kind: String
    var name: String
    var args: List[TypeId]
    var origin: SourceSpan

    def __init__(
        out self,
        var id: TypeId,
        var kind: String,
        var name: String,
        var args: List[TypeId],
        var origin: SourceSpan,
    ):
        self.id = id.copy()
        self.kind = kind^
        self.name = name^
        self.args = args^
        self.origin = origin^


struct TypeInterner(Movable):
    var records: List[TypeRecord]

    def __init__(out self):
        self.records = []

    def intern(
        mut self,
        var kind: String,
        var name: String,
        var args: List[TypeId],
        var origin: SourceSpan,
    ) -> TypeId:
        for index in range(len(self.records)):
            if self.records[index].kind != kind or self.records[index].name != name:
                continue
            if len(self.records[index].args) != len(args):
                continue
            var equal = True
            for arg_index in range(len(args)):
                if self.records[index].args[arg_index].raw != args[arg_index].raw:
                    equal = False
            if equal:
                return self.records[index].id.copy()

        var id = TypeId(len(self.records))
        self.records.append(
            TypeRecord(id.copy(), kind^, name^, args^, origin.copy())
        )
        return id.copy()


struct TypeChecker(Movable):
    var interner: TypeInterner
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.interner = TypeInterner()
        self.diagnostics = DiagnosticBag()

    def parse_type(
        mut self,
        tokens: List[SyntaxToken],
        start: Int,
        end: Int,
        var origin: SourceSpan,
    ) -> TypeId:
        return self.parse_range(tokens, start, end, origin.copy())

    def parse_range(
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
            return self.poison(origin.copy(), "type expression is empty")

        if tokens[last].text == "?":
            var inner = self.parse_range(tokens, first, last - 1, origin.copy())
            var args: List[TypeId] = [inner.copy()]
            return self.interner.intern(
                String("optional"),
                String("Optional"),
                args^,
                origin.copy(),
            )

        var result_operator = find_top_level_text(tokens, first, last, "!")
        if result_operator > first and result_operator < last:
            var left = self.parse_range(tokens, first, result_operator - 1, origin.copy())
            var right = self.parse_range(tokens, result_operator + 1, last, origin.copy())
            var args: List[TypeId] = [left.copy(), right.copy()]
            return self.interner.intern(
                String("result"),
                String("Result"),
                args^,
                origin.copy(),
            )

        if tokens[first].text == "Never" and first == last:
            var args: List[TypeId] = []
            return self.interner.intern(
                String("never"),
                String("Never"),
                args^,
                origin.copy(),
            )

        if (
            tokens[first].text == "borrow"
            or tokens[first].text == "mut"
            or tokens[first].text == "owned"
        ):
            var inner = self.parse_range(tokens, first + 1, last, origin.copy())
            var args: List[TypeId] = [inner.copy()]
            return self.interner.intern(
                String("ownership"),
                tokens[first].text.copy(),
                args^,
                origin.copy(),
            )

        if tokens[first].text == "dyn" and first < last:
            var inner = self.parse_range(tokens, first + 1, last, origin.copy())
            var args: List[TypeId] = [inner.copy()]
            return self.interner.intern(
                String("dyn"),
                String("dyn"),
                args^,
                origin.copy(),
            )

        if tokens[first].text == "(" and tokens[last].text == ")":
            if first + 1 == last:
                var args: List[TypeId] = []
                return self.interner.intern(
                    String("unit"),
                    String("Unit"),
                    args^,
                    origin.copy(),
                )
            var parts = split_ranges(tokens, first + 1, last - 1, ",")
            var types: List[TypeId] = []
            for index in range(len(parts)):
                if parts[index].start <= parts[index].end:
                    types.append(
                        self.parse_range(
                            tokens,
                            parts[index].start,
                            parts[index].end,
                            origin.copy(),
                        )
                    )
            if len(parts) == 1:
                return types[0].copy()
            return self.interner.intern(
                String("tuple"),
                String("Tuple"),
                types^,
                origin.copy(),
            )

        if tokens[first].text == "[" and tokens[last].text == "]":
            var semicolon = find_top_level_text(tokens, first + 1, last - 1, ";")
            if semicolon >= 0:
                var element = self.parse_range(
                    tokens,
                    first + 1,
                    semicolon - 1,
                    origin.copy(),
                )
                var length = join_token_text(tokens, semicolon + 1, last - 1)
                var args: List[TypeId] = [element.copy()]
                return self.interner.intern(
                    String("fixed_array"),
                    length^,
                    args^,
                    origin.copy(),
                )
            var element = self.parse_range(tokens, first + 1, last - 1, origin.copy())
            var args: List[TypeId] = [element.copy()]
            return self.interner.intern(
                String("array"),
                String("View"),
                args^,
                origin.copy(),
            )

        if tokens[first].text == "fn":
            var open = find_top_level_text(tokens, first + 1, last, "(")
            var close = matching_delimiter(tokens, open, last, "(", ")")
            if open < 0 or close < 0:
                return self.poison(origin.copy(), "function type is missing its parameter list")
            var params = split_ranges(tokens, open + 1, close - 1, ",")
            var types: List[TypeId] = []
            for index in range(len(params)):
                if params[index].start <= params[index].end:
                    types.append(
                        self.parse_range(
                            tokens,
                            params[index].start,
                            params[index].end,
                            origin.copy(),
                        )
                    )
            var arrow = find_arrow(tokens, close + 1, last)
            if arrow >= 0:
                var return_end = last
                var using = find_top_level_text(tokens, arrow + 2, last, "using")
                if using >= 0:
                    return_end = using - 1
                types.append(
                    self.parse_range(
                        tokens,
                        arrow + 2,
                        return_end,
                        origin.copy(),
                    )
                )
            else:
                var unit_args: List[TypeId] = []
                types.append(
                    self.interner.intern(
                        String("unit"),
                        String("Unit"),
                        unit_args^,
                        origin.copy(),
                    )
                )
            return self.interner.intern(
                String("function"),
                String("fn"),
                types^,
                origin.copy(),
            )

        var open_generic = first_text(tokens, first + 1, last, "[")
        if open_generic >= 0 and tokens[first].kind == "WORD":
            var close_generic = matching_delimiter(
                tokens,
                open_generic,
                last,
                "[",
                "]",
            )
            if close_generic >= 0 and close_generic == last:
                var args = split_ranges(
                    tokens,
                    open_generic + 1,
                    close_generic - 1,
                    ",",
                )
                var generic_args: List[TypeId] = []
                for index in range(len(args)):
                    if args[index].start <= args[index].end:
                        generic_args.append(
                            self.parse_range(
                                tokens,
                                args[index].start,
                                args[index].end,
                                origin.copy(),
                            )
                        )
                return self.interner.intern(
                    String("nominal"),
                    tokens[first].text.copy(),
                    generic_args^,
                    origin.copy(),
                )

        if tokens[first].kind == "WORD":
            var args: List[TypeId] = []
            return self.interner.intern(
                String("nominal"),
                tokens[first].text.copy(),
                args^,
                origin.copy(),
            )

        return self.poison(origin.copy(), "malformed type expression")

    def poison(mut self, var origin: SourceSpan, var message: String) -> TypeId:
        self.diagnostics.add(Diagnostic("T1001", origin.copy(), message^))
        return TypeId(-1)

    def unify(
        mut self,
        left: TypeId,
        right: TypeId,
        var origin: SourceSpan,
    ) -> TypeId:
        if left.raw < 0 or right.raw < 0:
            return TypeId(-1)
        if left.raw == right.raw:
            return left.copy()
        if self.interner.records[left.raw].kind == "never":
            return right.copy()
        if self.interner.records[right.raw].kind == "never":
            return left.copy()
        if self.interner.records[left.raw].kind == "unknown":
            return right.copy()
        if self.interner.records[right.raw].kind == "unknown":
            return left.copy()

        if (
            self.interner.records[left.raw].kind
                == self.interner.records[right.raw].kind
            and self.interner.records[left.raw].name
                == self.interner.records[right.raw].name
            and len(self.interner.records[left.raw].args)
                == len(self.interner.records[right.raw].args)
        ):
            var args: List[TypeId] = []
            for index in range(len(self.interner.records[left.raw].args)):
                args.append(
                    self.unify(
                        self.interner.records[left.raw].args[index].copy(),
                        self.interner.records[right.raw].args[index].copy(),
                        origin.copy(),
                    )
                )
            return self.interner.intern(
                self.interner.records[left.raw].kind.copy(),
                self.interner.records[left.raw].name.copy(),
                args^,
                origin.copy(),
            )

        self.diagnostics.add(
            Diagnostic(
                "T1002",
                origin.copy(),
                "type expressions do not unify",
            )
        )
        return TypeId(-1)

    def check_finite_layout(
        mut self,
        type_id: TypeId,
        var origin: SourceSpan,
    ) -> Bool:
        if type_id.raw < 0:
            return False
        if self.interner.records[type_id.raw].kind == "dyn":
            self.diagnostics.add(
                Diagnostic(
                    "T1003",
                    origin.copy(),
                    "dynamic protocol values require borrow, Box, or Shared",
                )
            )
            return False
        if (
            self.interner.records[type_id.raw].kind == "ownership"
            and len(self.interner.records[type_id.raw].args) == 1
        ):
            var owned_argument = self.interner.records[type_id.raw].args[0].raw
            if self.interner.records[owned_argument].kind == "dyn":
                return True
        for index in range(len(self.interner.records[type_id.raw].args)):
            if not self.check_finite_layout(
                self.interner.records[type_id.raw].args[index].copy(),
                origin.copy(),
            ):
                return False
        return True


def is_trivia(token: SyntaxToken) -> Bool:
    return (
        token.kind == "WHITESPACE"
        or token.kind == "COMMENT"
        or token.kind == "NEWLINE"
    )


def split_ranges(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    separator: String,
) -> List[TokenRange]:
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
            var range_end = index - 1
            while current <= range_end and is_trivia(tokens[current]):
                current += 1
            while range_end >= current and is_trivia(tokens[range_end]):
                range_end -= 1
            result.append(TokenRange(current, range_end))
            current = index + 1
    var range_end = end
    while current <= range_end and is_trivia(tokens[current]):
        current += 1
    while range_end >= current and is_trivia(tokens[range_end]):
        range_end -= 1
    result.append(TokenRange(current, range_end))
    return result^


def find_top_level_text(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    text: String,
) -> Int:
    if start > end:
        return -1
    var depth = 0
    for index in range(start, end + 1):
        if tokens[index].text == "(" or tokens[index].text == "[" or tokens[index].text == "{":
            if tokens[index].text == text and depth == 0:
                return index
            depth += 1
        elif tokens[index].text == ")" or tokens[index].text == "]" or tokens[index].text == "}":
            depth -= 1
        elif tokens[index].text == text and depth == 0:
            return index
    return -1


def matching_delimiter(
    tokens: List[SyntaxToken],
    open: Int,
    end: Int,
    left: String,
    right: String,
) -> Int:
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


def find_arrow(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end):
        if tokens[index].text == "-" and tokens[index + 1].text == ">":
            return index
    return -1


def first_text(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    text: String,
) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def join_token_text(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var result = String("")
    if start > end:
        return result
    for index in range(start, end + 1):
        if not is_trivia(tokens[index]):
            result += tokens[index].text
    return result
