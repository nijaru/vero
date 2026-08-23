from kero.kir_general import build_general_kir, build_general_kir_program
from kero.parser import parse_source
from kero.resolver import ModuleSource
from kero.sha256 import sha256_append_string, sha256_hex, sha256_hex_bytes
from kero.source import SourceFile, SourceId


# Deterministic canonical serialization for the `kero.kir.v0` envelope
# documented in docs/compiler-semantics.md. The digest input is the ASCII
# domain separator `kero.kir.v0`, one NUL byte, and the exact canonical UTF-8
# serialization of the `artifact` object without a trailing newline.


def kir_json_escape(value: String) -> String:
    var escaped = String("\"")
    for index in range(value.byte_length()):
        var ch = value.unsafe_ptr()[unsafe_offset=index]
        if ch == Byte(34) or ch == Byte(92):
            escaped += String("\\")
            escaped += String(value[byte=index : index + 1])
        elif ch == Byte(10):
            escaped += String("\\n")
        elif ch == Byte(13):
            escaped += String("\\r")
        elif ch == Byte(9):
            escaped += String("\\t")
        else:
            escaped += String(value[byte=index : index + 1])
    escaped += String("\"")
    return escaped^


def kir_sort_strings(values: List[String]) -> List[String]:
    # Insertion sort by byte order; stable and deterministic for small tables.
    var sorted_values = values.copy()
    for index in range(1, len(sorted_values)):
        var current = sorted_values[index].copy()
        var position = index - 1
        while position >= 0 and sorted_values[position] > current:
            sorted_values[position + 1] = sorted_values[position].copy()
            position -= 1
        sorted_values[position + 1] = current^
    return sorted_values^


def kir_find_key_index(keys: List[String], key: String) -> Int:
    for index in range(len(keys)):
        if keys[index] == key:
            return index
    return -1


def kir_sources_json(keys: List[String], texts: List[String]) -> String:
    var result = String("[")
    var sorted_keys = kir_sort_strings(keys)
    var first = True
    for key_index in range(len(sorted_keys)):
        var original = kir_find_key_index(keys, sorted_keys[key_index])
        if not first:
            result += String(",")
        first = False
        result += String("{\"key\":")
        result += kir_json_escape(sorted_keys[key_index])
        result += String(",\"sha256\":")
        result += kir_json_escape(sha256_hex(texts[original]))
        result += String("}")
    result += String("]")
    return result^


def kir_tests_json(functions: List[String], names: List[String]) -> String:
    var result = String("[")
    var sorted_functions = kir_sort_strings(functions)
    var first = True
    for function_index in range(len(sorted_functions)):
        var original = kir_find_key_index(functions, sorted_functions[function_index])
        if not first:
            result += String(",")
        first = False
        result += String("{\"function\":")
        result += kir_json_escape(sorted_functions[function_index])
        result += String(",\"name\":")
        result += kir_json_escape(names[original])
        result += String("}")
    result += String("]")
    return result^


struct KirArtifactInput(Movable):
    var edition: String
    var modules_json: String
    var package: String
    var profile: String
    var source_keys: List[String]
    var source_texts: List[String]
    var target: String
    var test_functions: List[String]
    var test_names: List[String]
    var toolchain: String

    def __init__(out self):
        self.edition = String("0")
        self.modules_json = String("[]")
        self.package = String("")
        self.profile = String("general-v0")
        self.source_keys = []
        self.source_texts = []
        self.target = String("")
        self.test_functions = []
        self.test_names = []
        self.toolchain = String("")


def kir_artifact_json(input: KirArtifactInput) -> String:
    # Object keys serialize in sorted order per the deterministic rules.
    var result = String("{")
    result += String("\"edition\":") + kir_json_escape(input.edition)
    result += String(",\"modules\":") + input.modules_json
    result += String(",\"package\":") + kir_json_escape(input.package)
    result += String(",\"profile\":") + kir_json_escape(input.profile)
    result += String(",\"sources\":")
    result += kir_sources_json(input.source_keys, input.source_texts)
    result += String(",\"target\":") + kir_json_escape(input.target)
    result += String(",\"tests\":")
    result += kir_tests_json(input.test_functions, input.test_names)
    result += String(",\"toolchain\":") + kir_json_escape(input.toolchain)
    result += String(",\"validation\":\"validated\"}")
    return result^


def kir_envelope_digest(artifact_json: String) -> String:
    # Digest input: ASCII domain separator, one NUL byte, then the exact
    # canonical artifact serialization.
    var digest_input = List[UInt8]()
    sha256_append_string(digest_input, String("kero.kir.v0"))
    digest_input.append(0)
    sha256_append_string(digest_input, artifact_json)
    return sha256_hex_bytes(digest_input^)


def kir_envelope_json(artifact_json: String) -> String:
    var result = String("{\"artifact\":")
    result += artifact_json
    result += String(",\"digest\":{\"algorithm\":\"sha256\",\"value\":")
    result += kir_json_escape(kir_envelope_digest(artifact_json))
    result += String("},\"schema\":\"kero.kir.v0\"}")
    return result^


