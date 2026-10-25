mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn conditional_copy_validation_reuses_shared_stored_type_templates() {
    // Each level has two identical stored types. Marker validation must traverse
    // the type DAG, not expand the exponentially larger hypothetical value tree.
    let mut source = String::from("#[copy] struct Leaf[T]{value:T}\n");
    let mut previous = String::from("Leaf");
    for level in 0..24 {
        let name = format!("Level{level}");
        source.push_str(&format!(
            "#[copy] struct {name}[T]{{left:{previous}[T],right:{previous}[T]}}\n"
        ));
        previous = name;
    }
    source.push_str("fn main()->I64{0}");
    check_source(&source).unwrap();
}

#[test]
fn nominal_arguments_determine_copy_drop_inhabitation_and_must_use() {
    for source in [
        "#[copy] struct Hold[T]{value:T}\nfn main()->I64{let a=Hold[I64]{value:7};let b=a;a.value+b.value}",
        "#[copy] struct Hold[T]{value:T}\nfn main()->I64{let a:Hold[_]=Hold{value:7};let b=a;a.value+b.value}",
        "struct Hold[T]{value:T}\nfn use8(x:Hold[U8])->Unit{}\nfn main()->I64{let a=Hold{value:7};use8(a);0}",
        "struct Hold[T]{value:T}\nfn use8(x:Hold[List[U8]])->Unit{}\nfn main()->I64{let a=Hold{value:list()};use8(a);0}",
        "enum Maybe[T]{Some(T),None}\nfn f(x:Maybe[Never])->I64{match x{Maybe[Never].None=>{1}}}\nfn main()->I64{f(Maybe[Never].None)}",
        "#[copy] struct Hold[T:Copy]{value:T}\nfn main()->I64{let a=Hold[I64]{value:7};let b=a;a.value+b.value}",
        "#[copy] struct Empty[T]{}\nfn main()->I64{let a=Empty[Bytes]{};let b=a;let _=a;let _=b;0}",
        "struct Hold[T]{value:T}\nfn main()->I64{Hold[Result[I64,I64]]{value:Ok(7)};0}",
        "struct Phantom[T]{}\nfn main()->I64{let _=Phantom[List[&'static mut &'static I64]]{};0}",
        "struct Phantom[T]{}\nfn main()->I64{let _=Phantom[List[&'static mut &'static mut I64]]{};0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (code, source) in [
        (
            "B001",
            "struct Hold[T]{value:T}\nfn main()->I64{let a=Hold[Bytes]{value:bytes()};let b=a;a.value.len();let _=b;0}",
        ),
        (
            "T001",
            "struct Hold[T:Copy]{value:T}\nfn f(x:Hold[Bytes])->Unit{}\nfn main()->I64{0}",
        ),
        (
            "B001",
            "struct Hold[T]{value:T}\nstruct Guard{}\nimpl Drop for Guard{fn drop(self:&mut Guard)->Unit{}}\nfn main()->I64{let a=Hold[Guard]{value:Guard{}};let b=a;let _=a;let _=b;0}",
        ),
        (
            "T003",
            "#[must_use]\nstruct Empty[T]{}\nfn main()->I64{Empty[I64]{};0}",
        ),
        (
            "T001",
            "struct Empty[T]{}\nfn main()->I64{let _=Empty[_]{};0}",
        ),
        (
            "T001",
            "struct Hold[T]{value:T}\nfn main()->I64{let _:Hold[U8]=Hold[I64]{value:7};0}",
        ),
        (
            "T010",
            "struct Phantom[T]{}\nfn main()->I64{let _=Phantom[List[&'static &'static mut I64]]{};0}",
        ),
        (
            "T001",
            "struct Wrap{item:Outer[Bytes]}\nstruct Outer[T]{item:Gate[T]}\nstruct Gate[T:Copy]{}\nfn main()->I64{0}",
        ),
        (
            "T010",
            "struct Node[T]{next:List[Node[T]]}\nfn main()->I64{0}",
        ),
        (
            "T010",
            "struct Hold[T]{value:T}\nstruct Node[T]{value:Hold[Node[T]]}\nfn main()->I64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
    check_source(
        "struct Hold[T]{value:T}\nimpl Hold[I64]{fn get(self:&Hold[I64])->&I64{&self.value}}\nfn main()->I64{0}",
    )
    .unwrap();
}

#[test]
fn closed_and_inferred_nominal_arguments_share_the_size_preflight() {
    let mut declarations = String::from("struct Phantom[A,B]{}\ntype T0=I64\n");
    for index in 1..=14 {
        declarations.push_str(&format!(
            "type T{index}=Result[T{},T{}]\n",
            index - 1,
            index - 1
        ));
    }
    check_source(&format!(
        "{declarations}fn main()->I64{{let _=Phantom[T13,T13]{{}};0}}"
    ))
    .unwrap();
    for application in ["Phantom[T14,T14]{}", "Phantom[T14,T14]=Phantom[_,_]{}"] {
        let source = if application.contains('=') {
            format!("{declarations}fn main()->I64{{let _:{application};0}}")
        } else {
            format!("{declarations}fn main()->I64{{let _={application};0}}")
        };
        assert_eq!(check_source(&source).err().unwrap().code, "T010");
    }
}

#[test]
fn parameterized_declaration_classification_preserves_shared_dags() {
    for reference in ["", "&'static "] {
        let mut source = String::from("struct R0[T]{a:I64,b:I64}\n");
        for index in 1..24 {
            source.push_str(&format!(
                "struct R{index}[T]{{a:{reference}R{}[T],b:{reference}R{}[T]}}\n",
                index - 1,
                index - 1
            ));
        }
        source.push_str("fn main()->I64{0}");
        check_source(&source).unwrap();
    }
}

#[test]
fn nominal_fields_preserve_borrowing_and_exclusive_authority() {
    check_source("struct Hold[T]{value:T}\nfn forward['a](x:Hold[&'a mut I64])->Hold[&'a mut I64]{x}\nfn main()->I64{var n=1;let h=forward(Hold[&mut I64]{value:&mut n});*h.value=7;n}").unwrap();
    for (code, source) in [
        (
            "B002",
            "struct Hold[T]{value:T}\nfn main()->I64{var n=1;let h=Hold[&mut I64]{value:&mut n};n=2;*h.value}",
        ),
        (
            "B003",
            "struct Hold[T]{value:T}\nfn bad()->Hold[&'static I64]{let n=1;Hold[&'static I64]{value:&n}}\nfn main()->I64{0}",
        ),
        (
            "B004",
            "struct Hold[T]{value:T}\nfn bad['a](h:&Hold[&'a mut I64])->Unit{*h.value=2}\nfn main()->I64{0}",
        ),
        (
            "B002",
            "struct Hold[T]{value:T}\nstruct Guard['a]{v:ByteView['a]}\nimpl['a] Drop for Guard['a]{fn drop(self:&mut Guard['a])->Unit{let _=print_u64(self.v.len())}}\nfn main()->I64{var b=bytes();let h=Hold[Guard]{value:Guard{v:b.view()}};b.push(65);0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn collection_declarations_preserve_remaining_member_envelope_boundaries() {
    // Closed pointees admit Shared or Exclusive contents; shared shells and
    // unknown owned referents still lack a supported member interpretation.
    for referent in ["&'a I64", "&'a mut I64"] {
        check_source(&format!(
            "struct R['a]{{items:List[&'a mut {referent}]}}\nfn main()->I64{{0}}"
        ))
        .unwrap();
    }
    for (declarations, message) in [
        (
            "struct R['a]{items:List[&'a &'a mut I64]}",
            "through collection elements",
        ),
        (
            "struct R['a,T]{items:List[&'a mut T]}",
            "through collection elements",
        ),
        (
            "struct Hidden['a]{p:&'a mut I64}\nstruct R['a,'b]{items:List[&'a Hidden['b]]}",
            "through collection elements",
        ),
        (
            "struct Mixed['a,T]{value:&'a mut I64,item:T}\nstruct R['a,T]{items:List[Mixed['a,T]]}",
            "unknown owned payloads needs general recovery",
        ),
    ] {
        let source = format!("{declarations}\nfn main()->I64{{0}}");
        let error = check_source(&source)
            .err()
            .expect("exclusive Element dependency admitted");
        assert_eq!(error.code, "T010", "{error:?}");
        assert!(error.message.contains(message), "{error:?}");
        assert_eq!(
            error.span.start,
            source.rfind("struct R").unwrap(),
            "{error:?}"
        );
    }
}

#[test]
fn native_instances_use_actual_layout_and_ordered_owned_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Hold[T] { value:T }
enum Maybe[T] { Some(T), None }
struct Guard { tag:I64 }
impl Drop for Guard {
    fn drop(self:&mut Guard)->Unit { let _=print_i64(self.tag) }
}
fn forward['a](x:Hold[&'a mut I64])->Hold[&'a mut I64] { x }
fn main()->I64 {
    let small=Hold[U8]{value:7}
    let wide=Hold[U64]{value:18446744073709551615}
    let _=print_u64(wide.value)
    let _=print_i64(I64.from(small.value))
    var n=1
    let h=forward(Hold[&mut I64]{value:&mut n})
    *h.value=9
    let _=print_i64(n)
    {
        let a=Hold[Guard]{value:Guard{tag:1}}
        let b=a
        let _=b
    }
    {
        var list:List[Maybe[Hold[Guard]]]=list()
        list.push(Maybe[Hold[Guard]].Some(Hold[Guard]{value:Guard{tag:2}}))
        list.push(Maybe[Hold[Guard]].None)
        list.push(Maybe[Hold[Guard]].Some(Hold[Guard]{value:Guard{tag:3}}))
    }
    0
}
"#,
        "generic-data",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"18446744073709551615\n7\n9\n1\n2\n3\n",
        b"",
    );
}
