use crate::support;

use std::process::Command;
use support::{Directory, expect};

const DECLARATIONS: &str = r#"
struct Row[origin a] { data:ByteView[origin a], n:i64 }
type Alias[origin a]=Row[origin a]
impl[origin data] Alias[origin data] {
    fn new(data:ByteView[origin data])->Row[origin data]{Row{data:data,n:1}}
    fn read(self:ref Row[origin data])->ByteView[origin data]{self.data}
    fn independent[origin other](self:ref Row[origin data],data:ByteView[origin other])->ByteView[origin other]{data}
    fn size(self:ref Row[origin data])->i64{self.n}
    fn bump[origin r](self:mut[r] Row[origin data])->void{self.n=self.n+1}
    fn borrow[origin r](self:ref[r] Row[origin data])->ref[r] i64{ref self.n}
}
struct Token[origin a] { n:i64 }
impl[origin bound] Token[origin bound] where origin bound:static {
    fn count()->i64{7}
    fn value(self:ref Token[origin bound])->i64{self.n}
}
"#;

#[test]
fn implementation_origins_constrain_headers_not_only_results_or_called_bodies() {
    for body in [
        "var b=Bytes.new();b.push(65).unwrap();let row=Row.new(b.view());i64.from(row.read().len())",
        "var b=Bytes.new();let row=Alias[origin _].new(b.view());i64.from(row.independent[origin static](b\"S\").len())",
        "let row=Row[origin static].new(b\"S\");row.size()",
        "var row=Row.new(b\"S\");row.bump();let p=row.borrow();deref p",
        "Token[origin static].count()+Token.count()",
    ] {
        vero::check_source(&format!("{DECLARATIONS}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}", error.message));
    }
    for (source, code) in [
        (
            "fn bad[origin caller]()->i64{Token[origin caller].count()}",
            "B003",
        ),
        (
            "fn bad[origin caller](v:ByteView[origin caller])->i64{Row[origin static].new(v).n}",
            "B003",
        ),
        (
            "fn bad[origin caller](v:ByteView[origin caller])->i64{let row=Row.new(v);row.size[origin _]()}",
            "T001",
        ),
        (
            "impl[origin a] Row[origin a]{fn bad[origin a](self:Row[origin a])->i64{0}}",
            "N001",
        ),
        (
            "impl[origin a] Row[origin a]{fn bad(self:Row[origin static])->i64{0}}",
            "T001",
        ),
        (
            "impl[origin a] Row[origin a]{fn bad(self:Row[origin a])->ByteView[origin static]{self.data}}",
            "B003",
        ),
        (
            "impl[origin a] Token[origin a]{fn unused()->ByteView{loop{}}}",
            "B003",
        ),
        (
            "impl[origin a] Row[origin a]{fn read(self:Row[origin a])->i64{0}}",
            "N001",
        ),
        ("impl[origin _] Row[origin _]{}", "N001"),
        ("impl Row[origin _]{}", "T001"),
    ] {
        let error = vero::check_source(&format!("{DECLARATIONS}\n{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}: {}", error.message);
    }
    for (source, code) in [
        (
            "struct G[origin a] where origin a:static {v:ByteView[origin a]}\nimpl[origin a] G[origin a]{}",
            "B003",
        ),
        (
            "struct G[origin a] where origin a:static {v:ByteView[origin a]}\nimpl[origin a] G[origin a] where origin a:static {}",
            "",
        ),
        (
            "struct G[origin a]{v:ByteView[origin a]}\ntype B[origin a]=G[origin a] where origin a:static\nimpl[origin a] B[origin a]{}",
            "B003",
        ),
        (
            "struct Pair[origin a,origin b]{x:ByteView[origin a],y:ByteView[origin b]}\nimpl[origin x,origin y] Pair[origin y,origin x]{fn get(self:Pair[origin x,origin y])->i64{0}}",
            "T001",
        ),
        (
            "struct Pair[origin a,origin b]{x:ByteView[origin a],y:ByteView[origin b]}\nimpl[origin x,origin y] Pair[origin y,origin x]{fn get(self:Pair[origin y,origin x])->ByteView[origin x]{self.y}}",
            "",
        ),
        (
            "struct P[origin a]{n:i64}\nimpl[origin a] P[origin a]{fn number()->i64{0}}\nfn ambiguous()->i64{P.number()}",
            "T001",
        ),
    ] {
        let result = vero::check_source(&format!("{source}\nfn main()->i64{{0}}"));
        if code.is_empty() {
            result.unwrap_or_else(|error| panic!("{source}: {}", error.message));
        } else {
            assert_eq!(result.err().unwrap().code, code, "{source}");
        }
    }
}

#[test]
fn applications_belong_to_type_and_member_declarations() {
    let declarations = r#"
struct Pair[origin left,origin right] { left:ByteView[origin left], right:ByteView[origin right] }
type Alias[origin a,origin b]=Pair[origin b,origin a]
impl[origin x,origin y] Pair[origin y,origin x] {
    fn new[origin extra](left:ByteView[origin y],right:ByteView[origin x],extra:ByteView[origin extra],n:ref i64)->Pair[origin y,origin x] {
        Pair{left:left,right:right}
    }
    fn select[origin extra](self:ref Pair[origin y,origin x],extra:ByteView[origin extra],n:ref i64)->ByteView[origin extra]{extra}
    fn borrow[origin slot](self:ref[slot] Pair[origin y,origin x])->ref[slot] ByteView[origin y]{ref self.left}
}
fn elided(value:ref i64)->ref i64{value}
"#;
    for body in [
        "let n=1;let p=Pair[origin static,origin static].new[origin static](b\"A\",b\"B\",b\"C\",ref n);i64.from(p.select[origin static](b\"S\",ref n).len())",
        "let n=1;let p=Alias[origin static,origin static].new[origin _](b\"A\",b\"B\",b\"C\",ref n);i64.from(Pair[origin static,origin static].select[origin static](ref p,b\"S\",ref n).len())",
        "let n=1;var b=Bytes.new();b.push(65).unwrap();let p=Alias[origin static,origin _].new[origin static](b.view(),b\"B\",b\"C\",ref n);i64.from(p.borrow[origin _]().len())",
        "let n=1;let p=Pair.new(b\"A\",b\"B\",b\"C\",ref n);i64.from(Pair.borrow[origin _](ref p).len())",
        "let n=1;deref elided(ref n)",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}", error.message));
    }
    for (body, code) in [
        (
            "let n=1;let p=Pair.new(b\"A\",b\"B\",b\"C\",ref n);p.select[origin _,origin _,origin _,origin _](b\"S\",ref n).len();0",
            "T001",
        ),
        ("let n=1;deref elided[origin _](ref n)", "T001"),
        (
            "let n=1;Pair[origin static,origin static].new[origin static,origin _](b\"A\",b\"B\",b\"C\",ref n);0",
            "T001",
        ),
        (
            "let n=1;Pair[origin static,origin static].new[i64](b\"A\",b\"B\",b\"C\",ref n);0",
            "T001",
        ),
        (
            "let n=1;Pair[origin static,origin static].new[origin missing](b\"A\",b\"B\",b\"C\",ref n);0",
            "N002",
        ),
        (
            "let n=1;var b=Bytes.new();Pair[origin static,origin static].new[origin static](b.view(),b\"B\",b\"C\",ref n);0",
            "B003",
        ),
        (
            "let n=1;let p=Pair.new(b\"A\",b\"B\",b\"C\",ref n);let r=Pair[origin static,origin static].borrow[origin static](ref p);r.len();0",
            "B003",
        ),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    // Nominal and implementation vectors have different orders. The prefix,
    // not the member application, fixes these embedded origins.
    let source = format!(
        "{declarations}\nfn forward[origin a,origin b](a:ByteView[origin a],b:ByteView[origin b])->Pair[origin a,origin b]{{let n=1;Alias[origin b,origin a].new[origin static](a,b,b\"S\",ref n)}}\nfn main()->i64{{0}}"
    );
    vero::check_source(&source).unwrap();
}

#[test]
fn native_origin_methods_keep_lending_slot_cleanup_and_prefix_contracts() {
    let directory = Directory::new();
    directory.write("row.vro", include_str!("../fixtures/origin_methods/native_origin_methods_keep_lending_slot_cleanup_and_prefix_contracts.vro"));
    let main_source = r#"
import "row.vro" as r
fn fail[origin a](row:r.Row[origin a])->Result[i64,IoError]{row.print()?;Err(IoError.Read)}
fn main()->Result[i64,IoError]{
    var data=Bytes.new();data.push(65).unwrap()
    var a=r.Alias[origin _].new_with[origin static](data.view(),b"S",ref 1)
    a.print()?
    print_view(a.independent[origin static](b"S"))?
    a.bump()
    print_i64(deref r.Row[origin _].peek[origin _](ref a))?
    var b=r.Row.new(b"B")
    var p=mut a
    r.Row.redirect(mut p,mut b)
    p.bump()
    print_i64(deref a.peek())?
    print_i64(deref b.peek())?
    print_i64((move b).finish())?
    match fail(move a){Ok(n)=>{print_i64(n)?},Err(_)=>{print_view(b"E")?}}
    print_i64(r.Token[origin static].count())?
    print_i64(r.Signal.new(b"XX").length())?
    Ok(0)
}
"#;
    let formatted = vero::format_source(main_source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let binary = directory.build(&formatted, "main");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"AS2\n2\n2\n2\nAE7\n2\n",
        b"",
    );
    let hidden = directory.write(
        "hidden.vro",
        "import \"row.vro\" as r\nfn main()->i64{r.Row.new(b\"A\").hidden(unknown)}",
    );
    assert!(vero::compile(&hidden).err().unwrap().contains("N003"));
    let foreign = directory.write("foreign.vro", "import \"row.vro\" as r\nimpl[origin a] r.Alias[origin a]{fn steal(self:r.Row[origin a])->i64{0}}\nfn main()->i64{0}");
    assert!(vero::compile(&foreign).err().unwrap().contains("N003"));
}
