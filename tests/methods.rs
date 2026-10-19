mod support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn inherent_members_resolve_headers_and_receiver_contracts_without_overloading() {
    let declarations = r#"
#[copy]
struct Counter { value:I64 }
impl Counter {
    fn new(value:I64)->Counter { Counter{value:value} }
    fn get(self:Counter)->I64 { self.value }
    fn len(self:Counter)->I64 { self.value }
    fn read_ref(c:&Counter)->I64 { c.value }
    fn from['a](n:&'a I64)->Counter { Counter{value:*n} }
    fn take(self:Counter)->I64 { self.value }
    fn add(self:&mut Counter,n:I64)->Unit { self.value=self.value+n }
    fn peek['a](self:&'a Counter)->&'a I64 { &self.value }
    fn bump['a](self:&'a mut Counter,n:I64)->Unit { self.value=self.value+n }
    fn inspect['a](self:&'a Counter)->I64 { self.value }
    fn independent['a,'b](self:&'b Counter,n:&'a I64)->&'a I64 { n }
    fn slot['a](slot:&'a mut &mut Counter)->Unit { slot.value=slot.value+1 }
}
"#;
    for body in [
        "var c=Counter.new(1);c.add(2);let n=c.get();let p=c.peek();*p+n",
        "var c=Counter.new(1);c.bump(2);var r=&mut c;r.bump(3);Counter.slot(&mut r);r.inspect()",
        "var c=Counter.new(1);let r=&c;r.get()",
        "var c=Counter.new(1);let r=&mut c;r.inspect();r.bump(2);0",
        "let c=Counter.new(1);let p=c.peek['_]();*p",
        "let c=Counter.new(1);let n=(move c).take();c.get()+n",
        "let c=Counter.new(1);c.take()",
        "let c=Counter.new(1);Counter.read_ref(&c)",
        "var c=Counter.new(1);Counter.add(&mut c,2);Counter.get(c)",
        "var c=Counter.new(1);(&mut c).bump(2);c.get()",
        "var c=Counter.new(1);c.inspect()",
        "let c=Counter.new(1);let s=&c;let r=&s;let p=r.peek();*p+r.len()",
        "var c=Counter.new(1);let r=&mut c;let p=&r;p.inspect()",
        "var c=Counter.new(1);var r=&mut c;let p=&mut r;Counter.slot(p);p.inspect()",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}", error.message));
    }
    vero::check_source(&format!("{declarations}\nfn forward(s:&'static I64)->&'static I64{{let c=Counter.new(1);c.independent['static,'_](s)}}\nfn main()->I64{{0}}" )).unwrap();
    vero::check_source(&format!("{declarations}\ntype Gate['a]=Counter where 'a:'static\nfn main()->I64{{let n=2;let a=Gate.from(&n);let b=Gate['static].from(&n);let c=Gate.from['_](&n);a.get()+b.get()+c.get()}}" )).unwrap();
    for (body, code) in [
        ("let c=Counter.new(1);c.add(2);0", "B004"),
        ("let c=Counter.new(1);c.bump(2);0", "B004"),
        ("var c=Counter.new(1);c.slot();0", "T001"),
        ("var c=Counter.new(1);Counter.slot(&mut (&mut c));0", "B004"),
        ("let p=Counter.new(1).peek();*p", "B003"),
        ("let c=Counter.new(1);let p=c.peek['static]();*p", "B003"),
        (
            "var c=Counter.new(1);let r=&mut c;let p=&r;p.bump(1);0",
            "B004",
        ),
        (
            "var c=Counter.new(1);let r=&mut c;Counter.slot(&mut r);0",
            "B004",
        ),
        ("var c=Counter.new(1);let r=&c;r.bump(1);0", "B004"),
        ("var c=Counter.new(1);let p=c.peek();c.add(1);*p", "B002"),
        ("var c=Counter.new(1);Counter.get()", "T001"),
        ("let c=Counter.new(1);c.new(2);0", "T001"),
        ("let c=Counter.new(1);let f=c.get;0", "T010"),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    for source in [
        "struct C{x:I64}\nimpl C{fn x(self:C)->I64{0}}\nfn main()->I64{0}",
        "struct C{x:I64}\nimpl C{fn get(self:C)->I64{0}}\nimpl C{fn get(self:C)->I64{1}}\nfn main()->I64{0}",
        "enum E{Empty}\nimpl E{fn Empty()->E{E.Empty}}\nfn main()->I64{0}",
    ] {
        assert_eq!(vero::check_source(source).err().unwrap().code, "N001");
    }
    for source in [
        "struct C{x:I64}\nimpl C{fn get(self:I64)->I64{0}}\nfn main()->I64{0}",
        "struct C{x:I64}\nimpl C{fn get(n:I64,self:C)->I64{0}}\nfn main()->I64{0}",
        "impl I64{fn get(self:I64)->I64{self}}\nfn main()->I64{0}",
    ] {
        assert_eq!(vero::check_source(source).err().unwrap().code, "T001");
    }
    for parameter in ["self:Counter", "var self:Counter"] {
        let source = format!(
            "{declarations}\nimpl Counter{{fn bad['a]({parameter})->&'a I64{{&self.value}}}}\nfn main()->I64{{0}}"
        );
        assert_eq!(vero::check_source(&source).err().unwrap().code, "B003");
    }
    for body in ["self.value=1", "self.bump(1)"] {
        let source = format!(
            "{declarations}\nimpl Counter{{fn wrong['a](self:&'a Counter)->Unit{{{body}}}}}\nfn main()->I64{{0}}"
        );
        assert_eq!(vero::check_source(&source).err().unwrap().code, "B004");
    }
}

