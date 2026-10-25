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
    let source = r#"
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
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "returned-opaque-owner");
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
