mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn declarations_freeze_access_and_check_unused_bodies() {
    for source in [
        "fn id[T](value:T)->T{value}\nfn main()->I64{id(7)}",
        "fn ignored[T:Copy](value:T)->Unit{value;}\nfn main()->I64{0}",
        "fn inspect[T](value:&T)->Unit{}\nfn main()->I64{let data=bytes();inspect(&data);I64.from(data.len())}",
        "fn id[T](value:T)->T{value}\nfn main()->I64{let n:U8=id(7);I64.from(n)}",
        "fn id[T](value:T)->T{value}\nfn main()->I64{let n=id[_](7);I64.from(n)}",
        "struct Pair[T]{first:T,second:T}\nfn dup[T:Copy](value:T)->Pair[T]{Pair[T]{first:value,second:value}}\nfn main()->I64{let p=dup(7);p.first+p.second}",
        "fn copied[T:Copy](value:T,n:I64)->I64{n}\nfn main()->I64{var n=1;copied(n,{n=2;0})}",
        "fn reference[T,'a](value:&'a T)->&'a T{value}\nfn main()->I64{let n=7;*reference[I64,'_](&n)}",
        "fn reference[T](value:&T)->&T{value}\nfn main()->I64{var n=7;let parent=&mut n;let nested=reference(&parent);**nested}",
        "fn reference[T](value:&T)->&T{value}\nfn copied[T:Copy](value:&T)->T{*value}\nfn main()->I64{let n:I64=7;copied(reference(&n))}",
        "fn reference[T](value:&T)->&T{value}\nfn forward[T](value:&T)->&T{reference(value)}\nfn main()->I64{let n=7;*forward(&n)}",
        "fn reference[T](value:&T)->&T{value}\nfn inspected_id[T](value:T)->T{let _=reference(&value);value}\nfn main()->I64{inspected_id(7)}",
        "struct Hold[T,'a]{p:&'a T}\nfn reference[T](value:&T)->&T{value}\nfn wrap[T](v:&T)->&T{let h:Hold[T,'_]=Hold{p:v};reference(h.p)}\nfn main()->I64{let n=7;*wrap(&n)}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (code, source) in [
        (
            "B002",
            "fn read[T](value:&T,n:I64)->I64{n}\nfn main()->I64{var n=1;read(&n,{n=2;0})}",
        ),
        (
            "T001",
            "fn wrong[T](left:T,right:T)->T{left+right}\nfn main()->I64{0}",
        ),
        // A concrete Copy instance cannot recheck a declaration's chosen Move.
        (
            "B001",
            "fn duplicate[T](value:T)->T{let other=value;value}\nfn main()->I64{duplicate[I64](7)}",
        ),
        (
            "T001",
            "struct Pair[T]{first:T,second:T}\nfn dup[T:Copy](value:T)->Pair[T]{Pair[T]{first:value,second:value}}\nfn main()->I64{let _=dup(bytes());0}",
        ),
        ("T001", "fn erased[T]()->I64{0}\nfn main()->I64{erased()}"),
        (
            "T001",
            "fn id[T](value:T)->T{value}\nfn main()->I64{id['static](7)}",
        ),
        (
            "T010",
            "fn discarded[T](value:T)->Unit{}\nfn main()->I64{0}",
        ),
        (
            "T010",
            "fn growing[T](value:T)->Unit{growing[List[T]](list())}\nfn main()->I64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn whole_transport_retains_suspension_and_cleanup_dependencies() {
    check_source("fn id[T](value:T)->T{value}\nfn main()->I64{var n=1;let parent=&mut n;let child=&*parent;let relocated=id(move parent);let _=print_i64(*child);*relocated=9;n}").unwrap();
    for (code, source) in [
        (
            "B002",
            "fn id[T](value:T)->T{value}\nfn main()->I64{var n=1;let parent=&mut n;let child=&*parent;let relocated=id(move parent);*relocated=9;*child}",
        ),
        (
            "B002",
            "fn id[T](value:T)->T{value}\nstruct Guard['a]{view:ByteView['a]}\nimpl['a] Drop for Guard['a]{fn drop(self:&mut Guard['a])->Unit{let _=print_u64(self.view.len())}}\nfn main()->I64{var b=bytes();let guard=id(Guard{view:b.view()});b.push(65);0}",
        ),
        (
            "B004",
            "fn reference[T](value:&T)->&T{value}\nfn main()->I64{var n=1;let parent=&mut n;let readonly=reference(&parent);**readonly=9;0}",
        ),
        (
            "B003",
            "fn reference[T](value:&T)->&T{value}\nfn escaped()->&'static I64{let n=1;reference(&n)}\nfn main()->I64{0}",
        ),
        (
            "B003",
            "fn reference[T](value:&T)->&T{value}\nfn escaped[T](value:T)->&'static T where T:'static{reference(&value)}\nfn main()->I64{0}",
        ),
        (
            "T001",
            "type Erase['a,T]=I64 where T:'a\nfn bad[T](value:T)->T{let x:Erase['static,T]=0;let _=x;value}\nfn main()->I64{0}",
        ),
        (
            "T001",
            "fn requires_static[T](value:&T)->&'static T where T:'static{loop{}}\nfn bad[T](value:&T)->I64{let r=requires_static(value);let _=&*r;0}\nfn main()->I64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn declaration_routes_preserve_same_type_occurrences_and_original_slots() {
    let pack = "struct Pair[T]{left:T,right:T}\nfn relay[T](a:T,b:T)->Pair[T]{pack(a,b)}\nfn pack[T](a:T,b:T)->Pair[T]{Pair[T]{left:a,right:b}}";
    for (body, code) in [
        (
            "let _=print_i64(*child);*pair.left=7;*pair.right=9;x+y",
            None,
        ),
        ("*pair.left=7;*child", Some("B002")),
    ] {
        // Main and relay precede the callee: routing cannot depend on source order.
        let source = format!(
            "fn main()->I64{{var x=1;var y=2;let parent=&mut x;let child=&*parent;let pair=relay(move parent,&mut y);{body}}}\n{pack}"
        );
        let result = check_source(&source);
        if let Some(code) = code {
            assert_eq!(
                result
                    .err()
                    .unwrap_or_else(|| panic!("accepted {source}"))
                    .code,
                code,
                "{source}"
            );
        } else {
            result.unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        }
    }
    let exchange = "fn exchange[T](slot:&mut T,incoming:T)->T{replace(*slot,incoming)}";
    for (body, code) in [
        ("let _=print_i64(*child);*old=7;*parent=9;x+y", None),
        ("*old=7;*child", Some("B002")),
    ] {
        let source = format!(
            "fn main()->I64{{var x=1;var y=2;var parent=&mut x;let child=&*parent;let old=exchange(&mut parent,&mut y);{body}}}\n{exchange}"
        );
        let result = check_source(&source);
        if let Some(code) = code {
            assert_eq!(
                result
                    .err()
                    .unwrap_or_else(|| panic!("accepted {source}"))
                    .code,
                code,
                "{source}"
            );
        } else {
            result.unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        }
    }
}

#[test]
fn native_instances_preserve_physical_types_and_transferred_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn id[T](value:T)->T { value }
fn reference[T](value:&T)->&T { value }
fn forward[T](value:&T)->&T { reference(value) }
fn inspected_id[T](value:T)->T { let _=reference(&value);value }
struct Pair[T] { left:T, right:T }
fn relay[T](left:T,right:T)->Pair[T] { pack(left,right) }
fn pack[T](left:T,right:T)->Pair[T] { Pair[T]{left:left,right:right} }
fn exchange[T](slot:&mut T,incoming:T)->T { replace(*slot,incoming) }
struct Guard { tag:I64 }
impl Drop for Guard {
    fn drop(self:&mut Guard)->Unit { let _=print_i64(self.tag) }
}
fn main()->I64 {
    let small=inspected_id(id[U8](7))
    let wide=id[U64](18446744073709551615)
    let _=print_u64(wide)
    let _=print_i64(I64.from(small))
    var n=1
    let parent=id(&mut n)
    *parent=9
    let _=print_i64(*forward(&n))
    { let _=inspected_id(id(Guard{tag:99})) }
    var left=3
    var right=4
    var pointer=&mut left
    let child=&*pointer
    let old=exchange(&mut pointer,&mut right)
    let _=print_i64(*child)
    let pair=relay(old,move pointer)
    let _=print_i64(*pair.left)
    *pair.right=11
    let _=print_i64(*pair.right)
    0
}
"#,
        "generic-functions",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"18446744073709551615\n7\n9\n99\n3\n3\n11\n",
        b"",
    );
}
