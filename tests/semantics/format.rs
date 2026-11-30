use crate::support;

use std::{fs, process::Command};
use support::Directory;

#[test]
fn cli_formats_directory_sources_in_order_without_following_symlinks() {
    use std::os::unix::fs::symlink;

    let directory = Directory::new();
    let input = "fn main()->i64{0}";
    let nested = directory.write("project/nested/example.test.vro", input);
    let first = directory.write("project/a.vro", input);
    let ignored = directory.write("project/not-source.txt", input);
    let external = directory.write("external/external.vro", input);
    let root = first.parent().unwrap();
    symlink(&external, root.join("linked.vro")).unwrap();
    symlink(external.parent().unwrap(), root.join("linked-directory")).unwrap();
    let fmt = |flag: Option<&str>| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("fmt")
            .arg(root)
            .args(flag)
            .output()
            .unwrap()
    };
    let missing = fmt(None);
    assert_eq!(missing.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("requires --check or --write"));
    let check = fmt(Some("--check"));
    support::expect(
        &check,
        1,
        b"",
        format!(
            "needs formatting: {}\nneeds formatting: {}\n",
            first.display(),
            nested.display()
        )
        .as_bytes(),
    );
    assert_eq!(fs::read_to_string(&first).unwrap(), input);
    let broken = directory.write("project/broken.vro", "fn broken(");
    let rewritten = fmt(Some("--write"));
    assert_eq!(rewritten.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rewritten.stderr).contains("broken.vro:"));
    assert_eq!(fs::read_to_string(&broken).unwrap(), "fn broken(");
    fs::remove_file(broken).unwrap();
    support::expect(&fmt(Some("--check")), 0, b"", b"");
    for file in [first, nested] {
        assert_eq!(
            fs::read_to_string(file).unwrap(),
            "fn main() -> i64 {\n    0\n}\n"
        );
    }
    for file in [external, ignored] {
        assert_eq!(fs::read_to_string(file).unwrap(), input);
    }
}

#[test]
fn formatting_keeps_captureless_literals_and_body_boundaries() {
    let source = "fn apply(f:fnptr(i64)->i64)->i64{f(41)}\nfn main()->i64{apply(fn [] (n:i64)->i64{# step\nlet _=n; n+1})}";
    let formatted = vero::format_source(source).unwrap();
    assert!(formatted.contains("apply(fn[](n: i64) -> i64 {\n"));
    assert!(formatted.contains("# step\n"));
    assert!(formatted.contains("let _ = n;"));
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    assert!(vero::check_source(&formatted).is_ok());
}

#[test]
fn formatting_keeps_derive_lists_and_attribute_comments() {
    let source = "@derive (\nCopy, # property\n) # derive\n@must_use pub struct Row{}";
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(
        formatted,
        "@derive(\n    Copy, # property\n) # derive\n@must_use\npub struct Row {\n}\n"
    );
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);

    let source = "@derive (Copy)@must_use struct Row{}";
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(formatted, "@derive(Copy)\n@must_use\nstruct Row {\n}\n");
}

