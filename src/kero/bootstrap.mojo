from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceId, SourceSpan


struct BootstrapPolicy(Movable):
    """The complete, reviewable input set for a Kero bootstrap comparison."""

    var schema: String
    var seed_id: String
    var source_archive: String
    var source_hash: String
    var compiler_binary: String
    var compiler_hash: String
    var toolchain: String
    var dependency_lock: String
    var target: String
    var build_command: String
    var stage2_command: String
    var stage3_command: String
    var comparison: String
    var normalize_object_metadata: Bool

    def __init__(
        out self,
        var schema: String,
        var seed_id: String,
        var source_archive: String,
        var source_hash: String,
        var compiler_binary: String,
        var compiler_hash: String,
        var toolchain: String,
        var dependency_lock: String,
        var target: String,
        var build_command: String,
        var stage2_command: String,
        var stage3_command: String,
        var comparison: String,
        normalize_object_metadata: Bool,
    ):
        self.schema = schema^
        self.seed_id = seed_id^
        self.source_archive = source_archive^
        self.source_hash = source_hash^
        self.compiler_binary = compiler_binary^
        self.compiler_hash = compiler_hash^
        self.toolchain = toolchain^
        self.dependency_lock = dependency_lock
        self.target = target^
        self.build_command = build_command^
        self.stage2_command = stage2_command
        self.stage3_command = stage3_command
        self.comparison = comparison^
        self.normalize_object_metadata = normalize_object_metadata

    def is_frozen(self) -> Bool:
        return (
            self.schema == "kero.bootstrap.v0"
            and nonempty(self.seed_id)
            and nonempty(self.source_archive)
            and nonempty(self.source_hash)
            and nonempty(self.compiler_binary)
            and nonempty(self.compiler_hash)
            and nonempty(self.toolchain)
            and nonempty(self.dependency_lock)
            and nonempty(self.target)
            and nonempty(self.build_command)
            and nonempty(self.stage2_command)
            and nonempty(self.stage3_command)
            and self.comparison == "semantic-byte-equal+object-metadata-normalized"
            and self.normalize_object_metadata
        )

    def canonical(self) -> String:
        var result = "schema=" + self.schema + "\n"
        result += "seed=" + self.seed_id + "\n"
        result += "source.archive=" + self.source_archive + "\n"
        result += "source.sha256=" + self.source_hash + "\n"
        result += "compiler.binary=" + self.compiler_binary + "\n"
        result += "compiler.sha256=" + self.compiler_hash + "\n"
        result += "toolchain=" + self.toolchain + "\n"
        result += "dependencies=" + self.dependency_lock + "\n"
        result += "target=" + self.target + "\n"
        result += "command.seed=" + self.build_command + "\n"
        result += "command.stage2=" + self.stage2_command + "\n"
        result += "command.stage3=" + self.stage3_command + "\n"
        result += "comparison=" + self.comparison + "\n"
        result += "normalize.object.metadata="
        if self.normalize_object_metadata:
            result += "true\n"
        else:
            result += "false\n"
        return result


struct BootstrapArtifact(Copyable, Movable):
    """An archived seed or self-hosted compiler output in a comparison set."""

    var stage: String
    var compiler_hash: String
    var source_hash: String
    var dependency_lock: String
    var target: String
    var toolchain: String
    var semantic_hash: String
    var object_hash: String
    var command: String
    var host_metadata: String

    def __init__(
        out self,
        var stage: String,
        var compiler_hash: String,
        var source_hash: String,
        var dependency_lock: String,
        var target: String,
        var toolchain: String,
        var semantic_hash: String,
        var object_hash: String,
        var command: String,
        var host_metadata: String,
    ):
        self.stage = stage^
        self.compiler_hash = compiler_hash^
        self.source_hash = source_hash^
        self.dependency_lock = dependency_lock^
        self.target = target
        self.toolchain = toolchain^
        self.semantic_hash = semantic_hash^
        self.object_hash = object_hash^
        self.command = command^
        self.host_metadata = host_metadata^

    def canonical(self) -> String:
        var result = "stage=" + self.stage + "\n"
        result += "compiler.sha256=" + self.compiler_hash + "\n"
        result += "source.sha256=" + self.source_hash + "\n"
        result += "dependencies=" + self.dependency_lock + "\n"
        result += "target=" + self.target + "\n"
        result += "toolchain=" + self.toolchain + "\n"
        result += "semantic.sha256=" + self.semantic_hash + "\n"
        result += "object.sha256=" + self.object_hash + "\n"
        result += "command=" + self.command + "\n"
        result += "host.metadata=" + self.host_metadata + "\n"
        return result


