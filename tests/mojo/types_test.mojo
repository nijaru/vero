from kero.parser import parse_source
from kero.source import SourceFile, SourceId, SourceSpan
from kero.types import TypeChecker
from std.testing import assert_equal, assert_true


def main() raises:
    var source = SourceFile(
        SourceId(800),
        open("tests/conformance/syntax/pass/types-composite.kero", "r").read(),
    )
    var tree = parse_source(source)
    var checker = TypeChecker()
    var parsed = 0
    for index in range(len(tree.nodes)):
        if tree.nodes[index].kind != "type_alias":
            continue
        var equals = -1
        for token_index in range(tree.nodes[index].first_token, tree.nodes[index].last_token + 1):
            if tree.lexed.tokens[token_index].text == "=":
                equals = token_index
                break
        if equals >= 0:
            _ = checker.parse_type(
                tree.lexed.tokens,
                equals + 1,
                tree.nodes[index].last_token,
                tree.nodes[index].span.copy(),
            )
            parsed += 1
    assert_equal(parsed, 6)

    var ownership_source = SourceFile(
        SourceId(804),
        open("tests/conformance/syntax/pass/types-ownership.kero", "r").read(),
    )
    var ownership_tree = parse_source(ownership_source)
    var ownership_aliases = 0
    for index in range(len(ownership_tree.nodes)):
        if ownership_tree.nodes[index].kind != "type_alias":
            continue
        var equals = -1
        for token_index in range(
            ownership_tree.nodes[index].first_token,
            ownership_tree.nodes[index].last_token + 1,
        ):
            if ownership_tree.lexed.tokens[token_index].text == "=":
                equals = token_index
                break
        _ = checker.parse_type(
            ownership_tree.lexed.tokens,
            equals + 1,
            ownership_tree.nodes[index].last_token,
            ownership_tree.nodes[index].span.copy(),
        )
        ownership_aliases += 1
    assert_equal(ownership_aliases, 4)

    var unit = checker.parse_type(
        tree.lexed.tokens,
        0,
        -1,
        SourceSpan(SourceId(800), 0, 0),
    )
    assert_true(unit.raw < 0)
    var never_source = SourceFile(SourceId(801), String("type N = Never\n"))
    var never_tree = parse_source(never_source)
    var never_equals = -1
    for token_index in range(len(never_tree.lexed.tokens)):
        if never_tree.lexed.tokens[token_index].text == "=":
            never_equals = token_index
            break
    var never = checker.parse_type(
        never_tree.lexed.tokens,
        never_equals + 1,
        never_tree.nodes[1].last_token,
        never_tree.nodes[1].span.copy(),
    )
    var int_source = SourceFile(SourceId(802), String("type I = Int\n"))
    var int_tree = parse_source(int_source)
    var int_equals = -1
    for token_index in range(len(int_tree.lexed.tokens)):
        if int_tree.lexed.tokens[token_index].text == "=":
            int_equals = token_index
            break
    var int_type = checker.parse_type(
        int_tree.lexed.tokens,
        int_equals + 1,
        int_tree.nodes[1].last_token,
        int_tree.nodes[1].span.copy(),
    )
    assert_equal(checker.unify(never, int_type, SourceSpan(SourceId(801), 0, 1)).raw, int_type.raw)
    var dyn_source = SourceFile(SourceId(803), String("type D = dyn Renderable\n"))
    var dyn_tree = parse_source(dyn_source)
    var dyn_equals = -1
    for token_index in range(len(dyn_tree.lexed.tokens)):
        if dyn_tree.lexed.tokens[token_index].text == "=":
            dyn_equals = token_index
            break
    var dyn = checker.parse_type(
        dyn_tree.lexed.tokens,
        dyn_equals + 1,
        dyn_tree.nodes[1].last_token,
        dyn_tree.nodes[1].span.copy(),
    )
    assert_true(not checker.check_finite_layout(dyn, SourceSpan(SourceId(803), 0, 1)))
    assert_true(len(checker.diagnostics.records) >= 2)
    print("type tests passed")