#[test]
fn formatting_preserves_comments_literal_spelling_boundaries_and_grouping() {
    let source = concat!(
        "# UTF-8 é; #[must_use] in a comment\r\n",
        "@must_use pub struct Row[origin a]{pub value:ref[a] i64, count:i64}\n",
        "type Read[origin a]=ref ref[a] i64\n",
        "fn f[origin a](var x:ref[a] i64)->ref[a] i64 where origin a:static {x}\n",
        "fn main()->i64{let raw=\"#not a comment é\\0\";",
        "let a=0xFF;let b=0b1_0;let c=1.00e+0;",
        "if a&b==b {1}else{0}}\n",
    );
    let formatted = vero::format_source(source).unwrap();
    assert!(
        formatted.starts_with("# UTF-8 é; #[must_use] in a comment\n@must_use\npub struct Row")
    );
    assert!(formatted.contains("value: ref[a] i64"));
    assert!(formatted.contains("var x: ref[a] i64"));
    assert!(formatted.contains("type Read[origin a] = ref ref[a] i64"));
    assert!(formatted.contains("\"#not a comment é\\0\""));
    assert!(
        formatted.contains("0xFF") && formatted.contains("0b1_0") && formatted.contains("1.00e+0")
    );
    assert!(formatted.contains("if (a & b) == b"));
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);

    for source in [
        "import std.text as words\nfn main()->i64{let text=words.Text.new();i64.from(text.len())}",
        "fn main()->i64{(1)|2==3}",
        "fn main()->i64{(1 | 2)==3}",
        "fn main()->i64{(1) | (2)==3}",
        "fn main()->i64{1<<2>=3}",
        "fn main()->i64{1 & (2==3)}",
        "fn main()->i64{(1|2\n)==3}",
        "fn main()->i64{let x=(1 #inner\n+2);x}",
        "fn main()->i64{1\n(2)}",
        "fn main()->i64{return\n1}",
        "fn main()->void{1;}",
        "# only a comment without a final newline",
        "",
    ] {
        let once = vero::format_source(source).unwrap();
        assert_eq!(vero::format_source(&once).unwrap(), once, "{source}");
    }
    for source in [
        ")",
        "fn main()->i64{(}",
        "fn main()->i64{1<2<3}",
        "fn main()->i64{é}",
    ] {
        let error = vero::format_source(source).unwrap_err();
        assert!(error.span.start <= error.span.end && error.span.end <= source.len());
    }
}

#[test]
fn formatting_keeps_record_shorthand_explicit_fields_and_attached_comments() {
    let source =
        "fn main()->i64{let value=7;let row=Row{value,# retained field\nother:value};row.value}";
    let formatted = vero::format_source(source).unwrap();
    assert!(
        formatted.contains("value, # retained field\n"),
        "{formatted}"
    );
    assert!(formatted.contains("other: value"), "{formatted}");
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
}

#[test]
fn formatting_preserves_blank_line_groups_without_leading_or_trailing_padding() {
    let source = concat!(
        "\n\n# setup\n\n \t\n",
        "fn main()->i64{\n",
        "let x=1 # inline\n\n\n",
        "# second group\n# explanation\nlet y=2\n\n",
        "x+y\n}\n\n\n",
    );
    let expected = concat!(
        "# setup\n\n",
        "fn main() -> i64 {\n",
        "    let x = 1 # inline\n\n",
        "    # second group\n    # explanation\n    let y = 2\n\n",
        "    x + y\n}\n",
    );
    for source in [source.to_owned(), source.replace('\n', "\r\n")] {
        let formatted = vero::format_source(&source).unwrap();
        assert_eq!(formatted, expected);
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
}

#[test]
fn nested_references_format_idempotently_without_changing_logical_and() {
    let source = concat!(
        "type Nested[origin a]=ref mut[a] Item\n",
        "fn f(x:ref ref Item)->void{let Wrap[ref ref Item]{value: binding}=x;",
        "ref ref value;ref mut deref slot;ref ref ref value;",
        "a and ref ref value or b;match x{Wrap[ref ref Item].Some(value)=>{value}}}\n",
    );
    let formatted = vero::format_source(source).unwrap();
    assert!(formatted.contains("type Nested[origin a] = ref mut[a] Item"));
    assert!(formatted.contains("x: ref ref Item"));
    assert_eq!(
        vero::format_source("type Pair[origin a] = ref [a](i64,i64)\n").unwrap(),
        "type Pair[origin a] = ref[a] (i64, i64)\n"
    );
    assert!(formatted.contains("ref ref value;"));
    assert!(formatted.contains("ref mut deref slot;"));
    assert!(formatted.contains("ref ref ref value;"));
    assert!(formatted.contains("a and ref ref value or b"));
    assert!(formatted.contains("Wrap[ref ref Item]"));
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
}

#[test]
fn actual_cli_formats_one_file_checks_without_writing_and_preserves_failed_inputs() {
    let directory = Directory::new();
    let path = directory.write(
        "sub/worker-file.vro",
        "import \"missing.vro\" as missing\n\nfn main()->i64{1}\n",
    );
    let cli = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("fmt")
            .arg(&path)
            .args(flags)
            .output()
            .unwrap()
    };
    let original = fs::read(&path).unwrap();
    let expected = vero::format_source(std::str::from_utf8(&original).unwrap()).unwrap();
    let output = cli(&[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.stdout, expected.as_bytes());
    assert_eq!(fs::read(&path).unwrap(), original);
    let check = cli(&["--check"]);
    assert_eq!(check.status.code(), Some(1));
    assert!(check.stdout.is_empty());
    assert!(String::from_utf8_lossy(&check.stderr).contains("needs formatting"));
    assert_eq!(fs::read(&path).unwrap(), original);
    let conflict = cli(&["--check", "--write"]);
    assert_eq!(conflict.status.code(), Some(2));
    assert_eq!(fs::read(&path).unwrap(), original);
    let write = cli(&["--write"]);
    assert!(write.status.success());
    assert!(write.stdout.is_empty() && write.stderr.is_empty());
    assert_eq!(fs::read(&path).unwrap(), expected.as_bytes());
    assert!(cli(&["--check"]).status.success());
    for source in ["fn main()->i64{(}", "#[other]\nfn main()->i64{0}"] {
        fs::write(&path, source).unwrap();
        let invalid = fs::read(&path).unwrap();
        let failure = cli(&["--write"]);
        assert_eq!(failure.status.code(), Some(1));
        assert!(String::from_utf8_lossy(&failure.stderr).contains("worker-file.vro:1:"));
        assert_eq!(fs::read(&path).unwrap(), invalid);
    }
    assert!(fs::read_dir(path.parent().unwrap()).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".vero-")
    }));

    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        fs::write(&path, "fn main()->i64{1}").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let link = path.parent().unwrap().join("linked.vro");
        symlink(&path, &link).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("fmt")
            .arg(&link)
            .arg("--write")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(fs::symlink_metadata(link).unwrap().file_type().is_symlink());
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }
}

