from kero.arena import DefId, ModuleId, ScopeId
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.parser import declaration_kind, parse_source
from kero.source import SourceFile, SourceId, SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree


struct ModuleSource(Movable):
    var path: String
    var id: SourceId
    var text: String

    def __init__(
        out self,
        var path: String,
        var id: SourceId,
        var text: String,
    ):
        self.path = path^
        self.id = id.copy()
        self.text = text^


struct ImportName(Movable):
    var name: String
    var binding: String
    var span: SourceSpan

    def __init__(
        out self,
        var name: String,
        var binding: String,
        var span: SourceSpan,
    ):
        self.name = name^
        self.binding = binding^
        self.span = span^


struct ImportSpec(Movable):
    var owner: ModuleId
    var path: String
    var names: List[ImportName]
    var span: SourceSpan

    def __init__(
        out self,
        var owner: ModuleId,
        var path: String,
        var names: List[ImportName],
        var span: SourceSpan,
    ):
        self.owner = owner.copy()
        self.path = path^
        self.names = names^
        self.span = span^


struct ModuleRecord(Movable):
    var id: ModuleId
    var path: String
    var root: ScopeId
    var imports: List[String]
    var definitions: List[DefId]

    def __init__(
        out self,
        var id: ModuleId,
        var path: String,
        var root: ScopeId,
    ):
        self.id = id.copy()
        self.path = path^
        self.root = root.copy()
        self.imports = []
        self.definitions = []


struct ScopeRecord(Movable):
    var id: ScopeId
    var module: ModuleId
    var parent: ScopeId
    var definitions: List[DefId]

    def __init__(
        out self,
        var id: ScopeId,
        var module: ModuleId,
        var parent: ScopeId,
    ):
        self.id = id.copy()
        self.module = module.copy()
        self.parent = parent.copy()
        self.definitions = []


struct Definition(Movable):
    var id: DefId
    var module: ModuleId
    var scope: ScopeId
    var name: String
    var kind: String
    var public: Bool
    var span: SourceSpan
    var target: DefId
    var generic_params: Int
    var poisoned: Bool

    def __init__(
        out self,
        var id: DefId,
        var module: ModuleId,
        var scope: ScopeId,
        var name: String,
        var kind: String,
        public: Bool,
        var span: SourceSpan,
        var target: DefId,
        generic_params: Int,
        poisoned: Bool,
    ):
        self.id = id.copy()
        self.module = module.copy()
        self.scope = scope.copy()
        self.name = name^
        self.kind = kind^
        self.public = public
        self.span = span^
        self.target = target.copy()
        self.generic_params = generic_params
        self.poisoned = poisoned


