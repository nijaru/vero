mod support;

use std::process::Command;
use support::{Directory, expect};

const HEADER: &str = r#"
struct Handle['slot,'data] {
    slot: &'slot mut &'data I64,
    backup: &'data I64,
}
fn id[T](value: T) -> T { value }
fn inspect[T](value: &mut T) -> Unit {}
fn readonly[T](value: &T) -> Unit {}
fn empty[T](values:List[T])->List[T]{let _=values;list()}
fn keep[T,U](value:T,_discarded:U)->T{value}
"#;

const RETURNED: &str = r#"
struct Returned['s,'d,'c]{
    slot:&'s mut &'d I64,
    backup:&'d I64,
    count:&'c mut I64,
}
impl['s,'d,'c] Drop for Returned['s,'d,'c]{
    fn drop(self:&mut Returned['s,'d,'c])->Unit{
        *self.slot=self.backup
        *self.count=*self.count+1
    }
}
"#;

fn body(operation: &str, observed: &str) -> String {
    format!(
        r#"
    var n = 1
    var m = 2
    var pointer = &n
    let old = pointer
    {operation}
    let _ = move handle
    m = 3
    print_i64(*{observed})?
    Ok(0)
"#
    )
}

#[test]
fn owning_and_borrowed_families_retain_potential_hidden_slot_suppliers() {
    for operation in [
        "let handle = id(Handle { slot: &mut pointer, backup: &m })",
        "var handle = Handle { slot: &mut pointer, backup: &m }; inspect(&mut handle)",
        "let handle = keep(0,Handle{slot:&mut pointer,backup:&m})",
        "var handles:List[Handle]=list();handles.push(Handle{slot:&mut pointer,backup:&m});let handle=empty(handles)",
    ] {
        let source = format!(
            "{HEADER}\nimpl['s,'d] Drop for Handle['s,'d]{{fn drop(self:&mut Handle['s,'d])->Unit{{*self.slot=self.backup}}}}\nfn main()->Result[I64,IoError]{{{}}}",
            body(operation, "pointer")
        );
        let Err(error) = vero::check_source(&source) else {
            panic!("accepted mutation of a possible hidden supplier");
        };
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "m");
    }
}

#[test]
fn mandatory_opaque_return_keeps_the_owner_until_its_actual_cleanup() {
    let source = [
        RETURNED,
        r#"
fn forward[T](value:T)->T{{let _=&value};value}
fn main()->Result[I64,IoError]{
    var n=1;var m=2;var count=0;var pointer=&n
    {
        let owner=forward(Returned{slot:&mut pointer,backup:&m,count:&mut count})
        print_i64(**owner.slot)?
        print_i64(*owner.count)?
    }
    print_i64(*pointer)?
    print_i64(count)?
    m=3
    print_i64(m)?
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
        "let handle = id(Handle { slot: &mut pointer, backup: &m })",
        "old",
    );
    let readonly = body(
        "let handle = Handle { slot: &mut pointer, backup: &m }; readonly(&handle)",
        "pointer",
    );
    let source = format!(
        "{HEADER}\nfn history()->Result[I64,IoError]{{{historical}}}\n\
         fn shared()->Result[I64,IoError]{{{readonly}}}\n\
         fn main()->Result[I64,IoError]{{history()?;shared()?;Ok(0)}}"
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
        r#"
pub struct Pair[T] {
    pub left: T,
    pub right: T
}
pub enum Choice[T] {
    First(T),
    Second(T)
}
pub struct Packet[T] {
    pub item: T,
    pub extra: List[T]
}
pub struct Holder[T] {
    pub value: Result[T, I64]
}
impl [T] Drop for Holder[T] {
    fn drop(self: &mut Holder[T]) -> Unit {
        let _ = print_i64(5)
    }
}
pub fn peel[T](var holder: Holder[T]) -> T {
    match replace(&mut holder.value, Err(0)) {
        Ok(item) => {
            item
        },
        Err(_) => {
            loop {
            }
        }
    }
}
pub fn pair[T](left: T, right: T) -> Pair[T] {
    Pair {left: left, right: right}
}
pub fn reorder[T](values: Pair[T]) -> Pair[T] {
    let Pair {left, right} = values;
    Pair {left: right, right: left}
}
pub fn choice[T](value: T, first: Bool) -> Choice[T] {
    if first {
        Choice.First(value)
    } else {
        Choice.Second(value)
    }
}
pub fn unwrap[T](value: Choice[T]) -> T {
    match value {
        Choice.First(item) => {
            item
        },
        Choice.Second(item) => {
            item
        }
    }
}
pub fn packet[T](item: T) -> Packet[T] {
    Packet {item: item, extra: list()}
}
"#,
    );
    let source = ["import \"inventory.vro\"\n", RETURNED, r#"
fn main() -> Result[I64, IoError] {
    var a = 1
    var b = 2
    var c = 3
    var d = 4
    var n = 0
    var m = 0
    var first = &a
    var second = &c
    let old = first
    {
        let owners = inventory.pair(Returned {slot: &mut first, backup: &b, count: &mut n}, Returned {slot: &mut second, backup: &d, count: &mut m})
        let owners = inventory.unwrap(inventory.choice(owners, true))
        var owners = inventory.peel(inventory.Holder {value: Ok(owners)})
        var times = 0
        while times < 2 {
            owners = inventory.reorder(owners);
            times = times + 1
        }
        let carried = inventory.packet(owners)
        print_i64(* *carried.item.left.slot)?
        print_i64(* *carried.item.right.slot)?
        print_i64(*carried.item.left.count + *carried.item.right.count)?
    }
    print_i64(*first)?
    print_i64(*second)?
    print_i64(n)?
    print_i64(m)?
    b = 8;
    d = 9
    print_i64(b)?
    print_i64(d)?
    print_i64(*old)?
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
