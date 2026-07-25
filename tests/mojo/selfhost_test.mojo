from kero.seed import compile_seed
from kero.resolver import ModuleSource
from kero.source import SourceId
from kero.selfhost import (
    SelfHostManifest,
    SelfHostPass,
    default_self_host_manifest,
    default_self_host_sources,
    execute_self_host_compiler,
    execute_self_host_sources,
    validate_self_host,
    validate_self_host_sources,
)
from kero.stage2 import generate_stage2_probe
from std.testing import assert_equal, assert_true


def add_passes(mut manifest: SelfHostManifest):
    var names = [
        String("source"), String("layout"), String("parse"), String("expand"),
        String("resolve"), String("types"), String("flow"), String("protocols"),
        String("contracts"), String("semantic"), String("ownership"), String("borrow"),
        String("effects"), String("cleanup"),
    ]
    for index in range(len(names)):
        manifest.add_pass(
            SelfHostPass(
                names[index].copy(),
                String("compiler/") + names[index] + String(".kero"),
                String("kero.facts.v0"),
                String("kero.facts.v0"),
                True,
                True,
                True,
            )
        )


def valid_manifest() -> SelfHostManifest:
    var manifest = SelfHostManifest(
        String("kero.selfhost.v0"),
        String("seed-2026-07-15"),
        String("mojo==1.0.0b2"),
        String("tests/conformance/manifest.toml"),
        String("kero.cache.v0"),
    )
    manifest.add_source_module(String("compiler/source.kero"))
    manifest.add_source_module(String("compiler/source_model.kero"))
    manifest.add_source_module(String("compiler/passes.kero"))
    manifest.add_stdlib_module(String("source"))
    manifest.add_stdlib_module(String("arena"))
    manifest.add_stdlib_module(String("interning"))
    manifest.add_stdlib_module(String("collections"))
    manifest.add_stdlib_module(String("diagnostics"))
    manifest.add_stdlib_module(String("process"))
    manifest.add_stdlib_module(String("build_graph"))
    add_passes(manifest)
    return manifest^