struct BootstrapReport(Movable):
    var artifacts: List[BootstrapArtifact]
    var diagnostics: DiagnosticBag

    def __init__(out self):
        self.artifacts = []
        self.diagnostics = DiagnosticBag()

    def is_valid(self) -> Bool:
        return len(self.diagnostics.records) == 0

    def explain(self) -> String:
        var result = "artifacts=" + String(len(self.artifacts)) + "\n"
        for index in range(len(self.artifacts)):
            result += self.artifacts[index].stage + "="
            result += self.artifacts[index].semantic_hash + "\n"
        for index in range(len(self.diagnostics.records)):
            result += self.diagnostics.records[index].code + "\n"
        return result


def bootstrap_key(policy: BootstrapPolicy) -> String:
    return "kero.bootstrap.v0\n" + policy.canonical()


def verify_bootstrap(
    policy: BootstrapPolicy,
    artifacts: List[BootstrapArtifact],
) -> BootstrapReport:
    var report = BootstrapReport()
    for index in range(len(artifacts)):
        report.artifacts.append(artifacts[index].copy())

    if not policy.is_frozen():
        report.diagnostics.add(
            Diagnostic(
                "B8001",
                SourceSpan(SourceId(0), 0, 0),
                "bootstrap policy is incomplete or not reproducibility-safe",
            )
        )

    if len(artifacts) != 3:
        report.diagnostics.add(
            Diagnostic(
                "B8002",
                SourceSpan(SourceId(0), 0, 0),
                "bootstrap comparison requires seed, stage-2, and stage-3 artifacts",
            )
        )
        return report^

    if artifacts[0].stage != "seed" or artifacts[1].stage != "stage-2" or artifacts[2].stage != "stage-3":
        report.diagnostics.add(
            Diagnostic(
                "B8002",
                SourceSpan(SourceId(0), 0, 0),
                "bootstrap stages must be ordered seed, stage-2, stage-3",
            )
        )

    for index in range(len(artifacts)):
        var artifact = artifacts[index].copy()
        var expected_command = policy.build_command
        if index == 1:
            expected_command = policy.stage2_command
        elif index == 2:
            expected_command = policy.stage3_command
        if (
            artifact.source_hash != policy.source_hash
            or artifact.dependency_lock != policy.dependency_lock
            or artifact.target != policy.target
            or artifact.toolchain != policy.toolchain
            or artifact.command != expected_command
            or artifact.semantic_hash == ""
            or artifact.object_hash == ""
        ):
            report.diagnostics.add(
                Diagnostic(
                    "B8003",
                    SourceSpan(SourceId(0), 0, 0),
                    "bootstrap artifact does not match the frozen seed inputs",
                )
            )
        if artifact.host_metadata != "none":
            report.diagnostics.add(
                Diagnostic(
                    "B8004",
                    SourceSpan(SourceId(0), 0, 0),
                    "host metadata is not allowed in reproducible bootstrap artifacts",
                )
            )

    if artifacts[0].compiler_hash != policy.compiler_hash:
        report.diagnostics.add(
            Diagnostic(
                "B8003",
                SourceSpan(SourceId(0), 0, 0),
                "archived seed compiler hash does not match the frozen provenance",
            )
        )

    if (
        artifacts[1].semantic_hash != artifacts[2].semantic_hash
        or artifacts[1].object_hash != artifacts[2].object_hash
    ):
        report.diagnostics.add(
            Diagnostic(
                "B8005",
                SourceSpan(SourceId(0), 0, 0),
                "stage-2 and stage-3 artifacts differ under the declared comparison policy",
            )
        )
    return report^


def nonempty(value: String) -> Bool:
    return value.byte_length() > 0
