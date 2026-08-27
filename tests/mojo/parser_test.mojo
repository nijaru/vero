from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from kero.syntax import SyntaxTree
from std.testing import assert_equal, assert_true


def count_nodes(tree: SyntaxTree, kind: String) -> Int:
    var count = 0
    for index in range(len(tree.nodes)):
        if tree.nodes[index].kind == kind:
            count += 1
    return count


def count_tokens(tree: SyntaxTree, kind: String) -> Int:
    var count = 0
    for index in range(len(tree.lexed.tokens)):
        if tree.lexed.tokens[index].kind == kind:
            count += 1
    return count


def count_text(tree: SyntaxTree, text: String) -> Int:
    var count = 0
    for index in range(len(tree.lexed.tokens)):
        if tree.lexed.tokens[index].text == text:
            count += 1
    return count


def first_node(tree: SyntaxTree, kind: String) -> Int:
    for index in range(len(tree.nodes)):
        if tree.nodes[index].kind == kind:
            return index
    return -1


def test_lossless_tokens_and_declarations() raises:
    var source = SourceFile(
        SourceId(10),
        String(
            "# keep this comment\n"
            "pub struct Config:\n"
            "    host: Str\n"
            "\n"
            "pub fn main() -> ():\n"
            "    print(\"ok\")\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(tree.nodes[0].kind, String("source_file"))
    assert_equal(count_nodes(tree, String("struct_decl")), 1)
    assert_equal(count_nodes(tree, String("function_decl")), 1)
    assert_equal(count_nodes(tree, String("suite")), 2)
    assert_true(tree.lexed.tokens[0].kind == String("COMMENT"))
    assert_true(tree.lexed.tokens[0].text == String("# keep this comment"))
    assert_true(tree.nodes[1].span.start < tree.nodes[1].span.end)


def test_recovery_for_missing_suite() raises:
    var source = SourceFile(SourceId(11), String("fn broken():\nnext\n"))
    var tree = parse_source(source)
    assert_true(len(tree.lexed.layout.diagnostics.records) >= 1)
    assert_equal(tree.lexed.layout.diagnostics.records[0].code, String("P1002"))


def test_attribute_and_visibility_prefixes() raises:
    var source = SourceFile(
        SourceId(12),
        String("@derive[Debug]\npub enum Value:\n    One\n"),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(count_nodes(tree, String("attribute")), 1)
    assert_equal(count_nodes(tree, String("enum_decl")), 1)
    assert_equal(count_nodes(tree, String("suite")), 1)


def test_top_level_declaration_shapes() raises:
    var source = SourceFile(
        SourceId(13),
        String(
            "import fs\n"
            "from net.http import Server\n"
            "type Name = Str\n"
            "const MAX: I32 = 1\n"
            "static CACHE: Str = \"cold\"\n"
            "extern \"C\" fn read() -> I32\n"
            "export \"C\" fn write(value: I32) -> ():\n"
            "    print(value)\n"
            "protocol Renderable:\n"
            "    fn render(self) -> Str\n"
            "extend Name:\n"
            "    fn render(self) -> Str:\n"
            "        self\n"
            "test \"shape\":\n"
            "    assert true\n"
        ),
    )
    var tree = parse_source(source)
    # extern/export are prototype-superset forms: parsed for recovery, then
    # rejected by the general-program-v0 profile gate.
    var unavailable = 0
    for index in range(len(tree.lexed.layout.diagnostics.records)):
        if tree.lexed.layout.diagnostics.records[index].code == String("P1012"):
            unavailable += 1
    assert_equal(unavailable, 2)
    assert_equal(count_nodes(tree, String("import_item")), 1)
    assert_equal(count_nodes(tree, String("from_import_item")), 1)
    assert_equal(count_nodes(tree, String("foreign_decl")), 1)
    assert_equal(count_nodes(tree, String("export_decl")), 1)
    assert_equal(count_nodes(tree, String("test_decl")), 1)


def test_trailing_import_comma_does_not_merge_declarations() raises:
    var source = SourceFile(
        SourceId(21),
        String(
            "from collections.map import Map, Entry as MapEntry,\n"
            "\n"
            "pub fn imports():\n"
            "    let _ = MapEntry\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(count_nodes(tree, String("from_import_item")), 1)
    assert_equal(count_nodes(tree, String("function_decl")), 1)


def test_suite_statement_starters() raises:
    var source = SourceFile(
        SourceId(14),
        String(
            "fn flow(value: I32):\n"
            "    let result = value\n"
            "    if value > 0:\n"
            "        return result\n"
            "    defer cleanup()\n"
            "    value = result\n"
            "    @items for item in values:\n"
            "        assert item >= 0\n"
            "    region scratch:\n"
            "        let allocated = allocate(scratch)\n"
        ),
    )
    var tree = parse_source(source)
    var unavailable = 0
    for index in range(len(tree.lexed.layout.diagnostics.records)):
        if tree.lexed.layout.diagnostics.records[index].code == String("P1012"):
            unavailable += 1
    assert_equal(unavailable, 1)
    assert_equal(count_nodes(tree, String("let_stmt")), 2)
    assert_equal(count_nodes(tree, String("if_expression")), 1)
    assert_equal(count_nodes(tree, String("defer_stmt")), 1)
    assert_equal(count_nodes(tree, String("assignment")), 1)
    assert_equal(count_nodes(tree, String("return_stmt")), 1)
    assert_equal(count_nodes(tree, String("for_stmt")), 1)
    assert_equal(count_nodes(tree, String("region_stmt")), 1)
    var if_index = first_node(tree, String("if_expression"))
    var return_index = first_node(tree, String("return_stmt"))
    var nested_suite = -1
    for index in range(len(tree.nodes)):
        if tree.nodes[index].kind == "suite" and tree.nodes[index].parent == if_index:
            nested_suite = index
    assert_true(nested_suite >= 0)
    assert_equal(tree.nodes[return_index].parent, nested_suite)


def test_frozen_v0_statement_forms() raises:
    var source = SourceFile(
        SourceId(23),
        String(
            "fn frozen() async:\n"
            "    let Some(value) = maybe() else:\n"
            "        return\n"
            "    async let pending = task()\n"
            "    with file = open(\"data\"):\n"
            "        use(file)\n"
            "    async with TaskGroup[Error]() as group:\n"
            "        group.spawn(fn() => work())\n"
            "        await group.join()?\n"
            "    region scratch:\n"
            "        let bytes = allocate(scratch)\n"
            "    nosuspend:\n"
            "        sync_only()\n"
            "    let widened = value as I64\n"
            "    let moved = consume(value)\n"
            "    let inner = box[]\n"
        ),
    )
    var tree = parse_source(source)
    # Every prototype-superset form is rejected by the profile gate while its
    # tree node remains available for recovery and tooling.
    var unavailable = 0
    for index in range(len(tree.lexed.layout.diagnostics.records)):
        if tree.lexed.layout.diagnostics.records[index].code == String("P1012"):
            unavailable += 1
    assert_true(unavailable >= 6)
    assert_equal(count_nodes(tree, String("let_else_stmt")), 1)
    assert_equal(count_nodes(tree, String("async_let_stmt")), 1)
    assert_equal(count_nodes(tree, String("with_stmt")), 1)
    assert_equal(count_nodes(tree, String("async_with_stmt")), 1)
    assert_equal(count_nodes(tree, String("region_stmt")), 1)
    assert_equal(count_nodes(tree, String("nosuspend_stmt")), 1)

    var malformed = SourceFile(
        SourceId(24),
        String(
            "fn malformed():\n"
            "    async with TaskGroup[Error]() group:\n"
            "        await group.join()?\n"
            "    let Some(value) = maybe() else\n"
            "    region:\n"
            "        allocate()\n"
            "    using region scratch:\n"
            "        allocate(scratch)\n"
        ),
    )
    var malformed_tree = parse_source(malformed)
    var found_shape_error = False
    var found_let_else_error = False
    for index in range(len(malformed_tree.lexed.layout.diagnostics.records)):
        if malformed_tree.lexed.layout.diagnostics.records[index].code == String("P1002"):
            found_shape_error = True
        if malformed_tree.lexed.layout.diagnostics.records[index].code == String("P1003"):
            found_let_else_error = True
    assert_true(found_shape_error)
    assert_true(found_let_else_error)


def test_suite_colon_after_capabilities_and_constraints() raises:
    var source = SourceFile(
        SourceId(19),
        String(
            "fn generic[T: Number](value: T) async -> T using heap: Alloc where T: Add + Copy:\n"
            "    value\n"
        ),
    )
    var tree = parse_source(source)
    var unavailable = 0
    for index in range(len(tree.lexed.layout.diagnostics.records)):
        if tree.lexed.layout.diagnostics.records[index].code == String("P1012"):
            unavailable += 1
    assert_equal(unavailable, 2)
    assert_equal(count_nodes(tree, String("function_decl")), 1)
    assert_equal(count_nodes(tree, String("suite")), 1)


def test_multiline_closure_suite_inside_call() raises:
    var source = SourceFile(
        SourceId(25),
        String(
            "fn closures(values: List[Int]):\n"
            "    let mapped = values.map(fn(item):\n"
            "        item + 1\n"
            "    )\n"
            "    mapped\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_true(count_nodes(tree, String("function_decl")) >= 1)
    assert_true(count_nodes(tree, String("suite")) >= 2)


def test_expression_arrows_are_not_assignments() raises:
    var source = SourceFile(
        SourceId(20),
        String(
            "fn closures():\n"
            "    let f = fn(value) => value + 1\n"
            "    let equal = value == 1\n"
            "    let different = value != 2\n"
            "    fn(value) => value + 1\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(count_nodes(tree, String("assignment")), 0)


def test_canonical_operator_spellings() raises:
    var source = SourceFile(
        SourceId(26),
        String(
            "fn operators(a: Bool, b: Bool, value: Int):\n"
            "    let logical = not a and b or a\n"
            "    let bits = ~value & value | value ^ value << 1 >> 1\n"
            "    let comparison = a != b\n"
            "    logical\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(count_text(tree, String("and")), 1)
    assert_equal(count_text(tree, String("or")), 1)
    assert_equal(count_text(tree, String("not")), 1)
    assert_equal(count_text(tree, String("~")), 1)
    assert_equal(count_text(tree, String("^")), 1)
    assert_equal(count_text(tree, String("<")), 2)
    assert_equal(count_text(tree, String(">")), 2)

    var multiline = parse_source(
        SourceFile(
            SourceId(29),
            String(
                "fn multiline(a: Bool, b: Bool):\n"
                "    let value = a and\n"
                "        b or a\n"
                "    value\n"
            ),
        )
    )
    assert_equal(len(multiline.lexed.layout.diagnostics.records), 0)

    var legacy = parse_source(
        SourceFile(
            SourceId(27),
            String("fn legacy(a: Bool, b: Bool):\n    a && b\n"),
        )
    )
    var found_legacy = False
    for index in range(len(legacy.lexed.layout.diagnostics.records)):
        if legacy.lexed.layout.diagnostics.records[index].code == String("P1015"):
            found_legacy = True
    assert_true(found_legacy)

    var legacy_never = parse_source(
        SourceFile(SourceId(28), String("type OldNever = !\n"))
    )
    var found_legacy_never = False
    for index in range(len(legacy_never.lexed.layout.diagnostics.records)):
        if legacy_never.lexed.layout.diagnostics.records[index].code == String("P1015"):
            found_legacy_never = True
    assert_true(found_legacy_never)


def test_protocol_and_conformance_forms() raises:
    var canonical = parse_source(
        SourceFile(
            SourceId(30),
            String(
                "protocol Ord extends Eq, PartialOrd:\n"
                "    type Output: Comparable\n"
                "    fn cmp(self, other: Self) -> Output\n"
                "struct Point:\n"
                "    value: I32\n"
                "implement Ord for Point:\n"
                "    type Output = Ordering\n"
                "    fn cmp(self, other: Self) -> Output:\n"
                "        Ordering.Equal\n"
            ),
        )
    )
    assert_equal(len(canonical.lexed.layout.diagnostics.records), 0)
    assert_equal(count_nodes(canonical, String("implementation_decl")), 1)

    var marker = parse_source(
        SourceFile(
            SourceId(32),
            String("protocol Sendable extends Send, Sync\n"),
        ),
    )
    assert_equal(len(marker.lexed.layout.diagnostics.records), 0)

    var stale = parse_source(
        SourceFile(
            SourceId(31),
            String(
                "protocol Ord: Eq:\n"
                "    fn cmp(self, other: Self) -> Ordering\n"
                "extend Point: Ord:\n"
                "    fn cmp(self, other: Self) -> Ordering:\n"
                "        Ordering.Equal\n"
            ),
        )
    )
    var found_stale = 0
    for index in range(len(stale.lexed.layout.diagnostics.records)):
        if stale.lexed.layout.diagnostics.records[index].code == String("P1016"):
            found_stale += 1
    assert_equal(found_stale, 2)


def test_prefixed_and_multiline_strings() raises:
    var source = SourceFile(
        SourceId(22),
        String(
            "const raw: Str = r\"raw\\ntext\"\n"
            "const byte: Byte = b'\\n'\n"
            "const formatted: Str = f\"value={items[0]}\"\n"
            "const multiline: Str = \"\"\"line one\n"
            "line two\"\"\"\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(count_tokens(tree, String("STRING")), 4)


def test_neutral_delimiter_groups_and_recovery() raises:
    var grouped = SourceFile(
        SourceId(15),
        String(
            "fn groups():\n"
            "    let value = call[Type](items[0])\n"
        ),
    )
    var grouped_tree = parse_source(grouped)
    assert_equal(len(grouped_tree.lexed.layout.diagnostics.records), 0)
    assert_true(count_nodes(grouped_tree, String("bracket_group")) >= 2)
    assert_true(count_nodes(grouped_tree, String("paren_group")) >= 2)

    var broken = SourceFile(SourceId(16), String("fn broken():\n    call(\n"))
    var broken_tree = parse_source(broken)
    assert_true(count_nodes(broken_tree, String("missing_group")) >= 1)
    assert_true(len(broken_tree.lexed.layout.diagnostics.records) >= 2)


def test_clause_parent_links() raises:
    var source = SourceFile(
        SourceId(17),
        String(
            "fn clauses(value: I32):\n"
            "    if value > 0:\n"
            "        return value\n"
            "    else:\n"
            "        return 0\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    var if_index = first_node(tree, String("if_expression"))
    var else_index = first_node(tree, String("else_clause"))
    assert_true(if_index >= 0)
    assert_true(else_index >= 0)
    assert_equal(tree.nodes[else_index].parent, if_index)


def test_match_arm_context() raises:
    var source = SourceFile(
        SourceId(18),
        String(
            "fn classify(value: I32):\n"
            "    match value:\n"
            "        0 => \"zero\"\n"
            "        n if n > 0 => n\n"
            "        _ => \"other\"\n"
        ),
    )
    var tree = parse_source(source)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(count_nodes(tree, String("match_expression")), 1)
    assert_equal(count_nodes(tree, String("match_arm")), 3)


def main() raises:
    test_lossless_tokens_and_declarations()
    test_recovery_for_missing_suite()
    test_attribute_and_visibility_prefixes()
    test_top_level_declaration_shapes()
    test_trailing_import_comma_does_not_merge_declarations()
    test_suite_statement_starters()
    test_frozen_v0_statement_forms()
    test_neutral_delimiter_groups_and_recovery()
    test_clause_parent_links()
    test_match_arm_context()
    test_suite_colon_after_capabilities_and_constraints()
    test_multiline_closure_suite_inside_call()
    test_expression_arrows_are_not_assignments()
    test_canonical_operator_spellings()
    test_protocol_and_conformance_forms()
    test_prefixed_and_multiline_strings()
    print("parser tests passed")
