use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn inherent_members_resolve_headers_and_receiver_contracts_without_overloading() {
    let declarations = r#"
@derive(Copy)
struct Counter { value:I64 }
impl Counter {
    fn new(value:I64)->Counter { Counter{value:value} }
    fn get(self:Counter)->I64 { self.value }
    fn len(self:Counter)->I64 { self.value }
    fn read_ref(c:ref Counter)->I64 { c.value }
    fn from['a](n:ref[a] I64)->Counter { Counter{value:deref n} }
    fn take(self:Counter)->I64 { self.value }
    fn add(self:mut Counter,n:I64)->void { self.value=self.value+n }
    fn peek['a](self:ref[a] Counter)->ref[a] I64 { ref self.value }
    fn bump['a](self:mut[a] Counter,n:I64)->void { self.value=self.value+n }
    fn inspect['a](self:ref[a] Counter)->I64 { self.value }
    fn independent['a,'b](self:ref[b] Counter,n:ref[a] I64)->ref[a] I64 { n }
    fn slot['a](slot:mut[a] mut Counter)->void { slot.value=slot.value+1 }
}
"#;
    for body in [
        "var c=Counter.new(1);c.add(2);let n=c.get();let p=c.peek();deref p+n",
        "var c=Counter.new(1);c.bump(2);var r=mut c;r.bump(3);Counter.slot(mut r);r.inspect()",
        "var c=Counter.new(1);let r=ref c;r.get()",
        "var c=Counter.new(1);let r=mut c;r.inspect();r.bump(2);0",
        "let c=Counter.new(1);let p=c.peek['_]();deref p",
        "let c=Counter.new(1);let n=c.take();c.get()+n",
        "let c=Counter.new(1);c.take()",
        "let c=Counter.new(1);Counter.read_ref(ref c)",
        "var c=Counter.new(1);Counter.add(mut c,2);Counter.get(c)",
        "var c=Counter.new(1);(mut c).bump(2);c.get()",
        "var c=Counter.new(1);c.inspect()",
        "let c=Counter.new(1);let s=ref c;let r=ref s;let p=r.peek();deref p+r.len()",
        "var c=Counter.new(1);let r=mut c;let p=ref r;p.inspect()",
        "var c=Counter.new(1);var r=mut c;let p=mut r;Counter.slot(mut deref p);p.inspect()",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}", error.message));
    }
    vero::check_source(&format!("{declarations}\nfn forward(s:ref[static] I64)->ref[static] I64{{let c=Counter.new(1);c.independent['static,'_](s)}}\nfn main()->I64{{0}}" )).unwrap();
    vero::check_source(&format!("{declarations}\ntype Gate['a]=Counter where 'a:'static\nfn main()->I64{{let n=2;let a=Gate.from(ref n);let b=Gate['static].from(ref n);let c=Gate.from['_](ref n);a.get()+b.get()+c.get()}}" )).unwrap();
    crate::rejected_at(
        &format!(
            "{declarations}\nfn main()->I64{{let c=Counter.new(1);let n=(move c).take();c.get()+n}}"
        ),
        "B001",
        "moved",
        "c.get()",
    );
    for (body, code) in [
        ("let c=Counter.new(1);c.add(2);0", "B004"),
        ("let c=Counter.new(1);c.bump(2);0", "B004"),
        ("var c=Counter.new(1);c.slot();0", "T001"),
        ("var c=Counter.new(1);Counter.slot(mut (mut c));0", "B004"),
        ("let p=Counter.new(1).peek();deref p", "B003"),
        (
            "let c=Counter.new(1);let p=c.peek['static]();deref p",
            "B003",
        ),
        (
            "var c=Counter.new(1);let r=mut c;let p=ref r;p.bump(1);0",
            "B004",
        ),
        (
            "var c=Counter.new(1);let r=mut c;Counter.slot(mut r);0",
            "B004",
        ),
        ("var c=Counter.new(1);let r=ref c;r.bump(1);0", "B004"),
        (
            "var c=Counter.new(1);var r=mut c;let p=mut r;Counter.slot(p);p.inspect()",
            "B001",
        ),
        (
            "var c=Counter.new(1);let p=c.peek();c.add(1);deref p",
            "B002",
        ),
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
            "{declarations}\nimpl Counter{{fn bad['a]({parameter})->ref[a] I64{{ref self.value}}}}\nfn main()->I64{{0}}"
        );
        assert_eq!(vero::check_source(&source).err().unwrap().code, "B003");
    }
    for body in ["self.value=1", "self.bump(1)"] {
        let source = format!(
            "{declarations}\nimpl Counter{{fn wrong['a](self:ref[a] Counter)->void{{{body}}}}}\nfn main()->I64{{0}}"
        );
        assert_eq!(vero::check_source(&source).err().unwrap().code, "B004");
    }
}

#[test]
fn native_methods_use_existing_calls_borrows_slots_and_owned_cleanup() {
    let directory = Directory::new();
    directory.write(
        "counter.vro",
        include_str!("../fixtures/methods/native_methods_use_existing_calls_borrows_slots_and_owned_cleanup.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/methods/native_methods_use_existing_calls_borrows_slots_and_owned_cleanup-2.vro"),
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
