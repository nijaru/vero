use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const POOL: &str = r#"
pub struct Pool[T] { free: Result[T, i64] }
@must_use
pub struct Lease[origin p, T] { pool: mut[p] Pool[T], item: Result[T, i64] }
impl[T] Pool[T] {
    pub fn new(item: T) -> Pool[T] { Pool[T] { free: Ok(item) } }
    pub fn checkout[origin p](self: mut[p] Pool[T]) -> Result[Lease[origin p, T], i64] {
        match replace(mut self.free, Err(0)) {
            Ok(item) => { Ok(Lease { pool: self, item: Ok(item) }) },
            Err(n) => { Err(n) }
        }
    }
}
impl[origin p, T] Lease[origin p, T] {
    pub fn get[origin s](self: ref[s] Lease[origin p, T]) -> ref[s] T {
        match ref self.item { Ok(item) => { item }, Err(error) => { loop {} } }
    }
    pub fn get_mut[origin s](self: mut[s] Lease[origin p, T]) -> mut[s] T {
        match mut self.item { Ok(item) => { item }, Err(error) => { loop {} } }
    }
    pub fn detach(self: Lease[origin p, T]) -> Result[T, i64] {
        let Lease {pool: _, item} = self
        item
    }
    pub fn release(self: Lease[origin p, T]) {
        let Lease {pool, item} = self
        pool.free = item
    }
}
"#;

#[test]
fn conditional_family_outputs_and_error_propagation_run_natively() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/family_variants/conditional_family_outputs_and_error_propagation_run_natively.vro"),
        "conditional-families",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n40\n",
        b"",
    );
}

#[test]
fn loop_collection_keeps_canonical_absence_behind_a_retained_pointer() {
    let source = r#"
enum E[origin a] { Empty, Data(ByteView[origin a]) }
fn bad[origin a](input:E[origin a])->ByteView[origin static] {
    match ref input {
        E.Empty => { match input { E.Empty => { loop {} }, E.Data(v) => { v } } },
        E.Data(_) => { b"" }
    }
}
fn main()->i64 { 0 }
"#;
    let error = check_source(source)
        .err()
        .expect("an inactive payload cannot establish a static lifetime");
    assert_eq!(error.code, "B003", "{error:?}");
}

#[test]
fn reachable_empty_slots_can_be_populated_but_absent_addresses_are_not_written() {
    let source = r#"
fn inspect[T](input: Result[mut T, i64]) -> void {}
fn populate[T](slot: mut Result[T, i64], value: T) -> void { deref slot = Ok(value) }
fn main() -> i64 {
    let absent: Result[mut i64, i64] = Err(0)
    inspect(absent)
    var n = 1
    var slot: Result[mut i64, i64] = Err(0)
    populate(mut slot, mut n)
    match slot { Ok(value) => { deref value = 7 }, Err(error) => {} }
    let _=print_i64(n)
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "conditional-addresses");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n", b"");
    let bad = source.replace("    match slot", "    n = 9\n    match slot");
    let error = check_source(&bad)
        .err()
        .expect("publication must retain the backing loan");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&bad[error.span.start..error.span.end], "n");
}

#[test]
fn whole_family_slot_peers_survive_inspection_and_permutation() {
    let source = r#"
struct Pair[T] { left: T, right: T }
fn inspect[T](pair: mut Pair[T]) -> void {}
fn shuffle[T](pair: mut Pair[T], spare: T) -> T {
    let old = replace(mut pair.left, spare)
    replace(mut pair.right, old)
}
fn main() -> i64 {
    var n = 1
    var m = 2
    var spare = 3
    var pair = Pair { left: mut n, right: mut m }
    inspect(mut pair)
    let old = shuffle(mut pair, mut spare)
    deref old = 20
    let child = mut deref pair.left
    deref pair.right = 10
    deref child = 30
    let _=print_i64(n)
    let _=print_i64(m)
    let _=print_i64(spare)
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "family-slot-peers");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n20\n30\n",
        b"",
    );
}

#[test]
fn conditional_suppliers_retain_every_compatible_color_but_not_other_parameters() {
    let source = r#"
fn choose[T](left: Result[T,i64], right: Result[T,i64], first: bool) -> Result[T,i64] {
    if first { left } else { right }
}
fn first[T,U](left: Result[T,i64], right: Result[U,i64]) -> Result[T,i64] { left }
fn main() -> i64 {
    var n = 1
    var m = 2
    let held = first(Ok(mut n), Ok(mut m))
    m = 3
    match held { Ok(value) => { deref value = 4 }, Err(error) => {} }
    let held = choose(Ok(mut n), Ok(mut m), true)
    match held { Ok(value) => { deref value = 5 }, Err(error) => {} }
    0
}
"#;
    check_source(source).unwrap_or_else(|error| panic!("{error:?}"));
    let bad = source.replace(
        "    match held { Ok(value) => { deref value = 5 }",
        "    m = 9\n    match held { Ok(value) => { deref value = 5 }",
    );
    let error = check_source(&bad)
        .err()
        .expect("the private branch cannot select one supplier");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&bad[error.span.start..error.span.end], "m");
}

