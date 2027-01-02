use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use vero::diag::{DiagClass, Diagnostic, FileId, SourceMap, Span};
use vero::hir;
use vero::pkg::{self, Mode, Target};
use vero::syntax::{self, ast, lexer};
use vero::util::TempDir;

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn target() -> Target<'static> {
    Target {
        os: "linux",
        arch: "x86_64",
        triple: "x86_64-unknown-linux-gnu",
    }
}

fn logical_path(path: &Path) -> String {
    let text = path.to_str().unwrap();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into()
    }
}

fn fixture() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn diagnostic(result: vero::diag::Result<ast::File>, text: &str) -> ast::File {
    let mut map = SourceMap::default();
    map.add(repo().join("example.vro"), None, text.into())
        .unwrap();
    result.unwrap_or_else(|error| panic!("{}", error.render_human(&map)))
}

// Reproduce an edit from the seed and byte offset. Never run edited programs:
// valid syntax says nothing about their behavior.
#[path = "support/frontend.rs"]
mod frontend;

#[test]
fn partial_edits_agree_across_parser_editor_and_formatter() {
    use frontend::check;

    for seed in [
        include_str!("../examples/readings.vro"),
        include_str!("../examples/views.vro"),
        "fn main() { let n = 3; print(f\"Zürich 界 {n + 1}\")? }\n",
    ] {
        check(seed);
        for (at, _) in seed.char_indices() {
            check(&seed[..at]);
            let mut deleted = seed.to_owned();
            deleted.remove(at);
            check(&deleted);
        }
    }
}

#[test]
fn unicode_scalar_columns_and_diagnostic_jsonl_schema() {
    let mut sources = SourceMap::default();
    let path = repo().canonicalize().unwrap().join("fictional.vro");
    let file = sources
        .add(path.clone(), Some("city".into()), "Zürich\n\t界x\n".into())
        .unwrap();
    let span = Span {
        file,
        start: 3,
        end: 5,
    };
    let related = Span {
        file,
        start: 12,
        end: 13,
    };
    let mut diagnostic = Diagnostic::invalid("T101", "message\nwith newline").at(span);
    diagnostic.related.push((related, "label".into()));
    diagnostic.hint = Some("repair".into());
    let line = diagnostic.render_json_line(&sources);
    assert_eq!(line.lines().count(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(&line).unwrap(),
        json!({
            "schema_version": 1, "class": "invalid_source", "code": "T101", "message": "message\nwith newline",
            "primary": { "file": path, "line": 1, "col": 3, "byte_start": 3, "byte_end": 5, "package": "city" },
            "related": [{ "file": path, "line": 2, "col": 3, "byte_start": 12, "byte_end": 13, "package": "city", "label": "label" }],
            "hint": "repair",
        })
    );
    assert_eq!(sources.get(file).byte_offset(1, 3), Some(3));
    assert_eq!(sources.get(file).byte_offset(2, 3), Some(12));
    let rendered = diagnostic.render_human(&sources);
    assert!(rendered.contains("1 | Zürich\n    |   ^^"));
    assert!(rendered.contains("2 |     界x\n    |       ^ label"));
    let no_span =
        Diagnostic::new("T102", DiagClass::Unsupported, "message").render_json_line(&sources);
    assert_eq!(
        serde_json::from_str::<Value>(&no_span).unwrap(),
        json!({
            "schema_version": 1, "class": "unsupported", "code": "T102", "message": "message", "related": [],
        })
    );
}

fn specimen_files(root: &Path, files: &mut Vec<PathBuf>) {
    for path in fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
    {
        if path.is_dir() {
            specimen_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "vro") {
            files.push(path);
        }
    }
}

#[test]
fn specimen_workloads_parse() {
    let root = repo().join("tests/specimens");
    let mut files = Vec::new();
    specimen_files(&root, &mut files);
    files.sort();
    let mut workloads = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for path in &files {
        workloads.insert(
            path.strip_prefix(&root)
                .unwrap()
                .components()
                .next()
                .unwrap(),
        );
        let mut sources = SourceMap::default();
        let file = sources
            .add(path.clone(), None, fs::read_to_string(path).unwrap())
            .unwrap();
        let source = sources.get(file);
        if let Err(error) = syntax::parse(&source.text, file) {
            failures.push(error.render_human(&sources));
        }
    }
    assert!(files.len() >= 14);
    assert!(workloads.len() >= 7);
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));

    let fixed = root.join("fixed-page");
    let text = fs::read_to_string(fixed.join("main.vro")).unwrap();
    let readme = fs::read_to_string(fixed.join("README.md")).unwrap();
    let (_, witness) = readme.split_once("```vero\n").unwrap();
    let (witness, _) = witness.split_once("```").unwrap();
    let text = format!("{text}\n{witness}");
    let ast = diagnostic(syntax::parse(&text, FileId(0)), &text);
    assert_eq!(ast.declarations.last().unwrap().name(), Some("escape"));
}

