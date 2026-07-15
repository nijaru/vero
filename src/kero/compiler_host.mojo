from kero.arena import Arena
from kero.build_graph import BuildGraph, PackageManifest, resolve_build_graph
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import NameInterner, SourceFile, SourceId, SourceSpan


struct SourceWrite(Movable):
    var path: String
    var contents: String

    def __init__(out self, var path: String, var contents: String):
        self.path = path^
        self.contents = contents^


def read_source_file(path: String, source: SourceId) raises -> SourceFile:
    var handle = open(path, "r")
    return SourceFile(source.copy(), handle.read())


def write_source_file(write: SourceWrite) raises:
    var handle = open(write.path, "w")
    handle.write(write.contents)


struct DeterministicMap(Movable):
    var keys: List[String]
    var values: List[String]

    def __init__(out self):
        self.keys = []
        self.values = []

    def insert(mut self, var key: String, var value: String):
        var found = self.find(key)
        if found >= 0:
            self.values[found] = value^
            return
        self.keys.append(key^)
        self.values.append(value^)
        self.sort_entries()

    def find(self, key: String) -> Int:
        for index in range(len(self.keys)):
            if self.keys[index] == key:
                return index
        return -1

    def get(self, key: String) -> String:
        var index = self.find(key)
        if index < 0:
            return String("")
        return self.values[index].copy()

    def canonical(self) -> String:
        var result = String("")
        for index in range(len(self.keys)):
            result += self.keys[index] + "=" + self.values[index] + "\n"
        return result

    def sort_entries(mut self):
        for index in range(len(self.keys)):
            var smallest = index
            for candidate in range(index + 1, len(self.keys)):
                if self.keys[candidate] < self.keys[smallest]:
                    smallest = candidate
            if smallest != index:
                var key = self.keys[index].copy()
                var value = self.values[index].copy()
                self.keys[index] = self.keys[smallest].copy()
                self.values[index] = self.values[smallest].copy()
                self.keys[smallest] = key^
                self.values[smallest] = value^


struct ProcessRequest(Movable):
    """Explicit child-process inputs; no ambient host environment is captured."""

    var program: String
    var arguments: List[String]
    var cwd: String
    var environment: DeterministicMap

    def __init__(out self, var program: String, var cwd: String):
        self.program = program^
        self.arguments = []
        self.cwd = cwd^
        self.environment = DeterministicMap()

    def add_argument(mut self, var argument: String):
        self.arguments.append(argument^)

    def set_environment(mut self, var key: String, var value: String):
        self.environment.insert(key^, value^)

    def canonical(self) -> String:
        var result = "program=" + self.program + "\n"
        result += "cwd=" + self.cwd + "\n"
        for index in range(len(self.arguments)):
            result += "arg=" + self.arguments[index] + "\n"
        result += "environment:\n" + self.environment.canonical()
        return result


struct ProcessResponse(Movable):
    var exit_code: Int
    var stdout: String
    var stderr: String
    var complete: Bool

    def __init__(
        out self,
        exit_code: Int,
        var stdout: String,
        var stderr: String,
        complete: Bool,
    ):
        self.exit_code = exit_code
        self.stdout = stdout^
        self.stderr = stderr^
        self.complete = complete


struct ProcessPlan(Movable):
    var request: String
    var diagnostics: DiagnosticBag

    def __init__(out self, var request: String):
        self.request = request^
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0


def plan_process(request: ProcessRequest) -> ProcessPlan:
    var plan = ProcessPlan(request.canonical())
    if request.program.byte_length() == 0:
        plan.diagnostics.add(
            Diagnostic(
                "P8001",
                SourceSpan(SourceId(0), 0, 0),
                "process program must be explicit",
            )
        )
    if request.cwd.byte_length() == 0:
        plan.diagnostics.add(
            Diagnostic(
                "P8002",
                SourceSpan(SourceId(0), 0, 0),
                "process working directory must be explicit",
            )
        )
    return plan^


def validate_process_response(
    plan: ProcessPlan,
    response: ProcessResponse,
) -> DiagnosticBag:
    var diagnostics = DiagnosticBag()
    if not plan.is_valid():
        diagnostics.add(
            Diagnostic(
                "P8003",
                SourceSpan(SourceId(0), 0, 0),
                "cannot execute an invalid process plan",
            )
        )
    if not response.complete:
        diagnostics.add(
            Diagnostic(
                "P8004",
                SourceSpan(SourceId(0), 0, 0),
                "process response must be complete before it enters compiler facts",
            )
        )
    return diagnostics^


struct CompilerWorkspace(Movable):
    var graph: BuildGraph
    var arena: Arena
    var interner: NameInterner
    var diagnostics: DiagnosticBag

    def __init__(out self, var graph: BuildGraph):
        self.graph = graph^
        self.arena = Arena()
        self.interner = NameInterner()
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "graph=" + self.graph.cache_key + "\n"
        result += "next-id=" + String(self.arena.next_id) + "\n"
        result += "interned=" + String(len(self.interner.names)) + "\n"
        result += "diagnostics=" + String(len(self.diagnostics.records)) + "\n"
        return result


def make_compiler_workspace(
    manifest: PackageManifest,
    paths: List[String],
    source: SourceId = SourceId(0),
) -> CompilerWorkspace:
    return CompilerWorkspace(resolve_build_graph(manifest, paths, source))