#[test]
fn formatted_native_program_preserves_tails_cleanup_literals_and_operand_effects() {
    let directory = Directory::new();
    let source = r#"
@must_use struct Resource{n:i64}
impl Resource{fn new(n:i64)->Resource{Resource{n:n}}}
impl Drop for Resource{fn drop(self:mut Resource)->void{let _=print_i64(self.n);}}
fn forward[origin a](x:ref[a] i64)->ref[a] i64{x}
fn marked(n:i64)->i64{let _=print_i64(n);n}
fn unit()->void{99;}
fn main()->Result[i64,IoError]{
let first=Resource.new(1);let second=Resource.new(2);
var n=0;let inner=ref n;let r=ref inner;print_i64(deref deref r)?;

let minimum:i8=-128;print_i64(i64.from(minimum))?;
let f:f32=1.0000000596046448;print_i64(if f>1{1}else{0})?;
print_view(b"é#\0")?;print_i64(deref forward(ref 3))?;
let bits=if marked(5)&marked(1)==1{7}else{9};print_i64(bits)?;
let tail={40+2
};print_i64(tail)?;unit();

'outer:loop{while n<2{n=n+1;continue;};break 'outer;};
var x=1;let old=replace(mut x,2);swap(mut x,mut n);print_i64(old+x+n)?;
let result:Result[i64,NumericError]=(8).try_add(1);
let value=match result{Ok(v)=>{v},Err(e)=>{0}};print_i64(value)?;Ok(0)
}
"#;
    let path = directory.write("main.vro", source);
    let before = directory.build(source, "before");
    let first = Command::new(&before).output().unwrap();
    let formatted = vero::format_source(source).unwrap();
    assert!(formatted.contains("(marked(5) & marked(1)) == 1"));
    assert!(formatted.contains("99;"));
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    fs::write(path, &formatted).unwrap();
    let after = directory.build(&formatted, "after");
    let second = Command::new(after).output().unwrap();
    let expected = b"0\n-128\n1\n\xc3\xa9#\x003\n5\n1\n7\n42\n5\n9\n2\n1\n";
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(second.status.code(), Some(0));
    assert_eq!(first.stdout, expected);
    assert_eq!(second.stdout, expected);
    assert!(first.stderr.is_empty() && second.stderr.is_empty());
}
