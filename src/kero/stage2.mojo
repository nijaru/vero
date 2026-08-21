from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.resolver import ModuleSource, normalized_module_path
from kero.source import SourceId, SourceSpan


struct Stage2Probe(Movable):
    """A deliberately narrow seed-built Kero-to-Mojo execution probe.

    This is not the self-hosted compiler. It translates only the stable
    source/host overlap (`fn`/`def`, visibility prefixes, compiler-local
    imports, and `Str`/`String`) so the generated file can execute one real
    Kero-authored pass before the full Kero frontend is available as a stage-2
    implementation.
    """

    var text: String
    var modules: Int
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.text = String("")
        self.modules = 0
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0 and self.modules == 10

    def explain(self) -> String:
        var result = "schema=kero.selfhost.stage2.v0\n"
        result += "modules=" + String(self.modules) + "\n"
        result += "bytes=" + String(self.text.byte_length()) + "\n"
        result += "diagnostics=" + String(len(self.diagnostics.records)) + "\n"
        for index in range(len(self.diagnostics.records)):
            result += self.diagnostics.records[index].code + "\n"
        return result


def generate_stage2_probe(sources: List[ModuleSource]) -> Stage2Probe:
    """Generate executable Mojo from the committed overlap subset."""
    var probe = Stage2Probe()
    var order = [
        String("compiler.source"),
        String("compiler.source_model"),
        String("compiler.diagnostics"),
        String("compiler.imports"),
        String("compiler.names"),
        String("compiler.bindings"),
        String("compiler.scalar"),
        String("compiler.syntax"),
        String("compiler.passes"),
        String("compiler.driver"),
    ]
    var source_fixture = String("")
    for index in range(len(order)):
        var source_index = find_source(sources, order[index])
        if source_index < 0:
            probe.diagnostics.add(
                Diagnostic(
                    "B8120",
                    SourceSpan(SourceId(0), 0, 0),
                    "stage-2 probe source module is missing: " + order[index],
                )
            )
            continue
        var source_text = sources[source_index].text.copy()
        if order[index] == "compiler.source":
            source_fixture = source_text.copy()
        probe.text += translate_module(source_text^)
        probe.text += "\n"
        probe.modules += 1

    if probe.modules == 10 and len(probe.diagnostics.records) == 0:
        probe.text += (
            "from std.sys import argv\n\n"
            "def main() raises:\n"
            "    var input_path = \"compiler/source.kero\"\n"
            "    var input_text = "
            + quote_mojo_string(source_fixture)
            + "\n"
            "    var emit_mlir = False\n"
            "    var target = \"declared-target\"\n"
            "    var arguments = argv()\n"
            "    if len(arguments) > 1:\n"
            "        input_path = arguments[1].copy()\n"
            "        input_text = open(input_path, \"r\").read()\n"
            "    if len(arguments) > 2 and arguments[2] == \"--emit-mlir\":\n"
            "        emit_mlir = True\n"
            "        if len(arguments) > 3:\n"
            "            target = arguments[3].copy()\n"
            "    if emit_mlir:\n"
            "        print(scalar_mlir_text(input_text, target))\n"
            "        return\n"
            "    print(\"input=\" + normalize_path(input_path))\n"
            "    print(\"normalized=\" + normalize_path(input_path))\n"
            "    print(\"source-words=\" + String(source_word_count("
            "input_text)))\n"
            "    print(\"source-tokens=\" + String(source_token_count("
            "input_text)))\n"
            "    print(\"source-lines=\" + String(source_line_count("
            "input_text)))\n"
            "    print(\"source-indent=\" + String(source_indent_max("
            "input_text)))\n"
            "    print(compile_source(input_text))\n"
            "    print(\"stage=\" + String(stage()))\n"
        )
    return probe^


def find_source(sources: List[ModuleSource], path: String) -> Int:
    for index in range(len(sources)):
        if normalized_module_path(sources[index].path.copy()) == path:
            return index
    return -1


def quote_mojo_string(value: String) -> String:
    var result = String("\"")
    for codepoint_slice in value.codepoint_slices():
        var codepoint = String(codepoint_slice)
        if codepoint == "\\":
            result += "\\\\"
        elif codepoint == "\"":
            result += "\\\""
        elif codepoint == "\n":
            result += "\\n"
        elif codepoint == "\t":
            result += "\\t"
        elif codepoint == "\r":
            result += "\\r"
        else:
            result += codepoint
    result += "\""
    return result


