from kero.compiler_host import ProcessResponse
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceId, SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree


struct MlirToolchain(Movable):
    var optimizer: String
    var translator: String
    var linker: String
    var target: String
    var cwd: String

    def __init__(
        out self,
        var optimizer: String,
        var translator: String,
        var linker: String,
        var target: String,
        var cwd: String,
    ):
        self.optimizer = optimizer^
        self.translator = translator^
        self.linker = linker^
        self.target = target^
        self.cwd = cwd^


struct MlirOperation(Movable):
    var opcode: String
    var result: String
    var operands: String
    var span: SourceSpan

    def __init__(
        out self,
        var opcode: String,
        var result: String,
        var operands: String,
        var span: SourceSpan,
    ):
        self.opcode = opcode^
        self.result = result^
        self.operands = operands^
        self.span = span^


struct MlirModule(Movable):
    var target: String
    var source: SourceId
    var text: String
    var operations: List[MlirOperation]
    var diagnostics: DiagnosticBag

    def __init__(out self, var target: String, source: SourceId):
        self.target = target^
        self.source = source.copy()
        self.text = String("")
        self.operations = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0


struct MlirPlan(Movable):
    var module: String
    var commands: List[String]
    var target: String
    var cwd: String
    var invokes_mojo: Bool
    var diagnostics: DiagnosticBag

    def __init__(out self, var module: String, var target: String, var cwd: String):
        self.module = module^
        self.commands = []
        self.target = target^
        self.cwd = cwd^
        self.invokes_mojo = False
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0 and not self.invokes_mojo

    def explain(self) -> String:
        var result = "target=" + self.target + "\n"
        result += "cwd=" + self.cwd + "\n"
        for index in range(len(self.commands)):
            result += "command=" + self.commands[index] + "\n"
        return result


struct MlirRunResult(Movable):
    var exit_code: Int
    var stdout: String
    var stderr: String
    var complete: Bool
    var invoked_mojo: Bool

    def __init__(
        out self,
        exit_code: Int,
        var stdout: String,
        var stderr: String,
        complete: Bool,
        invoked_mojo: Bool,
    ):
        self.exit_code = exit_code
        self.stdout = stdout^
        self.stderr = stderr^
        self.complete = complete
        self.invoked_mojo = invoked_mojo


def lower_scalar_module(tree: SyntaxTree, target: MlirToolchain) -> MlirModule:
    var module = MlirModule(target.target.copy(), tree.nodes[0].span.source.copy())
    var function_name = String("")
    var function_span = SourceSpan(tree.nodes[0].span.source.copy(), 0, 0)
    var constants: List[String] = []
    var constant_spans: List[SourceSpan] = []
    var operators: List[String] = []
    var operator_spans: List[SourceSpan] = []

    var function_index = -1
    var function_count = 0
    for index in range(1, len(tree.nodes)):
        if tree.nodes[index].kind == "function_decl":
            function_index = index
            function_count += 1

    if function_count != 1:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9004",
            "scalar MLIR v0 requires exactly one function",
        )
        return module^

    var function = SyntaxNode(
        tree.nodes[function_index].kind.copy(),
        tree.nodes[function_index].span.copy(),
        tree.nodes[function_index].parent,
        tree.nodes[function_index].first_token,
        tree.nodes[function_index].last_token,
    )
    var saw_fn = False
    for index in range(function.first_token, function.last_token + 1):
        if tree.lexed.tokens[index].text == "fn":
            saw_fn = True
            function_span = tree.lexed.tokens[index].span.copy()
        elif saw_fn and tree.lexed.tokens[index].kind == "WORD":
            function_name = tree.lexed.tokens[index].text.copy()
            break

    var body = scalar_body_tokens(tree, function)
    for index in range(len(body)):
        if is_integer_literal(body[index].text):
            constants.append(body[index].text.copy())
            constant_spans.append(body[index].span.copy())
        elif (
            body[index].text == "+"
            or body[index].text == "-"
            or body[index].text == "*"
        ):
            operators.append(body[index].text.copy())
            operator_spans.append(body[index].span.copy())
        else:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "scalar MLIR v0 body must be a literal binary expression",
            )
            return module^

    if function_name.byte_length() == 0:
        add_mlir_diagnostic(module.diagnostics, "M9001", "scalar MLIR lowering requires a function")
        return module^
    if len(constants) == 0:
        add_mlir_diagnostic(module.diagnostics, "M9002", "scalar MLIR lowering requires an integer literal")
        return module^
    if len(constants) > 8 or len(operators) != len(constants) - 1:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9003",
            "scalar MLIR v0 supports one literal or a uniform binary expression",
        )
        return module^
    if len(operators) > 0:
        for index in range(1, len(operators)):
            if operators[index] != operators[0]:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 rejects mixed binary operators",
                )
                return module^

    var text = "module attributes {llvm.target_triple = \""
    text += target.target + "\"} {\n"
    text += "  func.func @" + function_name + "() -> i32 {\n"
    for index in range(len(constants)):
        var result_name = "%k" + String(index)
        var value = constants[index].copy()
        var span = constant_spans[index].copy()
        module.operations.append(
            MlirOperation(
                String("arith.constant"),
                result_name.copy(),
                value.copy(),
                span.copy(),
            )
        )
        text += "    " + result_name + " = arith.constant " + value
        text += " : i32 " + location(span) + "\n"
    var current = String("%k0")
    if len(constants) > 1:
        for index in range(1, len(constants)):
            var operation = String("arith.addi")
            if operators[index - 1] == "-":
                operation = String("arith.subi")
            elif operators[index - 1] == "*":
                operation = String("arith.muli")
            var result_name = String("%v") + String(index)
            var operands = current + ", %k" + String(index)
            module.operations.append(
                MlirOperation(
                    operation.copy(),
                    result_name.copy(),
                    operands.copy(),
                    operator_spans[index - 1].copy(),
                )
            )
            text += "    " + result_name + " = " + operation
            text += " " + operands + " : i32 "
            text += location(operator_spans[index - 1]) + "\n"
            current = result_name^
    text += "    return " + current + " : i32 " + location(function_span) + "\n"
    text += "  }\n}\n"
    module.text = text^
    return module^


