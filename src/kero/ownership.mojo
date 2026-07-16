from kero.arena import PlaceId
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceSpan
from kero.syntax import SyntaxToken, SyntaxTree


struct StructOwnership(Movable):
    var name: String
    var fields: List[String]
    var reverse_fields: List[String]
    var copyable: Bool
    var custom_drop: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var fields: List[String],
        var reverse_fields: List[String],
        copyable: Bool,
        custom_drop: Bool,
        var span: SourceSpan,
    ):
        self.name = name^
        self.fields = fields^
        self.reverse_fields = reverse_fields^
        self.copyable = copyable
        self.custom_drop = custom_drop
        self.span = span^


struct PlaceRecord(Movable):
    var id: PlaceId
    var owner: Int
    var name: String
    var type_name: String
    var mutable: Bool
    var copyable: Bool
    var state: String
    var span: SourceSpan

    def __init__(
        out self,
        var id: PlaceId,
        owner: Int,
        var name: String,
        var type_name: String,
        mutable: Bool,
        copyable: Bool,
        var state: String,
        var span: SourceSpan,
    ):
        self.id = id.copy()
        self.owner = owner
        self.name = name^
        self.type_name = type_name^
        self.mutable = mutable
        self.copyable = copyable
        self.state = state^
        self.span = span^


struct OwnershipEvent(Movable):
    var place: PlaceId
    var operation: String
    var before: String
    var after: String
    var span: SourceSpan

    def __init__(
        out self,
        var place: PlaceId,
        var operation: String,
        var before: String,
        var after: String,
        var span: SourceSpan,
    ):
        self.place = place.copy()
        self.operation = operation^
        self.before = before^
        self.after = after^
        self.span = span^


struct FailureOwnership(Movable):
    var call: String
    var input: PlaceId
    var on_error: String
    var span: SourceSpan

    def __init__(
        out self,
        var call: String,
        var input: PlaceId,
        var on_error: String,
        var span: SourceSpan,
    ):
        self.call = call^
        self.input = input.copy()
        self.on_error = on_error^
        self.span = span^


def find_function_suite(tree: SyntaxTree, function: Int) -> Int:
    return find_child_kind(tree, function, "suite")


def find_child_kind(tree: SyntaxTree, parent: Int, kind: String) -> Int:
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
        if tokens[index].text == "struct":
            seen = True
    return String("")


def has_copy_attribute(tree: SyntaxTree, node: Int) -> Bool:
    var start = node - 3
    if start < 1:
        start = 1
    for index in range(start, node):
        if tree.nodes[index].kind != "attribute":
            continue
        if has_token(
            tree.lexed.tokens,
            tree.nodes[index].first_token,
            tree.nodes[index].last_token,
            "Copy",
        ):
            return True
    return False


