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
    var expression_body: List[SyntaxToken] = []
    var binding_names: List[String] = []
    var binding_values: List[String] = []
    var binding_mutable: List[Bool] = []
    var body_index = 0
    var saw_expression = False
    while body_index < len(body):
        while body_index < len(body) and body[body_index].kind == "NEWLINE":
            body_index += 1
        if body_index >= len(body):
            break
        var line_start = body_index
        while body_index < len(body) and body[body_index].kind != "NEWLINE":
            body_index += 1
        var line_end = body_index
        if line_end <= line_start:
            continue
        var first = body[line_start].text.copy()
        if first == "let" or first == "var":
            if saw_expression:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 requires bindings before the final expression",
                )
                return module^
            if line_end - line_start != 4:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 bindings require `let name = integer` or `var name = integer`",
                )
                return module^
            if body[line_start + 1].kind != "WORD" or body[line_start + 2].text != "=":
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 bindings require `let name = integer` or `var name = integer`",
                )
                return module^
            var binding_value = body[line_start + 3].text.copy()
            if not is_integer_literal(binding_value):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 binding values must be integer literals",
                )
                return module^
            binding_names.append(body[line_start + 1].text.copy())
            binding_values.append(binding_value^)
            binding_mutable.append(first == "var")
            continue
        if first == "return":
            if saw_expression:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 requires one final expression or return",
                )
                return module^
            if line_end - line_start <= 1:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 return requires an integer expression",
                )
                return module^
            saw_expression = True
            for line_index in range(line_start + 1, line_end):
                expression_body.append(
                    SyntaxToken(
                        body[line_index].kind.copy(),
                        body[line_index].text.copy(),
                        body[line_index].span.copy(),
                    )
                )
            continue
        if (
            line_end - line_start >= 2
            and body[line_start].kind == "WORD"
            and body[line_start + 1].text == "="
        ):
            if saw_expression:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 requires assignments before the final expression",
                )
                return module^
            if line_end - line_start != 3:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 assignments require `name = integer`",
                )
                return module^
            var assignment_index = scalar_binding_index(
                binding_names,
                body[line_start].text,
            )
            if assignment_index < 0 or not binding_mutable[assignment_index]:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 assignments require a prior `var` binding",
                )
                return module^
            var assignment_value = body[line_start + 2].text.copy()
            if not is_integer_literal(assignment_value):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 assignment values must be integer literals",
                )
                return module^
            binding_values[assignment_index] = assignment_value^
            continue
        if saw_expression:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "scalar MLIR v0 supports bindings before one final expression",
            )
            return module^
        saw_expression = True
        for line_index in range(line_start, line_end):
            expression_body.append(
                SyntaxToken(
                    body[line_index].kind.copy(),
                    body[line_index].text.copy(),
                    body[line_index].span.copy(),
                )
            )

    var resolved_body: List[SyntaxToken] = []
    for index in range(len(expression_body)):
        var token = SyntaxToken(
            expression_body[index].kind.copy(),
            expression_body[index].text.copy(),
            expression_body[index].span.copy(),
        )
        if token.kind == "WORD" and not is_integer_literal(token.text):
            var value = scalar_binding_value(binding_names, binding_values, token.text)
            if value.byte_length() > 0:
                resolved_body.append(
                    SyntaxToken(
                        token.kind.copy(),
                        value.copy(),
                        token.span.copy(),
                    )
                )
                continue
        resolved_body.append(token^)
    body = resolved_body^
    var normalized_body: List[SyntaxToken] = []
    var normalize_index = 0
    while normalize_index < len(body):
        var token = SyntaxToken(
            body[normalize_index].kind.copy(),
            body[normalize_index].text.copy(),
            body[normalize_index].span.copy(),
        )
        var unary_context = len(normalized_body) == 0
        if not unary_context and normalized_body[len(normalized_body) - 1].text == "(":
            unary_context = True
        if (
            not unary_context
            and is_scalar_operator(
                normalized_body[len(normalized_body) - 1].text
            )
        ):
            unary_context = True
        if (
            token.text == "-"
            and unary_context
            and normalize_index + 1 < len(body)
            and is_integer_literal(body[normalize_index + 1].text)
        ):
            var next_token = SyntaxToken(
                body[normalize_index + 1].kind.copy(),
                body[normalize_index + 1].text.copy(),
                body[normalize_index + 1].span.copy(),
            )
            var combined_span = SourceSpan(
                token.span.source.copy(),
                token.span.start,
                next_token.span.end,
            )
            normalized_body.append(
                SyntaxToken(
                    String("INTEGER"),
                    String("-") + next_token.text,
                    combined_span^,
                )
            )
            normalize_index += 2
            continue
        normalized_body.append(token^)
        normalize_index += 1
    body = normalized_body^
    var postfix_text: List[String] = []
    var postfix_kind: List[String] = []
    var postfix_spans: List[SourceSpan] = []
    var operator_stack: List[String] = []
    var operator_spans: List[SourceSpan] = []
    var expecting_value = True

    for index in range(len(body)):
        var token = SyntaxToken(
            body[index].kind.copy(),
            body[index].text.copy(),
            body[index].span.copy(),
        )
        if is_integer_literal(token.text):
            if not expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has adjacent integer literals",
                )
                return module^
            postfix_text.append(token.text.copy())
            postfix_kind.append(String("literal"))
            postfix_spans.append(token.span.copy())
            expecting_value = False
        elif token.text == "(":
            if not expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has an unexpected opening parenthesis",
                )
                return module^
            operator_stack.append(token.text.copy())
            operator_spans.append(token.span.copy())
        elif token.text == ")":
            if expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has an empty or incomplete parenthesized expression",
                )
                return module^
            var found_open = False
            while len(operator_stack) > 0:
                var top_index = len(operator_stack) - 1
                var top = operator_stack[top_index].copy()
                var top_span = operator_spans[top_index].copy()
                _ = operator_stack.pop()
                _ = operator_spans.pop()
                if top == "(":
                    found_open = True
                    break
                postfix_text.append(top^)
                postfix_kind.append(String("operator"))
                postfix_spans.append(top_span^)
            if not found_open:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 body has an unmatched closing parenthesis",
                )
                return module^
            expecting_value = False
        elif is_scalar_operator(token.text):
            if expecting_value:
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9003",
                    "scalar MLIR v0 does not support unary operators",
                )
                return module^
            while len(operator_stack) > 0:
                var top_index = len(operator_stack) - 1
                var top = operator_stack[top_index].copy()
                if top == "(" or scalar_precedence(top) < scalar_precedence(token.text):
                    break
                var top_span = operator_spans[top_index].copy()
                _ = operator_stack.pop()
                _ = operator_spans.pop()
                postfix_text.append(top^)
                postfix_kind.append(String("operator"))
                postfix_spans.append(top_span^)
            operator_stack.append(token.text.copy())
            operator_spans.append(token.span.copy())
            expecting_value = True
        else:
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "scalar MLIR v0 body must be an integer expression using +, -, *, /, %, and parentheses",
            )
            return module^

    if len(postfix_text) == 0 or expecting_value:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9003",
            "scalar MLIR v0 body must end with an integer value",
        )
        return module^
    while len(operator_stack) > 0:
        var top_index = len(operator_stack) - 1
        var top = operator_stack[top_index].copy()
        var top_span = operator_spans[top_index].copy()
        _ = operator_stack.pop()
        _ = operator_spans.pop()
        if top == "(":
            add_mlir_diagnostic(
                module.diagnostics,
                "M9003",
                "scalar MLIR v0 body has an unmatched opening parenthesis",
            )
            return module^
        postfix_text.append(top^)
        postfix_kind.append(String("operator"))
        postfix_spans.append(top_span^)

    if function_name.byte_length() == 0:
        add_mlir_diagnostic(module.diagnostics, "M9001", "scalar MLIR lowering requires a function")
        return module^
    var literal_count = 0
    var operator_count = 0
    for index in range(len(postfix_kind)):
        if postfix_kind[index] == "literal":
            literal_count += 1
        else:
            operator_count += 1
    if literal_count == 0:
        add_mlir_diagnostic(module.diagnostics, "M9002", "scalar MLIR lowering requires an integer literal")
        return module^
    if literal_count > 8 or operator_count != literal_count - 1:
        add_mlir_diagnostic(
            module.diagnostics,
            "M9003",
            "scalar MLIR v0 supports one literal or an expression with up to eight integer values",
        )
        return module^

    var text = "module attributes {llvm.target_triple = \""
    text += target.target + "\"} {\n"
    text += "  func.func @" + function_name + "() -> i32 {\n"
    var values: List[String] = []
    var values_are_zero: List[Bool] = []
    var values_exact: List[String] = []
    var next_constant = 0
    var next_value = 0
    for index in range(len(postfix_text)):
        if postfix_kind[index] == "literal":
            var result_name = "%k" + String(next_constant)
            var value = postfix_text[index].copy()
            var span = postfix_spans[index].copy()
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
            values.append(result_name^)
            values_are_zero.append(value == "0" or value == "-0")
            values_exact.append(value.copy())
            next_constant += 1
        else:
            if len(values) < 2:
                add_mlir_diagnostic(module.diagnostics, "M9003", "scalar MLIR operator is missing an operand")
                return module^
            var right = values[len(values) - 1].copy()
            _ = values.pop()
            var right_is_zero = values_are_zero[len(values_are_zero) - 1]
            _ = values_are_zero.pop()
            var right_exact = values_exact[len(values_exact) - 1].copy()
            _ = values_exact.pop()
            var left = values[len(values) - 1].copy()
            _ = values.pop()
            var left_is_zero = values_are_zero[len(values_are_zero) - 1]
            _ = values_are_zero.pop()
            var left_exact = values_exact[len(values_exact) - 1].copy()
            _ = values_exact.pop()
            var operation = scalar_mlir_operation(postfix_text[index])
            if (
                (postfix_text[index] == "/" or postfix_text[index] == "%")
                and right_is_zero
            ):
                add_mlir_diagnostic(
                    module.diagnostics,
                    "M9011",
                    "scalar MLIR v0 rejects a statically known zero divisor",
                )
                return module^

            var result_name = "%v" + String(next_value)
            var operands = left + ", " + right
            var span = postfix_spans[index].copy()
            module.operations.append(
                MlirOperation(
                    operation.copy(),
                    result_name.copy(),
                    operands.copy(),
                    span.copy(),
                )
            )
            text += "    " + result_name + " = " + operation
            text += " " + operands + " : i32 " + location(span) + "\n"
            values.append(result_name^)
            var result_exact = String("")
            if postfix_text[index] == "-" and left_exact.byte_length() > 0 and left_exact == right_exact:
                result_exact = String("0")
            elif postfix_text[index] == "+" and left_is_zero:
                result_exact = right_exact.copy()
            elif postfix_text[index] == "+" and right_is_zero:
                result_exact = left_exact.copy()
            elif postfix_text[index] == "-" and right_is_zero:
                result_exact = left_exact.copy()
            elif postfix_text[index] == "*" and (left_is_zero or right_is_zero):
                result_exact = String("0")
            elif (postfix_text[index] == "/" or postfix_text[index] == "%") and left_is_zero:
                result_exact = String("0")
            values_are_zero.append(result_exact == "0")
            values_exact.append(result_exact^)
            next_value += 1
    if len(values) != 1:
        add_mlir_diagnostic(module.diagnostics, "M9003", "scalar MLIR expression did not produce one result")
        return module^
    var current = values[0].copy()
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
    var first = True
    var digits = 0
    for codepoint in text.codepoint_slices():
        var value = String(codepoint)
        if first and value == "-":
            first = False
            continue
        first = False
        if value < "0" or value > "9":
            return False
        digits += 1
    return digits > 0


def is_scalar_operator(text: String) -> Bool:
    return (
        text == "+"
        or text == "-"
        or text == "*"
        or text == "/"
        or text == "%"
    )


def scalar_precedence(text: String) -> Int:
    if text == "*" or text == "/" or text == "%":
        return 2
    if text == "+" or text == "-":
        return 1
    return -1


def scalar_mlir_operation(text: String) -> String:
    if text == "-":
        return String("arith.subi")
    if text == "*":
        return String("arith.muli")
    if text == "/":
        return String("arith.divsi")
    if text == "%":
        return String("arith.remsi")
    return String("arith.addi")


def scalar_binding_value(
    names: List[String],
    values: List[String],
    name: String,
) -> String:
    var index = len(names) - 1
    while index >= 0:
        if names[index] == name:
            return values[index].copy()
        index -= 1
    return String("")


def scalar_binding_index(
    names: List[String],
    name: String,
) -> Int:
    var index = len(names) - 1
    while index >= 0:
        if names[index] == name:
            return index
        index -= 1
    return -1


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
        if token.kind == "NEWLINE":
            result.append(token^)
            continue
        if (
            token.kind == "WHITESPACE"
            or token.kind == "COMMENT"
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
