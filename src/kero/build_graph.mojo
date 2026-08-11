from kero.source import SourceSpan, SourceId


struct BuildDependency(Movable):
    var name: String
    var version: String
    var source: String

    def __init__(
        out self,
        var name: String,
        var version: String,
        var source: String,
    ):
        self.name = name^
        self.version = version^
        self.source = source^


struct PackageManifest(Movable):
    var name: String
    var version: String
    var edition: String
    var target: String
    var adapter: String
    var toolchain: String
    var profile: String
    var dependencies: List[BuildDependency]
    var features: List[String]

    def __init__(
        out self,
        var name: String,
        var version: String,
        var edition: String,
        var target: String,
        var adapter: String,
        var toolchain: String,
        var profile: String,
    ):
        self.name = name^
        self.version = version^
        self.edition = edition^
        self.target = target^
        self.adapter = adapter^
        self.toolchain = toolchain^
        self.profile = profile^
        self.dependencies = []
        self.features = []

    def add_dependency(mut self, var dependency: BuildDependency):
        self.dependencies.append(dependency^)

    def add_feature(mut self, var feature: String):
        self.features.append(feature^)

    def canonical(self) -> String:
        var result = "package.name=" + self.name + "\n"
        result += "package.version=" + self.version + "\n"
        result += "package.edition=" + self.edition + "\n"
        result += "build.target=" + self.target + "\n"
        result += "build.adapter=" + self.adapter + "\n"
        result += "build.toolchain=" + self.toolchain + "\n"
        result += "build.profile=" + self.profile + "\n"
        var dependencies = sorted_dependencies(self.dependencies)
        for index in range(len(dependencies)):
            result += "dependency=" + dependencies[index].name
            result += "@" + dependencies[index].version
            result += "#" + dependencies[index].source + "\n"
        var features = sorted_strings(self.features)
        for index in range(len(features)):
            result += "feature=" + features[index] + "\n"
        return result


struct BuildModule(Movable):
    var key: String
    var path: String
    var span: SourceSpan

    def __init__(out self, var key: String, var path: String, var span: SourceSpan):
        self.key = key^
        self.path = path^
        self.span = span^


struct BuildGraph(Movable):
    var manifest: String
    var modules: List[BuildModule]
    var cache_key: String

    def __init__(out self, var manifest: String):
        self.manifest = manifest^
        self.modules = []
        self.cache_key = String("")

    def finalize(mut self):
        var result = self.manifest
        for index in range(len(self.modules)):
            result += "module=" + self.modules[index].key + "\n"
        self.cache_key = "kero.cache.v0\n" + result

    def explain(self) -> String:
        var result = "cache=" + self.cache_key + "modules=" + String(len(self.modules)) + "\n"
        for index in range(len(self.modules)):
            result += self.modules[index].key + " <- " + self.modules[index].path + "\n"
        return result


def resolve_build_graph(
    manifest: PackageManifest,
    paths: List[String],
    source: SourceId = SourceId(0),
) -> BuildGraph:
    var graph = BuildGraph(manifest.canonical())
    var normalized = normalized_paths(paths)
    for index in range(len(normalized)):
        var path = normalized[index].copy()
        graph.modules.append(
            BuildModule(
                manifest.name + "::" + path,
                path^,
                SourceSpan(source.copy(), 0, 0),
            )
        )
    graph.finalize()
    return graph^


def normalized_paths(paths: List[String]) -> List[String]:
    var result: List[String] = []
    for index in range(len(paths)):
        var path = normalize_path(paths[index])
        if not contains_string(result, path):
            result.append(path^)
    sort_strings(result)
    return result^


def normalize_path(path: String) -> String:
    var result = String("")
    for codepoint in path.codepoint_slices():
        if codepoint == "\\":
            result += "/"
        else:
            result += String(codepoint)
    while result.byte_length() >= 2 and result[byte=0 : 2] == "./":
        var source = result.copy()
        result = String(source[byte=2 :])
    while result.byte_length() > 0 and result[byte=0] == "/":
        var source = result.copy()
        result = String(source[byte=1 :])
    return result


def contains_string(values: List[String], value: String) -> Bool:
    for index in range(len(values)):
        if values[index] == value:
            return True
    return False


def sort_strings(mut values: List[String]):
    for index in range(len(values)):
        var smallest = index
        for candidate in range(index + 1, len(values)):
            if values[candidate] < values[smallest]:
                smallest = candidate
        if smallest != index:
            var value = values[index].copy()
            values[index] = values[smallest].copy()
            values[smallest] = value^


def sorted_strings(values: List[String]) -> List[String]:
    var result: List[String] = []
    for index in range(len(values)):
        result.append(values[index].copy())
    sort_strings(result)
    var unique: List[String] = []
    for index in range(len(result)):
        if not contains_string(unique, result[index]):
            var value = result[index].copy()
            unique.append(value^)
    return unique^


def dependency_less(left: BuildDependency, right: BuildDependency) -> Bool:
    if left.name != right.name:
        return left.name < right.name
    if left.version != right.version:
        return left.version < right.version
    return left.source < right.source


def sorted_dependencies(values: List[BuildDependency]) -> List[BuildDependency]:
    var result: List[BuildDependency] = []
    for index in range(len(values)):
        result.append(
            BuildDependency(
                values[index].name.copy(),
                values[index].version.copy(),
                values[index].source.copy(),
            )
        )
    for index in range(len(result)):
        var smallest = index
        for candidate in range(index + 1, len(result)):
            if dependency_less(result[candidate], result[smallest]):
                smallest = candidate
        if smallest != index:
            var value = BuildDependency(
                result[index].name.copy(),
                result[index].version.copy(),
                result[index].source.copy(),
            )
            result[index] = BuildDependency(
                result[smallest].name.copy(),
                result[smallest].version.copy(),
                result[smallest].source.copy(),
            )
            result[smallest] = value^
    return result^
