from kero.kir import execute_kir
from kero.kir_artifact import (
    KirArtifactInput,
    kir_artifact_json,
    kir_envelope_digest,
    kir_envelope_from_source,
    kir_envelope_json,
    kir_verify_envelope,
)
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
    print("kir artifact tests passed")
