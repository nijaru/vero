use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};
use vero::diag::FileId;
use vero::syntax::{format, parse};
use vero::util::TempDir;

fn fixture() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, path: &str, source: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, source).unwrap();
}

fn invoke(root: &Path, command: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .arg(command)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) {
    assert!(
        output.status.success(),
        "{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// AST types carry offsets, but do not implement structural equality. Compare
// the full debug tree minus its span fields (not just the list of tokens).
fn tree(source: &str) -> Vec<String> {
    let ast = parse(source, FileId(0)).unwrap_or_else(|e| panic!("{e:?}\n{source}"));
    let pretty = format!("{ast:#?}");
    let mut lines = pretty.lines();
    let mut result = Vec::new();
    while let Some(line) = lines.next() {
        result.push(line.into());
        if matches!(line.trim(), "span: Span {" | "Span {") {
            // Keep the field/option shape, but ignore offsets, including
            // spans nested in optional source annotations.
            let end = format!("{}}},", &line[..line.len() - line.trim_start().len()]);
            assert!(lines.by_ref().any(|line| line == end));
            result.push(end);
        }
    }
    result
}

fn roundtrip(source: &str) -> String {
    let formatted = format(source, FileId(0)).unwrap();
    assert_eq!(tree(source), tree(&formatted), "{formatted}");
    assert_eq!(format(&formatted, FileId(0)).unwrap(), formatted);
    formatted
}

#[test]
fn range_types_are_distinct_from_arrays_and_type_arguments() {
    let formatted = roundtrip(
        "view struct Frame[B]{bytes:B}\nview enum Field{Data(view[u8]?)}\nfn f(xs:[int],mut dst:[u8],a:Frame[view mut[u8]],b:Result[view[u8],Error],c:List[view[u8]],d:view mut[u8]?,write:(mut[u8],u8)->int,read:(view[u8])->view[u8]){let row=[1,2];write(mut dst,row[0])}",
    );
    for expected in [
        "Data(view [u8]?)",
        "xs: [int]",
        "mut dst: [u8]",
        "Frame[view mut [u8]]",
        "Result[view [u8], Error]",
        "List[view [u8]]",
        "d: view mut [u8]?",
        "(mut [u8], u8) -> int",
        "(view [u8]) -> view [u8]",
    ] {
        assert!(formatted.contains(expected), "{formatted}");
    }
}

#[test]
fn ranges_and_grouped_handlers_keep_their_operands() {
    let formatted = roundtrip("fn f(){let x=a+1..b*2==c and d;return x catch _=>(y catch _=>z)}");
    assert!(formatted.contains("a + 1..b * 2 == c and d"), "{formatted}");
    assert!(
        formatted.contains("catch _ => (y catch _ => z)"),
        "{formatted}"
    );
}

#[test]
fn canonical_layout_and_check_mode() {
    assert_eq!(
        roundtrip("fn scan(){for line in mut cursor{print(line)}}"),
        "fn scan() {\n    for line in mut cursor {\n        print(line)\n    }\n}\n"
    );
    const MESSY: &str = "\r\n @ derive ( Copy ) pub struct  Cell{n :int,pub region state{n}};\r\nfn  a ( x :int )->int{let y=( x+  1 ); return y *-2 }\r\n\r\n";
    const CANONICAL: &str = "@derive(Copy)\npub struct Cell {\n    n: int,\n    pub region state { n }\n};\n\nfn a(x: int) -> int {\n    let y = (x + 1);\n    return y * -2\n}\n";
    assert_eq!(roundtrip(MESSY), CANONICAL);
    assert_eq!(roundtrip(" \r\n \t "), "\n");
    assert_eq!(
        roundtrip("fn\r\nf(a: int,\r\nb: int) {\r\n}\r\nfn g(\r\n) {}"),
        "fn f(\n    a: int,\n    b: int\n) {}\n\nfn g() {}\n"
    );
    let temp = fixture();
    let root = temp.path();
    write(root, "one.vro", MESSY);
    write(root, "two.vro", "fn b(){}\n");
    let output = invoke(
        root,
        "fmt",
        &["--check", "one.vro", "two.vro", "--message-format", "json"],
    );
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let paths: Vec<_> = stderr
        .lines()
        .map(|line| {
            let diag: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(diag["code"], "V0605");
            diag["primary"]["file"].as_str().unwrap().to_owned()
        })
        .collect();
    assert_eq!(
        paths,
        ["one.vro", "two.vro"].map(|p| root
            .canonicalize()
            .unwrap()
            .join(p)
            .to_str()
            .unwrap()
            .to_owned())
    );
    assert_eq!(fs::read_to_string(root.join("one.vro")).unwrap(), MESSY);
    assert_eq!(
        fs::read_to_string(root.join("two.vro")).unwrap(),
        "fn b(){}\n"
    );
    success(invoke(root, "fmt", &["one.vro", "two.vro"]));
    assert_eq!(fs::read_to_string(root.join("one.vro")).unwrap(), CANONICAL);
    let one = root.join("one.vro");
    let file = fs::File::options().write(true).open(&one).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000))
        .unwrap();
    let mtime = file.metadata().unwrap().modified().unwrap();
    success(invoke(root, "fmt", &["one.vro", "two.vro", "--check"]));
    success(invoke(root, "fmt", &["one.vro", "two.vro"]));
    assert_eq!(fs::metadata(one).unwrap().modified().unwrap(), mtime);
}