#[test]
fn aliased_variant_writes_keep_all_family_and_descriptor_dependencies() {
    let directory = Directory::new();
    for (name, signature, declaration, initial, replacement, selector, backing) in [
        (
            "families",
            "fn publish[T,U](var target:Result[mut T,mut U],left:T,right:U)->void",
            "",
            "mut original",
            "mut left",
            "",
            "right",
        ),
        (
            "subtrees",
            "fn publish[T,U](var target:Result[mut T,mut U],left:T,right:U)->void",
            "struct Cell[origin a]{value:mut[a] i64}",
            "Cell{value:mut original}",
            "Cell{value:mut left}",
            ".value",
            "right",
        ),
        (
            "descriptor",
            "fn publish[origin a,T](var target:Result[mut T,mut mut[a] i64],left:T,right:mut[a] i64)->void",
            "",
            "mut original",
            "mut left",
            "",
            "left",
        ),
    ] {
        let source = format!(
            r#"
{declaration}
{signature} {{
    match mut target {{
        Ok(slot) => {{ deref deref slot = left }}, Err(slot) => {{ deref deref slot = right }}
    }}
}}
fn run(first:bool)->i64 {{
    var original=0
    var left=1
    var right=2
    var slot={initial}
    let target=if first {{ Ok(mut slot) }} else {{ Err(mut slot{selector}) }}
    publish(target,{replacement},mut right)
    deref slot{selector} = 7
    let _=print_i64(original)
    let _=print_i64(left)
    let _=print_i64(right)
    0
}}
fn main()->i64 {{ let _=run(true); run(false) }}
"#
        );
        let binary = directory.build(&source, name);
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"0\n7\n2\n0\n1\n7\n",
            b"",
        );
        let use_slot = format!("    deref slot{selector} = 7");
        let bad = source.replace(&use_slot, &format!("    {backing}=9\n{use_slot}"));
        let error = check_source(&bad)
            .err()
            .expect("no alias alternative may erase a backing loan");
        assert_eq!(error.code, "B002", "{name}: {error:?}");
        assert_eq!(
            &bad[error.span.start..error.span.end],
            backing,
            "{name}: {error:?}"
        );
    }
}

#[test]
fn transferred_generic_reference_patterns_keep_checked_validity_without_widening() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/family_variants/transferred_generic_reference_patterns_keep_checked_validity_without_widening.vro"),
        "reference-patterns",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"3\n", b"");
    let bad = r#"
fn leak[origin a,T](value:Result[mut[a] T,i64])->mut[static] T where T:origin static {
    match value { Ok(item) => { item }, Err(error) => { loop {} } }
}
fn main()->i64{0}
"#;
    let error = check_source(bad)
        .err()
        .expect("valid referent types do not extend the storage loan");
    assert_eq!(error.code, "B003", "{error:?}");
}

#[test]
fn pool_getter_borrows_cannot_outlive_or_mutate_through_shared_carrier_storage() {
    for (body, codes) in [
        (
            "match pool.checkout() { Ok(lease) => { deref lease.get() = 2 }, Err(error) => {} }",
            &["B004"][..],
        ),
        (
            "match pool.checkout() { Ok(lease) => { let held = lease.get(); let detached = lease.detach(); let _=print_i64(deref held) }, Err(error) => {} }",
            &["B002"][..],
        ),
        (
            "let held = { match pool.checkout() { Ok(lease) => { lease.get() }, Err(error) => { loop {} } } }; let _=print_i64(deref held)",
            &["B002", "B003"][..],
        ),
        (
            "var backing=0; var borrowed=Pool.new(mut backing); let child={match borrowed.checkout(){Ok(item)=>{var lease=item; mut deref deref lease.get_mut()},Err(error)=>{loop{}}}}; deref child=2",
            &["B002", "B003"][..],
        ),
    ] {
        let source = format!("{POOL}fn main()->i64{{ var pool=Pool.new(1); {body}; 0 }}");
        let error = check_source(&source)
            .err()
            .expect("the getter borrows the carrier's storage");
        assert!(codes.contains(&error.code), "{error:?}");
    }
}

