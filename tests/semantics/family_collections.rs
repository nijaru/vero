use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const HELPERS: &str = r#"
fn pass[T](values:List[T])->List[T]{values}
fn pack[T](value:T)->List[T]{var values:List[T]=List[_].new();values.try_push(value).unwrap();pass(values)}
fn discard_packed[T](value:T)->void{let values=pack(value)}
fn empty[T]()->List[T]{List[_].new()}
fn empty_relay[T]()->List[T]{pass(empty[T]())}
"#;

const HELD: &str = r#"
struct Held[origin a]{value:ref[a] i64}
impl[origin a] Drop for Held[origin a]{fn drop(self:mut Held[origin a])->void{let _=print_i64(deref self.value)}}
"#;

#[test]
fn native_collection_transport_preserves_affine_values_borrows_and_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
{HELD}
fn relay[T](values:List[T])->Result[List[T],i64]{{Ok(pass(values))}}
fn through[T](values:List[T])->Result[List[T],i64]{{let items=relay(values)?;Ok(pass(items))}}
fn different[T,U](left:List[T],right:List[U])->List[T]{{left}}
struct Edit[origin a,origin b]{{counter:mut[a] i64,step:ref[b] i64}}
impl[origin a,origin b] Drop for Edit[origin a,origin b]{{
    fn drop(self:mut Edit[origin a,origin b])->void{{deref self.counter=deref self.counter+deref self.step}}
}}
fn main()->i64{{
    let left=7
    let right=9
    {{
        var values:List[Held]=List[_].new()
        values.try_push(Held{{value:ref left}}).unwrap()
        values.try_push(Held{{value:ref right}}).unwrap()
        match through(values){{
            Ok(returned)=>{{let _=print_i64(i64.from(returned.len()))}},
            Err(error)=>{{}}
        }}
    }}
    {{
        var values:List[Bytes]=List[_].new()
        values.try_push(Bytes.new()).unwrap()
        let returned=pass(values)
        let _=print_i64(i64.from(returned.len()))
    }}
    {{
        var values:List[Held]=empty_relay[Held]()
        values.try_push(Held{{value:ref left}}).unwrap()
        let returned=pass(values)
    }}
    var count=0
    var step=1
    discard_packed(Edit{{counter:mut count,step:ref step}})
    step=2
    let _=print_i64(count)
    {{
        var other=9
        var first:List[Held]=List[_].new()
        first.try_push(Held{{value:ref left}}).unwrap()
        var second:List[Held]=List[_].new()
        second.try_push(Held{{value:ref other}}).unwrap()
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
fn inspect[T](values:mut List[T])->void{}
fn inspect_again[T](values:mut List[T])->void{inspect(values)}
fn inspect_repeatedly[T](values:mut List[T])->void{
    var round=0
    while round<3{inspect_again(mut deref values);round=round+1}
}
fn inspect_other[T,U](values:mut List[T],other:List[U])->void{inspect(values)}
fn append[T](values:mut List[T],item:T)->void{values.try_push(item).unwrap()}
fn exchange[T](values:mut List[T],replacement:List[T])->List[T]{replace(values,replacement)}
fn append_both[T](left:mut List[T],right:mut List[T],x:T,y:T)->void{
    left.try_push(x).unwrap();right.try_push(y).unwrap()
}
fn select[origin a,T](left:mut[a] List[T],right:mut[a] List[T],first:bool)->mut[a] List[T]{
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
fn main()->i64{{
    let left=7
    let right=9
    {{
        var values:List[Held]=List[_].new()
        inspect_again(mut values)
        append(mut values,Held{{value:ref left}})
        append(mut values,Held{{value:ref right}})
        inspect_repeatedly(mut values)
        let _=print_i64(i64.from(values.len()))
    }}
    {{
        var values=pack(Held{{value:ref left}})
        let replacement=pack(Held{{value:ref right}})
        let previous=exchange(mut values,replacement)
        let _=print_i64(i64.from(values.len()))
        let _=print_i64(i64.from(previous.len()))
    }}
    {{
        var first:List[i64]=List[_].new()
        var second:List[i64]=List[_].new()
        append(select(mut first,mut second,true),3)
        append(select(mut first,mut second,false),4)
        let _=print_i64(first[0]+second[0])
    }}
    {{
        let a=7;let b=9;let c=11;let d=13
        let x=17;let y=19;let z=21;let w=23
        var first=pack(ref a);var second=pack(ref b)
        var third=pack(ref c);var fourth=pack(ref d)
        append_both(select(mut first,mut second,true),
            select(mut third,mut fourth,false),ref x,ref y)
        append_both(select(mut first,mut second,false),
            select(mut third,mut fourth,true),ref z,ref w)
        let _=print_i64(deref first[1]);let _=print_i64(deref second[1])
        let _=print_i64(deref third[1]);let _=print_i64(deref fourth[1])
    }}
    {{
        var independent=13
        var values=pack(Held{{value:ref left}})
        inspect_other(mut values,pack(Held{{value:ref independent}}))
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
        "inspect_repeatedly(mut values)",
        "append(mut values,Held{value:ref right})",
        "let previous=exchange(mut values,pack(Held{value:ref right}))",
    ] {
        for changed in ["left", "right"] {
            if changed == "right" && operation.starts_with("inspect") {
                continue;
            }
            let source = format!(
                "{HELPERS}\n{MUTABLE}\n{HELD}\nfn main()->i64{{var left=7;var right=9;var values=pack(Held{{value:ref left}});{operation};{changed}=13;0}}"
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
fn main()->i64{{
    let a=1;let b=2;let c=3;let d=4;var x=5;var y=6
    var first=pack(ref a);var second=pack(ref b)
    var third=pack(ref c);var fourth=pack(ref d)
    append_both(select(mut first,mut second,true),
        select(mut third,mut fourth,true),ref x,ref y)
    let _=second;let _=fourth
    {changed}=13
    deref {demanded}[1]
}}
"#
        );
        let error = check_source(&source)
            .err()
            .expect("every possible destination must retain incoming loans");
        assert_eq!(error.code, "B002", "{source}\n{error:?}");
    }
    for body in [
        "append(mut values,ref 9);deref values[0]",
        "{let item=9;append(mut values,ref item)};deref values[0]",
    ] {
        let source =
            format!("{MUTABLE}\nfn main()->i64{{var values:List[ref i64]=List[_].new();{body}}}");
        let error = check_source(&source)
            .err()
            .expect("collection publication cannot retain a dying owner");
        assert_eq!(error.code, "B003", "{source}\n{error:?}");
    }
}

const PUBLISH: &str = r#"
struct Publish[origin slot,origin data]{slot:mut[slot] ref[data] i64,item:ref[data] i64}
fn recover_packed[T](value:T)->T{
    var values=pack(value)
    values.pop().unwrap()
}
fn publish_packed[origin slot,origin data](input:Publish[origin slot,origin data]){
    let owner=recover_packed(input)
    deref owner.slot=owner.item
}
"#;

#[test]
fn explicit_publication_survives_an_opaque_collection_round_trip() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
{PUBLISH}
fn main()->i64{{
    let initial=7
    var item=9
    var slot=ref initial
    let before=slot
    publish_packed(Publish{{slot:mut slot,item:ref item}})
    let _=print_i64(deref before)
    let _=print_i64(deref slot)
    item=10
    let _=print_i64(deref before)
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
            "let initial=7;var item=9;var slot=ref initial;publish_packed(Publish{slot:mut slot,item:ref item});item=10;deref slot",
        ),
        (
            "B003",
            "let initial=7;var slot=ref initial;{let item=9;publish_packed(Publish{slot:mut slot,item:ref item})};deref slot",
        ),
        (
            "B003",
            "let initial=7;var slot=ref initial;publish_packed(Publish{slot:mut slot,item:ref 9});deref slot",
        ),
    ] {
        let source = format!("{HELPERS}\n{PUBLISH}\nfn main()->i64{{{body}}}");
        let error = check_source(&source)
            .err()
            .expect("published borrowing must outlive its continuing uses");
        assert_eq!(error.code, code, "{source}\n{error:?}");
        if code == "B002" {
            assert_eq!(&source[error.span.start..error.span.end], "item");
        }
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
fn main()->i64{{
    var left=7
    var right=9
    var first:List[Held]=List[_].new()
    first.try_push(Held{{value:ref left}}).unwrap()
    var second:List[Held]=List[_].new()
    second.try_push(Held{{value:ref right}}).unwrap()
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
fn native_exclusive_populations_preserve_whole_values_and_readonly_members() {
    // Formerly rejected at type admission. Exercise the real native route:
    // repeated calls retain member proofs, exchange moves whole populations,
    // and nested T does not lose its enclosing source occurrence.
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
{MUTABLE}
struct Item[T]{{target:T}}
fn collect[T](left:T,right:T)->List[T]{{var values=pack(left);values.try_push(right).unwrap();values}}
fn concrete[origin a](left:mut[a] i64,right:mut[a] i64)->List[Item[mut[a] i64]]{{
    collect(Item{{target:left}},Item{{target:right}})
}}
fn sum[origin a](values:ref List[Item[mut[a] i64]])->i64{{deref values[0].target+deref values[1].target}}
fn concrete_touch[origin a](values:mut List[Item[mut[a] i64]])->void{{}}
fn concrete_relay[origin a](values:mut List[Item[mut[a] i64]])->void{{concrete_touch(values)}}
fn concrete_append[origin a](values:mut List[Item[mut[a] i64]],item:Item[mut[a] i64])->void{{values.try_push(item).unwrap()}}
fn main()->i64{{
    var left=3
    var right=4
    var third=5
    var fourth=6
    {{
        var values=pass(concrete(mut left,mut right))
        inspect_repeatedly(mut values)
        var iteration=0
        while iteration<3{{concrete_relay(mut values);iteration=iteration+1}}
        concrete_append(mut values,Item{{target:mut third}})
        let _=print_i64(sum(ref values))
        let _=print_i64(deref values[2].target)
        let displaced=exchange(mut values,pack(Item{{target:mut fourth}}))
        let _=print_i64(deref values[0].target)
        let _=print_i64(i64.from(displaced.len()))
    }}
    {{
        let nested=pass(collect(pack(Item{{target:mut left}}),pack(Item{{target:mut right}})))
        let _=print_i64(deref nested[0][0].target+deref nested[1][0].target)
    }}
    left=8
    right=9
    let _=print_i64(left+right+third+fourth)
    {{
        let raw=pass(pack(mut left))
        let _=print_i64(deref raw[0])
    }}
    let empty=empty_relay[mut i64]()
    let _=print_i64(i64.from(empty.len()))
    0
}}
"#
        ),
        "exclusive-populations",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n5\n6\n3\n7\n28\n8\n0\n",
        b"",
    );
}

#[test]
fn concrete_member_fields_remain_jointly_usable_without_releasing_outside_loans() {
    let declarations = r#"
struct Pair[origin a]{left:mut[a] i64,right:mut[a] i64}
impl[origin a] Drop for Pair[origin a]{
    fn drop(self:mut Pair[origin a])->void{deref self.left=deref self.left+10;deref self.right=deref self.right+100}
}
fn forward[origin a](xs:List[Pair[origin a]])->List[Pair[origin a]]{xs}
fn roundtrip[origin a](xs:mut List[Pair[origin a]])->void{
    let old=replace(mut deref xs,List[_].new())
    let _=replace(mut deref xs,old)
}
fn relay[origin a](xs:mut List[Pair[origin a]])->void{roundtrip(xs)}
fn make[origin a](left:mut[a] i64,right:mut[a] i64)->List[Pair[origin a]]{
    var xs:List[Pair]=List[_].new();xs.try_push(Pair{left,right}).unwrap();xs
}
fn replace_from_spare[origin a](xs:mut List[Pair[origin a]],left:mut[a] i64,right:mut[a] i64)->void{
    let displaced=replace(xs,make(left,right))
}
"#;
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{declarations}
fn main()->Result[i64,IoError]{{
    var a=1;var b=2;var c=3;var d=4;var e=5;var f=6
    {{
        var xs=make(mut a,mut b)
        xs.try_push(Pair{{left:mut c,right:mut d}}).unwrap()
        var i=0
        while i<2{{relay(mut xs);i=i+1}}
        var xs=forward(xs)
        replace_from_spare(mut xs,mut e,mut f)
        let moved=forward(xs)
        print_i64(deref moved[0].left)?;print_i64(deref moved[0].right)?
    }}
    print_i64(a)?;print_i64(b)?;print_i64(c)?;print_i64(d)?;print_i64(e)?;print_i64(f)?
    Ok(0)
}}
"#
        ),
        "joint-member-fields",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"5\n6\n11\n102\n13\n104\n15\n106\n",
        b"",
    );

    let source = format!(
        r#"
{declarations}
fn publish[origin s,origin a](xs:mut[s] List[Pair[origin a]],out:mut List[ref[s] i64])->void{{
    out.try_push(ref deref xs[0].left).unwrap()
}}
fn main()->i64{{
    var a=1;var b=2;var xs=make(mut a,mut b);var out:List[ref i64]=List[_].new()
    publish(mut xs,mut out)
    let moved=forward(xs)
    deref out[0]
}}
"#
    );
    let error = check_source(&source)
        .err()
        .expect("internal joint compatibility must not release an outside child");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(
        error.span.start,
        source.find("forward(xs)").unwrap() + "forward(".len()
    );
}

#[test]
fn recursive_quicksort_preserves_actual_affine_elements() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/collections/recursive_quicksort.vro");
    let binary = directory.build(source, "recursive-quicksort");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n1\n2\n2\n3\n3\n",
        b"",
    );
}

#[test]
fn recursive_reversal_preserves_exclusive_targets_for_cleanup() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/collections/recursive_exclusive.vro");
    let binary = directory.build(source, "recursive-exclusive");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"44\n33\n22\n11\n",
        b"",
    );
    let before = "assert(deref data[0].target == 4)";
    assert_eq!(source.matches(before).count(), 1);
    let invalid = source.replace(before, &format!("d = 5\n        {before}"));
    let error = check_source(&invalid)
        .err()
        .expect("the mutable target must remain loaned after reversal");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(error.span.start, invalid.find("d = 5").unwrap());
}

#[test]
fn mutual_recursion_keeps_the_changed_population_on_refusal() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/collections/recursive_population.vro");
    let binary = directory.build(source, "recursive-population");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"66\n67\n1\n65\n",
        b"",
    );
    for (before, mutation) in [
        ("assert(equal(items[0].label", "first.set(0, b'a')"),
        ("assert(equal(kept", "independent.set(0, b'?')"),
    ] {
        assert_eq!(source.matches(before).count(), 1);
        let invalid = source.replace(before, &format!("{mutation}\n    {before}"));
        let error = check_source(&invalid)
            .err()
            .expect("recursion cannot release a live backing loan");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, invalid.find(mutation).unwrap());
    }
}