def main() raises:
    var manifest = valid_manifest()
    var report = validate_self_host(manifest)
    assert_true(report.is_valid())
    assert_true(manifest.canonical().find("pass=semantic@compiler/semantic.kero") >= 0)

    manifest.passes[2].name = String("resolve")
    var reordered = validate_self_host(manifest)
    assert_true(not reordered.is_valid())
    assert_equal(reordered.diagnostics.records[0].code, String("B8102"))

    var source_only = valid_manifest()
    source_only.source_modules[0] = String("compiler/source.mojo")
    var bad_source = validate_self_host(source_only)
    assert_true(not bad_source.is_valid())
    assert_equal(bad_source.diagnostics.records[0].code, String("B8104"))

    var broken_fact = valid_manifest()
    broken_fact.passes[5].preserves_origins = False
    var bad_facts = validate_self_host(broken_fact)
    assert_true(not bad_facts.is_valid())
    assert_equal(bad_facts.diagnostics.records[0].code, String("B8105"))

    var unpinned = valid_manifest()
    unpinned.toolchain = String("mojo-latest")
    var bad_provenance = validate_self_host(unpinned)
    assert_true(not bad_provenance.is_valid())
    assert_equal(bad_provenance.diagnostics.records[0].code, String("B8101"))

    var seed = compile_seed(
        String("selfhost"),
        String("kero-compiler"),
        String("aarch64-apple-darwin"),
        String("0"),
        String("debug"),
        default_self_host_sources(),
    )
    assert_true(seed.is_valid())
    var source_gate = validate_self_host_sources(
        default_self_host_manifest(),
        seed.sources,
        seed.is_valid(),
    )
    assert_true(source_gate.is_valid())
    assert_equal(len(source_gate.source_paths), 10)
    assert_true(source_gate.canonical().find("kero.selfhost.check.v0") >= 0)
    var stage2 = generate_stage2_probe(seed.sources)
    assert_true(stage2.is_valid())
    assert_true(stage2.text.find("def normalize_path") >= 0)
    assert_true(stage2.text.find("def source_word_count") >= 0)
    assert_true(stage2.text.find("def source_token_count") >= 0)
    assert_true(stage2.text.find("def source_is_punctuation") >= 0)
    assert_true(stage2.text.find("def source_token_is_word_char") >= 0)
    assert_true(stage2.text.find("def source_token_record") >= 0)
    assert_true(stage2.text.find("def source_token_facts") >= 0)
    assert_true(stage2.text.find("def source_layout_significant") >= 0)
    assert_true(stage2.text.find("def source_layout_indent") >= 0)
    assert_true(stage2.text.find("def source_layout_record") >= 0)
    assert_true(stage2.text.find("def source_layout_facts") >= 0)
    assert_true(stage2.text.find("def syntax_statement_indent") >= 0)
    assert_true(stage2.text.find("def syntax_statement_boundary") >= 0)
    assert_true(stage2.text.find("def syntax_statement_keyword") >= 0)
    assert_true(stage2.text.find("def syntax_labeled_statement_keyword") >= 0)
    assert_true(stage2.text.find("def syntax_statement_kind") >= 0)
    assert_true(stage2.text.find("def syntax_line_delimiter_delta") >= 0)
    assert_true(stage2.text.find("def syntax_indent_key") >= 0)
    assert_true(stage2.text.find("def syntax_logical_record") >= 0)
    assert_true(stage2.text.find("def syntax_logical_kind") >= 0)
    assert_true(stage2.text.find("def syntax_logical_facts") >= 0)
    assert_true(stage2.text.find("def syntax_tree_is_clause") >= 0)
    assert_true(stage2.text.find("def syntax_tree_binding_expression_kind") >= 0)
    assert_true(stage2.text.find("def syntax_tree_expression_kind") >= 0)
    assert_true(stage2.text.find("def syntax_tree_clause_target") >= 0)
    assert_true(stage2.text.find("def syntax_tree_record") >= 0)
    assert_true(stage2.text.find("def syntax_tree_facts") >= 0)
    assert_true(stage2.text.find("def syntax_diagnostic_record") >= 0)
    assert_true(stage2.text.find("def syntax_diagnostic_facts") >= 0)
    assert_true(stage2.text.find("def syntax_operator_symbol") >= 0)
    assert_true(stage2.text.find("def syntax_operator_compound") >= 0)
    assert_true(stage2.text.find("def syntax_operator_record") >= 0)
    assert_true(stage2.text.find("def syntax_operator_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_role") >= 0)
    assert_true(stage2.text.find("def syntax_expression_start") >= 0)
    assert_true(stage2.text.find("def syntax_expression_end") >= 0)
    assert_true(stage2.text.find("def syntax_expression_root_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_operator_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_operator_facts") >= 0)
    assert_true(stage2.text.find("def syntax_precedence_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_precedence_facts") >= 0)
    assert_true(stage2.text.find("def syntax_record_value") >= 0)
    assert_true(stage2.text.find("def syntax_precedence_tree_should_pop") >= 0)
    assert_true(stage2.text.find("def syntax_precedence_tree_node_record") >= 0)
    assert_true(stage2.text.find("def syntax_precedence_tree_root_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_precedence_tree_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_forest_span_start") >= 0)
    assert_true(stage2.text.find("def syntax_expression_forest_group_owner") >= 0)
    assert_true(stage2.text.find("def syntax_expression_forest_edge_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_forest_from_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_forest_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_token_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_token_facts_from_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_token_group_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_token_groups_from_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_parser_input_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_parser_span_before") >= 0)
    assert_true(stage2.text.find("def syntax_expression_parser_input_from_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_group_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_group_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_node_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_tree_from_facts") >= 0)
    assert_true(
        stage2.text.find("def syntax_logical_items_with_tree_from_facts") >= 0
    )
    assert_true(stage2.text.find("def syntax_atom_kind") >= 0)
    assert_true(stage2.text.find("def syntax_expression_atom_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_atom_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_atom_context_role") >= 0)
    assert_true(stage2.text.find("def syntax_expression_atom_context_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_atom_context_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_reference_record") >= 0)
    assert_true(stage2.text.find("def syntax_expression_reference_facts") >= 0)
    assert_true(stage2.text.find("def syntax_suite_header") >= 0)
    assert_true(stage2.text.find("def syntax_statement_record") >= 0)
    assert_true(stage2.text.find("def syntax_statement_facts") >= 0)
    assert_true(stage2.text.find("def source_facts") >= 0)
    assert_true(stage2.text.find("def source_line_count") >= 0)
    assert_true(stage2.text.find("def source_indent_max") >= 0)
    assert_true(stage2.text.find("def source_declaration_name") >= 0)
    assert_true(stage2.text.find("def source_declaration_facts") >= 0)
    assert_true(stage2.text.find("struct SourceId") >= 0)
    assert_true(stage2.text.find("var raw: Int") >= 0)
    assert_true(stage2.text.find("def source_origin_facts") >= 0)
    assert_true(stage2.text.find("def source_parameter_count") >= 0)
    assert_true(stage2.text.find("def source_parameter_facts") >= 0)
    assert_true(stage2.text.find("def source_signature_facts") >= 0)
    assert_true(stage2.text.find("struct Diagnostic") >= 0)
    assert_true(stage2.text.find("var code: String") >= 0)
    assert_true(stage2.text.find("def diagnostic_span_is_valid") >= 0)
    assert_true(stage2.text.find("def diagnostic_escape") >= 0)
    assert_true(stage2.text.find("def diagnostic_facts") >= 0)
    assert_true(stage2.text.find("def source_import_facts") >= 0)
    assert_true(stage2.text.find("def source_name_facts") >= 0)
    assert_true(stage2.text.find("def source_binding_facts") >= 0)
    assert_true(stage2.text.find("def bindings_name_char") >= 0)
    assert_true(stage2.text.find("def bindings_name") >= 0)
    assert_true(stage2.text.find("def bindings_candidate_record") >= 0)
    assert_true(stage2.text.find("def source_binding_candidate_facts") >= 0)
    assert_true(stage2.text.find("def bindings_match_record") >= 0)
    assert_true(stage2.text.find("def source_name_match_facts") >= 0)
    assert_true(stage2.text.find("def source_name_resolution_from_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_resolution_from_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_operands_from_facts") >= 0)
    assert_true(stage2.text.find("def syntax_expression_operator_edges_from_facts") >= 0)
    assert_true(stage2.text.find("def compile_source") >= 0)
    assert_true(stage2.text.find("def scalar_mlir_text") >= 0)
    assert_true(stage2.text.find("def scalar_mlir_facts") >= 0)
    assert_true(stage2.text.find("def syntax_facts") >= 0)
    assert_true(stage2.text.find("arith.addi") >= 0)
    assert_true(stage2.text.find("--emit-mlir") >= 0)
    assert_true(stage2.text.find("from compiler.") < 0)
    assert_true(stage2.text.find("from std.sys import argv") >= 0)
    assert_true(stage2.text.find("open(input_path, \"r\").read()") >= 0)
    assert_true(stage2.text.find("var input_text = \"# Kero-authored") >= 0)
    assert_true(stage2.text.find("False") >= 0)
    assert_true(stage2.text.find("\nfn normalize_path") < 0)
    assert_true(stage2.text.find("def stage()") >= 0)
    var incomplete_stage2_sources: List[ModuleSource] = []
    incomplete_stage2_sources.append(
        ModuleSource(String("compiler/source.kero"), SourceId(3002), String(""))
    )
    var incomplete_stage2 = generate_stage2_probe(incomplete_stage2_sources)
    assert_true(not incomplete_stage2.is_valid())
    assert_true(incomplete_stage2.explain().find("B8120") >= 0)
    var execution = execute_self_host_sources(seed.sources, String("stage"))
    assert_true(execution.is_valid())
    assert_equal(execution.result, 45)
    assert_equal(execution.functions, 187)
    assert_true(execution.canonical().find("result=45") >= 0)

    var unsupported_sources: List[ModuleSource] = []
    unsupported_sources.append(
        ModuleSource(
            String("compiler/unsupported.kero"),
            SourceId(3001),
            String("fn bad() -> Int:\n    1 + 2\n"),
        )
    )
    var arithmetic_execution = execute_self_host_sources(
        unsupported_sources,
        String("bad"),
    )
    assert_true(arithmetic_execution.is_valid())
    assert_equal(arithmetic_execution.result, 3)

    var compiler_execution = execute_self_host_compiler(
        seed.sources,
        String("fn main():\n    40 + 2\n"),
    )
    assert_true(compiler_execution.is_valid())
    assert_true(compiler_execution.value.kind == "string")
    assert_true(compiler_execution.value.text.find("schema=kero.stage2.compiler.v0") >= 0)
    assert_true(compiler_execution.value.text.find("operation=arith.addi") >= 0)

    var precedence_execution = execute_self_host_compiler(
        seed.sources,
        String("fn main():\n    1 + 2 * 3\n"),
    )
    assert_true(precedence_execution.is_valid())
    assert_true(
        precedence_execution.value.text.find("operation=arith.addi\noperation=arith.muli") >= 0
    )

    var incomplete_seed = compile_seed(
        String("selfhost"),
        String("kero-compiler"),
        String("aarch64-apple-darwin"),
        String("0"),
        String("debug"),
        [String("compiler/source.kero")],
    )
    var incomplete_gate = validate_self_host_sources(
        default_self_host_manifest(),
        incomplete_seed.sources,
        incomplete_seed.is_valid(),
    )
    assert_true(not incomplete_gate.is_valid())
    assert_true(incomplete_gate.explain().find("B8106") >= 0)
    print("self-host tests passed")
