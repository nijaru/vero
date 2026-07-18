from kero.arena import ModuleId
from kero.resolver import ModuleSource, Resolution, resolve_modules
from kero.source import SourceId, SourceSpan
from std.testing import assert_equal, assert_true


def has_code(graph: Resolution, code: String) -> Bool:
    for index in range(len(graph.diagnostics.records)):
        if graph.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var sources: List[ModuleSource] = []
    sources.append(
        ModuleSource(
            String("app/main.kero"),
            SourceId(700),
            String(
                "import app.core\n"
                "pub fn main():\n"
                "    let value = app.core.answer\n"
                "    value\n"
            ),
        )
    )
    sources.append(
        ModuleSource(
            String("app/core.kero"),
            SourceId(701),
            String(
                "pub const answer: Int = 42\n"
                "fn hidden():\n"
                "    answer\n"
            ),
        )
    )
    var graph = resolve_modules(sources)
    assert_equal(len(graph.modules), 2)
    assert_equal(graph.modules[0].path, String("app.core"))
    assert_equal(graph.modules[1].path, String("app.main"))
    assert_equal(len(graph.diagnostics.records), 0)

    var path: List[String] = [String("app"), String("core"), String("answer")]
    var resolved = graph.lookup_path(
        ModuleId(1),
        graph.modules[1].root.copy(),
        path,
        SourceSpan(SourceId(700), 0, 1),
    )
    assert_true(resolved.raw >= 0)
    var private_path: List[String] = [String("app"), String("core"), String("hidden")]
    _ = graph.lookup_path(
        ModuleId(1),
        graph.modules[1].root.copy(),
        private_path,
        SourceSpan(SourceId(700), 0, 1),
    )
    assert_true(has_code(graph, String("N1003")))

    var duplicate_sources: List[ModuleSource] = []
    duplicate_sources.append(
        ModuleSource(
            String("duplicate.kero"),
            SourceId(702),
            String("fn same():\n    1\n\nfn same():\n    2\n"),
        )
    )
    var duplicate_graph = resolve_modules(duplicate_sources)
    assert_true(has_code(duplicate_graph, String("N1001")))

    var semantic_sources: List[ModuleSource] = []
    semantic_sources.append(
        ModuleSource(
            String("protocols.kero"),
            SourceId(703),
            String(
                "@derive[Debug, Unknown]\n"
                "protocol Renderable[Context]:\n"
                "    type Output: Display\n"
                "    fn render(self, context: Context) -> Self.Output\n"
            ),
        )
    )
    var semantic_graph = resolve_modules(semantic_sources)
    assert_true(has_code(semantic_graph, String("N1005")))
    var generic_found = False
    var member_found = False
    for index in range(len(semantic_graph.definitions)):
        if semantic_graph.definitions[index].name == "Context":
            generic_found = True
        if semantic_graph.definitions[index].name == "render":
            member_found = True
    assert_true(generic_found)
    assert_true(member_found)

    var typed_sources: List[ModuleSource] = []
    typed_sources.append(
        ModuleSource(
            String("typed.kero"),
            SourceId(704),
            String(
                "fn emit(existing: Str, kind: Str, start: Int, end: Int, text: Str):\n"
                "    existing\n"
            ),
        )
    )
    var typed_graph = resolve_modules(typed_sources)
    assert_true(not has_code(typed_graph, String("N1001")))
    print("resolver tests passed")