#[test]
fn real_manifest_graphs_and_standalone_hir() {
    for (relative, names, module_count) in [
        (
            "kv-server/server",
            &["checksum", "server", "storage"][..],
            4,
        ),
        ("gpu-transpose", &["gpu-transpose"][..], 2),
        ("log-aggregator", &["log-aggregator"][..], 2),
        ("streaming-processor", &["streaming-processor"][..], 2),
    ] {
        let directory = repo().join("tests/specimens").join(relative);
        let graph = pkg::load(
            repo(),
            None,
            Some(&directory.join("vero.toml")),
            target(),
            Mode::Test,
        )
        .unwrap();
        let mut actual_names: Vec<_> = graph
            .packages
            .values()
            .map(|p| p.name.as_deref().unwrap())
            .collect();
        actual_names.sort_unstable();
        assert_eq!(actual_names, names);
        assert_eq!(
            graph
                .packages
                .values()
                .map(|p| p.modules.len())
                .sum::<usize>(),
            module_count
        );
        let mut sources = SourceMap::default();
        let program = hir::build(&graph, &mut sources)
            .unwrap_or_else(|e| panic!("{}", e.render_human(&sources)));
        // The prelude also loads the source module that owns Map methods.
        let package_modules = program
            .modules
            .values()
            .filter(|module| graph.packages.contains_key(&module.package))
            .count();
        assert_eq!(package_modules, module_count);
        if relative == "kv-server/server" {
            let server = graph.root_package();
            assert_eq!(server.dependencies.len(), 2);
            assert_eq!(server.modules.len(), 2);
            assert_eq!(program.modules[&server.root].files.len(), 1);
            assert_eq!(program.modules[&server.root].tests.len(), 3);
            let storage = &graph.packages[&server.dependencies["storage"]];
            assert_eq!(program.modules[&storage.root].files.len(), 2);
            assert!(program.modules[&storage.root].tests.is_empty());
            assert_eq!(
                graph.packages[&server.dependencies["checksum"]].links,
                ["z"]
            );
        } else if relative == "gpu-transpose" {
            let id = program.modules[&graph.root_package().root].declarations["cells"];
            assert_eq!(program.integer_constants[&id], 15);
        }
    }
    let fixed = repo().join("tests/specimens/fixed-page/main.vro");
    let graph = pkg::load(repo(), Some(&fixed), None, target(), Mode::Compile).unwrap();
    let real = fixed.canonicalize().unwrap();
    let package = graph.root_package();
    assert_eq!(graph.root, real);
    assert_eq!(graph.selected, std::slice::from_ref(&real));
    assert_eq!(package.module_identity(&real), logical_path(&real));
    let mut sources = SourceMap::default();
    let program =
        hir::build(&graph, &mut sources).unwrap_or_else(|e| panic!("{}", e.render_human(&sources)));
    let module = &program.modules[&real];
    assert!(program.has_main(&real));
    assert_eq!(
        program.integer_constants[&module.declarations["header_size"]],
        3
    );
    assert_eq!(
        program.integer_constants[&module.declarations["page_size"]],
        8
    );
}

#[test]
fn standalone_check_uses_the_selected_platform() {
    use vero::checked::{Constant, Type, check_package};

    let dir = fixture();
    let path = dir.path().join("probe.vro");
    write(
        dir.path(),
        "probe.vro",
        r#"import std.ffi.{CChar, CInt, CUInt, CLong, CULong, CSize}
const Bare = comptime if target.os == .None { true } else { false }
const Arm = comptime if target.arch == .Aarch64 { true } else { false }
pub extern "C" fn probe(c: CChar, i: CInt, j: CUInt, n: CLong, u: CULong, size: CSize) -> CChar { return c }
"#,
    );
    for (platform, bare, arm, char_ty) in [
        (Target::AARCH64_NONE, true, true, Type::U8),
        (target(), false, false, Type::I8),
    ] {
        let graph = pkg::load(dir.path(), Some(&path), None, platform, Mode::Compile).unwrap();
        let mut sources = SourceMap::default();
        let hir = hir::build(&graph, &mut sources).unwrap();
        let program =
            check_package(&hir, &graph).unwrap_or_else(|e| panic!("{}", e.render_human(&sources)));
        for (name, expected) in [("Bare", bare), ("Arm", arm)] {
            let item = program
                .consts
                .iter()
                .find(|item| item.name == name)
                .unwrap();
            assert_eq!(item.value, Constant::Bool(expected), "{name}");
        }
        let probe = program
            .functions
            .iter()
            .find(|f| f.name == "probe")
            .unwrap();
        assert_eq!(
            probe.params.iter().map(|p| &p.ty).collect::<Vec<_>>(),
            [
                &char_ty,
                &Type::I32,
                &Type::U32,
                &Type::I64,
                &Type::U64,
                &Type::UInt
            ]
        );
    }
}

