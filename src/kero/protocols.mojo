from kero.arena import DefId, ModuleId
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.resolver import Resolution
from kero.source import SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree


struct AssociatedTypeRequirement(Movable):
    var name: String
    var bound: String
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var bound: String,
        var span: SourceSpan,
    ):
        self.name = name^
        self.bound = bound^
        self.span = span^


struct AssociatedTypeBinding(Movable):
    var name: String
    var value: String
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var value: String,
        var span: SourceSpan,
    ):
        self.name = name^
        self.value = value^
        self.span = span^


struct ProtocolRecord(Movable):
    var name: String
    var module: ModuleId
    var bases: List[String]
    var members: List[String]
    var associated_types: List[AssociatedTypeRequirement]
    var object_safe: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var module: ModuleId,
        var bases: List[String],
        var members: List[String],
        var associated_types: List[AssociatedTypeRequirement],
        object_safe: Bool,
        var span: SourceSpan,
    ):
        self.name = name^
        self.module = module.copy()
        self.bases = bases^
        self.members = members^
        self.associated_types = associated_types^
        self.object_safe = object_safe
        self.span = span^


struct ProtocolImpl(Movable):
    var type_name: String
    var protocol_name: String
    var module: ModuleId
    var associated_bindings: List[AssociatedTypeBinding]
    var unsafe: Bool
    var span: SourceSpan

    def __init__(
        out self,
        var type_name: String,
        var protocol_name: String,
        var module: ModuleId,
        var associated_bindings: List[AssociatedTypeBinding],
        unsafe: Bool,
        var span: SourceSpan,
    ):
        self.type_name = type_name^
        self.protocol_name = protocol_name^
        self.module = module.copy()
        self.associated_bindings = associated_bindings^
        self.unsafe = unsafe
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
            elif tree.nodes[node_index].kind == "implementation_decl":
                self.add_impl(tree, node_index, module.copy(), resolution)

    def add_protocol(mut self, tree: SyntaxTree, node_index: Int, module: ModuleId):
        var name = declaration_name(tree.lexed.tokens, tree.nodes[node_index])
        var bases: List[String] = []
        var extends = first_text(
            tree.lexed.tokens,
            tree.nodes[node_index].first_token,
            tree.nodes[node_index].last_token,
            "extends",
        )
        if extends >= 0:
            var base_end = extends + 1
            while (
                base_end <= tree.nodes[node_index].last_token
                and tree.lexed.tokens[base_end].kind != "NEWLINE"
                and tree.lexed.tokens[base_end].kind != "EOF"
            ):
                base_end += 1
            base_end -= 1
            var base_depth = 0
            var base_scan = extends + 1
            while base_scan <= base_end:
                if tree.lexed.tokens[base_scan].text == "[":
                    base_depth += 1
                elif tree.lexed.tokens[base_scan].text == "]":
                    if base_depth > 0:
                        base_depth -= 1
                elif (
                    base_depth == 0
                    and tree.lexed.tokens[base_scan].kind == "WORD"
                ):
                    bases.append(tree.lexed.tokens[base_scan].text.copy())
                base_scan += 1

        var members: List[String] = []
        var associated_types: List[AssociatedTypeRequirement] = []
        var object_safe = True
        for child in range(1, len(tree.nodes)):
            if (
                tree.nodes[child].parent != node_index
                or tree.nodes[child].kind != "suite"
            ):
                continue
            for member_index in range(1, len(tree.nodes)):
                if tree.nodes[member_index].parent != child:
                    continue
                var member = member_name(tree.lexed.tokens, tree.nodes[member_index])
                if member != "":
                    members.append(member.copy())
                var associated = first_text(
                    tree.lexed.tokens,
                    tree.nodes[member_index].first_token,
                    tree.nodes[member_index].last_token,
                    "type",
                )
                if associated >= 0:
                    var associated_name = next_word(
                        tree.lexed.tokens,
                        associated + 1,
                        tree.nodes[member_index].last_token,
                    )
                    if associated_name >= 0:
                        var bound = type_tail(
                            tree.lexed.tokens,
                            associated_name + 1,
                            tree.nodes[member_index].last_token,
                        )
                        associated_types.append(
                            AssociatedTypeRequirement(
                                tree.lexed.tokens[associated_name].text.copy(),
                                bound^,
                                tree.nodes[member_index].span.copy(),
                            )
                        )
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
                associated_types^,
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
        var implement = first_text(
            tree.lexed.tokens,
            tree.nodes[node_index].first_token,
            tree.nodes[node_index].last_token,
            "implement",
        )
        if implement < 0:
            return
        var protocol_index = next_word(
            tree.lexed.tokens,
            implement + 1,
            tree.nodes[node_index].last_token,
        )
        var for_index = first_text(
            tree.lexed.tokens,
            protocol_index + 1,
            tree.nodes[node_index].last_token,
            "for",
        )
        var type_index = -1
        if for_index >= 0:
            type_index = next_word(
                tree.lexed.tokens,
                for_index + 1,
                tree.nodes[node_index].last_token,
            )
        if protocol_index < 0 or type_index < 0:
            return

        var protocol = tree.lexed.tokens[protocol_index].text.copy()
        var type_name = tree.lexed.tokens[type_index].text.copy()
        var type_defined = owns_definition(
            resolution,
            module,
            type_name,
            "struct_decl",
        ) or owns_definition(
            resolution,
            module,
            type_name,
            "enum_decl",
        ) or owns_definition(
            resolution,
            module,
            type_name,
            "type_alias",
        )
        var protocol_defined = owns_definition(
            resolution,
            module,
            protocol,
            "protocol_decl",
        )
        if not type_defined and not protocol_defined:
            self.diagnostics.add(
                Diagnostic(
                    "N3001",
                    tree.nodes[node_index].span.copy(),
                    "conformance is orphaned: package defines neither type nor protocol",
                )
            )

        var associated_bindings: List[AssociatedTypeBinding] = []
        for suite in range(1, len(tree.nodes)):
            if (
                tree.nodes[suite].parent != node_index
                or tree.nodes[suite].kind != "suite"
            ):
                continue
            for child in range(1, len(tree.nodes)):
                if tree.nodes[child].parent != suite:
                    continue
                var binding_type = first_text(
                    tree.lexed.tokens,
                    tree.nodes[child].first_token,
                    tree.nodes[child].last_token,
                    "type",
                )
                if binding_type < 0:
                    continue
                var binding_name = next_word(
                    tree.lexed.tokens,
                    binding_type + 1,
                    tree.nodes[child].last_token,
                )
                var equals = first_text(
                    tree.lexed.tokens,
                    binding_type + 1,
                    tree.nodes[child].last_token,
                    "=",
                )
                if binding_name >= 0 and equals >= 0:
                    var value = type_tail(
                        tree.lexed.tokens,
                        equals + 1,
                        tree.nodes[child].last_token,
                    )
                    associated_bindings.append(
                        AssociatedTypeBinding(
                            tree.lexed.tokens[binding_name].text.copy(),
                            value^,
                            tree.nodes[child].span.copy(),
                        )
                    )

        for protocol_index in range(len(self.protocols)):
            if self.protocols[protocol_index].name != protocol:
                continue
            for requirement_index in range(
                len(self.protocols[protocol_index].associated_types)
            ):
                var required_name = self.protocols[protocol_index].associated_types[
                    requirement_index
                ].name.copy()
                var binding_found = False
                for binding_index in range(len(associated_bindings)):
                    if associated_bindings[binding_index].name == required_name:
                        binding_found = True
                        break
                if not binding_found:
                    self.diagnostics.add(
                        Diagnostic(
                            "N3004",
                            tree.nodes[node_index].span.copy(),
                            String("conformance is missing associated type '")
                                + required_name
                                + String("'"),
                        )
                    )
            for left in range(len(associated_bindings)):
                for right in range(left + 1, len(associated_bindings)):
                    if associated_bindings[left].name == associated_bindings[right].name:
                        self.diagnostics.add(
                            Diagnostic(
                                "N3005",
                                associated_bindings[right].span.copy(),
                                String("associated type binding is duplicated"),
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
        var is_unsafe = first_text(
            tree.lexed.tokens,
            tree.nodes[node_index].first_token,
            implement,
            "unsafe",
        ) >= 0
        self.impls.append(
            ProtocolImpl(
                type_name^,
                protocol^,
                module.copy(),
                associated_bindings^,
                is_unsafe,
                tree.nodes[node_index].span.copy(),
            )
        )

    def associated_type(
        self,
        protocol_name: String,
        type_name: String,
    ) -> String:
        for index in range(len(self.impls)):
            if self.impls[index].protocol_name != protocol_name:
                continue
            for binding_index in range(
                len(self.impls[index].associated_bindings)
            ):
                if self.impls[index].associated_bindings[binding_index].name == type_name:
                    return self.impls[index].associated_bindings[binding_index].value.copy()
        return String("")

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


def owns_definition(
    resolution: Resolution,
    module: ModuleId,
    name: String,
    kind: String,
) -> Bool:
    for index in range(len(resolution.definitions)):
        if (
            resolution.definitions[index].module.raw == module.raw
            and resolution.definitions[index].name == name
            and resolution.definitions[index].kind == kind
        ):
            return True
    return False


def type_tail(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> String:
    var result = String("")
    var current = start
    while current <= end:
        if tokens[current].kind == "WORD" or (
            tokens[current].kind == "PUNCT"
            and (
                tokens[current].text == "."
                or tokens[current].text == "["
                or tokens[current].text == "]"
                or tokens[current].text == ","
                or tokens[current].text == "!"
                or tokens[current].text == "?"
                or tokens[current].text == "("
                or tokens[current].text == ")"
            )
        ):
            result += tokens[current].text
        current += 1
    return result^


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