def translate_module(text: String) -> String:
    var result = String("")
    var in_function = False
    var in_function_header = False
    var in_struct = False
    for line_slice in text.split("\n"):
        var line = String(line_slice)
        var translated = lower_list_constructors(translate_line(line))
        translated = strip_visibility_prefix(translated)
        var content = strip_leading_spaces(translated)
        var indent_prefix = leading_indent(translated)
        var indent = indent_prefix.byte_length()
        if indent == 0 and (
            starts_with_text(content, "from compiler.")
            or starts_with_text(content, "import compiler.")
        ):
            continue
        if starts_with_text(content, "def ") and indent == 0:
            in_function = True
            in_function_header = content.find(":") < 0
        elif in_function and in_function_header:
            if content.find("->") >= 0 or starts_with_text(content, "):"):
                in_function_header = False
        elif in_function and indent == 0 and content.byte_length() > 0 and not starts_with_text(content, "#"):
            in_function = False
        if starts_with_text(content, "struct ") and indent == 0:
            in_struct = True
        elif in_struct and indent == 0 and content.byte_length() > 0 and not starts_with_text(content, "#"):
            in_struct = False
        if in_struct and indent > 0:
            translated = translate_struct_field(translated)
        if in_function and not in_function_header and indent > 0 and is_terminal_expression(content):
            translated = indent_prefix + "return " + content
        result += translated
        result += "\n"
    return result


def translate_struct_field(value: String) -> String:
    var indent_prefix = leading_indent(value)
    var content = strip_leading_spaces(value)
    if (
        content.byte_length() == 0
        or starts_with_text(content, "#")
        or starts_with_text(content, "def ")
        or content.find(":") < 0
    ):
        return value
    return indent_prefix + "var " + content


def line_has_list_bracket_before(line: String, closer: Int) -> Bool:
    # Walk back from "]" to its matching "[" and require the word "List".
    var depth = 1
    var index = closer - 1
    while index >= 0:
        var ch = String(line[byte=index])
        if ch == "]":
            depth += 1
        elif ch == "[":
            depth -= 1
            if depth == 0:
                if index < 4:
                    return False
                for offset in range(4):
                    if String(line[byte=index - 4 + offset]) != String("List"[byte=offset]):
                        return False
                return True
        index -= 1
    return False


def lower_list_constructors(line: String) -> String:
    # List[T].new() is the Kero constructor spelling; Mojo constructs via
    # List[T]().
    var result = String("")
    var index = 0
    var length = line.byte_length()
    while index < length:
        if (
            index + 6 <= length
            and index > 0
            and String(line[byte=index]) == "."
            and String(line[byte=index + 1]) == "n"
            and String(line[byte=index + 2]) == "e"
            and String(line[byte=index + 3]) == "w"
            and String(line[byte=index + 4]) == "("
            and String(line[byte=index + 5]) == ")"
            and String(line[byte=index - 1]) == "]"
            and line_has_list_bracket_before(line, index - 1)
        ):
            result += "()"
            index += 6
            continue
        result += String(line[byte=index])
        index += 1
    return result


def translate_line(line: String) -> String:
    var result = String("")
    var word = String("")
    var in_string = False
    var escaped = False
    var in_comment = False

    for codepoint_slice in line.codepoint_slices():
        var codepoint = String(codepoint_slice)
        if in_comment:
            result += codepoint
            continue
        if in_string:
            result += codepoint
            if escaped:
                escaped = False
            elif codepoint == "\\":
                escaped = True
            elif codepoint == "\"":
                in_string = False
            continue
        if codepoint == "#":
            flush_word(result, word)
            in_comment = True
            result += codepoint
            continue
        if codepoint == "\"" or codepoint == "'":
            flush_word(result, word)
            in_string = True
            result += codepoint
            continue
        if is_word_char(codepoint):
            word += codepoint
            continue
        flush_word(result, word)
        result += codepoint
    flush_word(result, word)
    return result


def flush_word(mut result: String, mut word: String):
    if word.byte_length() == 0:
        return
    if word == "fn":
        result += "def"
    elif word == "Str":
        result += "String"
    elif word == "true":
        result += "True"
    elif word == "false":
        result += "False"
    else:
        result += word
    word = String("")


