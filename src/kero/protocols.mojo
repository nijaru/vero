from kero.arena import DefId, ModuleId
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.resolver import Resolution
from kero.source import SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree


struct ProtocolRecord(Movable):
    var name: String
    var module: ModuleId
    var bases: List[String]
    var members: List[String]
    var object_safe: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var module: ModuleId,
        var bases: List[String],
        var members: List[String],
        object_safe: Bool,
        var span: SourceSpan,
    ):
        self.name = name^
        self.module = module.copy()
        self.bases = bases^
        self.members = members^
        self.object_safe = object_safe
        self.span = span^


struct ProtocolImpl(Movable):
    var type_name: String
    var protocol_name: String
    var module: ModuleId
    var span: SourceSpan

    def __init__(
        out self,
        var type_name: String,
        var protocol_name: String,
        var module: ModuleId,
        var span: SourceSpan,
    ):
        self.type_name = type_name^
        self.protocol_name = protocol_name^
        self.module = module.copy()
        self.span = span^


struct DispatchCandidate(Movable):
    var name: String
    var owner: String
    var kind: String
    var definition: DefId
    var viable: Bool

    def __init__(
        out self,
        var name: String,
        var owner: String,
        var kind: String,
        var definition: DefId,
        viable: Bool,
    ):
        self.name = name^
        self.owner = owner^
        self.kind = kind^
        self.definition = definition.copy()
        self.viable = viable


struct ProtocolChecker(Movable):
    var protocols: List[ProtocolRecord]
    var impls: List[ProtocolImpl]
    var candidates: List[DispatchCandidate]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.protocols = []
        self.impls = []
        self.candidates = []
        self.diagnostics = DiagnosticBag()

    def check_module(
        mut self,
        tree: SyntaxTree,
        module: ModuleId,
        resolution: Resolution,
    ):
        for node_index in range(1, len(tree.nodes)):
            if tree.nodes[node_index].kind == "protocol_decl":
                self.add_protocol(tree, node_index, module.copy())
            elif tree.nodes[node_index].kind == "extension_decl":
                self.add_impl(tree, node_index, module.copy(), resolution)

    def add_protocol(mut self, tree: SyntaxTree, node_index: Int, module: ModuleId):
        var name = declaration_name(tree.lexed.tokens, tree.nodes[node_index])
        var bases: List[String] = []
        var colon = -1
        for index in range(tree.nodes[node_index].first_token, tree.nodes[node_index].last_token + 1):
            if tree.lexed.tokens[index].text == ":":
                colon = index
                break
        if colon >= 0:
            var base = next_word(tree.lexed.tokens, colon + 1, tree.nodes[node_index].last_token)
            if base >= 0:
                bases.append(tree.lexed.tokens[base].text.copy())

        var members: List[String] = []
        var object_safe = True
        for child in range(1, len(tree.nodes)):
            if tree.nodes[child].parent < 0 or tree.nodes[child].parent >= len(tree.nodes):
                continue
            if tree.nodes[child].kind != "suite":
                continue
            for member_index in range(1, len(tree.nodes)):
                if tree.nodes[member_index].parent != child:
                    continue
                var member = member_name(tree.lexed.tokens, tree.nodes[member_index])
                if member != "":
                    members.append(member^)
                if tree.nodes[member_index].kind == "expression":
                    if first_text(
                        tree.lexed.tokens,
                        tree.nodes[member_index].first_token,
                        tree.nodes[member_index].last_token,
                        "type",
                    ) >= 0:
                        object_safe = False
                        self.diagnostics.add(
                            Diagnostic(
                                "N3003",
                                tree.nodes[member_index].span.copy(),
                                "protocol with associated types is not dyn-compatible",
                            )
                        )
                if has_text(
                    tree.lexed.tokens,
                    tree.nodes[member_index].first_token,
                    tree.nodes[member_index].last_token,
                    "Self",
                ) or has_text(
                    tree.lexed.tokens,
                    tree.nodes[member_index].first_token,
                    tree.nodes[member_index].last_token,
                    "async",
                ):
                    object_safe = False
                    self.diagnostics.add(
                        Diagnostic(
                            "N3003",
                            tree.nodes[member_index].span.copy(),
                            "protocol member is not dyn-compatible",
                        )
                    )

        for existing in range(len(self.protocols)):
            if self.protocols[existing].name == name:
                self.diagnostics.add(
                    Diagnostic(
                        "N3002",
                        tree.nodes[node_index].span.copy(),
                        "duplicate protocol declaration",
                    )
                )
        self.protocols.append(
            ProtocolRecord(
                name^,
                module.copy(),
                bases^,
                members^,
                object_safe,
                tree.nodes[node_index].span.copy(),
            )
        )

    def add_impl(
        mut self,
        tree: SyntaxTree,
        node_index: Int,
        module: ModuleId,
        resolution: Resolution,
    ):
        var type_index = next_word(
            tree.lexed.tokens,
            tree.nodes[node_index].first_token + 1,
            tree.nodes[node_index].last_token,
        )
        if type_index < 0:
            return
        var protocol = String("")
        var colon = first_text(
            tree.lexed.tokens,
            type_index + 1,
            tree.nodes[node_index].last_token,
            ":",
        )
        if colon >= 0:
            var protocol_index = next_word(
                tree.lexed.tokens,
                colon + 1,
                tree.nodes[node_index].last_token,
            )
            if protocol_index >= 0:
                protocol = tree.lexed.tokens[protocol_index].text.copy()
        if protocol == "":
            return

        var type_name = tree.lexed.tokens[type_index].text.copy()
        var type_defined = has_definition(resolution, type_name, "struct_decl") or has_definition(resolution, type_name, "enum_decl") or has_definition(resolution, type_name, "type_alias")
        var protocol_defined = False
        for index in range(len(self.protocols)):
            if self.protocols[index].name == protocol:
                protocol_defined = True
        if not type_defined and not protocol_defined:
            self.diagnostics.add(
                Diagnostic(
                    "N3001",
                    tree.nodes[node_index].span.copy(),
                    "conformance is orphaned: package defines neither type nor protocol",
                )
            )
        for index in range(len(self.impls)):
            if (
                self.impls[index].type_name == type_name
                and self.impls[index].protocol_name == protocol
            ):
                self.diagnostics.add(
                    Diagnostic(
                        "N3002",
                        tree.nodes[node_index].span.copy(),
                        "conformance overlaps an existing implementation",
                    )
                )
        self.impls.append(
            ProtocolImpl(
                type_name^,
                protocol^,
                module.copy(),
                tree.nodes[node_index].span.copy(),
            )
        )

    def candidates_for(mut self, name: String) -> List[DispatchCandidate]:
        var result: List[DispatchCandidate] = []
        for index in range(len(self.protocols)):
            for member_index in range(len(self.protocols[index].members)):
                if self.protocols[index].members[member_index] == name:
                    result.append(
                        DispatchCandidate(
                            name.copy(),
                            self.protocols[index].name.copy(),
                            String("protocol_member"),
                            DefId(-1),
                            True,
                        )
                    )
        return result^


