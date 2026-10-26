mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const POOL: &str = r#"
pub struct Pool[T] { free: Result[T, I64] }
pub struct Lease['p, T] { pool: &'p mut Pool[T], item: Result[T, I64] }
impl[T] Pool[T] {
    pub fn new(item: T) -> Pool[T] { Pool[T] { free: Ok(item) } }
    pub fn checkout['p](self: &'p mut Pool[T]) -> Result[Lease['p, T], I64] {
        match replace(&mut self.free, Err(0)) {
            Ok(item) => { Ok(Lease { pool: self, item: Ok(item) }) },
            Err(n) => { Err(n) }
        }
    }
}
impl['p, T] Lease['p, T] {
    pub fn get['s](self: &'s Lease['p, T]) -> &'s T {
        match &self.item { Ok(item) => { item }, Err(error) => { loop {} } }
    }
    pub fn get_mut['s](self: &'s mut Lease['p, T]) -> &'s mut T {
        match &mut self.item { Ok(item) => { item }, Err(error) => { loop {} } }
    }
    pub fn detach(var self: Lease['p, T]) -> Result[T, I64] {
        replace(&mut self.item, Err(0))
    }
}
impl['p, T] Drop for Lease['p, T] {
    fn drop(self: &mut Lease['p, T]) -> Unit {
        self.pool.free = replace(&mut self.item, Err(0))
    }
}
"#;

#[test]
fn conditional_family_outputs_and_error_propagation_run_natively() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token { id: I64 }
impl Drop for Token { fn drop(self: &mut Token) -> Unit { let _=print_i64(self.id) } }
enum Maybe[T] { Empty, Full(T) }
fn choose[T](value: T, keep: Bool) -> Result[T, I64] {
    if keep { Ok(value) } else { Err(0) }
}
fn relay[T](value: T, keep: Bool) -> Result[T, I64] { choose(value, keep) }
fn wrap[T](value: T) -> Maybe[T] { Maybe.Full(value) }
fn unpack[T](value: Maybe[T]) -> Result[T, I64] {
    match value { Maybe.Empty => { Err(0) }, Maybe.Full(item) => { Ok(item) } }
}
fn pass[T](value: Result[I64, T]) -> Result[I64, T] { value }
fn propagate[T](value: Result[I64, T]) -> Result[I64, T] {
    let _=pass(value)?
    Ok(0)
}
fn main() -> I64 {
    { let _=relay(Token { id: 1 }, true) }
    { let _=relay(Token { id: 2 }, false) }
    { let _=unpack(wrap(Token { id: 3 })) }
    { let _=unpack[Token](Maybe.Empty) }
    { let _=propagate[I64](Ok(7)) }
    var n = 4
    match propagate(Err(&mut n)) {
        Ok(value) => {}, Err(value) => { *value = 40 }
    }
    let _=print_i64(n)
    0
}
"#,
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
enum E['a] { Empty, Data(ByteView['a]) }
fn bad['a](input:E['a])->ByteView['static] {
    match &input {
        E.Empty => { match input { E.Empty => { loop {} }, E.Data(v) => { v } } },
        E.Data(_) => { b"" }
    }
}
fn main()->I64 { 0 }
"#;
    let error = check_source(source)
        .err()
        .expect("an inactive payload cannot establish a static lifetime");
    assert_eq!(error.code, "B003", "{error:?}");
}

#[test]
fn reachable_empty_slots_can_be_populated_but_absent_addresses_are_not_written() {
    let source = r#"
fn inspect[T](input: Result[&mut T, I64]) -> Unit {}
fn populate[T](slot: &mut Result[T, I64], value: T) -> Unit { *slot = Ok(value) }
fn main() -> I64 {
    let absent: Result[&mut I64, I64] = Err(0)
    inspect(absent)
    var n = 1
    var slot: Result[&mut I64, I64] = Err(0)
    populate(&mut slot, &mut n)
    match slot { Ok(value) => { *value = 7 }, Err(error) => {} }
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
fn inspect[T](pair: &mut Pair[T]) -> Unit {}
fn shuffle[T](pair: &mut Pair[T], spare: T) -> T {
    let old = replace(&mut pair.left, spare)
    replace(&mut pair.right, old)
}
fn main() -> I64 {
    var n = 1
    var m = 2
    var spare = 3
    var pair = Pair { left: &mut n, right: &mut m }
    inspect(&mut pair)
    let old = shuffle(&mut pair, &mut spare)
    *old = 20
    let child = &mut *pair.left
    *pair.right = 10
    *child = 30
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
fn choose[T](left: Result[T,I64], right: Result[T,I64], first: Bool) -> Result[T,I64] {
    if first { left } else { right }
}
fn first[T,U](left: Result[T,I64], right: Result[U,I64]) -> Result[T,I64] { left }
fn main() -> I64 {
    var n = 1
    var m = 2
    let held = first(Ok(&mut n), Ok(&mut m))
    m = 3
    match held { Ok(value) => { *value = 4 }, Err(error) => {} }
    let held = choose(Ok(&mut n), Ok(&mut m), true)
    match held { Ok(value) => { *value = 5 }, Err(error) => {} }
    0
}
"#;
    check_source(source).unwrap_or_else(|error| panic!("{error:?}"));
    let bad = source.replace(
        "    match held { Ok(value) => { *value = 5 }",
        "    m = 9\n    match held { Ok(value) => { *value = 5 }",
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
            "fn publish[T,U](var target:Result[&mut T,&mut U],left:T,right:U)->Unit",
            "",
            "&mut original",
            "&mut left",
            "",
            "right",
        ),
        (
            "subtrees",
            "fn publish[T,U](var target:Result[&mut T,&mut U],left:T,right:U)->Unit",
            "struct Cell['a]{value:&'a mut I64}",
            "Cell{value:&mut original}",
            "Cell{value:&mut left}",
            ".value",
            "right",
        ),
        (
            "descriptor",
            "fn publish['a,T](var target:Result[&mut T,&mut &'a mut I64],left:T,right:&'a mut I64)->Unit",
            "",
            "&mut original",
            "&mut left",
            "",
            "left",
        ),
    ] {
        let source = format!(
            r#"
{declaration}
{signature} {{
    match &mut target {{
        Ok(slot) => {{ **slot = left }}, Err(slot) => {{ **slot = right }}
    }}
}}
fn run(first:Bool)->I64 {{
    var original=0
    var left=1
    var right=2
    var slot={initial}
    let target=if first {{ Ok(&mut slot) }} else {{ Err(&mut slot{selector}) }}
    publish(target,{replacement},&mut right)
    *slot{selector} = 7
    let _=print_i64(original)
    let _=print_i64(left)
    let _=print_i64(right)
    0
}}
fn main()->I64 {{ let _=run(true); run(false) }}
"#
        );
        let binary = directory.build(&source, name);
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"0\n7\n2\n0\n1\n7\n",
            b"",
        );
        let use_slot = format!("    *slot{selector} = 7");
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
        r#"
struct Pointer['a,T] { value: &'a mut T }
fn from_result[T](target: Result[&mut T,I64], value:T)->Unit {
    match target { Ok(slot) => { *slot=value }, Err(error) => {} }
}
fn from_record['a,T](holder: Pointer['a,T], value:T)->Unit {
    let Pointer { value:slot } = move holder
    *slot=value
}
fn main()->I64 {
    var n=1
    from_result(Ok(&mut n),2)
    from_record(Pointer { value:&mut n },3)
    let _=print_i64(n)
    0
}
"#,
        "reference-patterns",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"3\n", b"");
    let bad = r#"
fn leak['a,T](value:Result[&'a mut T,I64])->&'static mut T where T:'static {
    match value { Ok(item) => { item }, Err(error) => { loop {} } }
}
fn main()->I64{0}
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
            "match pool.checkout() { Ok(lease) => { *lease.get() = 2 }, Err(error) => {} }",
            &["B004"][..],
        ),
        (
            "match pool.checkout() { Ok(lease) => { let held = lease.get(); let detached = lease.detach(); let _=print_i64(*held) }, Err(error) => {} }",
            &["B002"][..],
        ),
        (
            "let held = { match pool.checkout() { Ok(lease) => { lease.get() }, Err(error) => { loop {} } } }; let _=print_i64(*held)",
            &["B002", "B003"][..],
        ),
        (
            "var backing=0; var borrowed=Pool.new(&mut backing); let child={match borrowed.checkout(){Ok(item)=>{var lease=item; &mut **lease.get_mut()},Err(error)=>{loop{}}}}; *child=2",
            &["B002", "B003"][..],
        ),
    ] {
        let source = format!("{POOL}fn main()->I64{{ var pool=Pool.new(1); {body}; 0 }}");
        let error = check_source(&source)
            .err()
            .expect("the getter borrows the carrier's storage");
        assert!(codes.contains(&error.code), "{error:?}");
    }
}