def is_word_char(value: String) -> Bool:
    return (
        value == "_"
        or value == "0" or value == "1" or value == "2" or value == "3"
        or value == "4" or value == "5" or value == "6" or value == "7"
        or value == "8" or value == "9"
        or value == "a" or value == "b" or value == "c" or value == "d"
        or value == "e" or value == "f" or value == "g" or value == "h"
        or value == "i" or value == "j" or value == "k" or value == "l"
        or value == "m" or value == "n" or value == "o" or value == "p"
        or value == "q" or value == "r" or value == "s" or value == "t"
        or value == "u" or value == "v" or value == "w" or value == "x"
        or value == "y" or value == "z"
        or value == "A" or value == "B" or value == "C" or value == "D"
        or value == "E" or value == "F" or value == "G" or value == "H"
        or value == "I" or value == "J" or value == "K" or value == "L"
        or value == "M" or value == "N" or value == "O" or value == "P"
        or value == "Q" or value == "R" or value == "S" or value == "T"
        or value == "U" or value == "V" or value == "W" or value == "X"
        or value == "Y" or value == "Z"
    )


def strip_leading_spaces(value: String) -> String:
    var result = String("")
    var leading = True
    for codepoint_slice in value.codepoint_slices():
        var codepoint = String(codepoint_slice)
        if leading and (codepoint == " " or codepoint == "\t"):
            continue
        leading = False
        result += codepoint
    return result


def strip_visibility_prefix(value: String) -> String:
    var indent = leading_indent(value)
    var content = strip_leading_spaces(value)
    if not starts_with_text(content, "pub "):
        return value
    var result = indent
    var after_prefix = False
    for codepoint_slice in content.codepoint_slices():
        var codepoint = String(codepoint_slice)
        if not after_prefix:
            if codepoint == " ":
                after_prefix = True
            continue
        result += codepoint
    return result


def leading_indent(value: String) -> String:
    var result = String("")
    for codepoint_slice in value.codepoint_slices():
        var codepoint = String(codepoint_slice)
        if codepoint == " " or codepoint == "\t":
            result += codepoint
        else:
            break
    return result


def is_terminal_expression(value: String) -> Bool:
    if value.byte_length() == 0 or starts_with_text(value, "#"):
        return False
    if value == "continue" or value == "break" or value == "return":
        return False
    if (
        starts_with_text(value, "if ")
        or starts_with_text(value, "elif ")
        or starts_with_text(value, "for ")
        or starts_with_text(value, "while ")
        or starts_with_text(value, "match ")
        or starts_with_text(value, "else")
        or starts_with_text(value, "var ")
        or starts_with_text(value, "let ")
        or starts_with_text(value, "const ")
    ):
        return False
    if is_decimal(value) or is_identifier(value):
        return True
    if (
        value.find(" == ") >= 0
        or value.find(" != ") >= 0
        or value.find(" <= ") >= 0
        or value.find(" >= ") >= 0
        or value.find(" < ") >= 0
        or value.find(" > ") >= 0
    ):
        return True
    return is_zero_argument_call(value)


def starts_with_text(value: String, prefix: String) -> Bool:
    if value.byte_length() < prefix.byte_length():
        return False
    var index = 0
    for codepoint_slice in prefix.codepoint_slices():
        var codepoint = String(codepoint_slice)
        if String(value[byte=index]) != codepoint:
            return False
        index += codepoint.byte_length()
    return True


def is_decimal(value: String) -> Bool:
    if value.byte_length() == 0:
        return False
    for codepoint_slice in value.codepoint_slices():
        if not is_digit(String(codepoint_slice)):
            return False
    return True


def is_digit(value: String) -> Bool:
    return (
        value == "0" or value == "1" or value == "2" or value == "3"
        or value == "4" or value == "5" or value == "6" or value == "7"
        or value == "8" or value == "9"
    )


def is_identifier(value: String) -> Bool:
    if value.byte_length() == 0:
        return False
    for codepoint_slice in value.codepoint_slices():
        if not is_word_char(String(codepoint_slice)):
            return False
    return True


def is_zero_argument_call(value: String) -> Bool:
    var name = String("")
    var state = 0
    for codepoint_slice in value.codepoint_slices():
        var codepoint = String(codepoint_slice)
        if state == 0 and is_word_char(codepoint):
            name += codepoint
        elif state == 0 and codepoint == "(":
            if name.byte_length() == 0:
                return False
            state = 1
        elif state == 1 and codepoint == ")":
            state = 2
        else:
            return False
    return state == 2
