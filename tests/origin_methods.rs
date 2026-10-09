mod support;

use std::process::Command;
use support::{Directory, expect};

const DECLARATIONS: &str = r#"
struct Row['a] { data:ByteView['a], n:I64 }
type Alias['a]=Row['a]
impl['data] Alias['data] {
    fn new(data:ByteView['data])->Row['data]{Row{data:data,n:1}}
    fn read(self:Row['data])->ByteView['data]{self.data}
    fn independent['other](self:Row['data],data:ByteView['other])->ByteView['other]{data}
    fn size(self:&Row['data])->I64{self.n}
    fn bump['r](move self:&'r mut Row['data])->Unit{self.n=self.n+1}
    fn borrow['r](self:&'r Row['data])->&'r I64{&self.n}
}
struct Token['a] { n:I64 }
impl['bound] Token['bound] where 'bound:'static {
    fn count()->I64{7}
    fn value(self:Token['bound])->I64{self.n}
}
"#;

#[test]
fn implementation_origins_constrain_headers_not_only_results_or_called_bodies() {
    for body in [
        "var b=bytes();b.push(65);let row=Row.new(b.view());I64.from(row.read().len())",
        "var b=bytes();let row=Alias['_].new(b.view());I64.from(row.independent['_,'static](b\"S\").len())",
        "let row=Row['static].new(b\"S\");row.size['_,'_]()",
        "var row=Row.new(b\"S\");row.bump();let p=row.borrow();*p",
        "Token['static].count()+Token.count()",
    ] {
        kero::check_source(&format!("{DECLARATIONS}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}", error.message));
    }
    for (source, code) in [
        ("fn bad['caller]()->I64{Token['caller].count()}", "B003"),
        (
            "fn bad['caller](v:ByteView['caller])->I64{Row['static].new(v).n}",
            "B003",
        ),
        (
            "fn bad['caller](v:ByteView['caller])->I64{let row=Row.new(v);row.size['_]()}",
            "T001",
        ),
        ("impl['a] Row['a]{fn bad['a](self:Row['a])->I64{0}}", "N001"),
        (
            "impl['a] Row['a]{fn bad(self:Row['static])->I64{0}}",
            "T001",
        ),
        (
            "impl['a] Row['a]{fn bad(self:Row['a])->ByteView['static]{self.data}}",
            "B003",
        ),
        ("impl['a] Token['a]{fn unused()->ByteView{loop{}}}", "B003"),
        ("impl['a] Row['a]{fn read(self:Row['a])->I64{0}}", "N001"),
        ("impl['_] Row['_]{}", "N001"),
        ("impl Row['_]{}", "T001"),
    ] {
        let error = kero::check_source(&format!("{DECLARATIONS}\n{source}\nfn main()->I64{{0}}"))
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
            "struct Pair['a,'b]{x:ByteView['a],y:ByteView['b]}\nimpl['x,'y] Pair['y,'x]{fn get(self:Pair['x,'y])->I64{0}}",
            "T001",
        ),
        (
            "struct Pair['a,'b]{x:ByteView['a],y:ByteView['b]}\nimpl['x,'y] Pair['y,'x]{fn get(self:Pair['y,'x])->ByteView['x]{self.y}}",
            "",
        ),
        (
            "struct P['a]{n:I64}\nimpl['a] P['a]{fn number()->I64{0}}\nfn ambiguous()->I64{P.number()}",
            "T001",
        ),
    ] {
        let result = kero::check_source(&format!("{source}\nfn main()->I64{{0}}"));
        if code.is_empty() {
            result.unwrap_or_else(|error| panic!("{source}: {}", error.message));
        } else {
            assert_eq!(result.err().unwrap().code, code, "{source}");
        }
    }
}

#[test]
fn native_origin_methods_keep_lending_slot_cleanup_and_prefix_contracts() {
    let directory = Directory::new();
    directory.write("row.kero", r#"
pub struct Row['a] { data:ByteView['a], n:I64, owned:Bytes }
pub type Alias['a]=Row['a]
impl['data] Row['data] {
    pub fn new(data:ByteView['data])->Row['data]{Row{data:data,n:1,owned:bytes()}}
    pub fn print(self:Row['data])->Result[Unit,IoError]{print_view(self.data)}
    pub fn independent['other](self:Row['data],data:ByteView['other])->ByteView['other]{data}
    pub fn bump['r](move self:&'r mut Row['data])->Unit{self.n=self.n+1}
    pub fn peek['r](self:&'r Row['data])->&'r I64{&self.n}
    pub fn redirect['r](mut self:&'r mut Row['data],move other:&'r mut Row['data])->Unit{self=move other}
    pub fn finish(move self:Row['data])->I64{self.n}
    fn hidden(self:Row['data])->I64{self.n}
}
pub struct Token['a] { n:I64 }
impl['bound] Token['bound] where 'bound:'static { pub fn count()->I64{7} }
pub enum Signal['a] { Data(ByteView['a]), Empty }
impl['data] Signal['data] {
    pub fn new(data:ByteView['data])->Signal['data]{Signal.Data(data)}
    pub fn length(self:Signal['data])->I64{match self{Signal.Data(v)=>{I64.from(v.len())},Signal.Empty=>{0}}}
}
"#);
    let binary = directory.build(
        r#"
import "row.kero" as r
fn fail['a](move row:r.Row['a])->Result[I64,IoError]{row.print()?;Err(IoError.Read)}
fn main()->Result[I64,IoError]{
    var data=bytes();data.push(65)
    var a=r.Alias['_].new(data.view())
    a.print()?
    print_view(a.independent['_,'static](b"S"))?
    a.bump()
    print_i64(*a.peek())?
    var b=r.Row.new(b"B")
    var p=&mut a
    p.redirect(&mut b)
    p.bump()
    print_i64(*a.peek())?
    print_i64(*b.peek())?
    print_i64((move b).finish())?
    match fail(move a){Ok(n)=>{print_i64(n)?},Err(_)=>{print_view(b"E")?}}
    print_i64(r.Token['static].count())?
    print_i64(r.Signal.new(b"XX").length())?
    Ok(0)
}
"#,
        "main",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"AS2\n2\n2\n2\nAE7\n2\n",
        b"",
    );
    let hidden = directory.write(
        "hidden.kero",
        "import \"row.kero\" as r\nfn main()->I64{r.Row.new(b\"A\").hidden(unknown)}",
    );
    assert!(kero::compile(&hidden).err().unwrap().contains("N003"));
    let foreign = directory.write("foreign.kero", "import \"row.kero\" as r\nimpl['a] r.Alias['a]{fn steal(self:r.Row['a])->I64{0}}\nfn main()->I64{0}");
    assert!(kero::compile(&foreign).err().unwrap().contains("N003"));
}