#[test]
fn repeated_transport_preserves_lineage_guards_and_readonly_access() {
    let error =
        check_source("fn cycle[T](values:List[T])->List[T]{cycle(values)}\nfn main()->i64{0}")
            .err()
            .expect("a recursive promise cannot bootstrap its own lineage");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error
            .message
            .contains("whole-family transport or outgoing lineage is not established"),
        "{error:?}"
    );

    for (code, body) in [
        (
            "B002",
            "var n=1;let parent=mut n;let child=mut deref parent;let values=collect(parent,child);0",
        ),
        (
            "B002",
            "var n=1;let values=collect(pack(mut n),pack(mut n));0",
        ),
        (
            "B004",
            "var n=1;let values=pack(mut n);let shared=ref values;deref shared[0]=9;0",
        ),
        (
            "B002",
            "var n=1;let values=pack(mut n);let child=ref deref values[0];let moved=pass(values);let _=print_i64(deref child);0",
        ),
        (
            "B002",
            "var left=1;var right=2;let a=pack(mut left);let b=pack(mut right);let kept=choose(a,b);right=9;let _=print_i64(i64.from(kept.len()));0",
        ),
        (
            "B002",
            "var n=1;var xs=pack(mut n);var out:List[ref i64]=List[_].new();publish(mut xs,mut out);let moved=pass(xs);deref out[0]",
        ),
    ] {
        let source = format!(
            "{HELPERS}\nfn collect[T](a:T,b:T)->List[T]{{var xs=pack(a);xs.try_push(b).unwrap();xs}}\nfn choose[T](a:List[T],b:List[T])->List[T]{{a}}\nfn publish[origin s,origin a](xs:mut[s] List[mut[a] i64],out:mut List[ref[s] i64])->void{{out.try_push(ref deref xs[0]).unwrap()}}\nfn main()->i64{{{body}}}"
        );
        let error = check_source(&source)
            .err()
            .expect("population proof cannot waive a real conflicting owner or readonly route");
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
    let source = format!(
        "{HELPERS}\nstruct Graph[origin a]{{parent:mut[a] i64,child:ref[a] i64}}\nfn main()->i64{{var n=7;let other=2;let graph=Graph{{parent:mut n,child:ref other}};let child=ref deref graph.parent;discard_packed(graph);deref child}}"
    );
    let error = check_source(&source)
        .err()
        .expect("wrapping cannot acquire a suspended actual input");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(error.message.contains("live loan"), "{error:?}");
}