#[test]
fn native_methods_use_existing_calls_borrows_slots_and_owned_cleanup() {
    let directory = Directory::new();
    directory.write(
        "counter.vro",
        r#"
#[copy]
pub struct Counter { value:I64 }
pub type Count=Counter
impl Counter {
    pub fn new(value:I64)->Counter { Counter{value:value} }
    pub fn get(self:Counter)->I64 { self.value }
    pub fn snapshot(self:Counter,n:I64)->I64 { self.value+n }
    pub fn add(self:&mut Counter,n:I64)->Unit { self.value=self.value+n }
    pub fn peek['a](self:&'a Counter)->&'a I64 { &self.value }
    pub fn bump['a](self:&'a mut Counter,n:I64)->Unit { self.value=self.value+n }
    pub fn inspect['a](self:&'a Counter)->I64 { self.value }
    pub fn redirect['a](slot:&mut &'a mut Counter,other:&'a mut Counter)->Unit { *slot=move other }
    fn hidden(self:Counter)->I64 { self.value }
}
pub struct Bag { data:Bytes }
impl Bag {
    pub fn new()->Bag { var b=bytes();b.push(65);Bag{data:move b} }
    pub fn len(self:&Bag)->I64 { I64.from(self.data.len()) }
    pub fn try_len(self:&Bag)->Result[I64,IoError] { Ok(I64.from(self.data.len())) }
    pub fn consume(self:Bag)->I64 { I64.from(self.data.len()) }
    pub fn append(var self:Bag)->Bag { self.data.push(66);move self }
}
impl Count { pub fn doubled(self:Count)->I64 { self.get()+self.get() } }
pub enum Code { Ready(I64), Empty }
impl Code {
    pub fn new(n:I64)->Code { Code.Ready(n) }
    pub fn value(self:&Code)->I64 { match self { Code.Ready(n)=>{*n},Code.Empty=>{0} } }
}
"#,
    );
    let binary = directory.build(
        r#"
import "counter.vro" as c
fn effect()->I64 { let _=print_view(b"E");2 }
fn main()->Result[I64,IoError] {
    var a=c.Count.new(1)
    a.add(effect())
    print_i64(a.get())?
    print_i64(*a.peek['_]())?
    a.bump(4)
    var r=&mut a
    r.bump(1)
    print_i64(r.inspect())?
    var b=c.Counter.new(9)
    c.Counter.redirect(&mut r,&mut b)
    r.bump(1)
    print_i64(a.get())?
    print_i64(b.get())?
    print_i64(a.snapshot({a.add(10);1}))?
    print_i64(a.get())?
    let bag=c.Bag.new()
    print_i64(bag.try_len()?)?
    let bag2=(move bag).append()
    print_i64((move bag2).consume())?
    print_i64(c.Bag.new().consume())?
    print_i64(c.Code.new(4).value())?
    print_i64(a.doubled())?
    Ok(0)
}
"#,
        "main",
    );
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"E3\n3\n8\n8\n10\n9\n18\n1\n2\n1\n4\n36\n",
        b"",
    );
    let hidden = directory.write(
        "hidden.vro",
        "import \"counter.vro\" as c\nfn main()->I64{c.Counter.new(1).hidden(unknown)}",
    );
    let error = vero::compile(&hidden).err().unwrap();
    assert!(error.contains("N003"), "{error}");
    let foreign=directory.write("foreign.vro", "import \"counter.vro\" as c\nimpl c.Counter{fn steal(self:c.Counter)->I64{0}}\nfn main()->I64{0}");
    assert!(vero::compile(&foreign).err().unwrap().contains("N003"));
}