struct Resolution(Movable):
    var modules: List[ModuleRecord]
    var scopes: List[ScopeRecord]
    var definitions: List[Definition]
    var imports: List[ImportSpec]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.modules = []
        self.scopes = []
        self.definitions = []
        self.imports = []
        self.diagnostics = DiagnosticBag()

    def lookup(
        mut self,
        module: ModuleId,
        scope: ScopeId,
        name: String,
        var span: SourceSpan,
    ) -> DefId:
        var current = scope.copy()
        while current.raw >= 0:
            var found = find_in_scope(self, current, name)
            if found >= 0:
                var target = self.definitions[found].id.copy()
                if self.definitions[found].target.raw >= 0:
                    target = self.definitions[found].target.copy()
                if (
                    self.definitions[found].module.raw != module.raw
                    and not self.definitions[found].public
                ):
                    self.diagnostics.add(
                        Diagnostic(
                            "N1003",
                            span.copy(),
                            "name is private to its defining module",
                        )
                    )
                    return DefId(-1)
                return target.copy()
            current = self.scopes[current.raw].parent.copy()

        self.diagnostics.add(
            Diagnostic(
                "N1002",
                span.copy(),
                "name is not defined in this scope",
            )
        )
        return DefId(-1)

    def lookup_path(
        mut self,
        module: ModuleId,
        scope: ScopeId,
        parts: List[String],
        var span: SourceSpan,
    ) -> DefId:
        if len(parts) == 0:
            return DefId(-1)
        if len(parts) == 1:
            return self.lookup(module.copy(), scope.copy(), parts[0].copy(), span.copy())

        var prefix = parts[0].copy()
        for split in range(1, len(parts)):
            prefix += "." + parts[split]
            var target_module = find_module(self, prefix)
            if target_module < 0:
                continue
            if (
                target_module != module.raw
                and not module_imported(self, module, prefix)
            ):
                self.diagnostics.add(
                    Diagnostic(
                        "N1004",
                        span.copy(),
                        "qualified name requires an import of its module",
                    )
                )
                return DefId(-1)
            if split != len(parts) - 2:
                self.diagnostics.add(
                    Diagnostic(
                        "N1002",
                        span.copy(),
                        "qualified name has an unsupported nested module path",
                    )
                )
                return DefId(-1)
            var target_definition = find_in_scope(
                self,
                self.modules[target_module].root.copy(),
                parts[len(parts) - 1],
            )
            if target_definition < 0:
                self.diagnostics.add(
                    Diagnostic(
                        "N1002",
                        span.copy(),
                        "name is not defined in the target module",
                    )
                )
                return DefId(-1)
            if (
                target_module != module.raw
                and not self.definitions[target_definition].public
            ):
                self.diagnostics.add(
                    Diagnostic(
                        "N1003",
                        span.copy(),
                        "name is private to its defining module",
                    )
                )
                return DefId(-1)
            var target = self.definitions[target_definition].id.copy()
            if self.definitions[target_definition].target.raw >= 0:
                target = self.definitions[target_definition].target.copy()
            return target.copy()

        return self.lookup(module.copy(), scope.copy(), parts[0].copy(), span.copy())


def normalized_module_path(path: String) -> String:
    var values: List[String] = []
    for codepoint in path.codepoint_slices():
        var value = String(codepoint)
        if value == "/" or value == "\\":
            value = String(".")
        values.append(value^)

    var limit = len(values)
    if len(values) >= 5:
        if (
            values[limit - 5] == "."
            and values[limit - 4] == "k"
            and values[limit - 3] == "e"
            and values[limit - 2] == "r"
            and values[limit - 1] == "o"
        ):
            limit -= 5

    var result = String("")
    for index in range(limit):
        result += values[index]
    return result


def ordered_indices(sources: List[ModuleSource]) -> List[Int]:
    var picked: List[Bool] = []
    for _ in range(len(sources)):
        picked.append(False)
    var result: List[Int] = []
    for _ in range(len(sources)):
        var candidate = -1
        for index in range(len(sources)):
            if picked[index]:
                continue
            if candidate < 0 or sources[index].path < sources[candidate].path:
                candidate = index
        if candidate >= 0:
            picked[candidate] = True
            result.append(candidate)
    return result^


def create_scope(
    mut resolution: Resolution,
    module: ModuleId,
    parent: ScopeId,
) -> ScopeId:
    var id = ScopeId(len(resolution.scopes))
    resolution.scopes.append(ScopeRecord(id.copy(), module.copy(), parent.copy()))
    return id.copy()


def find_module(resolution: Resolution, path: String) -> Int:
    for index in range(len(resolution.modules)):
        if resolution.modules[index].path == path:
            return index
    return -1


def module_imported(
    resolution: Resolution,
    module: ModuleId,
    path: String,
) -> Bool:
    for index in range(len(resolution.modules[module.raw].imports)):
        if resolution.modules[module.raw].imports[index] == path:
            return True
    return False


def find_in_scope(resolution: Resolution, scope: ScopeId, name: String) -> Int:
    for index in range(len(resolution.scopes[scope.raw].definitions)):
        var definition_id = resolution.scopes[scope.raw].definitions[index].copy()
        if resolution.definitions[definition_id.raw].name == name:
            return definition_id.raw
    return -1


def add_definition(
    mut resolution: Resolution,
    module: ModuleId,
    scope: ScopeId,
    var name: String,
    var kind: String,
    public: Bool,
    var span: SourceSpan,
    target: DefId,
    generic_params: Int,
) -> DefId:
    var duplicate = find_in_scope(resolution, scope, name) >= 0
    var id = DefId(len(resolution.definitions))
    resolution.definitions.append(
        Definition(
            id.copy(),
            module.copy(),
            scope.copy(),
            name^,
            kind^,
            public,
            span.copy(),
            target.copy(),
            generic_params,
            duplicate,
        )
    )
    resolution.scopes[scope.raw].definitions.append(id.copy())
    resolution.modules[module.raw].definitions.append(id.copy())
    if duplicate:
        resolution.diagnostics.add(
            Diagnostic(
                "N1001",
                span.copy(),
                "duplicate definition in the same scope",
            )
        )
    return id.copy()