#[test]
fn target_selectors_tests_and_nested_packages() {
    let dir = fixture();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        r#"
[package]
name = "fixture"
entry = "src"
[build]
files = ["src/io.generated.vro", "src/./io.generated.vro", "src/nested/ignored.gen.vro"]
[build.os.linux]
files = ["src/io.linux.vro"]
[build.os.macos]
files = ["src/io.macos.vro"]
[build.arch.x86_64]
files = ["src/io.x64.vro"]
[build.target.linux.x86_64]
files = ["src/io.target.vro", "src/io_test.target.vro"]
[build.os.none]
files = ["src/io.none.vro"]
[build.arch.aarch64]
files = ["src/io.arm.vro"]
[build.target.none.aarch64]
files = ["src/io.elf.vro"]
"#,
    );
    for path in [
        "main.vro",
        "a_test.vro",
        "io.generated.vro",
        "io.linux.vro",
        "io.macos.vro",
        "io.x64.vro",
        "io.target.vro",
        "io_test.target.vro",
        "io.none.vro",
        "io.arm.vro",
        "io.elf.vro",
        "io.unlisted.vro",
        "nested/ignored.gen.vro",
    ] {
        write(root, &format!("src/{path}"), "");
    }
    write(
        root,
        "src/nested/vero.toml",
        "[package]\nname = 'nested'\nroot = '.'\n",
    );
    write(root, "src/nested/ordinary.vro", "");
    let compile = pkg::load(root, None, None, target(), Mode::Compile).unwrap();
    let package = compile.root_package();
    let files = |graph: &pkg::PackageGraph| {
        graph
            .root_package()
            .modules
            .values()
            .flatten()
            .map(|p| p.file_name().unwrap().to_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        files(&compile),
        [
            "io.generated.vro",
            "io.linux.vro",
            "io.target.vro",
            "io.x64.vro",
            "main.vro"
        ]
    );
    let host = vero::db::CompilerHost::default();
    let db = host.database(vero::db::SelectionMode::Compile);
    let bare = db
        .load_disk_for_target(
            root,
            Some(Path::new("src/io.elf.vro")),
            None,
            false,
            &mut SourceMap::default(),
            Target::AARCH64_NONE,
        )
        .unwrap();
    assert_eq!(
        files(bare.graph()),
        [
            "io.arm.vro",
            "io.elf.vro",
            "io.generated.vro",
            "io.none.vro",
            "main.vro"
        ]
    );
    let test = pkg::load(root, None, None, target(), Mode::Test).unwrap();
    assert!(files(&test).contains(&"io_test.target.vro".into()));
    let format = pkg::load(root, None, None, target(), Mode::Format).unwrap();
    assert!(files(&format).contains(&"io.macos.vro".into()));
    for path in ["src/a_test.vro", "src/io.unlisted.vro", "src/io.macos.vro"] {
        let error =
            pkg::load(root, Some(Path::new(path)), None, target(), Mode::Compile).unwrap_err();
        assert_eq!(error.class, DiagClass::InvalidSource);
        assert!(
            error.message.contains("excluded") || error.message.contains("not selected"),
            "{error:?}"
        );
    }
    assert_eq!(
        package.output_path(&package.root, target(), true),
        package.id.parent().unwrap().join("build/bin/fixture")
    );
    assert_eq!(
        package
            .output_path(&package.root, target(), false)
            .file_name()
            .unwrap(),
        "fixture-c9ef461dd261a0bf.a"
    );
}

