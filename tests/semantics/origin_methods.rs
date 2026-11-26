use crate::support;

use std::process::Command;
use support::{Directory, expect};

const DECLARATIONS: &str = r#"
struct Row['a] { data:ByteView['a], n:i64 }
type Alias['a]=Row['a]
impl['data] Alias['data] {
    fn new(data:ByteView['data])->Row['data]{Row{data:data,n:1}}
    fn read(self:ref Row['data])->ByteView['data]{self.data}
    fn independent['other](self:ref Row['data],data:ByteView['other])->ByteView['other]{data}
    fn size(self:ref Row['data])->i64{self.n}
    fn bump['r](self:mut[r] Row['data])->void{self.n=self.n+1}
    fn borrow['r](self:ref[r] Row['data])->ref[r] i64{ref self.n}
}
struct Token['a] { n:i64 }
impl['bound] Token['bound] where 'bound:'static {
    fn count()->i64{7}
    fn value(self:ref Token['bound])->i64{self.n}
}
"#;

#[test]
fn implementation_origins_constrain_headers_not_only_results_or_called_bodies() {
    for body in [
        "var b=Bytes.new();b.push(65);let row=Row.new(b.view());i64.from(row.read().len())",
        "var b=Bytes.new();let row=Alias['_].new(b.view());i64.from(row.independent['static](b\"S\").len())",
        "let row=Row['static].new(b\"S\");row.size()",
        "var row=Row.new(b\"S\");row.bump();let p=row.borrow();deref p",
        "Token['static].count()+Token.count()",
    ] {
        vero::check_source(&format!("{DECLARATIONS}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}", error.message));
    }
    for (source, code) in [
        ("fn bad['caller]()->i64{Token['caller].count()}", "B003"),
        (
            "fn bad['caller](v:ByteView['caller])->i64{Row['static].new(v).n}",
            "B003",
        ),
        (
            "fn bad['caller](v:ByteView['caller])->i64{let row=Row.new(v);row.size['_]()}",
            "T001",
        ),
        ("impl['a] Row['a]{fn bad['a](self:Row['a])->i64{0}}", "N001"),
        (
            "impl['a] Row['a]{fn bad(self:Row['static])->i64{0}}",
            "T001",
        ),
        (
            "impl['a] Row['a]{fn bad(self:Row['a])->ByteView['static]{self.data}}",
            "B003",
        ),
        ("impl['a] Token['a]{fn unused()->ByteView{loop{}}}", "B003"),
        ("impl['a] Row['a]{fn read(self:Row['a])->i64{0}}", "N001"),
        ("impl['_] Row['_]{}", "N001"),
        ("impl Row['_]{}", "T001"),
    ] {
        let error = vero::check_source(&format!("{DECLARATIONS}\n{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}: {}", error.message);
    }
    for (source, code) in [
        (
            "struct G['a] where 'a:'static {v:ByteView['a]}\nimpl['a] G['a]{}",
            "B003",
        ),
        (
            "struct G['a] where 'a:'static {v:ByteView['a]}\nimpl['a] G['a] where 'a:'static {}",
            "",
        ),
        (
            "struct G['a]{v:ByteView['a]}\ntype B['a]=G['a] where 'a:'static\nimpl['a] B['a]{}",
            "B003",
        ),
        (
            "struct Pair['a,'b]{x:ByteView['a],y:ByteView['b]}\nimpl['x,'y] Pair['y,'x]{fn get(self:Pair['x,'y])->i64{0}}",
            "T001",
        ),
        (
            "struct Pair['a,'b]{x:ByteView['a],y:ByteView['b]}\nimpl['x,'y] Pair['y,'x]{fn get(self:Pair['y,'x])->ByteView['x]{self.y}}",
            "",
        ),
        (
            "struct P['a]{n:i64}\nimpl['a] P['a]{fn number()->i64{0}}\nfn ambiguous()->i64{P.number()}",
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
struct Pair['left,'right] { left:ByteView['left], right:ByteView['right] }
type Alias['a,'b]=Pair['b,'a]
impl['x,'y] Pair['y,'x] {
    fn new['extra](left:ByteView['y],right:ByteView['x],extra:ByteView['extra],n:ref i64)->Pair['y,'x] {
        Pair{left:left,right:right}
    }
    fn select['extra](self:ref Pair['y,'x],extra:ByteView['extra],n:ref i64)->ByteView['extra]{extra}
    fn borrow['slot](self:ref[slot] Pair['y,'x])->ref[slot] ByteView['y]{ref self.left}
}
fn elided(value:ref i64)->ref i64{value}
"#;
    for body in [
        "let n=1;let p=Pair['static,'static].new['static](b\"A\",b\"B\",b\"C\",ref n);i64.from(p.select['static](b\"S\",ref n).len())",
        "let n=1;let p=Alias['static,'static].new['_](b\"A\",b\"B\",b\"C\",ref n);i64.from(Pair['static,'static].select['static](ref p,b\"S\",ref n).len())",
        "let n=1;var b=Bytes.new();b.push(65);let p=Alias['static,'_].new['static](b.view(),b\"B\",b\"C\",ref n);i64.from(p.borrow['_]().len())",
        "let n=1;let p=Pair.new(b\"A\",b\"B\",b\"C\",ref n);i64.from(Pair.borrow['_](ref p).len())",
        "let n=1;deref elided(ref n)",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}", error.message));
    }
    for (body, code) in [
        (
            "let n=1;let p=Pair.new(b\"A\",b\"B\",b\"C\",ref n);p.select['_,'_,'_,'_](b\"S\",ref n).len();0",
            "T001",
        ),
        ("let n=1;deref elided['_](ref n)", "T001"),
        (
            "let n=1;Pair['static,'static].new['static,'_](b\"A\",b\"B\",b\"C\",ref n);0",
            "T001",
        ),
        (
            "let n=1;Pair['static,'static].new[i64](b\"A\",b\"B\",b\"C\",ref n);0",
            "T001",
        ),
        (
            "let n=1;Pair['static,'static].new['missing](b\"A\",b\"B\",b\"C\",ref n);0",
            "N002",
        ),
        (
            "let n=1;var b=Bytes.new();Pair['static,'static].new['static](b.view(),b\"B\",b\"C\",ref n);0",
            "B003",
        ),
        (
            "let n=1;let p=Pair.new(b\"A\",b\"B\",b\"C\",ref n);let r=Pair['static,'static].borrow['static](ref p);r.len();0",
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
        "{declarations}\nfn forward['a,'b](a:ByteView['a],b:ByteView['b])->Pair['a,'b]{{let n=1;Alias['b,'a].new['static](a,b,b\"S\",ref n)}}\nfn main()->i64{{0}}"
    );
    vero::check_source(&source).unwrap();
}

#[test]
fn native_origin_methods_keep_lending_slot_cleanup_and_prefix_contracts() {
    let directory = Directory::new();
    directory.write("row.vro", include_str!("../fixtures/origin_methods/native_origin_methods_keep_lending_slot_cleanup_and_prefix_contracts.vro"));
    let main_source = r#"
import "row.vro" as r
fn fail['a](row:r.Row['a])->Result[i64,IoError]{row.print()?;Err(IoError.Read)}
fn main()->Result[i64,IoError]{
    var data=Bytes.new();data.push(65)
    var a=r.Alias['_].new_with['static](data.view(),b"S",ref 1)
    a.print()?
    print_view(a.independent['static](b"S"))?
    a.bump()
    print_i64(deref r.Row['_].peek['_](ref a))?
    var b=r.Row.new(b"B")
    var p=mut a
    r.Row.redirect(mut p,mut b)
    p.bump()
    print_i64(deref a.peek())?
    print_i64(deref b.peek())?
    print_i64((move b).finish())?
    match fail(move a){Ok(n)=>{print_i64(n)?},Err(_)=>{print_view(b"E")?}}
    print_i64(r.Token['static].count())?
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
    let foreign = directory.write("foreign.vro", "import \"row.vro\" as r\nimpl['a] r.Alias['a]{fn steal(self:r.Row['a])->i64{0}}\nfn main()->i64{0}");
    assert!(vero::compile(&foreign).err().unwrap().contains("N003"));
}