def declaration_keyword(tokens: List[SyntaxToken], node: SyntaxNode) -> Int:
    for index in range(node.first_token, node.last_token + 1):
        if tokens[index].kind == "WORD" and declaration_kind(tokens[index].text) != "":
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


def declaration_name(
    tokens: List[SyntaxToken],
    node: SyntaxNode,
    keyword: Int,
    kind: String,
) -> String:
    var name_index = next_word(tokens, keyword + 1, node.last_token)
    if kind == "foreign_decl" or kind == "export_decl":
        for index in range(keyword + 1, node.last_token + 1):
            if tokens[index].text == "fn":
                name_index = next_word(tokens, index + 1, node.last_token)
                break
    if name_index < 0:
        return String("")
    return tokens[name_index].text.copy()


def is_named_declaration(kind: String) -> Bool:
    return (
        kind == "function_decl"
        or kind == "struct_decl"
        or kind == "enum_decl"
        or kind == "protocol_decl"
        or kind == "extension_decl"
        or kind == "type_alias"
        or kind == "const_decl"
        or kind == "static_decl"
        or kind == "foreign_decl"
        or kind == "export_decl"
        or kind == "test_decl"
    )


def is_public_declaration(tokens: List[SyntaxToken], node: SyntaxNode) -> Bool:
    return (
        node.first_token <= node.last_token
        and tokens[node.first_token].kind == "WORD"
        and tokens[node.first_token].text == "pub"
    )


def first_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    for index in range(start, end + 1):
        if tokens[index].text == text:
            return index
    return -1