def operator_protocol(operator: String) -> String:
    if operator == "+":
        return String("Add")
    if operator == "-":
        return String("Sub")
    if operator == "*":
        return String("Mul")
    if operator == "/":
        return String("Div")
    if operator == "%":
        return String("Rem")
    if operator == "~":
        return String("BitNot")
    if operator == "&":
        return String("BitAnd")
    if operator == "|":
        return String("BitOr")
    if operator == "^":
        return String("BitXor")
    if operator == "<<":
        return String("Shl")
    if operator == ">>":
        return String("Shr")
    if operator == "==" or operator == "!=":
        return String("PartialEq")
    if operator == "<" or operator == ">" or operator == "<=" or operator == ">=":
        return String("PartialOrd")
    if operator == "[]":
        return String("Index")
    return String("")


def declaration_name(tokens: List[SyntaxToken], node: SyntaxNode) -> String:
    var keyword = first_text(tokens, node.first_token, node.last_token, "protocol")
    if keyword < 0:
        return String("")
    var name = next_word(tokens, keyword + 1, node.last_token)
    if name < 0:
        return String("")
    return tokens[name].text.copy()


def member_name(tokens: List[SyntaxToken], node: SyntaxNode) -> String:
    var function_keyword = first_text(tokens, node.first_token, node.last_token, "fn")
    if function_keyword >= 0:
        var name = next_word(tokens, function_keyword + 1, node.last_token)
        if name >= 0:
            return tokens[name].text.copy()
    var type = first_text(tokens, node.first_token, node.last_token, "type")
    if type >= 0:
        var name = next_word(tokens, type + 1, node.last_token)
        if name >= 0:
            return tokens[name].text.copy()
    return String("")


def has_definition(resolution: Resolution, name: String, kind: String) -> Bool:
    for index in range(len(resolution.definitions)):
        if (
            resolution.definitions[index].name == name
            and resolution.definitions[index].kind == kind
        ):
            return True
    return False


def first_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def next_word(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD":
            return index
    return -1


def has_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    return first_text(tokens, start, end, text) >= 0