#[test]
fn module_visibility_file_scopes_and_facade() {
    let dir = fixture();
    let root = dir.path();
    write(
        root,
        "app/vero.toml",
        "[package]\nname = 'app'\n[dependencies]\ndep = { path = '../dep' }\nother = { path = '../dep/.' }",
    );
    write(root, "dep/vero.toml", "[package]\nname = 'dep'");
    write(
        root,
        "dep/src/lib.vro",
        "pub import .implementation.Value\n",
    );
    write(
        root,
        "dep/src/implementation/lib.vro",
        "pub const Value = 40\nconst Private = 0\n",
    );
    write(root, "app/src/local/lib.vro", "pub const Value = 2\n");
    write(
        root,
        "app/src/a.vro",
        "import dep.Value as Hidden\npub import .local.Value as Shared\nconst A = Hidden + Shared\n",
    );
    write(
        root,
        "app/src/b.vro",
        "const B = Shared + 1\nimport other.Value as Also\nconst C = Also\n",
    );
    let cwd = root.join("app");
    let graph = pkg::load(&cwd, None, None, target(), Mode::Compile).unwrap();
    assert_eq!(graph.packages.len(), 2);
    let mut sources = SourceMap::default();
    let program = hir::build(&graph, &mut sources).unwrap();
    let module = &program.modules[&graph.root_package().root];
    let [a, b] = module.files[..] else {
        panic!("expected two files");
    };
    let site = program.declaration(module.declarations["A"]).span;
    assert!(program.lookup(a, "Hidden", site).unwrap().is_some());
    assert!(program.lookup(b, "Hidden", site).unwrap().is_none());
    assert!(program.lookup(b, "Shared", site).unwrap().is_some());
    assert_eq!(program.integer_constants[&module.declarations["A"]], 42);
    assert_eq!(program.integer_constants[&module.declarations["B"]], 3);
    assert_eq!(program.integer_constants[&module.declarations["C"]], 40);
    write(root, "app/src/a.vro", "import dep.implementation.Value\n");
    let error = hir::build(&graph, &mut SourceMap::default()).unwrap_err();
    assert_eq!(error.class, DiagClass::InvalidSource);
    assert!(error.message.contains("no public member"), "{error:?}");
    write(
        root,
        "app/src/a.vro",
        "import \"../../dep/src/implementation\"\n",
    );
    let error = hir::build(&graph, &mut SourceMap::default()).unwrap_err();
    assert!(error.message.contains("root facade"), "{error:?}");
}

#[test]
fn duplicates_report_the_original_span() {
    let dir = fixture();
    let root = dir.path();
    write(root, "vero.toml", "[package]\nname = 'duplicates'");
    write(root, "src/a.vro", "const x = 1\nconst x = 2\n");
    let graph = pkg::load(root, None, None, target(), Mode::Compile).unwrap();
    let error = hir::build(&graph, &mut SourceMap::default()).unwrap_err();
    assert!(error.message.contains("duplicate declaration"));
    assert_eq!(error.related[0].0.start, 0);
    write(root, "src/a.vro", "test \"same\" {}\n");
    write(root, "src/b_test.vro", "test \"s\\x61me\" {}\n");
    let graph = pkg::load(root, None, None, target(), Mode::Test).unwrap();
    let error = hir::build(&graph, &mut SourceMap::default()).unwrap_err();
    assert!(error.message.contains("duplicate test"));
    assert_ne!(error.primary.unwrap().file, error.related[0].0.file);
}

#[test]
fn invalid_manifest_paths_and_keys() {
    let dir = fixture();
    let root = dir.path();
    write(root, "src/main.vro", "");
    write(root, "out.vro", "");
    for (manifest, expected) in [
        ("[package]\nname = 'Upper'", "invalid package.name"),
        ("[package]\nname = 'test'\nentry = '.'", "package.entry"),
        (
            "[package]\nname = 'test'\n[dependencies]\nstd = { path = '.' }",
            "invalid dependency alias",
        ),
        (
            "[package]\nname = 'test'\n[build.os.wrong]\nfiles = []",
            "unknown manifest key",
        ),
        (
            "[package]\nname = 'test'\n[build.target.macos.x86_64]\nfiles = ['out.vro']",
            "inside package.root",
        ),
        (
            "[package]\nname = 'test'\n[build.arch.aarch64]\nunknown = []",
            "unknown manifest key",
        ),
    ] {
        write(root, "vero.toml", manifest);
        let error = pkg::load(root, None, None, target(), Mode::Compile).unwrap_err();
        assert!(error.message.contains(expected), "{error:?}");
    }
    write(
        root,
        "vero.toml",
        "[package]\nname = 'outer'\nroot = '.'\n[dependencies]\ninner = { path = 'inner' }",
    );
    write(
        root,
        "inner/vero.toml",
        "[package]\nname = 'inner'\nroot = '.'",
    );
    let error = pkg::load(root, None, None, target(), Mode::Compile).unwrap_err();
    assert!(
        error.message.contains("overlapping source roots"),
        "{error:?}"
    );
}