def has_token(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return find_text(tokens, start, end, text) >= 0


def find_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    if start > end:
        return -1
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def first_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    return next_word(tokens, start, end)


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


def next_parameter_end(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].text == ",":
            return index - 1
    return end


def if_equals_or_end(equals: Int, end: Int) -> Int:
    if equals >= 0:
        return equals - 1
    return end


def join_words(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var result = String("")
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD" or tokens[index].text == "[" or tokens[index].text == "]":
            result += tokens[index].text
    return result


def single_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    var found = -1
    for index in range(start, end + 1):
        if tokens[index].kind != "WORD":
            continue
        if found >= 0:
            return -1
        found = index
    return found


def starts_with(value: String, prefix: String) -> Bool:
    if value.byte_length() < prefix.byte_length():
        return False
    return value[byte=0 : prefix.byte_length()] == prefix


def contains_int(values: List[Int], value: Int) -> Bool:
    for index in range(len(values)):
        if values[index] == value:
            return True
    return False


def is_parameter_modifier(text: String) -> Bool:
    return (
        text == "mut"
        or text == "owned"
        or text == "const"
        or text == "inout"
        or text == "using"
    )


def is_ownership_keyword(text: String) -> Bool:
    return (
        text == "let"
        or text == "var"
        or text == "const"
        or text == "return"
        or text == "consume"
        or text == "if"
        or text == "else"
        or text == "match"
        or text == "Some"
        or text == "None"
        or text == "Ok"
        or text == "Err"
        or text == "true"
        or text == "false"
    )


struct OwnershipReport(Movable):
    var places: List[PlaceRecord]
    var events: List[OwnershipEvent]
    var failures: List[FailureOwnership]
    var structs: List[StructOwnership]
    var diagnostics: DiagnosticBag
    var next_place: Int

    def __init__(out self):
        self.places = []
        self.events = []
        self.failures = []
        self.structs = []
        self.diagnostics = DiagnosticBag()
        self.next_place = 0

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def check_tree(mut self, tree: SyntaxTree):
        self.collect_structs(tree)
        for node_index in range(1, len(tree.nodes)):
            if tree.nodes[node_index].kind != "function_decl":
                continue
            var suite = find_function_suite(tree, node_index)
            if suite < 0:
                continue
            self.add_parameters(tree, node_index, suite)
            for child in range(1, len(tree.nodes)):
                if tree.nodes[child].parent != suite:
                    continue
                if (
                    tree.nodes[child].kind == "let_stmt"
                    or tree.nodes[child].kind == "let_else_stmt"
                    or tree.nodes[child].kind == "async_let_stmt"
                    or tree.nodes[child].kind == "var_stmt"
                ):
                    self.process_binding(tree, node_index, child)
                elif (
                    tree.nodes[child].kind == "return_stmt"
                    or tree.nodes[child].kind == "expression"
                    or tree.nodes[child].kind == "assignment"
                ):
                    self.process_statement(tree, node_index, child)
            self.schedule_drops(
                node_index,
                tree.nodes[suite].span.copy(),
            )

    def collect_structs(mut self, tree: SyntaxTree):
        for node_index in range(1, len(tree.nodes)):
            if tree.nodes[node_index].kind != "struct_decl":
                continue
            var name = declaration_name(
                tree.lexed.tokens,
                tree.nodes[node_index].first_token,
                tree.nodes[node_index].last_token,
            )
            if name == "":
                continue
            var fields: List[String] = []
            var custom_drop = False
            var suite = find_child_kind(tree, node_index, "suite")
            if suite >= 0:
                for child in range(1, len(tree.nodes)):
                    if tree.nodes[child].parent != suite:
                        continue
                    if has_token(
                        tree.lexed.tokens,
                        tree.nodes[child].first_token,
                        tree.nodes[child].last_token,
                        "drop",
                    ):
                        custom_drop = True
                    var colon = find_text(
                        tree.lexed.tokens,
                        tree.nodes[child].first_token,
                        tree.nodes[child].last_token,
                        ":",
                    )
                    if colon > tree.nodes[child].first_token:
                        var field = next_word(
                            tree.lexed.tokens,
                            tree.nodes[child].first_token,
                            colon - 1,
                        )
                        if field >= 0:
                            fields.append(tree.lexed.tokens[field].text.copy())
            var copyable = has_copy_attribute(tree, node_index)
            var reverse_fields: List[String] = []
            for reverse in range(len(fields)):
                reverse_fields.append(fields[len(fields) - reverse - 1].copy())
            self.structs.append(
                StructOwnership(
                    name^,
                    fields^,
                    reverse_fields^,
                    copyable,
                    custom_drop,
                    tree.nodes[node_index].span.copy(),
                )
            )
            if copyable and custom_drop:
                self.diagnostics.add(
                    Diagnostic(
                        "O4003",
                        tree.nodes[node_index].span.copy(),
                        "Copy and custom Drop cannot be implemented together",
                    )
                )

    def add_parameters(mut self, tree: SyntaxTree, owner: Int, suite: Int):
        var open = find_text(
            tree.lexed.tokens,
            tree.nodes[owner].first_token,
            tree.nodes[owner].last_token,
            "(",
        )
        if open < 0:
            return
        var close = matching_close(
            tree.lexed.tokens,
            open,
            tree.nodes[owner].last_token,
        )
        if close < 0:
            return
        var index = open + 1
        while index < close:
            if tree.lexed.tokens[index].kind != "WORD":
                index += 1
                continue
            var previous = ""
            if index > open + 1:
                previous = tree.lexed.tokens[index - 1].text.copy()
            if (
                previous == "(" or previous == ","
            ) and not is_parameter_modifier(tree.lexed.tokens[index].text):
                var name = tree.lexed.tokens[index].text.copy()
                var colon = find_text(tree.lexed.tokens, index + 1, close - 1, ":")
                var type_name = String("")
                if colon >= 0:
                    type_name = join_words(
                        tree.lexed.tokens,
                        colon + 1,
                        next_parameter_end(tree.lexed.tokens, colon + 1, close - 1),
                    )
                var parameter_copyable = self.is_copyable(type_name)
                self.add_place(
                    owner,
                    name^,
                    type_name^,
                    False,
                    parameter_copyable,
                    String("initialized"),
                    tree.lexed.tokens[index].span.copy(),
                )
            index += 1

    def process_binding(mut self, tree: SyntaxTree, owner: Int, node: Int):
        var keyword = first_word(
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
        var name_index = next_word(
            tree.lexed.tokens,
            keyword + 1,
            tree.nodes[node].last_token,
        )
        if name_index < 0 or tree.lexed.tokens[name_index].text == "_":
            return
        var equals = find_text(
            tree.lexed.tokens,
            name_index + 1,
            tree.nodes[node].last_token,
            "=",
        )
        var colon = find_text(
            tree.lexed.tokens,
            name_index + 1,
            tree.nodes[node].last_token,
            ":",
        )
        var type_name = String("")
        if colon >= 0 and (equals < 0 or colon < equals):
            type_name = join_words(
                tree.lexed.tokens,
                colon + 1,
                if_equals_or_end(
                    equals,
                    tree.nodes[node].last_token,
                ),
            )
        var copyable = self.is_copyable(type_name)
        var state = String("initialized")
        if starts_with(type_name, "MaybeUninit"):
            state = String("uninitialized")
        if equals < 0 and state != "uninitialized":
            state = String("uninitialized")
            self.diagnostics.add(
                Diagnostic(
                    "O4004",
                    tree.nodes[node].span.copy(),
                    "local binding is not definitely initialized",
                )
            )
        self.add_place(
            owner,
            tree.lexed.tokens[name_index].text.copy(),
            type_name^,
            tree.lexed.tokens[keyword].text == "var",
            copyable,
            state^,
            tree.lexed.tokens[name_index].span.copy(),
        )
        if equals >= 0:
            self.process_tokens(
                tree,
                owner,
                node,
                name_index,
                equals + 1,
            )
            var source = single_word(
                tree.lexed.tokens,
                equals + 1,
                tree.nodes[node].last_token,
            )
            if source >= 0:
                self.move_place(
                    owner,
                    tree.lexed.tokens[source].text.copy(),
                    tree.lexed.tokens[source].span.copy(),
                    String("assignment"),
                )

    def process_statement(mut self, tree: SyntaxTree, owner: Int, node: Int):
        self.process_tokens(
            tree,
            owner,
            node,
            -1,
            tree.nodes[node].first_token,
        )
        if tree.nodes[node].kind == "return_stmt":
            var source = single_word(
                tree.lexed.tokens,
                tree.nodes[node].first_token + 1,
                tree.nodes[node].last_token,
            )
            if source >= 0:
                self.move_place(
                    owner,
                    tree.lexed.tokens[source].text.copy(),
                    tree.lexed.tokens[source].span.copy(),
                    String("return"),
                )

    def process_tokens(
        mut self,
        tree: SyntaxTree,
        owner: Int,
        node: Int,
        skip_name: Int,
        start: Int,
    ):
        var consumed: List[Int] = []
        var index = start
        while index <= tree.nodes[node].last_token:
            if (
                tree.lexed.tokens[index].text == "."
                and index + 2 <= tree.nodes[node].last_token
                and tree.lexed.tokens[index + 1].text == "."
            ):
                var base = next_word(
                    tree.lexed.tokens,
                    index + 2,
                    tree.nodes[node].last_token,
                )
                if base >= 0:
                    consumed.append(base)
                    self.move_place(
                        owner,
                        tree.lexed.tokens[base].text.copy(),
                        tree.lexed.tokens[base].span.copy(),
                        String("struct_update"),
                    )
            if (
                tree.lexed.tokens[index].text == "assume_init"
                and index >= 2
                and tree.lexed.tokens[index - 1].text == "."
                and tree.lexed.tokens[index - 2].kind == "WORD"
            ):
                var slot = tree.lexed.tokens[index - 2].text.copy()
                var place = self.find_place(owner, slot)
                if place >= 0 and self.report_state(place) == "uninitialized":
                    consumed.append(index - 2)
                    self.assume_initialized(
                        owner,
                        slot^,
                        tree.lexed.tokens[index - 2].span.copy(),
                    )
            if (
                tree.lexed.tokens[index].text == "write"
                and index >= 2
                and tree.lexed.tokens[index - 1].text == "."
                and tree.lexed.tokens[index - 2].kind == "WORD"
            ):
                var slot = tree.lexed.tokens[index - 2].text.copy()
                var place = self.find_place(owner, slot)
                if place >= 0:
                    consumed.append(index - 2)
                    self.initialize_place(
                        owner,
                        slot^,
                        tree.lexed.tokens[index - 2].span.copy(),
                        String("initialize"),
                    )
            if tree.lexed.tokens[index].text == "consume":
                var open = next_nontrivia(tree.lexed.tokens, index + 1, tree.nodes[node].last_token)
                var target = next_word(tree.lexed.tokens, open + 1, tree.nodes[node].last_token)
                if open >= 0 and tree.lexed.tokens[open].text == "(" and target >= 0:
                    consumed.append(target)
                    self.move_place(
                        owner,
                        tree.lexed.tokens[target].text.copy(),
                        tree.lexed.tokens[target].span.copy(),
                        String("consume"),
                    )
            if (
                tree.lexed.tokens[index].kind == "WORD"
                and starts_with(tree.lexed.tokens[index].text, "try_")
            ):
                var open = next_nontrivia(
                    tree.lexed.tokens,
                    index + 1,
                    tree.nodes[node].last_token,
                )
                var target = next_word(
                    tree.lexed.tokens,
                    open + 1,
                    tree.nodes[node].last_token,
                )
                if open >= 0 and tree.lexed.tokens[open].text == "(" and target >= 0:
                    var place = self.find_place(
                        owner,
                        tree.lexed.tokens[target].text,
                    )
                    if place >= 0:
                        consumed.append(target)
                        self.move_place(
                            owner,
                            tree.lexed.tokens[target].text.copy(),
                            tree.lexed.tokens[target].span.copy(),
                            String("fallible_consume"),
                        )
                        self.failures.append(
                            FailureOwnership(
                                tree.lexed.tokens[index].text.copy(),
                                self.places[place].id.copy(),
                                String("drop_on_error"),
                                tree.lexed.tokens[index].span.copy(),
                            )
                        )
            index += 1
        for index in range(start, tree.nodes[node].last_token + 1):
            if index == skip_name or contains_int(consumed, index):
                continue
            if tree.lexed.tokens[index].kind != "WORD":
                continue
            var text = tree.lexed.tokens[index].text.copy()
            if is_ownership_keyword(text) or text == "consume":
                continue
            var place = self.find_place(owner, text)
            if place < 0:
                continue
            if self.places[place].state == "uninitialized":
                self.diagnostics.add(
                    Diagnostic(
                        "O4004",
                        tree.lexed.tokens[index].span.copy(),
                        "read of a place before initialization",
                    )
                )
            elif self.places[place].state == "moved":
                self.diagnostics.add(
                    Diagnostic(
                        "O4001",
                        tree.lexed.tokens[index].span.copy(),
                        "use of a place after move",
                    )
                )
            if index + 1 <= tree.nodes[node].last_token and tree.lexed.tokens[index + 1].text == "=" :
                if not self.places[place].mutable:
                    self.diagnostics.add(
                        Diagnostic(
                            "O4002",
                            tree.lexed.tokens[index].span.copy(),
                            "assignment requires a mutable binding",
                        )
                    )

    def report_state(self, place: Int) -> String:
        return self.places[place].state.copy()

    def initialize_place(
        mut self,
        owner: Int,
        name: String,
        span: SourceSpan,
        operation: String,
    ):
        var place = self.find_place(owner, name)
        if place < 0:
            return
        var before = self.places[place].state.copy()
        if before != "uninitialized":
            self.diagnostics.add(
                Diagnostic(
                    "O4006",
                    span.copy(),
                    "MaybeUninit place is initialized more than once",
                )
            )
            return
        self.places[place].state = String("initialized")
        self.events.append(
            OwnershipEvent(
                self.places[place].id.copy(),
                operation.copy(),
                before^,
                String("initialized"),
                span.copy(),
            )
        )

    def assume_initialized(mut self, owner: Int, name: String, span: SourceSpan):
        var place = self.find_place(owner, name)
        if place < 0:
            return
        var before = self.places[place].state.copy()
        self.places[place].state = String("moved")
        self.events.append(
            OwnershipEvent(
                self.places[place].id.copy(),
                String("assume_init"),
                before^,
                String("moved"),
                span.copy(),
            )
        )

    def schedule_drops(mut self, owner: Int, span: SourceSpan):
        for index in range(len(self.places) - 1, -1, -1):
            if (
                self.places[index].owner == owner
                and self.places[index].state == "initialized"
                and not self.places[index].copyable
            ):
                var before = self.places[index].state.copy()
                self.places[index].state = String("dropped")
                self.events.append(
                    OwnershipEvent(
                        self.places[index].id.copy(),
                        String("drop"),
                        before^,
                        String("dropped"),
                        span.copy(),
                    )
                )

    def add_place(
        mut self,
        owner: Int,
        var name: String,
        var type_name: String,
        mutable: Bool,
        copyable: Bool,
        var state: String,
        var span: SourceSpan,
    ):
        self.places.append(
            PlaceRecord(
                PlaceId(self.next_place),
                owner,
                name^,
                type_name^,
                mutable,
                copyable,
                state^,
                span^,
            )
        )
        self.next_place += 1

    def find_place(self, owner: Int, name: String) -> Int:
        for index in range(len(self.places) - 1, -1, -1):
            if (
                self.places[index].owner == owner
                and self.places[index].name == name
            ):
                return index
        return -1

    def move_place(
        mut self,
        owner: Int,
        name: String,
        span: SourceSpan,
        operation: String,
    ):
        var place = self.find_place(owner, name)
        if place < 0:
            return
        var before = self.places[place].state.copy()
        if before == "uninitialized":
            self.diagnostics.add(
                Diagnostic(
                    "O4004",
                    span.copy(),
                    "move of a place before initialization",
                )
            )
            return
        if self.places[place].copyable:
            self.events.append(
                OwnershipEvent(
                    self.places[place].id.copy(),
                    String("copy"),
                    before^,
                    String("initialized"),
                    span.copy(),
                )
            )
            return
        if before == "moved":
            self.diagnostics.add(
                Diagnostic(
                    "O4005",
                    span.copy(),
                    "place is moved more than once",
                )
            )
        self.places[place].state = String("moved")
        self.events.append(
            OwnershipEvent(
                self.places[place].id.copy(),
                operation.copy(),
                before^,
                String("moved"),
                span.copy(),
            )
        )

    def is_copyable(self, type_name: String) -> Bool:
        if type_name == "":
            return False
        var builtins = [
            String("Int"),
            String("I8"),
            String("I16"),
            String("I32"),
            String("I64"),
            String("U8"),
            String("U16"),
            String("U32"),
            String("U64"),
            String("F32"),
            String("F64"),
            String("Bool"),
            String("Byte"),
            String("Rune"),
            String("Str"),
            String("RawPtr"),
        ]
        for index in range(len(builtins)):
            if type_name == builtins[index]:
                return True
        for index in range(len(self.structs)):
            if self.structs[index].name == type_name:
                return self.structs[index].copyable
        return False


def analyze_ownership(tree: SyntaxTree) -> OwnershipReport:
    var report = OwnershipReport()
    report.check_tree(tree)
    return report^