def join_path(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var result = String("")
    for index in range(start, end + 1):
        if tokens[index].kind == "WORD" or tokens[index].text == ".":
            result += tokens[index].text
    return result^


def parse_import(
    tree: SyntaxTree,
    node: SyntaxNode,
    module: ModuleId,
) -> ImportSpec:
    var keyword = node.first_token
    while keyword <= node.last_token and tree.lexed.tokens[keyword].text != "import" and tree.lexed.tokens[keyword].text != "from":
        keyword += 1

    var names: List[ImportName] = []
    if (
        keyword <= node.last_token
        and tree.lexed.tokens[keyword].text == "from"
    ):
        var import_keyword = first_text(
            tree.lexed.tokens,
            keyword + 1,
            node.last_token,
            "import",
        )
        if import_keyword < 0:
            return ImportSpec(module.copy(), String(""), names^, node.span.copy())
        var path = join_path(
            tree.lexed.tokens,
            keyword + 1,
            import_keyword - 1,
        )
        var current = import_keyword + 1
        while current <= node.last_token:
            if (
                tree.lexed.tokens[current].kind != "WORD"
                or tree.lexed.tokens[current].text == "as"
            ):
                current += 1
                continue
            var name = tree.lexed.tokens[current].text.copy()
            var binding = name.copy()
            if (
                current + 2 <= node.last_token
                and tree.lexed.tokens[current + 1].text == "as"
                and tree.lexed.tokens[current + 2].kind == "WORD"
            ):
                binding = tree.lexed.tokens[current + 2].text.copy()
                current += 2
            names.append(
                ImportName(
                    name^,
                    binding^,
                    tree.lexed.tokens[current].span.copy(),
                )
            )
            current += 1
        return ImportSpec(module.copy(), path^, names^, node.span.copy())

    var path = join_path(tree.lexed.tokens, keyword + 1, node.last_token)
    return ImportSpec(module.copy(), path^, names^, node.span.copy())


def add_parameters(
    mut resolution: Resolution,
    tree: SyntaxTree,
    declaration: SyntaxNode,
    module: ModuleId,
    scope: ScopeId,
):
    var open = first_text(
        tree.lexed.tokens,
        declaration.first_token,
        declaration.last_token,
        "(",
    )
    var close = first_text(
        tree.lexed.tokens,
        open + 1,
        declaration.last_token,
        ")",
    )
    if open < 0 or close < 0:
        return

    var current = open + 1
    var expect_name = True
    var delimiter_depth = 0
    while current < close:
        var token_text = tree.lexed.tokens[current].text.copy()
        var token_kind = tree.lexed.tokens[current].kind.copy()
        if token_text == "(" or token_text == "[" or token_text == "{":
            delimiter_depth += 1
        elif token_text == ")" or token_text == "]" or token_text == "}":
            if delimiter_depth > 0:
                delimiter_depth -= 1
        if delimiter_depth == 0 and token_text == ",":
            expect_name = True
            current += 1
            continue
        if expect_name and token_kind == "WORD":
            var name = token_text.copy()
            if (
                name != "mut"
                and name != "owned"
                and name != "using"
                and name != "const"
                and name != "var"
                and name != "read"
                and name != "ref"
                and name != "out"
                and name != "deinit"
            ):
                _ = add_definition(
                    resolution,
                    module.copy(),
                    scope.copy(),
                    name^,
                    String("parameter"),
                    False,
                    tree.lexed.tokens[current].span.copy(),
                    DefId(-1),
                    0,
                )
                expect_name = False
        current += 1


def add_generic_parameters(
    mut resolution: Resolution,
    tree: SyntaxTree,
    declaration: SyntaxNode,
    module: ModuleId,
    scope: ScopeId,
):
    var open = first_text(
        tree.lexed.tokens,
        declaration.first_token,
        declaration.last_token,
        "[",
    )
    if open < 0:
        return
    var close = first_text(
        tree.lexed.tokens,
        open + 1,
        declaration.last_token,
        "]",
    )
    if close < 0:
        return
    for index in range(open + 1, close):
        if tree.lexed.tokens[index].kind != "WORD":
            continue
        var previous = ""
        if index > open + 1:
            previous = tree.lexed.tokens[index - 1].text.copy()
        if (
            tree.lexed.tokens[index].text != "const"
            and previous != "."
            and previous != "as"
        ):
            _ = add_definition(
                resolution,
                module.copy(),
                scope.copy(),
                tree.lexed.tokens[index].text.copy(),
                String("generic_param"),
                False,
                tree.lexed.tokens[index].span.copy(),
                DefId(-1),
                0,
            )


def enclosing_declaration_kind(tree: SyntaxTree, node: SyntaxNode) -> String:
    var parent = node.parent
    while parent >= 0:
        if is_named_declaration(tree.nodes[parent].kind) or tree.nodes[parent].kind == "implementation_decl":
            return tree.nodes[parent].kind.copy()
        parent = tree.nodes[parent].parent
    return String("")


def validate_derive(
    mut resolution: Resolution,
    tree: SyntaxTree,
    node: SyntaxNode,
):
    var derive = first_text(
        tree.lexed.tokens,
        node.first_token,
        node.last_token,
        "derive",
    )
    if derive < 0:
        return
    var known = [
        String("Copy"),
        String("PartialEq"),
        String("Eq"),
        String("PartialOrd"),
        String("Ord"),
        String("Hash"),
        String("Debug"),
        String("Clone"),
        String("Default"),
    ]
    for index in range(derive + 1, node.last_token + 1):
        if tree.lexed.tokens[index].kind != "WORD":
            continue
        var found = False
        for known_index in range(len(known)):
            if tree.lexed.tokens[index].text == known[known_index]:
                found = True
        if not found and tree.lexed.tokens[index].text != "derive":
            resolution.diagnostics.add(
                Diagnostic(
                    "N1005",
                    tree.lexed.tokens[index].span.copy(),
                    "derive name is not part of the fixed standard set",
                )
            )


def resolve_imports(mut resolution: Resolution):
    for import_index in range(len(resolution.imports)):
        var owner = resolution.imports[import_index].owner.copy()
        var target_module = find_module(
            resolution,
            resolution.imports[import_index].path.copy(),
        )
        if target_module < 0:
            resolution.diagnostics.add(
                Diagnostic(
                    "N1004",
                    resolution.imports[import_index].span.copy(),
                    "imported module is not present in the compilation graph",
                )
            )
            continue

        var already_imported = False
        for existing in range(len(resolution.modules[owner.raw].imports)):
            if (
                resolution.modules[owner.raw].imports[existing]
                == resolution.imports[import_index].path
            ):
                already_imported = True
        if not already_imported:
            resolution.modules[owner.raw].imports.append(
                resolution.imports[import_index].path.copy()
            )

        for name_index in range(len(resolution.imports[import_index].names)):
            var imported_name = ImportName(
                resolution.imports[import_index].names[name_index].name.copy(),
                resolution.imports[import_index].names[name_index].binding.copy(),
                resolution.imports[import_index].names[name_index].span.copy(),
            )
            var target_scope = resolution.modules[target_module].root.copy()
            var target_definition = find_in_scope(
                resolution,
                target_scope,
                imported_name.name,
            )
            if target_definition < 0:
                resolution.diagnostics.add(
                    Diagnostic(
                        "N1002",
                        imported_name.span.copy(),
                        "imported name is not defined in the target module",
                    )
                )
                continue
            if (
                target_module != owner.raw
                and not resolution.definitions[target_definition].public
            ):
                resolution.diagnostics.add(
                    Diagnostic(
                        "N1003",
                        imported_name.span.copy(),
                        "imported name is private to its defining module",
                    )
                )
                continue
            _ = add_definition(
                resolution,
                owner.copy(),
                resolution.modules[owner.raw].root.copy(),
                imported_name.binding.copy(),
                String("import"),
                True,
                imported_name.span.copy(),
                resolution.definitions[target_definition].id.copy(),
                0,
            )


def resolve_modules(sources: List[ModuleSource]) -> Resolution:
    var resolution = Resolution()
    var order = ordered_indices(sources)

    for order_index in range(len(order)):
        var source_index = order[order_index]
        var path = normalized_module_path(sources[source_index].path)
        var module = ModuleId(len(resolution.modules))
        var root = create_scope(resolution, module.copy(), ScopeId(-1))
        resolution.modules.append(ModuleRecord(module.copy(), path^, root.copy()))

        var tree = parse_source(
            SourceFile(
                sources[source_index].id.copy(),
                sources[source_index].text.copy(),
            )
        )
        var scope_by_node: List[ScopeId] = []
        for _ in range(len(tree.nodes)):
            scope_by_node.append(ScopeId(-1))
        if len(scope_by_node) > 0:
            scope_by_node[0] = root.copy()

        var pending_attribute = -1
        for node_index in range(1, len(tree.nodes)):
            var node = SyntaxNode(
                tree.nodes[node_index].kind.copy(),
                tree.nodes[node_index].span.copy(),
                tree.nodes[node_index].parent,
                tree.nodes[node_index].first_token,
                tree.nodes[node_index].last_token,
            )
            if node.kind == "attribute":
                pending_attribute = node_index
                continue

            var containing_scope = root.copy()
            if node.parent >= 0 and scope_by_node[node.parent].raw >= 0:
                containing_scope = scope_by_node[node.parent].copy()
            scope_by_node[node_index] = containing_scope.copy()

            if node.kind == "suite":
                var suite_scope = create_scope(
                    resolution,
                    module.copy(),
                    containing_scope.copy(),
                )
                scope_by_node[node_index] = suite_scope.copy()
                if node.parent >= 0 and tree.nodes[node.parent].kind == "function_decl":
                    add_parameters(
                        resolution,
                        tree,
                        copy_node(tree, node.parent),
                        module.copy(),
                        suite_scope.copy(),
                    )
                    add_generic_parameters(
                        resolution,
                        tree,
                        copy_node(tree, node.parent),
                        module.copy(),
                        suite_scope.copy(),
                    )
                elif (
                    node.parent >= 0
                    and tree.nodes[node.parent].kind == "protocol_decl"
                ):
                    add_generic_parameters(
                        resolution,
                        tree,
                        copy_node(tree, node.parent),
                        module.copy(),
                        suite_scope.copy(),
                    )
                continue

            var keyword = declaration_keyword(tree.lexed.tokens, node)
            if is_named_declaration(node.kind) and keyword >= 0:
                var name = declaration_name(
                    tree.lexed.tokens,
                    node,
                    keyword,
                    node.kind,
                )
                if name != "":
                    _ = add_definition(
                        resolution,
                        module.copy(),
                        containing_scope.copy(),
                        name^,
                        node.kind.copy(),
                        is_public_declaration(tree.lexed.tokens, node),
                        node.span.copy(),
                        DefId(-1),
                        0,
                    )
                if pending_attribute >= 0:
                    validate_derive(
                        resolution,
                        tree,
                        copy_node(tree, pending_attribute),
                    )
                pending_attribute = -1
            elif node.kind == "import_item" or node.kind == "from_import_item":
                var spec = parse_import(tree, node, module.copy())
                resolution.imports.append(spec^)
            elif (
                node.kind == "let_stmt"
                or node.kind == "let_else_stmt"
                or node.kind == "async_let_stmt"
                or node.kind == "var_stmt"
            ):
                var local_text = String("let")
                if node.kind == "var_stmt":
                    local_text = String("var")
                var local_keyword = first_text(
                    tree.lexed.tokens,
                    node.first_token,
                    node.last_token,
                    local_text,
                )
                if local_keyword >= 0:
                    var local = next_word(
                        tree.lexed.tokens,
                        local_keyword + 1,
                        node.last_token,
                    )
                    if local >= 0 and tree.lexed.tokens[local].text != "_":
                        _ = add_definition(
                            resolution,
                            module.copy(),
                            containing_scope.copy(),
                            tree.lexed.tokens[local].text.copy(),
                            node.kind.copy(),
                            False,
                            tree.lexed.tokens[local].span.copy(),
                            DefId(-1),
                            0,
                        )
            elif node.kind == "for_stmt":
                var loop = first_text(tree.lexed.tokens, node.first_token, node.last_token, "for")
                if loop >= 0:
                    var local = next_word(tree.lexed.tokens, loop + 1, node.last_token)
                    if local >= 0:
                        _ = add_definition(
                            resolution,
                            module.copy(),
                            containing_scope.copy(),
                            tree.lexed.tokens[local].text.copy(),
                            String("iteration_binding"),
                            False,
                            tree.lexed.tokens[local].span.copy(),
                            DefId(-1),
                            0,
                        )
            elif node.kind == "expression":
                var enclosing = enclosing_declaration_kind(tree, node)
                if (
                    enclosing == "struct_decl"
                    or enclosing == "protocol_decl"
                    or enclosing == "extension_decl"
                    or enclosing == "implementation_decl"
                ):
                    if (
                        tree.lexed.tokens[node.first_token].text == "fn"
                        or (
                            tree.lexed.tokens[node.first_token].text == "pub"
                            and node.first_token + 1 <= node.last_token
                            and tree.lexed.tokens[node.first_token + 1].text == "fn"
                        )
                    ):
                        var member_start = node.first_token
                        if tree.lexed.tokens[member_start].text == "pub":
                            member_start += 1
                        var member = next_word(
                            tree.lexed.tokens,
                            member_start + 1,
                            node.last_token,
                        )
                        if member >= 0:
                            _ = add_definition(
                                resolution,
                                module.copy(),
                                containing_scope.copy(),
                                tree.lexed.tokens[member].text.copy(),
                                String("member"),
                                tree.lexed.tokens[node.first_token].text == "pub",
                                tree.lexed.tokens[member].span.copy(),
                                DefId(-1),
                                0,
                            )
                        continue
                    var colon = first_text(
                        tree.lexed.tokens,
                        node.first_token,
                        node.last_token,
                        ":",
                    )
                    if colon > node.first_token:
                        var field = next_word(
                            tree.lexed.tokens,
                            node.first_token,
                            colon - 1,
                        )
                        if field >= 0:
                            _ = add_definition(
                                resolution,
                                module.copy(),
                                containing_scope.copy(),
                                tree.lexed.tokens[field].text.copy(),
                                String("member"),
                                tree.lexed.tokens[node.first_token].text == "pub",
                                tree.lexed.tokens[field].span.copy(),
                                DefId(-1),
                                0,
                            )

    resolve_imports(resolution)
    return resolution^