#[test]
fn lexer_interpolation_literals_and_rejections() {
    use lexer::{Fragment, Kind, Literal};
    let source = r#"0xFe_EFu32 0b10_01 0o17 1_000 1.25e-5f32 1e+4 ""
b'\xFF' b"\x00\t\'\"\\" "Z\u{fc}rich" f"\u{7B}{{{Record { x: "}" }}}}" ?? ? .. ..= -> => ! @ # comment"#;
    let tokens = lexer::lex(source, FileId(0)).unwrap();
    assert!(
        matches!(&tokens[0].kind, Kind::Literal(Literal::Integer { digits, radix: 16, suffix: Some(suffix) }) if digits == "FeEF" && suffix == "u32")
    );
    assert!(
        matches!(&tokens[4].kind, Kind::Literal(Literal::Float { digits, .. }) if digits == "1.25e-5")
    );
    assert!(
        tokens
            .iter()
            .any(|t| t.kind == Kind::Literal(Literal::Text("Zürich".into())))
    );
    let parts = tokens
        .iter()
        .find_map(|token| match &token.kind {
            Kind::Interpolated(parts) => Some(parts),
            _ => None,
        })
        .unwrap();
    assert!(
        matches!(parts.as_slice(), [Fragment::Text(left), Fragment::Expression(_), Fragment::Text(right)] if left == "{{" && right == "}")
    );
    for bad in [
        r#""\xff""#,
        r#"b'æ'"#,
        r#"b'AB'"#,
        r#""\q""#,
        r#""\u{D800}""#,
        r#"f"}""#,
        r#"f"{x"#,
        "1__0",
        "0b012",
        "1e-",
        "42f32",
        "1.0u32",
    ] {
        assert!(lexer::lex(bad, FileId(0)).is_err(), "{bad}");
    }
}

#[test]
fn precedence_newlines_and_type_operators() {
    use ast::{DeclKind, ExprKind, StmtKind, TypeKind};
    let text = "fn check(a: int) -> int? ! Error {\n    let x = left ?? fail .Missing\n    let y = not a < b and ready\n    let z = (a\n + b) *\n 3\n    return z\n}\nfn discard() { 1;\n}\n";
    let file = diagnostic(syntax::parse(text, FileId(0)), text);
    let DeclKind::Function(f) = &file.declarations[0].kind else {
        panic!()
    };
    assert!(
        matches!(&f.result.as_ref().unwrap().kind, TypeKind::Fallible(ok, _) if matches!(ok.kind, TypeKind::Option(_)))
    );
    let body = f.body.as_ref().unwrap();
    assert!(
        matches!(&body.statements[0].kind, StmtKind::Binding { value, .. }
        if matches!(&value.kind, ExprKind::Binary("??", _, rhs) if matches!(rhs.kind, ExprKind::Transfer { kind: "fail", .. })))
    );
    assert!(
        matches!(&body.statements[1].kind, StmtKind::Binding { value, .. }
        if matches!(&value.kind, ExprKind::Binary("and", lhs, _) if matches!(&lhs.kind, ExprKind::Binary("<", unary, _) if matches!(unary.kind, ExprKind::Unary("not", _)))))
    );
    assert!(body.tail.is_some());
    let DeclKind::Function(f) = &file.declarations[1].kind else {
        panic!()
    };
    assert!(f.body.as_ref().unwrap().tail.is_none());
    for bad in [
        "fn f(x: T??) {}",
        "fn f(x: int ! Error) {}",
        "type Saved = int ! Error",
        "fn f() -> int ! Error ! Setup {}",
        "fn f() { 1 < 2 < 3 }",
        "fn f() { 0..= }",
        "fn f() { 0..1..2 }",
        "@repr(C) fn f() {}",
    ] {
        assert!(syntax::parse(bad, FileId(0)).is_err(), "{bad}");
    }
}

#[test]
fn missing_operand_preserves_the_next_statement() {
    for next in [
        "\n    let b = true",
        "\n\n    var b = true",
        "; let b = true",
        "",
    ] {
        let source = format!("fn main() {{\n    let a = 1 +{next}\n}}");
        let insertion = source.find('+').unwrap() as u32 + 1;
        let (_, errors) = ast::File::parse_recovering(&source, FileId(0)).unwrap();
        assert_eq!(errors.len(), 1, "{source}: {errors:?}");
        let error = &errors[0];
        assert_eq!(error.code, "V0301");
        assert_eq!(error.message, "expected expression");
        let span = error.primary.unwrap();
        assert_eq!((span.start, span.end), (insertion, insertion));
        frontend::check(&source);
        syntax::parse(&source.replace('+', "+\n        2"), FileId(0)).unwrap();
    }

    // The diagnostic is a point, but the damaged operand includes the newline.
    let (file, _) = ast::File::parse_recovering("fn f() { return 1 +\n}", FileId(0)).unwrap();
    assert!(file.recovery.transfers[0].incomplete);

    // A second incomplete binding must still receive its own diagnostic.
    let source = "fn main() {\n    let a = 1 +\n    let b = true and\n    let c = false\n}";
    let (_, errors) = ast::File::parse_recovering(source, FileId(0)).unwrap();
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert_eq!(
        errors[1].primary.unwrap().start,
        source.find("and").unwrap() as u32 + 3
    );
}

