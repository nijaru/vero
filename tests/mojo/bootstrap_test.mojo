from kero.bootstrap import (
    BootstrapArtifact,
    BootstrapPolicy,
    bootstrap_key,
    verify_bootstrap,
)
from std.testing import assert_equal, assert_true


def policy() -> BootstrapPolicy:
    return BootstrapPolicy(
        String("kero.bootstrap.v0"),
        String("seed-2026-07-15"),
        String("archive/kero-seed.tar.zst"),
        String("source-sha256"),
        String("archive/kero-seed"),
        String("compiler-sha256"),
        String("mojo==1.0.0b2"),
        String("dependencies.lock.sha256"),
        String("aarch64-apple-darwin"),
        String("pixi run build-seed"),
        String("seed build kero --stage=2"),
        String("stage-2 build kero --stage=3"),
        String("semantic-byte-equal+object-metadata-normalized"),
        True,
    )


def artifact(
    stage: String,
    compiler_hash: String,
    semantic_hash: String,
    object_hash: String,
    host_metadata: String = String("none"),
) -> BootstrapArtifact:
    var command = String("stage-2 build kero --stage=3")
    if stage == "seed":
        command = String("pixi run build-seed")
    elif stage == "stage-2":
        command = String("seed build kero --stage=2")
    return BootstrapArtifact(
        stage.copy(),
        compiler_hash.copy(),
        String("source-sha256"),
        String("dependencies.lock.sha256"),
        String("aarch64-apple-darwin"),
        String("mojo==1.0.0b2"),
        semantic_hash.copy(),
        object_hash.copy(),
        command^,
        host_metadata.copy(),
    )


def main() raises:
    var frozen = policy()
    assert_true(frozen.is_frozen())
    assert_true(bootstrap_key(frozen).find("command.stage3=") >= 0)

    var artifacts: List[BootstrapArtifact] = []
    artifacts.append(artifact(String("seed"), String("compiler-sha256"), String("seed-semantic"), String("seed-object")))
    artifacts.append(artifact(String("stage-2"), String("stage2-compiler"), String("shared-semantic"), String("shared-object")))
    artifacts.append(artifact(String("stage-3"), String("stage3-compiler"), String("shared-semantic"), String("shared-object")))
    var report = verify_bootstrap(frozen, artifacts)
    assert_true(report.is_valid())
    assert_equal(len(report.artifacts), 3)

    artifacts[2].semantic_hash = String("different")
    var mismatch = verify_bootstrap(frozen, artifacts)
    assert_true(not mismatch.is_valid())
    assert_equal(mismatch.diagnostics.records[len(mismatch.diagnostics.records) - 1].code, String("B8005"))

    artifacts[2].semantic_hash = String("shared-semantic")
    artifacts[1].host_metadata = String("machine-id")
    var host = verify_bootstrap(frozen, artifacts)
    assert_true(not host.is_valid())
    assert_equal(host.diagnostics.records[0].code, String("B8004"))

    var incomplete = frozen^
    incomplete.stage3_command = String("")
    var invalid = verify_bootstrap(incomplete, artifacts)
    assert_true(not invalid.is_valid())
    assert_equal(invalid.diagnostics.records[0].code, String("B8001"))
    print("bootstrap tests passed")