def make_mlir_plan(module: MlirModule, tools: MlirToolchain) -> MlirPlan:
    var plan = MlirPlan(module.text.copy(), module.target.copy(), tools.cwd.copy())
    if not module.is_valid():
        add_mlir_diagnostic(plan.diagnostics, "M9005", "cannot plan an invalid MLIR module")
        return plan^
    if tools.optimizer.find("mojo") >= 0 or tools.translator.find("mojo") >= 0 or tools.linker.find("mojo") >= 0:
        plan.invokes_mojo = True
        add_mlir_diagnostic(plan.diagnostics, "M9006", "direct MLIR plan must not invoke the Mojo compiler")
        return plan^
    plan.commands.append(
        "cwd=" + tools.cwd + " " + tools.optimizer
        + " --verify-each --convert-arith-to-llvm"
        + " --convert-func-to-llvm --reconcile-unrealized-casts"
    )
    plan.commands.append(
        "cwd=" + tools.cwd + " " + tools.translator + " --mlir-to-llvmir"
    )
    plan.commands.append(
        "cwd=" + tools.cwd + " " + tools.linker
        + " <llvm-ir> -o <binary> --target=" + module.target
    )
    return plan^


def validate_mlir_result(plan: MlirPlan, result: MlirRunResult) -> DiagnosticBag:
    var diagnostics = DiagnosticBag()
    if not plan.is_valid():
        add_mlir_diagnostic(diagnostics, "M9007", "cannot accept a result for an invalid MLIR plan")
    if result.invoked_mojo:
        add_mlir_diagnostic(diagnostics, "M9006", "direct MLIR execution invoked the Mojo compiler")
    if not result.complete:
        add_mlir_diagnostic(diagnostics, "M9008", "MLIR execution response must be complete")
    if result.exit_code != 0:
        add_mlir_diagnostic(diagnostics, "M9009", "MLIR CPU execution failed")
    return diagnostics^


def location(span: SourceSpan) -> String:
    return "loc(\"kero:" + String(span.source.raw) + ":" + String(span.start) + ":" + String(span.end) + "\")"


def is_integer_literal(text: String) -> Bool:
    if text.byte_length() == 0:
        return False
    for codepoint in text.codepoint_slices():
        var value = String(codepoint)
        if value < "0" or value > "9":
            return False
    return True


def scalar_body_tokens(tree: SyntaxTree, node: SyntaxNode) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    var header_end = node.first_token
    while (
        header_end <= node.last_token
        and tree.lexed.tokens[header_end].kind != "NEWLINE"
    ):
        header_end += 1
    for index in range(header_end + 1, node.last_token + 1):
        var token = SyntaxToken(
            tree.lexed.tokens[index].kind.copy(),
            tree.lexed.tokens[index].text.copy(),
            tree.lexed.tokens[index].span.copy(),
        )
        if (
            token.kind == "WHITESPACE"
            or token.kind == "COMMENT"
            or token.kind == "NEWLINE"
            or token.kind == "INDENT"
            or token.kind == "DEDENT"
            or token.kind == "EOF"
        ):
            continue
        result.append(token^)
    return result^


def add_mlir_diagnostic(mut diagnostics: DiagnosticBag, code: String, message: String):
    diagnostics.add(
        Diagnostic(code.copy(), SourceSpan(SourceId(0), 0, 0), message.copy())
    )
