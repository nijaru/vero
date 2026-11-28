use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn conditional_copy_validation_reuses_shared_stored_type_templates() {
    // Each level has two identical stored types. Marker validation must traverse
    // the type DAG, not expand the exponentially larger hypothetical value tree.
    let mut source = String::from("@derive(Copy) struct Leaf[T]{value:T}\n");
    let mut previous = String::from("Leaf");
    for level in 0..24 {
        let name = format!("Level{level}");
        source.push_str(&format!(
            "@derive(Copy) struct {name}[T]{{left:{previous}[T],right:{previous}[T]}}\n"
        ));
        previous = name;
    }
    source.push_str("fn main()->i64{0}");
    check_source(&source).unwrap();
}

#[test]
fn nominal_arguments_determine_copy_drop_inhabitation_and_must_use() {
    for source in [
        "@derive(Copy) struct Hold[T]{value:T}\nfn main()->i64{let a=Hold[i64]{value:7};let b=a;a.value+b.value}",
        "@derive(Copy) struct Hold[T]{value:T}\nfn main()->i64{let a:Hold[_]=Hold{value:7};let b=a;a.value+b.value}",
        "struct Hold[T]{value:T}\nfn use8(x:Hold[u8])->void{}\nfn main()->i64{let a=Hold{value:7};use8(a);0}",
        "struct Hold[T]{value:T}\nfn use8(x:Hold[List[u8]])->void{}\nfn main()->i64{let a=Hold{value:List[_].new()};use8(a);0}",
        "enum Maybe[T]{Some(T),None}\nfn f(x:Maybe[never])->i64{match x{Maybe[never].None=>{1}}}\nfn main()->i64{f(Maybe[never].None)}",
        "@derive(Copy) struct Hold[T:Copy]{value:T}\nfn main()->i64{let a=Hold[i64]{value:7};let b=a;a.value+b.value}",
        "@derive(Copy) struct Empty[T]{}\nfn main()->i64{let a=Empty[Bytes]{};let b=a;let _=a;let _=b;0}",
        "struct Hold[T]{value:T}\nfn main()->i64{Hold[Result[i64,i64]]{value:Ok(7)};0}",
        "struct Phantom[T]{}\nfn main()->i64{let _=Phantom[List[mut[static] ref[static] i64]]{};0}",
        "struct Phantom[T]{}\nfn main()->i64{let _=Phantom[List[mut[static] mut[static] i64]]{};0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (code, source) in [
        (
            "B001",
            "struct Hold[T]{value:T}\nfn main()->i64{let a=Hold[Bytes]{value:Bytes.new()};let b=a;a.value.len();let _=b;0}",
        ),
        (
            "T001",
            "struct Hold[T:Copy]{value:T}\nfn f(x:Hold[Bytes])->void{}\nfn main()->i64{0}",
        ),
        (
            "B001",
            "struct Hold[T]{value:T}\nstruct Guard{}\nimpl Drop for Guard{fn drop(self:mut Guard)->void{}}\nfn main()->i64{let a=Hold[Guard]{value:Guard{}};let b=a;let _=a;let _=b;0}",
        ),
        (
            "T003",
            "@must_use\nstruct Empty[T]{}\nfn main()->i64{Empty[i64]{};0}",
        ),
        (
            "T001",
            "struct Empty[T]{}\nfn main()->i64{let _=Empty[_]{};0}",
        ),
        (
            "T001",
            "struct Hold[T]{value:T}\nfn main()->i64{let _:Hold[u8]=Hold[i64]{value:7};0}",
        ),
        (
            "T010",
            "struct Phantom[T]{}\nfn main()->i64{let _=Phantom[List[ref[static] mut[static] i64]]{};0}",
        ),
        (
            "T001",
            "struct Wrap{item:Outer[Bytes]}\nstruct Outer[T]{item:Gate[T]}\nstruct Gate[T:Copy]{}\nfn main()->i64{0}",
        ),
        (
            "T010",
            "struct Node[T]{next:List[Node[T]]}\nfn main()->i64{0}",
        ),
        (
            "T010",
            "struct Hold[T]{value:T}\nstruct Node[T]{value:Hold[Node[T]]}\nfn main()->i64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
    check_source(
        "struct Hold[T]{value:T}\nimpl Hold[i64]{fn get(self:ref Hold[i64])->ref i64{ref self.value}}\nfn main()->i64{0}",
    )
    .unwrap();
}

#[test]
fn closed_and_inferred_nominal_arguments_share_the_size_preflight() {
    let mut declarations = String::from("struct Phantom[A,B]{}\ntype T0=i64\n");
    for index in 1..=14 {
        declarations.push_str(&format!(
            "type T{index}=Result[T{},T{}]\n",
            index - 1,
            index - 1
        ));
    }
    check_source(&format!(
        "{declarations}fn main()->i64{{let _=Phantom[T13,T13]{{}};0}}"
    ))
    .unwrap();
    for application in ["Phantom[T14,T14]{}", "Phantom[T14,T14]=Phantom[_,_]{}"] {
        let source = if application.contains('=') {
            format!("{declarations}fn main()->i64{{let _:{application};0}}")
        } else {
            format!("{declarations}fn main()->i64{{let _={application};0}}")
        };
        assert_eq!(check_source(&source).err().unwrap().code, "T010");
    }
}

#[test]
fn parameterized_declaration_classification_preserves_shared_dags() {
    for reference in ["", "ref[static] "] {
        let mut source = String::from("struct R0[T]{a:i64,b:i64}\n");
        for index in 1..24 {
            source.push_str(&format!(
                "struct R{index}[T]{{a:{reference}R{}[T],b:{reference}R{}[T]}}\n",
                index - 1,
                index - 1
            ));
        }
        source.push_str("fn main()->i64{0}");
        check_source(&source).unwrap();
    }
}

#[test]
fn nominal_fields_preserve_borrowing_and_exclusive_authority() {
    check_source("struct Hold[T]{value:T}\nfn forward[origin a](x:Hold[mut[a] i64])->Hold[mut[a] i64]{x}\nfn main()->i64{var n=1;let h=forward(Hold[mut i64]{value:mut n});deref h.value=7;n}").unwrap();
    for (code, source) in [
        (
            "B002",
            "struct Hold[T]{value:T}\nfn main()->i64{var n=1;let h=Hold[mut i64]{value:mut n};n=2;deref h.value}",
        ),
        (
            "B003",
            "struct Hold[T]{value:T}\nfn bad()->Hold[ref[static] i64]{let n=1;Hold[ref[static] i64]{value:ref n}}\nfn main()->i64{0}",
        ),
        (
            "B004",
            "struct Hold[T]{value:T}\nfn bad[origin a](h:ref Hold[mut[a] i64])->void{deref h.value=2}\nfn main()->i64{0}",
        ),
        (
            "B002",
            "struct Hold[T]{value:T}\nstruct Guard[origin a]{v:ByteView[origin a]}\nimpl[origin a] Drop for Guard[origin a]{fn drop(self:mut Guard[origin a])->void{let _=print_int(self.v.len())}}\nfn main()->i64{var b=Bytes.new();let h=Hold[Guard]{value:Guard{v:b.view()}};b.push(65).unwrap();0}",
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
    for referent in ["ref[a] i64", "mut[a] i64"] {
        check_source(&format!(
            "struct R[origin a]{{items:List[mut[a] {referent}]}}\nfn main()->i64{{0}}"
        ))
        .unwrap();
    }
    for (declarations, message) in [
        (
            "struct R[origin a]{items:List[ref[a] mut[a] i64]}",
            "through collection elements",
        ),
        (
            "struct R[origin a,T]{items:List[mut[a] T]}",
            "through collection elements",
        ),
        (
            "struct Hidden[origin a]{p:mut[a] i64}\nstruct R[origin a,origin b]{items:List[ref[a] Hidden[origin b]]}",
            "through collection elements",
        ),
        (
            "struct Mixed[origin a,T]{value:mut[a] i64,item:T}\nstruct R[origin a,T]{items:List[Mixed[origin a,T]]}",
            "unknown owned payloads needs general recovery",
        ),
    ] {
        let source = format!("{declarations}\nfn main()->i64{{0}}");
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
        include_str!("../fixtures/generic_data/native_instances_use_actual_layout_and_ordered_owned_cleanup.vro"),
        "generic-data",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"18446744073709551615\n7\n9\n1\n2\n3\n",
        b"",
    );
}
