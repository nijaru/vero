mod support;

use std::process::Command;
use support::{Directory, expect};

const HEADER: &str = "fn set_to(slot:&mut I64,value:I64)->Unit{*slot=value}\nfn pair(a:&mut I64,b:&mut I64)->Unit{*a=1;*b=2}";

#[test]
fn only_immediate_addresses_defer_exclusive_activation() {
    for body in [
        "set_to(&mut n,n+1);n",
        "set_to((&mut n),n+1);n",
        "let view=&n;set_to(&mut n,*view+1);n",
        "let p=&mut n;set_to(&mut *p,*p+1);*p",
        "var p=&mut n;set_to(&mut *p,{p=&mut m;*p});n+m",
        "var p=&mut n;let outer=&mut p;set_to(&mut **outer,**outer+1);n",
        "var p=&mut n;let outer=&mut p;pair(&mut **outer,&mut m);n+m",
        "set_to(&mut n,loop{break n+1});n",
        "set_to(&mut n,loop{var other=1;set_to(&mut other,{break n+2})});n",
        "var p=&mut n;set_to(&mut *p,{if true{p=&mut m};3});let v=*p;n+v",
    ] {
        let source = format!("{HEADER}\nfn main()->I64{{var n=7;var m=9;{body}}}");
        vero::check_source(&source).unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for body in [
        "let p=&mut n;set_to(p,n+1);n",
        "let p=&mut n;set_to(&mut n,*p+1);n",
        "set_to(&mut n,{n=3;4});n",
        "set_to(&mut n,{set_to(&mut n,3);4});n",
        "set_to(&mut n,loop{n=3;break 4});n",
        "set_to({&mut n},n+1);n",
        "set_to(if true{&mut n}else{&mut n},n+1);n",
        "pair(&mut n,&mut n);n",
        "let view=&n;set_to(&mut n,0);*view",
        "let child=&mut n;set_to(&mut n,0);*child",
        "var p=&mut n;let outer=&mut p;set_to(&mut **outer,{*outer=&mut m;1});n",
    ] {
        let source = format!("{HEADER}\nfn main()->I64{{var n=7;var m=9;{body}}}");
        let error = vero::check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "B002", "{body}: {error:?}");
    }
    let source = format!(
        "{HEADER}\nfn identity(p:&mut I64)->&mut I64{{p}}\nfn main()->I64{{var n=7;set_to(identity(&mut n),n+1);n}}"
    );
    assert_eq!(
        vero::check_source(&source)
            .err()
            .expect("returned reference is actual")
            .code,
        "B002"
    );
}

#[test]
fn builtin_receivers_share_the_reservation_lifecycle() {
    for body in [
        "var values:List[U64]=list();values.push(values.len());I64.from(values.at(0))",
        "var bytes=bytes();bytes.push(7);bytes.set(0,bytes.at(0)+1);I64.from(bytes.at(0))",
        "var bytes=bytes();let view=bytes.view();bytes.push(U8.from(view.len()));I64.from(bytes.len())",
        "var bytes=bytes();let p=&mut bytes;p.push(U8.from(p.len()));I64.from(p.len())",
        "var bytes=bytes();let p=&mut bytes;p.push({return 8})",
    ] {
        vero::check_source(&format!("fn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (body, code) in [
        (
            "var bytes=bytes();let view=bytes.view();bytes.push(1);I64.from(view.len())",
            "B002",
        ),
        ("var bytes=bytes();bytes.push({bytes.push(1);2});0", "B002"),
        (
            "var bytes=bytes();(&mut bytes).push(U8.from(bytes.len()));0",
            "B002",
        ),
        ("var bytes=bytes();let p=&bytes;p.push(1);0", "B004"),
    ] {
        let error = vero::check_source(&format!("fn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {error:?}");
    }
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn escape()->I64{var values:List[U64]=list();values.push({return 9})}
fn main()->I64{
    var values:List[U64]=list();values.push(values.len());values.push(values.len());
    let _=print_u64(values.at(0));let _=print_u64(values.at(1));
    var bytes=bytes();bytes.push(7);bytes.set(0,bytes.at(0)+1);
    let _=print_u64(U64.from(bytes.at(0)));
    let view=bytes.view();bytes.push(U8.from(view.len()));
    let _=print_u64(bytes.len());let _=print_i64(escape());0
}
"#,
        "builtin-reservations",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n1\n8\n2\n9\n",
        b"",
    );
}

#[test]
fn native_activation_captures_addresses_and_cancels_before_crossed_cleanup() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"{HEADER}
struct Cell{{value:I64}}
impl Cell{{fn set(self:&mut Cell,value:I64)->Unit{{self.value=value}}}}
struct Guard['data]{{slot:&'data mut I64,tag:I64}}
impl['data] Drop for Guard['data]{{fn drop(self:&mut Guard['data])->Unit{{*self.slot=self.tag;let _=print_i64(self.tag)}}}}
struct Token{{tag:I64}}
impl Drop for Token{{fn drop(self:&mut Token)->Unit{{let _=print_i64(self.tag)}}}}
fn consume['data](prefix:Token,guard:&mut Guard['data],value:I64)->Unit{{*guard.slot=value}}
fn abandoned()->I64{{var n=1;var guard=Guard{{slot:&mut n,tag:20}};consume(Token{{tag:21}},&mut guard,{{return 5}})}}
fn branch(change:Bool)->I64{{var n=7;var m=9;var p=&mut n;set_to(&mut *p,{{if change{{p=&mut m}};3}});let v=*p;n+v}}
fn main()->I64{{
    var n=7;set_to(&mut n,n+1);let _=print_i64(n);
    let p=&mut n;set_to(&mut *p,*p+1);let _=print_i64(*p);
    var m=4;var selected=&mut n;
    set_to(&mut *selected,{{selected=&mut m;*selected+1}});
    let _=print_i64(n);let _=print_i64(*selected);
    var cell=Cell{{value:10}};cell.set(cell.value+1);let _=print_i64(cell.value);
    let _=print_i64(abandoned());
    set_to(&mut n,loop{{break n+1}});let _=print_i64(n);
    set_to(&mut n,loop{{var other=1;set_to(&mut other,{{break n+2}})}});let _=print_i64(n);
    let _=print_i64(branch(true));let _=print_i64(branch(false));
    0
}}
"#),"reservations");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"8\n9\n5\n4\n11\n21\n20\n5\n6\n8\n12\n6\n",
        b"",
    );
}