#[test]
fn removed_forms_and_callable_boundaries() {
    let dir = fixture();
    let check = |source: &str| {
        write(dir.path(), "main.vro", source);
        std::process::Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(dir.path())
            .args(["check", "main.vro"])
            .output()
            .unwrap()
    };
    for (source, message) in [
        ("fn main() { while true {} }", "V0301"),
        ("fn main() { loop {} }", "loop requires"),
        ("fn main() { for x? in mut cursor {} }", "V0301"),
        ("enum E { @from A(int) }\nfn main() {}", "V0301"),
        ("fn main() { let x = 1; take (x) }", "after capture list"),
        ("fn main() { let x = 1; take\n(x) }", "after capture list"),
        (
            "fn main() { a catch e => fail b catch _ => c }",
            "group nested recovery",
        ),
        (
            "fn main() { let jobs = 1; scope jobs {} }",
            "hide an existing",
        ),
        (
            "fn main() { let f = |n: int| { let n = 0; return n } }",
            "hide an existing",
        ),
        (
            "fn main() { a catch _ => b catch _ => c }",
            "group nested recovery",
        ),
        ("fn main() { let x = 1; let x = 2 }", "hide an existing"),
        (
            "fn f(x: int) { if true { let x = 1 } }\nfn main() {}",
            "hide an existing",
        ),
        (
            "fn f(x: int) { for x in [1] {} }\nfn main() {}",
            "hide an existing",
        ),
        (
            "fn f(x: int) { match Some(1) { Some(x) => (), None => () } }\nfn main() {}",
            "hide an existing",
        ),
        ("fn f() -> int { 1 }\nfn main() {}", "explicit `return`"),
        ("fn f() -> int {}\nfn main() {}", "explicit `return`"),
        ("fn main() { let f = |n: int| { n } }", "explicit `return`"),
        (
            "enum E { A(int) }\nfn g() -> ! int { fail 1 }\nfn f() -> ! E { g()? }\nfn main() {}",
            "cannot propagate int as E",
        ),
    ] {
        let out = check(source);
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(message),
            "{source}: {out:?}"
        );
    }
    let out = check(
        r#"fn choose(x: int) -> int {
    let f = |x: int| x + 1
    let g = |x: int| { return x }
    let h = || { let x = 1; return x }
    { let result = f(x) }
    { let result = g(x) }
    return match Some(x) { Some(n) => if n > 0 { n } else { 0 }, None => 0 }
}
fn main() { let loop = 1; let while = choose(loop) }
"#,
    );
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn range_binds_between_arithmetic_and_comparison() {
    use ast::{DeclKind, ExprKind};
    let source = "fn f() { 1 + 2..3 * 4 == ..5 and ok }";
    let file = diagnostic(syntax::parse(source, FileId(0)), source);
    let DeclKind::Function(f) = &file.declarations[0].kind else {
        panic!()
    };
    let ExprKind::Binary("and", cmp, _) = &f.body.as_ref().unwrap().tail.as_ref().unwrap().kind
    else {
        panic!()
    };
    let ExprKind::Binary("==", left, right) = &cmp.kind else {
        panic!()
    };
    assert!(
        matches!(&left.kind, ExprKind::Range { start: Some(a), end: Some(b), .. } if matches!(a.kind, ExprKind::Binary("+", ..)) && matches!(b.kind, ExprKind::Binary("*", ..)))
    );
    assert!(matches!(right.kind, ExprKind::Range { start: None, .. }));
    for handler in ["(b catch _ => c)", "{ b catch _ => c }"] {
        syntax::parse(&format!("fn f() {{ a catch _ => {handler} }}"), FileId(0)).unwrap();
    }
}

