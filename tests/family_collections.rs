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
            "fn inspect[T](values:&mut List[T])->Unit{}\nfn main()->I64{var values:List[I64]=list();values.push(1);inspect(&mut values);0}",
            "family slot transport needs one exact whole occurrence",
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
