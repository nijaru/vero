use crate::support;

use std::process::Command;
use support::{Directory, expect};

const HEADER: &str = r#"
struct Handle[origin slot,origin data] {
    slot: mut[slot] ref[data] i64,
    backup: ref[data] i64,
}
fn id[T](value: T) -> T { value }
fn inspect[T](value: mut T) -> void {}
fn readonly[T](value: ref T) -> void {}
fn pop[T](var values:List[T])->T{values.pop().unwrap()}
fn keep[T,U](value:T,_discarded:U)->T{value}
fn publish[origin s,origin d](handle:Handle[origin s,origin d]){deref handle.slot=handle.backup}
"#;

const RETURNED: &str = r#"
struct Returned[origin s,origin d,origin c]{
    slot:mut[s] ref[d] i64,
    backup:ref[d] i64,
    count:mut[c] i64,
}
impl[origin s,origin d,origin c] Drop for Returned[origin s,origin d,origin c]{
    fn drop(self:mut Returned[origin s,origin d,origin c])->void{
        deref self.count=deref self.count+1
    }
}
fn publish[origin s,origin d,origin c](owner:Returned[origin s,origin d,origin c]){
    deref owner.slot=owner.backup
}
"#;

fn body(operation: &str, finish: &str, observed: &str) -> String {
    format!(
        r#"
    var n = 1
    var m = 2
    var pointer = ref n
    let old = pointer
    {operation}
    {finish}
    m = 3
    print_i64(deref {observed})?
    Ok(0)
"#
    )
}

#[test]
fn explicit_publication_keeps_suppliers_after_owning_and_borrowed_family_calls() {
    for operation in [
        "let handle = id(Handle { slot: mut pointer, backup: ref m })",
        "var handle = Handle { slot: mut pointer, backup: ref m }; inspect(mut handle)",
        "let handle = keep(Handle{slot:mut pointer,backup:ref m},0)",
        "var handles:List[Handle]=List[_].new();handles.try_push(Handle{slot:mut pointer,backup:ref m}).unwrap();let handle=pop(handles)",
    ] {
        let source = format!(
            "{HEADER}\nfn main()->Result[i64,IoError]{{{}}}",
            body(operation, "publish(handle)", "pointer")
        );
        let Err(error) = vero::check_source(&source) else {
            panic!("accepted mutation of a possible hidden supplier");
        };
        assert_eq!(error.code, "B002", "{error:?}");
        let start = source.rfind("m = 3").unwrap();
        assert_eq!(error.span.start..error.span.end, start..start + 1);
    }
}

#[test]
fn mandatory_opaque_return_keeps_the_owner_until_its_actual_cleanup() {
    let source = [
        RETURNED,
        r#"
fn forward[T](value:T)->T{{let _=ref value};value}
fn main()->Result[i64,IoError]{
    var n=1;var m=2;var count=0;var pointer=ref n
    {
        let owner=forward(Returned{slot:mut pointer,backup:ref m,count:mut count})
        print_i64(deref deref owner.slot)?
        print_i64(deref owner.count)?
        publish(owner)
    }
    print_i64(deref pointer)?
    print_i64(count)?
    m=3
    print_i64(m)?
    var untouched=ref n
    {
        let owner=forward(Returned{slot:mut untouched,backup:ref m,count:mut count})
        if deref owner.count!=1{return Ok(1)}
        drop(owner)
    }
    if count!=2 or deref untouched!=1{return Ok(2)}
    m=4
    Ok(0)
}
"#,
    ]
    .concat();
    let directory = Directory::new();
    let binary = directory.build(&source, "returned-opaque-owner");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n0\n2\n1\n3\n",
        b"",
    );
}

#[test]
fn historical_copies_and_shared_exposure_preserve_their_original_data() {
    let historical = body(
        "let handle = id(Handle { slot: mut pointer, backup: ref m })",
        "publish(handle)",
        "old",
    );
    let readonly = body(
        "let handle = Handle { slot: mut pointer, backup: ref m }; readonly(ref handle)",
        "drop(handle)",
        "pointer",
    );
    let source = format!(
        "{HEADER}\nfn history()->Result[i64,IoError]{{{historical}}}\n\
         fn shared()->Result[i64,IoError]{{{readonly}}}\n\
         fn main()->Result[i64,IoError]{{history()?;shared()?;Ok(0)}}"
    );
    vero::check_source(&source).unwrap();
    let directory = Directory::new();
    let binary = directory.build(&source, "hidden-descriptors");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n1\n", b"");
}

#[test]
fn finite_opaque_products_and_sums_preserve_owners_without_skipping_wrapper_hooks() {
    let directory = Directory::new();
    directory.write(
        "inventory.vro",
        include_str!("../fixtures/hidden_descriptors/finite_opaque_products_and_sums_preserve_owners_without_skipping_wrapper_hooks.vro"),
    );
    let source = ["import \"inventory.vro\"\n", RETURNED, r#"
fn main() -> Result[i64, IoError] {
    var a = 1
    var b = 2
    var c = 3
    var d = 4
    var n = 0
    var m = 0
    var first = ref a
    var second = ref c
    let old = first
    {
        let owners = inventory.pair(Returned {slot: mut first, backup: ref b, count: mut n}, Returned {slot: mut second, backup: ref d, count: mut m})
        let owners = inventory.unwrap(inventory.choice(owners, true))
        var owners = inventory.peel(inventory.Holder {value: Ok(owners)})
        var times = 0
        while times < 2 {
            owners = inventory.reorder(owners);
            times = times + 1
        }
        let carried = inventory.packet(owners)
        print_i64(deref deref carried.item.left.slot)?
        print_i64(deref deref carried.item.right.slot)?
        print_i64(deref carried.item.left.count + deref carried.item.right.count)?
        let inventory.Pair {left, right}=move carried.item
        publish(left)
        publish(right)
    }
    print_i64(deref first)?
    print_i64(deref second)?
    print_i64(n)?
    print_i64(m)?
    b = 8;
    d = 9
    print_i64(b)?
    print_i64(d)?
    print_i64(deref old)?
    Ok(0)
}
"#].concat();
    let binary = directory.build(&source, "returned-opaque-inventory");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"5\n1\n3\n0\n2\n4\n1\n1\n8\n9\n1\n",
        b"",
    );
}