#[test]
fn cli_reports_formatter_and_target_errors() {
    let folder = fixture();
    let root = folder.path();
    write(root, "vero.toml", "[package]\nname = 'test'\nentry = 'src'");
    write(root, "src/main.vro", "fn main() {}\n");
    write(root, "src/other/lib.vro", "pub fn helper() {}\n");
    write(root, "src/smoke_test.vro", "test \"example\"{}\n");
    fn invoke(root: &Path, command: &str, args: &[&str]) -> Value {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .arg(command)
            .args(["--message-format", "json"])
            .args(args)
            .output()
            .unwrap();
        assert!(!output.status.success(), "{command} {args:?}");
        assert!(output.stdout.is_empty(), "{command} {args:?}");
        serde_json::from_slice(&output.stderr).unwrap_or_else(|_| {
            panic!(
                "{command} {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            )
        })
    }
    assert_eq!(
        invoke(root, "fmt", &["--check", "src/smoke_test.vro", "src/other"])["code"],
        "V0605"
    );
    assert_eq!(
        invoke(root, "check", &["src/smoke_test.vro"])["class"],
        "invalid_source"
    );
    assert_eq!(
        invoke(root, "run", &["src/other"])["class"],
        "invalid_source"
    );
    write(
        root,
        "src/main.vro",
        "fn main() { let city = \"Zürich\"; @ }\n",
    );
    let error = invoke(root, "check", &[]);
    assert_eq!(error["class"], "invalid_source");
    assert_eq!(error["primary"]["package"], "test");
    assert_eq!(error["primary"]["col"], 34);
    assert_eq!(error["primary"]["byte_start"], 34);
}

#[test]
fn declaration_and_control_ast_preserve_early_stage_syntax() {
    use ast::{DeclKind, ExprKind, FunctionFlavor, Intent, PatternKind, StmtKind, TypeKind};
    let text = r#"
pub import .records.{Page as Document, Error}
import "../utilities" as utility

@repr(C)
@derive(Copy, Debug)
pub struct Location { x: int, y: int }
@must_use
view struct Page { payload: view [u8] }
enum Error { BadTag, TooShort(int), Invalid { position: int } }

trait Visit[T, E = never] {
    fn visit(read self, call: mut (T) -> void) -> void ! E
}
impl Visit[int] for Location {
    fn visit(self, call) { call(self.x) }
    accessor at(mut self) -> mut int { yield (mut self.x) }
}

fn choose[const N: int = 8](
    read left: view [u8], take right: Array[u8, N], run: own once (int) -> bool,
) -> Result[view [u8], Error]? from left,
    right
{
    let a = [0; N]
    let b = [0, 1, 2]
    let n = a[0] + b[0]
    let x = map.[dyn Visit[int]](n) catch _ => { 0 }
    let y = f"{{x}} {Location { x, y: 1 }}"
    'outer: for {
        let Some(value) = opt()
        else { break 'outer }
        if let .Invalid { position } = value {
            return None
        } else if n > 0 {
            continue 'outer
        }
        for let Some(item) = next() { defer close(item) }
        for mut value in b { value += 1 }?
        for value in mut cursor { consume(value) }
        match x {
            -10..=0 => continue 'outer,
            _ if run(n) => break 'outer,
            _ => {},
        }
    }
    let handler = own |x: int| -> int ! Error { return x }
    unsafe { indirect(handler) }
    scope s(deadline: get_deadline()) { s.spawn(|| {}) }
    return None
}

test "fallible" -> void ! Error { check()? }
"#;
    let file = diagnostic(syntax::parse(text, FileId(0)), text);
    let DeclKind::Impl { members, .. } = &file.declarations[6].kind else {
        panic!()
    };
    let DeclKind::Function(accessor) = &members[1].kind else {
        panic!()
    };
    assert_eq!(accessor.flavor, FunctionFlavor::Accessor { always: false });
    assert_eq!(accessor.result_intent, Some(Intent::Mut));
    assert!(matches!(
        accessor.body.as_ref().unwrap().statements[0].kind,
        StmtKind::Yield(_)
    ));

    let DeclKind::Function(choose) = &file.declarations[7].kind else {
        panic!()
    };
    assert_eq!(
        choose
            .from
            .as_ref()
            .unwrap()
            .terms
            .iter()
            .map(|term| (term.name.as_str(), term.kind.inherited()))
            .collect::<Vec<_>>(),
        [("left", false), ("right", false)]
    );
    assert!(
        matches!(&choose.result.as_ref().unwrap().kind, TypeKind::Option(inner)
        if matches!(&inner.kind, TypeKind::Path(path) if path[0].name == "Result"))
    );
    let block = choose.body.as_ref().unwrap();
    assert!(
        matches!(&block.statements[3].kind, StmtKind::Binding { value, .. }
        if matches!(&value.kind, ExprKind::Catch { value, .. }
            if matches!(&value.kind, ExprKind::Call(callee, _) if matches!(callee.kind, ExprKind::Specialize(..)))))
    );
    let StmtKind::Expression(outer) = &block.statements[5].kind else {
        panic!()
    };
    let ExprKind::For { label, body, .. } = &outer.kind else {
        panic!()
    };
    assert_eq!(label.as_deref(), Some("outer"));
    assert!(
        matches!(&body.tail.as_ref().unwrap().kind, ExprKind::Match { arms, .. }
        if matches!(arms[0].pattern.kind, PatternKind::Range { inclusive: true, .. }))
    );
}

#[test]
fn standalone_artifact_stem_uses_utf8_byte_limit() {
    let temp = fixture();
    let stem = format!("{}€tail", "é".repeat(31));
    let file = format!("{stem}.vro");
    write(temp.path(), &file, "const width = 4\n");
    let graph = pkg::load(
        temp.path(),
        Some(Path::new(&file)),
        None,
        target(),
        Mode::Compile,
    )
    .unwrap();
    let package = graph.root_package();
    let module = &graph.selected[0];
    let target = Target {
        os: "windows",
        arch: "x86_64",
        triple: "x86_64-pc-windows-msvc",
    };
    let output = package.output_path(module, target, false);
    let hashed = output.file_stem().unwrap().to_str().unwrap();
    let (prefix, hash) = hashed.rsplit_once('-').unwrap();
    assert_eq!(prefix, "é".repeat(31));
    assert_eq!(hash.len(), 16);
    assert_eq!(output.extension().unwrap(), "lib");
    let id: Vec<String> = serde_json::from_str(&package.test_id(module, "Zürich")).unwrap();
    assert_eq!(
        id,
        [
            logical_path(&package.id),
            logical_path(module),
            "Zürich".into()
        ]
    );
}

#[cfg(unix)]
#[test]
fn manifest_paths_use_real_identity_and_reject_symlink_escapes() {
    use std::os::unix::fs::symlink;
    let temp = fixture();
    let root = temp.path();
    write(root, "src/io.generated.vro", "");
    write(root, "src/main.vro", "");
    write(root, "outside.vro", "");
    write(root, "src/nested/vero.toml", "[package]\nname = 'nested'");
    write(root, "src/nested/src/lib.vro", "");
    symlink("nested/src/lib.vro", root.join("src/foreign.vro")).unwrap();
    symlink("main.vro", root.join("src/alias.vro")).unwrap();
    symlink(".", root.join("src/loop")).unwrap();
    symlink("io.generated.vro", root.join("src/alias.generated.vro")).unwrap();
    symlink("../outside.vro", root.join("src/escape.generated.vro")).unwrap();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'symlink'\n[build]\nfiles = ['src/io.generated.vro', 'src/alias.generated.vro']",
    );
    let graph = pkg::load(root, None, None, target(), Mode::Compile).unwrap();
    let package = graph.root_package();
    assert_eq!(package.modules.len(), 1);
    assert_eq!(package.modules[&package.root].len(), 2);
    write(
        root,
        "vero.toml",
        "[package]\nname = 'symlink'\n[build.os.wasi]\nfiles = ['src/escape.generated.vro']",
    );
    let error = pkg::load(root, None, None, target(), Mode::Compile).unwrap_err();
    assert_eq!(error.class, DiagClass::InvalidSource);
    assert!(error.message.contains("inside package.root"));
}

