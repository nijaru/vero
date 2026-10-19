mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const HELPERS: &str = r#"
fn pass[T](values:List[T])->List[T]{values}
fn pack[T](value:T)->List[T]{var values:List[T]=list();values.push(value);pass(values)}
fn discard_packed[T](value:T)->Unit{let values=pack(value)}
fn empty[T]()->List[T]{list()}
fn empty_relay[T]()->List[T]{pass(empty[T]())}
"#;

const HELD: &str = r#"
struct Held['a]{value:&'a I64}
impl['a] Drop for Held['a]{fn drop(self:&mut Held['a])->Unit{let _=print_i64(*self.value)}}
"#;

#[test]
fn native_collection_transport_preserves_affine_values_borrows_and_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
{HELD}
fn relay[T](values:List[T])->Result[List[T],I64]{{Ok(pass(values))}}
fn through[T](values:List[T])->Result[List[T],I64]{{let items=relay(values)?;Ok(pass(items))}}
fn different[T,U](left:List[T],right:List[U])->List[T]{{left}}
struct Edit['a]{{counter:&'a mut I64}}
impl['a] Drop for Edit['a]{{fn drop(self:&mut Edit['a])->Unit{{*self.counter=*self.counter+1}}}}
fn main()->I64{{
    let left=7
    let right=9
    {{
        var values:List[Held]=list()
        values.push(Held{{value:&left}})
        values.push(Held{{value:&right}})
        match move through(values){{
            Ok(returned)=>{{let _=print_i64(I64.from(returned.len()))}},
            Err(error)=>{{}}
        }}
    }}
    {{
        var values:List[Bytes]=list()
        values.push(bytes())
        let returned=pass(values)
        let _=print_i64(I64.from(returned.len()))
    }}
    {{
        var values:List[Held]=empty_relay[Held]()
        values.push(Held{{value:&left}})
        let returned=pass(values)
    }}
    var count=0
    discard_packed(Edit{{counter:&mut count}})
    let _=print_i64(count)
    {{
        var other=9
        var first:List[Held]=list()
        first.push(Held{{value:&left}})
        var second:List[Held]=list()
        second.push(Held{{value:&other}})
        let kept=different(first,second)
        other=13
        let _=print_i64(other)
    }}
    0
}}
"#
        ),
        "family-collections",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n7\n9\n1\n7\n1\n9\n13\n7\n",
        b"",
    );
}

const MUTABLE: &str = r#"
fn inspect[T](values:&mut List[T])->Unit{}
fn inspect_again[T](values:&mut List[T])->Unit{inspect(values)}
fn inspect_repeatedly[T](values:&mut List[T])->Unit{
    var round=0
    while round<3{inspect_again(&mut *values);round=round+1}
}
fn inspect_other[T,U](values:&mut List[T],other:List[U])->Unit{inspect(values)}
fn append[T](values:&mut List[T],item:T)->Unit{values.push(item)}
fn exchange[T](values:&mut List[T],replacement:List[T])->List[T]{replace(values,replacement)}
fn append_both[T](left:&mut List[T],right:&mut List[T],x:T,y:T)->Unit{
    left.push(x);right.push(y)
}
fn select['a,T](left:&'a mut List[T],right:&'a mut List[T],first:Bool)->&'a mut List[T]{
    if first{left}else{right}
}
"#;

#[test]
fn native_mutable_collection_helpers_preserve_members_and_displaced_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
{MUTABLE}
{HELD}
fn main()->I64{{
    let left=7
    let right=9
    {{
        var values:List[Held]=list()
        inspect_again(&mut values)
        append(&mut values,Held{{value:&left}})
        append(&mut values,Held{{value:&right}})
        inspect_repeatedly(&mut values)
        let _=print_i64(I64.from(values.len()))
    }}
    {{
        var values=pack(Held{{value:&left}})
        let replacement=pack(Held{{value:&right}})
        let previous=exchange(&mut values,replacement)
        let _=print_i64(I64.from(values.len()))
        let _=print_i64(I64.from(previous.len()))
    }}
    {{
        var first:List[I64]=list()
        var second:List[I64]=list()
        append(select(&mut first,&mut second,true),3)
        append(select(&mut first,&mut second,false),4)
        let _=print_i64(first.at(0)+second.at(0))
    }}
    {{
        let a=7;let b=9;let c=11;let d=13
        let x=17;let y=19;let z=21;let w=23
        var first=pack(&a);var second=pack(&b)
        var third=pack(&c);var fourth=pack(&d)
        append_both(select(&mut first,&mut second,true),
            select(&mut third,&mut fourth,false),&x,&y)
        append_both(select(&mut first,&mut second,false),
            select(&mut third,&mut fourth,true),&z,&w)
        let _=print_i64(*first.at(1));let _=print_i64(*second.at(1))
        let _=print_i64(*third.at(1));let _=print_i64(*fourth.at(1))
    }}
    {{
        var independent=13
        var values=pack(Held{{value:&left}})
        inspect_other(&mut values,pack(Held{{value:&independent}}))
        independent=14
        let _=print_i64(independent)
    }}
    0
}}
"#
        ),
        "mutable-family-collections",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n7\n9\n1\n1\n7\n9\n7\n17\n21\n23\n19\n13\n14\n7\n",
        b"",
    );
}

#[test]
fn mutable_collection_helpers_retain_old_and_every_compatible_new_supplier() {
    for operation in [
        "inspect_repeatedly(&mut values)",
        "append(&mut values,Held{value:&right})",
        "let previous=exchange(&mut values,pack(Held{value:&right}))",
    ] {
        for changed in ["left", "right"] {
            if changed == "right" && operation.starts_with("inspect") {
                continue;
            }
            let source = format!(
                "{HELPERS}\n{MUTABLE}\n{HELD}\nfn main()->I64{{var left=7;var right=9;var values=pack(Held{{value:&left}});{operation};{changed}=13;0}}"
            );
            let error = check_source(&source)
                .err()
                .expect("mutable publication must retain its compatible backing loans");
            assert_eq!(error.code, "B002", "{source}\n{error:?}");
        }
    }
    // Two ambiguous reference arguments bypass selected-world execution. End
    // the unselected owners before the demanded read, so their stale summaries
    // cannot accidentally mask a missing scatter to the selected destinations.
    for (changed, demanded) in [("x", "first"), ("y", "third")] {
        let source = format!(
            r#"
{HELPERS}
{MUTABLE}
fn main()->I64{{
    let a=1;let b=2;let c=3;let d=4;var x=5;var y=6
    var first=pack(&a);var second=pack(&b)
    var third=pack(&c);var fourth=pack(&d)
    append_both(select(&mut first,&mut second,true),
        select(&mut third,&mut fourth,true),&x,&y)
    let _=second;let _=fourth
    {changed}=13
    *{demanded}.at(1)
}}
"#
        );
        let error = check_source(&source)
            .err()
            .expect("every possible destination must retain incoming loans");
        assert_eq!(error.code, "B002", "{source}\n{error:?}");
    }
    for body in [
        "append(&mut values,&9);*values.at(0)",
        "{let item=9;append(&mut values,&item)};*values.at(0)",
    ] {
        let source = format!("{MUTABLE}\nfn main()->I64{{var values:List[&I64]=list();{body}}}");
        let error = check_source(&source)
            .err()
            .expect("collection publication cannot retain a dying owner");
        assert_eq!(error.code, "B003", "{source}\n{error:?}");
    }
}

const PUBLISH: &str = r#"
struct Publish['slot,'data]{slot:&'slot mut &'data I64,item:&'data I64}
impl['slot,'data] Drop for Publish['slot,'data]{
    fn drop(self:&mut Publish['slot,'data])->Unit{*self.slot=self.item}
}
"#;

#[test]
fn publication_survives_opaque_collection_wrapping_and_destruction() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
{PUBLISH}
fn main()->I64{{
    let initial=7
    var item=9
    var slot=&initial
    let before=slot
    discard_packed(Publish{{slot:&mut slot,item:&item}})
    let _=print_i64(*before)
    let _=print_i64(*slot)
    item=10
    let _=print_i64(*before)
    0
}}
"#
        ),
        "collection-publication",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n7\n",
        b"",
    );
    for (code, body) in [
        (
            "B002",
            "let initial=7;var item=9;var slot=&initial;discard_packed(Publish{slot:&mut slot,item:&item});item=10;*slot",
        ),
        (
            "B003",
            "let initial=7;var slot=&initial;{let item=9;discard_packed(Publish{slot:&mut slot,item:&item})};*slot",
        ),
        (
            "B003",
            "let initial=7;var slot=&initial;discard_packed(Publish{slot:&mut slot,item:&9});*slot",
        ),
    ] {
        let source = format!("{HELPERS}\n{PUBLISH}\nfn main()->I64{{{body}}}");
        let error = check_source(&source)
            .err()
            .expect("published borrowing must outlive its continuing uses");
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn collection_results_retain_every_eligible_formal_supplier() {
    for changed in ["left", "right"] {
        let source = format!(
            r#"
{HELPERS}
{HELD}
fn choose[T](left:List[T],right:List[T])->List[T]{{left}}
fn main()->I64{{
    var left=7
    var right=9
    var first:List[Held]=list()
    first.push(Held{{value:&left}})
    var second:List[Held]=list()
    second.push(Held{{value:&right}})
    let kept=choose(first,second)
    {changed}=13
    0
}}
"#
        );
        let error = check_source(&source)
            .err()
            .expect("the private choice cannot release another eligible supplier");
        assert_eq!(error.code, "B002", "{changed}: {error:?}");
    }
}

#[test]
fn repeated_transport_does_not_grant_exclusive_multiplicity_or_ungrounded_lineage() {
    for (source, diagnostic) in [
        (
            "fn pass[T](values:List[T])->List[T]{values}\nfn main()->I64{var n=1;var values:List[&mut I64]=list();values.push(&mut n);let kept=pass(values);0}",
            "exclusive borrowed components through collection elements",
        ),
        (
            "fn cycle[T](values:List[T])->List[T]{cycle(values)}\nfn main()->I64{0}",
            "whole-family transport or outgoing lineage is not established",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("unsupported evidence must remain explicit");
        assert_eq!(error.code, "T010", "{source}\n{error:?}");
        assert!(error.message.contains(diagnostic), "{source}\n{error:?}");
    }
    let source = format!(
        "{HELPERS}\nstruct Graph['a]{{parent:&'a mut I64,child:&'a I64}}\nfn main()->I64{{var n=7;let parent=&mut n;let child=&*parent;let graph=Graph{{parent:parent,child:child}};discard_packed(graph);0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("wrapping cannot acquire a suspended actual input");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(
        error.message.contains("simultaneous call entitlement"),
        "{error:?}"
    );
}