#[test]
fn known_pair_release_preserves_each_selected_family_slot() {
    let directory = Directory::new();
    let source = format!(
        r#"{POOL}
struct Pair[T] {{ left:T, right:T }}
fn pair[T](a:T,b:T)->Pair[T] {{ Pair{{left:a,right:b}} }}
fn main()->Result[i64,IoError] {{
    var a=Bytes.new()
    a.push(65).unwrap()
    var b=Bytes.new()
    b.push(66).unwrap()
    var first=Pool.new(mut a)
    var second=Pool.new(mut b)
    {{
        let left=match first.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(1)}} }}
        let right=match second.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(2)}} }}
        print_view(left.get().view())?
        print_view(b"\n")?
        let Pair{{left,right}}=pair(left,right)
        left.release()
        right.release()
    }}
    {{
        let left=match first.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(3)}} }}
        print_view(left.get().view())?
        print_view(b"\n")?
        left.release()
    }}
    {{
        let right=match second.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(4)}} }}
        print_view(right.get().view())?
        print_view(b"\n")?
        right.release()
    }}
    Ok(0)
}}
"#
    );
    let binary = directory.build(&source, "known-pair-family-publication");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nA\nB\n",
        b"",
    );
    let retained = source.replace(
        "    {\n        let right=match second.checkout()",
        "    b.push(67).unwrap()\n    {\n        let right=match second.checkout()",
    );
    let error = check_source(&retained)
        .err()
        .expect("the later pool use retains its published backing after both carriers end");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&retained[error.span.start..error.span.end], "b.push");
}

#[test]
fn result_lease_release_detach_and_abandon_have_distinct_cleanup() {
    let source = format!(
        "{POOL}{}",
        r#"
struct Token { id: i64 }
impl Drop for Token { fn drop(self: mut Token) -> void { let _=print_i64(self.id) } }
struct Edit[origin a] { count: mut[a] i64 }
impl[origin a] Drop for Edit[origin a] { fn drop(self: mut Edit[origin a]) -> void { deref self.count = deref self.count + 1 } }
fn main() -> i64 {
    var values = Pool.new(3)
    match values.checkout() {
        Ok(item) => {
            var lease = item
            let _=print_i64(deref lease.get())
            deref lease.get_mut() = 5
            lease.release()
        }, Err(error) => {}
    }
    let Pool { free: scalar } = move values
    match scalar { Ok(value) => { let _=print_i64(value) }, Err(error) => {} }
    var n = 7
    var pool = Pool.new(mut n)
    match pool.checkout() {
        Ok(item) => {
            var lease = item
            let _=print_i64(deref deref lease.get())
            deref deref lease.get_mut() = 8
            let _=print_i64(deref deref lease.get())
            lease.release()
        }, Err(error) => {}
    }
    match pool.checkout() {
        Ok(lease) => { let _=print_i64(deref deref lease.get()); lease.release() }, Err(error) => { return 1 }
    }
    let Pool { free: free } = move pool
    match free { Ok(value) => { deref value = 9 }, Err(error) => {} }
    let _=print_i64(n)
    var tokens = Pool.new(Token { id: 10 })
    match tokens.checkout() {
        Ok(lease) => { let detached = lease.detach() }, Err(error) => {}
    }
    match tokens.checkout() {
        Ok(lease) => { return 1 }, Err(error) => {}
    }
    var drops = 0
    {
        var edits = Pool.new(Edit { count: mut drops })
        match edits.checkout() { Ok(lease) => { lease.release() }, Err(_) => { return 2 } }
        match edits.checkout() { Ok(lease) => { lease.release() }, Err(_) => { return 2 } }
    }
    let _=print_i64(drops)
    let detached = {
        var holder = Pool.new(mut n)
        match holder.checkout() {
            Ok(lease) => { lease.detach() }, Err(error) => { Err(error) }
        }
    }
    match detached { Ok(value) => { deref value = 12 }, Err(error) => { return 1 } }
    let _=print_i64(n)
    var abandoned=0
    var edits=Pool.new(Edit{count:mut abandoned})
    match edits.checkout() { Ok(lease) => { drop(lease) }, Err(_) => { return 3 } }
    match edits.checkout() { Ok(lease) => { drop(lease); return 4 }, Err(_) => {} }
    drop(edits)
    if abandoned != 1 { return 5 }
    0
}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "pool-lease");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n5\n7\n8\n8\n9\n10\n1\n12\n",
        b"",
    );
    let bad = source.replace(
        "    let Pool { free: free }",
        "    n = 11\n    let Pool { free: free }",
    );
    let error = check_source(&bad)
        .err()
        .expect("returning a resource does not release its backing loan");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&bad[error.span.start..error.span.end], "n");
}
