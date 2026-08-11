from kero.build_graph import (
    BuildDependency,
    PackageManifest,
    resolve_build_graph,
)
from kero.source import SourceId
from std.testing import assert_equal, assert_true


def main() raises:
    var first = PackageManifest(
        String("demo"),
        String("0.1.0"),
        String("0"),
        String("aarch64-apple-darwin"),
        String("mojo-mlir-v0"),
        String("mojo==1.0.0"),
        String("debug"),
    )
    first.add_dependency(BuildDependency(String("zeta"), String("2"), String("registry")))
    first.add_dependency(BuildDependency(String("alpha"), String("1"), String("path")))
    first.add_feature(String("simd"))
    first.add_feature(String("default"))
    var second = PackageManifest(
        String("demo"),
        String("0.1.0"),
        String("0"),
        String("aarch64-apple-darwin"),
        String("mojo-mlir-v0"),
        String("mojo==1.0.0"),
        String("debug"),
    )
    second.add_dependency(BuildDependency(String("alpha"), String("1"), String("path")))
    second.add_dependency(BuildDependency(String("zeta"), String("2"), String("registry")))
    second.add_feature(String("default"))
    second.add_feature(String("simd"))
    var paths: List[String] = [
        String("./src/b.kero"),
        String("src/a.kero"),
        String("src/a.kero"),
    ]
    var graph = resolve_build_graph(first, paths, SourceId(2200))
    var reordered = resolve_build_graph(second, [String("/src/a.kero"), String("src/b.kero")], SourceId(2200))
    assert_equal(graph.cache_key, reordered.cache_key)
    assert_equal(len(graph.modules), 2)
    assert_equal(graph.modules[0].path, String("src/a.kero"))
    assert_equal(graph.modules[0].key, String("demo::src/a.kero"))
    assert_true(graph.explain().find("modules=2") >= 0)

    second.target = String("x86_64-unknown-linux-gnu")
    var changed = resolve_build_graph(second, [String("src/a.kero"), String("src/b.kero")])
    assert_true(changed.cache_key != graph.cache_key)
    print("build graph tests passed")
