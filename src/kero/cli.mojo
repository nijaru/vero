from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceId, SourceSpan


struct CliRequest(Movable):
    var command: String
    var package: String
    var target: String
    var edition: String
    var profile: String
    var backend: String
    var output: String
    var machine: Bool
    var stage2: Bool
    var runtime: Bool
    var positionals: List[String]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.command = String("")
        self.package = String("")
        self.target = String("")
        self.edition = String("")
        self.profile = String("")
        self.backend = String("")
        self.output = String("")
        self.machine = False
        self.stage2 = False
        self.runtime = False
        self.positionals = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0 and known_command(self.command)


comptime KERO_VERSION = "0.0.1"


def kero_version() -> String:
    return String(KERO_VERSION)


def command_is_implemented(command: String) -> Bool:
    return (
        command == "version"
        or command == "check"
        or command == "build"
        or command == "run"
        or command == "test"
        or command == "fmt"
        or command == "selfhost"
    )


def parse_cli(arguments: List[String]) -> CliRequest:
    var request = CliRequest()
    if len(arguments) == 0:
        add_cli_error(request, "C5001", "a command is required")
        return request^
    if arguments[0] == "--version":
        if len(arguments) != 1:
            add_cli_error(request, "C5002", "--version does not accept arguments")
            return request^
        request.command = String("version")
        return request^
    request.command = arguments[0].copy()
    if not known_command(request.command):
        add_cli_error(request, "C5001", "unknown command: " + request.command)
    for index in range(1, len(arguments)):
        var argument = arguments[index].copy()
        if starts_with(argument, "--target="):
            request.target = option_value(argument)
        elif starts_with(argument, "--edition="):
            request.edition = option_value(argument)
        elif starts_with(argument, "--profile="):
            request.profile = option_value(argument)
        elif starts_with(argument, "--backend="):
            request.backend = option_value(argument)
        elif starts_with(argument, "--out="):
            request.output = option_value(argument)
        elif starts_with(argument, "--package="):
            request.package = option_value(argument)
        elif starts_with(argument, "--message-format="):
            var format = option_value(argument)
            if format == "json":
                request.machine = True
            elif format == "human":
                request.machine = False
            else:
                add_cli_error(request, "C5002", "unsupported message format")
        elif argument == "--stage2":
            if request.command != "selfhost":
                add_cli_error(request, "C5002", "--stage2 is valid only for selfhost")
            elif request.runtime:
                add_cli_error(request, "C5002", "--stage2 cannot be combined with --runtime")
            else:
                request.stage2 = True
        elif argument == "--runtime":
            if request.command != "selfhost":
                add_cli_error(request, "C5002", "--runtime is valid only for selfhost")
            elif request.stage2:
                add_cli_error(request, "C5002", "--runtime cannot be combined with --stage2")
            else:
                request.runtime = True
        elif starts_with(argument, "--"):
            add_cli_error(request, "C5002", "unknown option: " + argument)
        else:
            request.positionals.append(argument^)
    if request.backend.byte_length() > 0 and not known_backend(request.backend):
        add_cli_error(request, "C5005", "unsupported backend: " + request.backend)
    return request^


def command_plan(request: CliRequest) -> List[String]:
    var plan: List[String] = []
    if not request.is_valid():
        return plan^
    if request.command == "new":
        plan.append(String("manifest"))
    elif request.command == "check":
        plan.append(String("load"))
        plan.append(String("resolve"))
        plan.append(String("frontend"))
        plan.append(String("diagnostics"))
    elif request.command == "build":
        plan.append(String("load"))
        plan.append(String("resolve"))
        plan.append(String("frontend"))
        plan.append(String("lower"))
        plan.append(String("emit"))
    elif request.command == "run":
        plan.append(String("build"))
        plan.append(String("run"))
    elif request.command == "test":
        plan.append(String("load"))
        plan.append(String("resolve"))
        plan.append(String("tests"))
    elif request.command == "fmt":
        plan.append(String("load"))
        plan.append(String("format"))
    elif request.command == "doc":
        plan.append(String("load"))
        plan.append(String("resolve"))
        plan.append(String("docs"))
    elif request.command == "fix":
        plan.append(String("load"))
        plan.append(String("resolve"))
        plan.append(String("fix"))
        plan.append(String("format"))
    elif request.command == "clean":
        plan.append(String("clean"))
    elif request.command == "selfhost":
        plan.append(String("load"))
        plan.append(String("resolve"))
        plan.append(String("frontend"))
        plan.append(String("source-gate"))
        if request.runtime:
            plan.append(String("runtime-execute"))
        elif request.stage2:
            plan.append(String("stage2-probe"))
        else:
            plan.append(String("emit"))
    elif request.command == "version":
        plan.append(String("report"))
    return plan^


def cli_exit_code(request: CliRequest) -> Int:
    return 0 if request.is_valid() else 2


def render_cli(request: CliRequest) -> String:
    var plan = command_plan(request)
    if request.machine:
        var result = "{\"command\":\"" + request.command + "\",\"plan\":["
        for index in range(len(plan)):
            if index > 0:
                result += ","
            result += "\"" + plan[index] + "\""
        result += "],\"diagnostics\":["
        for index in range(len(request.diagnostics.records)):
            if index > 0:
                result += ","
            result += "{\"code\":\"" + request.diagnostics.records[index].code
            result += "\",\"message\":\"" + request.diagnostics.records[index].message + "\"}"
        result += "]}"
        return result
    if not request.is_valid():
        return request.diagnostics.records[0].code + ": " + request.diagnostics.records[0].message
    var result = request.command + ":"
    for index in range(len(plan)):
        result += " " + plan[index]
    return result


def known_command(command: String) -> Bool:
    return (
        command == "new"
        or command == "check"
        or command == "build"
        or command == "run"
        or command == "test"
        or command == "fmt"
        or command == "doc"
        or command == "fix"
        or command == "clean"
        or command == "selfhost"
        or command == "version"
    )


def known_backend(backend: String) -> Bool:
    return backend == "mojo" or backend == "mlir" or backend == "kir"


def starts_with(value: String, prefix: String) -> Bool:
    if value.byte_length() < prefix.byte_length():
        return False
    return value[byte=0 : prefix.byte_length()] == prefix


def option_value(argument: String) -> String:
    var equals = argument.find("=")
    if equals < 0:
        return String("")
    return String(argument[byte=equals + 1 :])


def add_cli_error(mut request: CliRequest, code: String, message: String):
    request.diagnostics.add(
        Diagnostic(code.copy(), SourceSpan(SourceId(0), 0, 0), message.copy())
    )
