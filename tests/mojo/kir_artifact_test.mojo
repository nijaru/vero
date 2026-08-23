from kero.kir import execute_kir, kir_module_from_canonical
from kero.kir_artifact import kir_canonical_from_envelope
from kero.kir_general import build_general_kir
from kero.kir_artifact import (
    KirArtifactInput,
    kir_artifact_json,
    kir_envelope_digest,
    kir_envelope_from_source,
    kir_envelope_from_sources,
    kir_envelope_json,
    kir_verify_envelope,
)
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from kero.sha256 import sha256_hex, sha256_matches
from std.testing import assert_equal, assert_true


def main() raises:
    # NIST SHA-256 vectors
    assert_equal(
        sha256_hex(String("")),
        String("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"),
    )
    assert_equal(
        sha256_hex(String("abc")),
        String("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
    )
    assert_equal(
        sha256_hex(
            String(
                "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )
        ),
        String(
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        ),
    )
    assert_true(not sha256_matches(String("kero"), String("KERO-DIGESTS-NORMALIZE-CASE")))

    # canonical artifact: sorted sources/tests, deterministic digest
    var input = KirArtifactInput()
    input.package = String("demo")
    input.target = String("arm64-apple-macosx")
    input.toolchain = String("kero-0.0.1")
    input.source_keys.append(String("demo/main"))
    input.source_keys.append(String("demo/util"))
    input.source_texts.append(String("fn main() -> Int:\n    42\n"))
    input.source_texts.append(String("fn util() -> Int:\n    1\n"))
    input.test_functions.append(String("demo/main::grows"))
    input.test_names.append(String("grows"))
    var artifact = kir_artifact_json(input)
    assert_true(artifact.find(String("\"demo/main\"")) < artifact.find(String("\"demo/util\"")))
    var envelope = kir_envelope_json(artifact)
    assert_true(kir_verify_envelope(envelope))

    # determinism across rebuilds
    assert_equal(kir_envelope_digest(kir_artifact_json(input)), kir_envelope_digest(artifact))

    # tamper detection: corrupted embedded artifact is rejected
    var tampered_envelope = envelope.replace(
        String("arm64-apple-macosx"),
        String("arm63-apple-macosx"),
    )
    assert_true(not kir_verify_envelope(tampered_envelope))
    assert_true(not kir_verify_envelope(String("{\"schema\":\"kero.kir.v0\"}")))

    # The serialized path preserves unit-result and F32 operations.
    var f32_envelope = kir_envelope_from_source(
        String(
            "fn main() -> I32:\n"
            "    var values = [1.0F32, 2.0F32]\n"
            "    if values[0] + values[1] > 2.0F32:\n"
            "        1\n"
            "    else:\n"
            "        0\n"
        ),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_true(kir_verify_envelope(f32_envelope))
    var f32_consumed = kir_module_from_canonical(
        kir_canonical_from_envelope(f32_envelope)
    )
    assert_true(f32_consumed.is_valid())
    var f32_consumed_result = execute_kir(f32_consumed)
    assert_true(f32_consumed_result.is_valid())
    assert_equal(f32_consumed_result.value, 1)

    var unit_envelope = kir_envelope_from_source(
        String("fn main() -> ()!I32:\n    Ok(())\n"),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_true(kir_verify_envelope(unit_envelope))

    # Typed struct fields survive the serialized roundtrip: float member
    # stores carry their domain marker and float loads keep their type.
    var typed_struct_envelope = kir_envelope_from_source(
        String(
            "struct Sample:\n"
            "    count: I32\n"
            "    ratio: F64\n"
            "fn main() -> I32:\n"
            "    var sample = Sample { count: 2, ratio: 1.5 }\n"
            "    if sample.ratio > 1.0:\n"
            "        sample.count\n"
            "    else:\n"
            "        0\n"
        ),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_true(kir_verify_envelope(typed_struct_envelope))
    var typed_consumed = kir_module_from_canonical(
        kir_canonical_from_envelope(typed_struct_envelope)
    )
    assert_true(typed_consumed.is_valid())
    var typed_result = execute_kir(typed_consumed)
    assert_true(typed_result.is_valid())
    assert_equal(typed_result.value, 2)

    # Array-typed struct fields survive the serialized roundtrip.
    var array_field_envelope = kir_envelope_from_source(
        String(
            "struct Buffer:\n"
            "    counters: [I32; 2]\n"
            "fn main() -> I32:\n"
            "    var buffer = Buffer { counters: [4, 5] }\n"
            "    buffer.counters[0] = buffer.counters[1] + 10\n"
            "    buffer.counters[0]\n"
        ),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_true(kir_verify_envelope(array_field_envelope))
    var array_consumed = kir_module_from_canonical(
        kir_canonical_from_envelope(array_field_envelope)
    )
    assert_true(array_consumed.is_valid())
    var array_result = execute_kir(array_consumed)
    assert_true(array_result.is_valid())
    assert_equal(array_result.value, 15)
    var unit_consumed = kir_module_from_canonical(
        kir_canonical_from_envelope(unit_envelope)
    )
    assert_true(unit_consumed.is_valid())
    var unit_consumed_result = execute_kir(unit_consumed)
    assert_true(unit_consumed_result.is_valid())
    assert_true(unit_consumed_result.success)
    assert_equal(unit_consumed_result.value, 0)

    var module_keys: List[String] = [String("app/main.kero"), String("app/core.kero")]
    var module_texts: List[String] = [
        String(
            "from app.core import add\n"
            "fn main() -> I32:\n"
            "    add(40, 2)\n"
        ),
        String(
            "pub fn add(left: I32, right: I32) -> I32:\n"
            "    left + right\n"
        ),
    ]
    var module_envelope = kir_envelope_from_sources(
        module_keys,
        module_texts,
        String("app.main"),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_true(kir_verify_envelope(module_envelope))
    var module_consumed = kir_module_from_canonical(
        kir_canonical_from_envelope(module_envelope)
    )
    assert_true(module_consumed.is_valid())
    var module_result = execute_kir(module_consumed)
    assert_true(module_result.is_valid())
    assert_equal(module_result.value, 42)

    # Emission from source: a clean module yields a verified envelope whose
    # KIR executes; the envelope digest is stable across emissions.
    var emitted = kir_envelope_from_source(
        String("fn main() -> I32:\n    40 + 2\n"),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_true(emitted.byte_length() > 0)
    assert_true(kir_verify_envelope(emitted))
    var emitted_again = kir_envelope_from_source(
        String("fn main() -> I32:\n    40 + 2\n"),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_equal(emitted, emitted_again)

    # A program outside the lowered family emits no validated envelope.
    var rejected = kir_envelope_from_source(
        String("struct Config:\n    pub host: Str\n"),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_equal(rejected.byte_length(), 0)

    # Serialized-consumer roundtrip: envelope -> canonical -> module ->
    # execution matches the in-process result.
    var consumer_tree = parse_source(
        SourceFile(SourceId(730), open("examples/scalar_loop.kero", "r").read())
    )
    var consumer_module = build_general_kir(consumer_tree, String("main"))
    assert_true(consumer_module.is_valid())
    var direct_result = execute_kir(consumer_module)
    var consumer_envelope = kir_envelope_from_source(
        open("examples/scalar_loop.kero", "r").read(),
        String("main"),
        String("demo"),
        String("general-v0"),
        String("arm64-apple-macosx"),
        String("kero-0.0.1"),
    )
    assert_true(kir_verify_envelope(consumer_envelope))
    var consumed_module = kir_module_from_canonical(
        kir_canonical_from_envelope(consumer_envelope)
    )
    assert_true(consumed_module.is_valid())
    # The envelope was emitted from a SourceId(0) parse; compare structure
    # after normalizing the source id out of both canonical forms.
    assert_equal(
        consumed_module.canonical().replace(
            String("source=4242\n"),
            String("source=X\n"),
        ),
        consumer_module.canonical().replace(
            String("source=730\n"),
            String("source=X\n"),
        ),
    )
    var consumed_result = execute_kir(consumed_module)
    assert_true(consumed_result.is_valid())
    assert_equal(consumed_result.value, direct_result.value)
    print("kir artifact tests passed")