#[test]
fn known_pair_cleanup_keeps_each_selected_family_slot_conditional() {
    let directory = Directory::new();
    let source = format!(
        r#"{POOL}
struct Pair[T] {{ left:T, right:T }}
fn pair[T](a:T,b:T)->Pair[T] {{ Pair{{left:a,right:b}} }}
fn main()->Result[I64,IoError] {{
    var a=bytes()
    a.push(65)
    var b=bytes()
    b.push(66)
    var first=Pool.new(&mut a)
    var second=Pool.new(&mut b)
    {{
        let left=match first.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(1)}} }}
        let right=match second.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(2)}} }}
        print_view(left.get().view())?
        print_view(b"\n")?
        let pair=pair(left,right)
    }}
    {{
        let left=match first.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(3)}} }}
        print_view(left.get().view())?
        print_view(b"\n")?
    }}
    {{
        let right=match second.checkout() {{ Ok(v)=>{{v}}, Err(_)=>{{return Ok(4)}} }}
        print_view(right.get().view())?
        print_view(b"\n")?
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
        "    b.push(67)\n    {\n        let right=match second.checkout()",
    );
    let error = check_source(&retained)
        .err()
        .expect("the later pool use retains its published backing after both carriers end");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&retained[error.span.start..error.span.end], "b.push(67)");
}

