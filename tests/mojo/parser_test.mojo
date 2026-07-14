from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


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
    assert_equal(len(tree.nodes), 5)
    assert_equal(tree.nodes[0].kind, String("source_file"))
    assert_equal(tree.nodes[1].kind, String("struct_decl"))
    assert_equal(tree.nodes[3].kind, String("function_decl"))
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
    assert_equal(len(tree.nodes), 4)
    assert_equal(tree.nodes[2].kind, String("enum_decl"))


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
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)
    assert_equal(len(tree.nodes), 15)
    assert_equal(tree.nodes[1].kind, String("import_item"))
    assert_equal(tree.nodes[6].kind, String("foreign_decl"))
    assert_equal(tree.nodes[13].kind, String("test_decl"))


def main() raises:
    test_lossless_tokens_and_declarations()
    test_recovery_for_missing_suite()
    test_attribute_and_visibility_prefixes()
    test_top_level_declaration_shapes()
    print("parser tests passed")