#[cfg(unix)]
#[test]
fn formatting_publishes_a_complete_replacement_or_leaves_the_original() {
    use std::os::unix::fs::PermissionsExt;
    let temp = fixture();
    let root = temp.path();
    let original = format!("fn main(){{}}\n# {}\n", "x".repeat(4096));
    write(root, "app.vro", &original);
    let path = root.join("app.vro");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
    fs::hard_link(&path, root.join("original")).unwrap();
    // Force a short write and then EFBIG, rather than killing the formatter.
    let failed = Command::new("/bin/sh")
        .current_dir(root)
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f 1 || exit; exec \"$@\"",
            "fmt",
            env!("CARGO_BIN_EXE_vero"),
            "fmt",
            "app.vro",
        ])
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(String::from_utf8_lossy(&failed.stderr).contains("V0604"));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
    success(invoke(root, "fmt", &["app.vro"]));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format(&original, FileId(0)).unwrap()
    );
    assert_eq!(
        fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert_eq!(fs::read_to_string(root.join("original")).unwrap(), original);
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn explicit_files_share_one_package_graph() {
    let temp = fixture();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'app'\n[dependencies.lib]\npath = 'lib'\n",
    );
    write(root, "lib/src/lib.vro", "fn f() {}\n");
    for i in 0..100 {
        write(root, &format!("src/m{i}/lib.vro"), "fn f() {}\n");
    }
    // Supply a valid manifest exactly once. A second graph load would see
    // the invalid replacement, independent of machine speed or clock skew.
    success(
        Command::new("/bin/sh")
            .current_dir(root)
            .args([
                "-c",
                r#"
        mkfifo lib/vero.toml || exit 1
        (
            rm lib/vero.toml && echo invalid > lib/vero.toml
            printf "[package]\\nname = 'lib'\\n"
        ) > lib/vero.toml &
        writer=$!
        "$1" fmt --check src/*/lib.vro
        status=$?
        kill "$writer" 2>/dev/null || :
        wait "$writer" 2>/dev/null || :
        exit "$status"
    "#,
                "fmt",
                env!("CARGO_BIN_EXE_vero"),
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(
        fs::read_to_string(root.join("lib/vero.toml")).unwrap(),
        "invalid\n"
    );
}

#[test]
fn comments_stay_at_their_tokens_and_literal_text_is_opaque() {
    let source = r##" # file header: Zürich
fn  a()->int{ # block opening
let x= 1; # binding

 # standalone paragraph

return match x{0=>{ 0 # inner tail
}, # zero arm
_=>x, # other arm
}}

# declaration documentation
fn b(){let a=b"#}";let c=b'#';let s=f"{{#}} \u{7B} { x+ 1 } { { # interpolation
2
} } {f"{ 3 * 4 }"}"} # trailing declaration

# EOF"##;
    let expected = r##"# file header: Zürich
fn a() -> int { # block opening
    let x = 1; # binding

    # standalone paragraph

    return match x {
        0 => {
            0 # inner tail
        }, # zero arm
        _ => x, # other arm
    }
}

# declaration documentation
fn b() {
    let a = b"#}";
    let c = b'#';
    let s = f"{{#}} \u{7B} {x + 1} { { # interpolation
        2
    }} {f"{3 * 4}"}"
} # trailing declaration

# EOF
"##;
    assert_eq!(roundtrip(source), expected);
    assert_eq!(
        roundtrip(" \r\n  # only comment\r\n\r\n"),
        "# only comment\n"
    );
}

#[test]
fn generic_parameters_attach_to_function_signatures() {
    let source = "fn make[T: Trait[Pair[int, int]]] () {}\n\nimpl[T] (T, T) { fn pick[const N: int] (self) { make.[T] () } }";
    assert_eq!(
        roundtrip(source),
        "fn make[T: Trait[Pair[int, int]]]() {}\n\nimpl[T] (T, T) {\n    fn pick[const N: int](self) {\n        make.[T]()\n    }\n}\n"
    );
}

#[test]
fn syntax_sensitive_spacing_and_continuations() {
    let source = r#"
import ... .example.{write as out,*}
@repr ( C ) @derive(Copy, Debug) pub struct Rec {x:int,
pub region slot{x}}
enum E{One(int),Two{readback: int},Three}
trait T {fn f(read(slot) self,x:mut (int)->int)->int;type A}
impl T for Rec { fn f(read(slot) self, x) {return x(self.x)};type A=int }
extern "C" fn exit_process(n:int)
portable fn p(from:int)->int {return comptime if true {1} else {0}+from}
pub pure
portable fn square(x:f32)->f32{return x*x}
pub pure fn increases(old:int,next:int)->bool{return next>old}
fn apply(action:(int)->void)via action{action(3)}
kernel [gpu] fn k(x:int)
  requires (x>0)
{ }
impl Rec { accessor slot(mut(x) self)->mut int{yield (mut self.x)} }
test "body"{unsafe {exit_process(0)}}
fn g(from:int)->int {
    let helper=own | x :int |x + from
    let empty=| | 1
    let a=1 .0
    let nested=pair . 0 . 1
    let b=some_value? ?
    let c=scope run(deadline: limit) {helper(a)}
    let Some(d)=c
    else {return 2}
    return if implies(d)
    {3}
    else if implies(4){4} else {5}
}
fn boundaries() {
    return
    (f)
    x..
    -y
    left
    .Case
    foo
    [0]
}
fn multi() { let r = (x + y
 ..-z); let closure = |x: Array[int, const (a | b)] | x; let tuple = (x,); let space = [1; 4] }
"#;
    let output = roundtrip(source);
    for spelling in [
        "extern \"C\" fn",
        "requires (x > 0)",
        "read(slot) self",
        "own |x: int| x",
        "| | 1",
        "yield (mut self.x)",
        "1 .0",
        "pair.0.1",
        "some_value? ?",
        "[1; 4]",
        "else if implies(4) {",
    ] {
        assert!(output.contains(spelling), "missing {spelling:?}\n{output}");
    }
}

#[test]
fn native_execution_distinguishes_discard_and_return() {
    let temp = fixture();
    let root = temp.path();
    let source = "fn ignore(x:int){x;}\nfn identity(x:int)->int{return x}\nfn branch(flag:bool)->int{return if flag{1}else{2}}\nfn select(n:int)->int{return match n {0=>{3}, _=>{4},}}\nfn main(){ignore(5);assert(identity(7)==7);assert(branch(true)==1);assert(branch(false)==2);assert(select(0)==3);assert(select(6)==4);if true{1}else{2};match 0 {0=>3,_=>4,};}\n";
    write(root, "main.vro", source);
    success(invoke(root, "check", &["main.vro"]));
    success(invoke(root, "fmt", &["main.vro"]));
    let formatted = fs::read_to_string(root.join("main.vro")).unwrap();
    assert_eq!(tree(source), tree(&formatted));
    assert!(formatted.contains("fn ignore(x: int) {\n    x;\n}"));
    assert!(formatted.contains("fn identity(x: int) -> int {\n    return x\n}"));
    success(invoke(root, "check", &["main.vro"]));
    success(invoke(root, "run", &["main.vro"]));
}

#[test]
fn paths_select_packages_subtrees_and_excluded_files() {
    let temp = fixture();
    let root = temp.path();
    write(
        root,
        "first/vero.toml",
        "[package]\nname = 'first'\nroot = 'code/src'\n[build]\nfiles = ['code/src/a/global.generated.vro']\n[build.os.none]\nfiles = ['code/src/a/os.none.vro']\n[build.arch.wasm32]\nfiles = ['code/src/b/arch.wasm32.vro']\n[build.target.none.riscv64]\nfiles = ['code/src/b/pair.none-riscv64.vro']\n",
    );
    write(root, "second/vero.toml", "[package]\nname = 'second'\n");
    write(
        root,
        "first/code/src/a/nested/vero.toml",
        "[package]\nname = 'nested'\n",
    );
    const FILES: &[&str] = &[
        "first/code/src/a/a.vro",
        "first/code/src/a/deep/deep.vro",
        "first/code/src/a/global.generated.vro",
        "first/code/src/a/os.none.vro",
        "first/code/src/a/also_test.vro",
        "first/code/src/b/arch.wasm32.vro",
        "first/code/src/b/pair.none-riscv64.vro",
        "first/code/src/a/nested/src/nested.vro",
        "first/code/src/a/excluded.other.vro",
        "second/src/second.vro",
        "loose/alone.vro",
    ];
    for path in FILES {
        write(root, path, "fn a(){}\n");
    }
    let formatted =
        |index: usize| fs::read_to_string(root.join(FILES[index])).unwrap() == "fn a() {}\n";
    success(invoke(&root.join("first"), "fmt", &["code/src/a"]));
    assert!((0..5).all(formatted));
    assert!((5..FILES.len()).all(|i| !formatted(i)));
    success(invoke(root, "fmt", &["--manifest", "first/vero.toml"]));
    assert!((0..7).all(formatted));
    assert!((7..FILES.len()).all(|i| !formatted(i)));
    assert!(
        !invoke(&root.join("first"), "fmt", &["../loose"])
            .status
            .success()
    );
    success(invoke(
        &root.join("first"),
        "fmt",
        &[
            "code/src/a/nested",
            "../second/src",
            "../loose/alone.vro",
            "code/src/a/excluded.other.vro",
        ],
    ));
    assert!((0..FILES.len()).all(formatted));
    success(invoke(root, "fmt", &["first/code", "--check"]));
    success(invoke(root, "fmt", &["first", "--check"]));
}

fn copy_sources(from: &Path, to: &Path, sources: &mut Vec<PathBuf>) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let dest = to.join(entry.file_name());
        let source = entry.path();
        if source.is_dir() {
            copy_sources(&source, &dest, sources);
        } else {
            fs::copy(&source, &dest).unwrap();
            if dest.extension().is_some_and(|ext| ext == "vro") {
                sources.push(dest);
            }
        }
    }
}

fn check_result(root: &Path, target: &[&str]) -> (bool, Vec<(String, String, String)>) {
    let mut args = vec!["--message-format", "json"];
    args.extend(target);
    let output = invoke(root, "check", &args);
    let diagnostics = String::from_utf8(output.stderr)
        .unwrap()
        .lines()
        .map(|line| {
            let diag: serde_json::Value = serde_json::from_str(line).unwrap();
            let field = |key: &str| diag[key].as_str().unwrap().to_owned();
            (field("class"), field("code"), field("message"))
        })
        .collect();
    (output.status.success(), diagnostics)
}

#[test]
fn specimens_roundtrip_in_copies() {
    let temp = fixture();
    let specimens = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/specimens");
    for entry in fs::read_dir(&specimens).unwrap() {
        let entry = entry.unwrap();
        if !entry.file_type().unwrap().is_dir() {
            continue;
        }
        let filename = entry.file_name();
        let name = filename.to_str().unwrap();
        let root = temp.path().join(name);
        let mut files = Vec::new();
        copy_sources(&specimens.join(name), &root, &mut files);
        let routes: &[&[&str]] = match name {
            "kv-server" => &[
                &["--manifest", "server/vero.toml"],
                &["--manifest", "storage/vero.toml"],
                &["--manifest", "checksum/vero.toml"],
            ],
            "fixed-page" | "request-arena" | "physics-table" => &[&["main.vro"]],
            _ => &[&[]],
        };
        let before: Vec<_> = routes
            .iter()
            .map(|target| check_result(&root, target))
            .collect();
        let expected: Vec<_> = files
            .iter()
            .map(|path| roundtrip(&fs::read_to_string(path).unwrap()))
            .collect();
        let paths: Vec<_> = files.iter().map(|path| path.to_str().unwrap()).collect();
        success(invoke(&root, "fmt", &paths));
        for (file, expected) in files.iter().zip(expected) {
            assert_eq!(
                fs::read_to_string(file).unwrap(),
                expected,
                "{}",
                file.display()
            );
        }
        let mut check = vec!["--check"];
        check.extend(paths);
        success(invoke(&root, "fmt", &check));
        let after: Vec<_> = routes
            .iter()
            .map(|target| check_result(&root, target))
            .collect();
        assert_eq!(before, after, "{name}");
    }
}

#[test]
fn contextual_pure_keeps_newline_separator_in_import_group() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let file = dir.path().join("pure_import.vro");
    fs::write(&file, "import .model.{pure\nother}\n").unwrap();
    success(invoke(dir.path(), "fmt", &[file.to_str().unwrap()]));
    let formatted = fs::read_to_string(&file).unwrap();
    assert!(
        formatted.contains("pure\n"),
        "lost separator: {formatted:?}"
    );
    success(invoke(
        dir.path(),
        "fmt",
        &["--check", file.to_str().unwrap()],
    ));
}