#[test]
fn pool_lease_drop_returns_borrowed_resources_and_detach_destroys_once() {
    let source = format!(
        "{POOL}{}",
        r#"
struct Token { id: I64 }
impl Drop for Token { fn drop(self: &mut Token) -> Unit { let _=print_i64(self.id) } }
struct Edit['a] { count: &'a mut I64 }
impl['a] Drop for Edit['a] { fn drop(self: &mut Edit['a]) -> Unit { *self.count = *self.count + 1 } }
fn main() -> I64 {
    var values = Pool.new(3)
    match values.checkout() {
        Ok(item) => {
            var lease = item
            let _=print_i64(*lease.get())
            *lease.get_mut() = 5
        }, Err(error) => {}
    }
    let Pool { free: scalar } = move values
    match scalar { Ok(value) => { let _=print_i64(value) }, Err(error) => {} }
    var n = 7
    var pool = Pool.new(&mut n)
    match pool.checkout() {
        Ok(item) => {
            var lease = item
            let _=print_i64(**lease.get())
            **lease.get_mut() = 8
            let _=print_i64(**lease.get())
        }, Err(error) => {}
    }
    match pool.checkout() {
        Ok(lease) => { let _=print_i64(**lease.get()) }, Err(error) => { return 1 }
    }
    let Pool { free: free } = move pool
    match free { Ok(value) => { *value = 9 }, Err(error) => {} }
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
        var edits = Pool.new(Edit { count: &mut drops })
        { let lease = edits.checkout() }
        { let lease = edits.checkout() }
    }
    let _=print_i64(drops)
    let detached = {
        var holder = Pool.new(&mut n)
        match holder.checkout() {
            Ok(lease) => { lease.detach() }, Err(error) => { Err(error) }
        }
    }
    match detached { Ok(value) => { *value = 12 }, Err(error) => { return 1 } }
    let _=print_i64(n)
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
