mod support;

use std::process::Command;
use support::{Directory, expect};

const TYPES: &str = r#"
enum Pick['data]{Empty,Full(&'data mut I64)}
fn read['data](move value:Pick['data])->I64{match move value{Pick.Empty=>{0},Pick.Full(p)=>{*p}}}
fn inspect['slot,'data](value:&'slot Pick['data])->I64{match *value{Pick.Empty=>{0},Pick.Full(p)=>{**p}}}
fn child['slot,'data](move value:&'slot mut Pick['data])->Pick['data]{match mut *value{Pick.Empty=>{Pick.Empty},Pick.Full(p)=>{Pick.Full(&mut **p)}}}
fn install['slot,'data](move value:&'slot mut Pick['data],move parent:&'data mut I64)->Pick['data]{let old=replace(*value,Pick.Full(move parent));let _=move old;child(move value)}
fn rebind['slot,'data](move mut original:&'slot mut Pick['data],move other:&'slot mut Pick['data])->Pick['data]{original=move other;child(move original)}
fn result_child['slot,'data](move value:&'slot mut Result[&'data mut I64,IoError])->Pick['data]{match mut *value{Ok(p)=>{Pick.Full(&mut **p)},Err(_)=>{Pick.Empty}}}
enum Pointer['slot,'data]{Empty,Full(&'slot mut Pick['data])}
fn deep['slot,'data](move value:Pointer['slot,'data])->Pick['data]{match move value{Pointer.Empty=>{Pick.Empty},Pointer.Full(p)=>{child(move p)}}}
fn touch['outer,'slot,'data](move value:&'outer mut Pointer['slot,'data])->Unit{}
fn increment_choice['data](mut left:Pick['data],mut right:Pick['data],first:Bool)->Unit{let selected=if first{&mut left}else{&mut right};match mut *selected{Pick.Empty=>{},Pick.Full(p)=>{**p=**p+1}}}
"#;

#[test]
fn referenced_payloads_preserve_original_slots_and_displaced_children() {
    for body in [
        "var empty:Pick['static]=Pick.Empty;read(child(&mut empty))+inspect(&empty)",
        "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);let _=read(move selected);inspect(&value)",
        "var n=7;var value:Pick=Pick.Empty;let selected=install(&mut value,&mut n);let _=read(move selected);inspect(&value)",
        "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);let old=replace(value,Pick.Empty);let _=move old;inspect(&value)+read(move selected)",
        "var n=1;var m=2;var left=Pick.Full(&mut n);var right=Pick.Full(&mut m);let selected=rebind(&mut left,&mut right);let independent=inspect(&left);independent+read(move selected)",
        "var n=7;var value:Result[&mut I64,IoError]=Ok(&mut n);read(result_child(&mut value))",
        "var empty:Pick['static]=Pick.Empty;read(deep(Pointer.Full(&mut empty)))",
        "var n=7;var value=Pick.Full(&mut n);read(deep(Pointer.Full(&mut value)))",
    ] {
        kero::check_source(&format!("{TYPES}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for body in [
        "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);let parent=inspect(&value);parent+read(move selected)",
        "var n=7;var value:Pick=Pick.Empty;let selected=install(&mut value,&mut n);let parent=inspect(&value);parent+read(move selected)",
        "var n=1;var m=2;var left=Pick.Full(&mut n);var right=Pick.Full(&mut m);let selected=rebind(&mut left,&mut right);let parent=inspect(&right);parent+read(move selected)",
        "var n=1;var m=2;var value:Pick=Pick.Empty;let first=install(&mut value,&mut n);let second=install(&mut value,&mut m);read(move first)+read(move second)",
    ] {
        let error = kero::check_source(&format!("{TYPES}\nfn main()->I64{{{body}}}"))
            .err()
            .expect("live children suspend conflicting referenced parents");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

#[test]
fn readonly_and_missing_ancestor_data_cannot_supply_exclusive_payload_access() {
    for (declaration, body, code) in [
        (
            "fn bad['slot,'data](value:&'slot Pick['data])->Unit{match mut *value{Pick.Empty=>{},Pick.Full(p)=>{**p=9}}}",
            "0",
            "B004",
        ),
        (
            "fn bad['slot,'data](move value:&'slot mut Pick['data])->Unit{match *value{Pick.Empty=>{},Pick.Full(p)=>{**p=9}}}",
            "0",
            "B004",
        ),
        (
            "fn ghost()->&'static mut Pick['static]{ghost()}",
            "read(child(ghost()))",
            "B002",
        ),
        (
            "fn ghost()->Pick['static]{ghost()}",
            "var value=ghost();read(child(&mut value))",
            "B002",
        ),
        (
            "fn ghost()->Pick['static]{ghost()}",
            "var value=ghost();var outer=Pointer.Full(&mut value);touch(&mut outer);0",
            "B002",
        ),
        (
            "fn bad['slot,'data](move value:&'slot mut Result[&'data mut I64,IoError])->Result[&'data mut I64,IoError]{let p=(*value)?;Ok(move p)}",
            "0",
            "B001",
        ),
    ] {
        let error =
            kero::check_source(&format!("{TYPES}\n{declaration}\nfn main()->I64{{{body}}}"))
                .err()
                .expect("referenced sums do not confer missing DATA or writable ownership");
        assert_eq!(error.code, code, "{}", error.message);
    }
}

#[test]
fn finite_descriptor_choices_waive_only_their_current_reflexive_holder() {
    let pair = "struct Pair['a]{left:&'a mut I64,right:&'a mut I64}";
    kero::check_source(&format!("{pair}\nfn main()->I64{{var a=1;var b=2;var pair=Pair{{left:&mut a,right:&mut b}};let selected=if true{{&mut pair.left}}else{{&mut pair.right}};**selected=3;*pair.left+*pair.right}}" )).unwrap();
    for body in [
        "var n=1;let parent=&mut n;let child=&mut *parent;var pair=Pair{left:move parent,right:move child};let selected=if true{&mut pair.left}else{&mut pair.right};**selected=3;*pair.right",
        "var a=1;var b=2;var pair=Pair{left:&mut a,right:&mut b};let selected=if true{&mut pair.left}else{&mut pair.right};take(&mut **selected,{**selected=3;0})",
    ] {
        let error = kero::check_source(&format!(
            "{pair}\nfn take(move p:&mut I64,n:I64)->I64{{*p+n}}\nfn main()->I64{{{body}}}"
        ))
        .err()
        .expect("a holder choice cannot waive cross-candidate conflicts or reservations");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
    // Ambiguous finite destruction checks payloads as alternatives. The input
    // objects' tags stay unknown; choosing one does not refine every owner.
    kero::check_source(r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(mut self:Edit['a])->Unit{*self.value=*self.value+1}}
enum Work['a]{Empty,Left(Edit['a]),Right(Edit['a])}
fn clear['a](first:Bool,mut left:Work['a],mut right:Work['a])->Unit{let dest=if first{&mut left}else{&mut right};*dest=Work.Empty}
fn main()->I64{0}
"#).unwrap();
}

const CLEANUP: &str = r#"
struct Watch['slot,'data]{target:&'slot mut Pick['data]}
impl['slot,'data] Drop for Watch['slot,'data]{fn drop(mut self:Watch['slot,'data])->Unit{match mut *self.target{Pick.Empty=>{},Pick.Full(p)=>{**p=**p+1}}}}
struct Clear['slot,'data]{target:&'slot mut Pick['data]}
impl['slot,'data] Drop for Clear['slot,'data]{fn drop(mut self:Clear['slot,'data])->Unit{let old=replace(*self.target,Pick.Empty);let _=move old}}
struct Pending['outer,'slot,'data]{target:&'outer mut Pointer['slot,'data]}
impl['outer,'slot,'data] Drop for Pending['outer,'slot,'data]{fn drop(mut self:Pending['outer,'slot,'data])->Unit{}}
"#;

#[test]
fn referenced_payload_cleanup_checks_nested_dependencies_even_for_empty_hooks() {
    for (declaration, body) in [
        (
            "",
            "var n=7;var value=Pick.Full(&mut n);let selected=child(&mut value);{let watch=Watch{target:&mut value}};read(move selected)",
        ),
        (
            "fn ghost()->Pick['static]{ghost()}",
            "var value=ghost();var outer=Pointer.Full(&mut value);let pending=Pending{target:&mut outer};0",
        ),
    ] {
        let error = kero::check_source(&format!(
            "{TYPES}\n{CLEANUP}\n{declaration}\nfn main()->I64{{{body}}}"
        ))
        .err()
        .expect("implicit cleanup retains ancestor validity and parent suspension");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{TYPES}
{CLEANUP}
fn main()->I64{{
    var empty:Pick['static]=Pick.Empty
    {{let watch=Watch{{target:&mut empty}}}}
    var n=7
    var value=Pick.Full(&mut n)
    {{let watch=Watch{{target:&mut value}}}}
    let _=print_i64(inspect(&value))
    {{let clear=Clear{{target:&mut value}}}}
    let _=print_i64(inspect(&value))
    let _=print_i64(n)
    0
}}
"#
        ),
        "referenced-exclusive-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"8\n0\n8\n",
        b"",
    );
}

#[test]
fn mutable_arguments_lend_current_cleanup_slots_not_readonly_snapshots() {
    let directory = Directory::new();
    let binary=directory.build(r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(mut self:Edit['a])->Unit{*self.value=*self.value+1}}
enum Work['a]{Empty,Left(Edit['a]),Right(Edit['a])}
fn noop['a](mut left:Work['a],mut right:Work['a])->Unit{}
fn main()->I64{
    var n=0
    var m=10
    {var left=Work.Left(Edit{value:&mut n});var right=Work.Right(Edit{value:&mut m});noop(left,right)}
    let _=print_i64(n)
    let _=print_i64(m)
    0
}
"#,"mutable-cleanup-argument-slots");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n11\n", b"");
}

#[test]
fn native_referenced_payloads_install_and_rebind_without_retargeting_children() {
    let directory = Directory::new();
    let binary = directory.build(&format!(r#"
{TYPES}
fn increment['data](move value:Pick['data])->Unit{{match move value{{Pick.Empty=>{{}},Pick.Full(p)=>{{*p=*p+1}}}}}}
fn main()->I64{{
    var empty:Pick['static]=Pick.Empty
    let _=print_i64(read(child(&mut empty)))
    let _=print_i64(inspect(&empty))
    var n=7
    var value:Pick=Pick.Empty
    let first=install(&mut value,&mut n)
    increment(move first)
    let _=print_i64(inspect(&value))
    let old_child=child(&mut value)
    let old=replace(value,Pick.Empty)
    let _=move old
    increment(move old_child)
    let _=print_i64(n)
    var a=1
    var b=2
    var left=Pick.Full(&mut a)
    var right=Pick.Full(&mut b)
    let selected=rebind(&mut left,&mut right)
    let _=print_i64(inspect(&left))
    increment(move selected)
    let _=print_i64(inspect(&right))
    var c=3
    var result:Result[&mut I64,IoError]=Ok(&mut c)
    increment(result_child(&mut result))
    let _=print_i64(read(result_child(&mut result)))
    var failed:Result[&'static mut I64,IoError]=Err(IoError.Read)
    let _=print_i64(read(result_child(&mut failed)))
    increment_choice(left,right,true)
    increment_choice(left,right,false)
    let _=print_i64(inspect(&left))
    let _=print_i64(inspect(&right))
    0
}}
"#), "referenced-exclusive-payloads");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n8\n9\n1\n3\n4\n0\n2\n4\n",
        b"",
    );
}