def kir_extract_artifact_json(envelope: String) -> String:
    # The envelope embeds exactly one artifact object after the fixed prefix;
    # locate its balanced closing brace.
    var marker = String("{\"artifact\":")
    if envelope.byte_length() < marker.byte_length():
        return String("")
    if envelope[byte=0 : marker.byte_length()] != marker:
        return String("")
    var depth = 0
    var in_string = False
    var index = marker.byte_length()
    while index < envelope.byte_length():
        var ch = envelope.unsafe_ptr()[unsafe_offset=index]
        if in_string:
            if ch == Byte(92):
                index += 1
            elif ch == Byte(34):
                in_string = False
            index += 1
            continue
        if ch == Byte(34):
            in_string = True
        elif ch == Byte(123):
            depth += 1
        elif ch == Byte(125):
            depth -= 1
            if depth == 0:
                return String(envelope[byte=marker.byte_length() : index + 1])
        index += 1
    return String("")


def kir_verify_envelope(envelope: String) -> Bool:
    # A serialized consumer verifies the schema, recomputes the digest over
    # the exact embedded artifact bytes, and compares it to the recorded
    # value before any execution or lowering.
    var schema_marker = String("\"schema\":\"kero.kir.v0\"}")
    if envelope.byte_length() < schema_marker.byte_length():
        return False
    var tail_start = envelope.byte_length() - schema_marker.byte_length()
    if envelope[byte=tail_start :] != schema_marker:
        return False
    var artifact = kir_extract_artifact_json(envelope)
    if artifact.byte_length() == 0:
        return False
    var recorded = String("")
    var value_marker = String("\"digest\":{\"algorithm\":\"sha256\",\"value\":\"")
    var marker_index = envelope.find(value_marker)
    if marker_index < 0:
        return False
    var value_start = marker_index + value_marker.byte_length()
    for index in range(value_start, envelope.byte_length()):
        var ch = envelope.unsafe_ptr()[unsafe_offset=index]
        if ch == Byte(34):
            break
        recorded += String(envelope[byte=index : index + 1])
    var computed = kir_envelope_digest(artifact)
    var verified = computed == recorded
    return verified


def kir_modules_json(module_key: String, canonical: String) -> String:
    var result = String("[{\"key\":")
    result += kir_json_escape(module_key)
    result += String(",\"canonical\":")
    result += kir_json_escape(canonical)
    result += String("}]")
    return result^


# Lower one source module through the general builder and serialize the
# canonical validated envelope. Returns an empty string when the module does
# not lower cleanly: a failed or recovered compilation never emits a
# validated KIR envelope.
def kir_envelope_from_source(
    var source_text: String,
    var module_key: String,
    var package: String,
    var profile: String,
    var target: String,
    var toolchain: String,
) -> String:
    var tree = parse_source(SourceFile(SourceId(4242), source_text.copy()))
    var module = build_general_kir(tree, String("main"))
    if not module.is_valid():
        return String("")
    if len(module.diagnostics.records) != 0:
        return String("")

    var key_copy = module_key.copy()
    var text_copy = source_text.copy()
    var input = KirArtifactInput()
    input.package = package.copy()
    input.profile = profile.copy()
    input.target = target.copy()
    input.toolchain = toolchain.copy()
    input.source_keys.append(key_copy)
    input.source_texts.append(text_copy)
    input.modules_json = kir_modules_json(key_copy, module.canonical())
    return kir_envelope_json(kir_artifact_json(input))


def kir_envelope_from_sources(
    source_keys: List[String],
    source_texts: List[String],
    var entry_module: String,
    var entry_name: String,
    var package: String,
    var profile: String,
    var target: String,
    var toolchain: String,
) -> String:
    if len(source_keys) == 0 or len(source_keys) != len(source_texts):
        return String("")
    var sources: List[ModuleSource] = []
    for index in range(len(source_keys)):
        sources.append(
            ModuleSource(
                source_keys[index].copy(),
                SourceId(4242 + index),
                source_texts[index].copy(),
            )
        )
    var module = build_general_kir_program(
        sources^,
        entry_module.copy(),
        entry_name.copy(),
    )
    if not module.is_valid() or len(module.diagnostics.records) != 0:
        return String("")

    var input = KirArtifactInput()
    input.package = package.copy()
    input.profile = profile.copy()
    input.target = target.copy()
    input.toolchain = toolchain.copy()
    for index in range(len(source_keys)):
        input.source_keys.append(source_keys[index].copy())
        input.source_texts.append(source_texts[index].copy())
    input.modules_json = kir_modules_json(entry_module.copy(), module.canonical())
    return kir_envelope_json(kir_artifact_json(input))


def kir_canonical_from_envelope(envelope: String) -> String:
    # Extract the first module's canonical KIR text from the modules slot.
    var marker = String("\"canonical\":")
    var marker_index = envelope.find(marker)
    if marker_index < 0:
        return String("")
    var value_start = marker_index + marker.byte_length()
    if value_start >= envelope.byte_length() or envelope.unsafe_ptr()[unsafe_offset=value_start] != Byte(34):
        return String("")
    var decoded = String("")
    var index = value_start + 1
    while index < envelope.byte_length():
        var ch = envelope.unsafe_ptr()[unsafe_offset=index]
        if ch == Byte(92):
            index += 1
            if index < envelope.byte_length():
                var esc = envelope.unsafe_ptr()[unsafe_offset=index]
                if esc == Byte(110):
                    decoded += String("\n")
                elif esc == Byte(114):
                    decoded += String("\r")
                elif esc == Byte(116):
                    decoded += String("\t")
                else:
                    decoded += String(envelope[byte=index : index + 1])
            index += 1
            continue
        if ch == Byte(34):
            break
        decoded += String(envelope[byte=index : index + 1])
        index += 1
    return decoded^