#[test]
fn wildcard_exports_relative_paths_and_cycles() {
    let temp = fixture();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname = 'visibility'");
    write(
        root,
        "src/app/sub/main.vro",
        "import ...facade.*\nconst answer = Base + 1\n",
    );
    write(root, "src/facade/lib.vro", "pub import .implementation.*\n");
    write(
        root,
        "src/facade/implementation/lib.vro",
        "pub const Base = 41\n",
    );
    let graph = pkg::load(
        root,
        Some(Path::new("src/app/sub")),
        None,
        target(),
        Mode::Compile,
    )
    .unwrap();
    let program = hir::build(&graph, &mut SourceMap::default()).unwrap();
    let answer = program.modules[&graph.selected[0]].declarations["answer"];
    assert_eq!(program.integer_constants[&answer], 42);

    write(
        root,
        "src/app/sub/main.vro",
        "import first as second\nimport second as first\n",
    );
    let failure = hir::build(&graph, &mut SourceMap::default()).unwrap_err();
    assert_eq!(failure.class, DiagClass::InvalidSource);
    assert!(failure.message.contains("alias cycle"));
}

#[test]
fn contextual_from_works_as_identifier_and_dependency() {
    let source = r#"
struct Edge {
    from: int,
    to: int,
}

fn slice_from(bytes: [u8], from: int, to: int) -> view [u8] from bytes {
    bytes[from..to]
}

fn echo(from: Str) -> Str from from {
    from
}

fn main() {
    let from = Edge { from: 1, to: 2 }
    assert(from.from == 1 and from.to == 2)
}
"#;
    let parsed = vero::syntax::parse(source, FileId(0)).unwrap();
    assert_eq!(parsed.declarations.len(), 4);
}
