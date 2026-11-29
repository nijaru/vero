use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn affine_alternates_preserve_constructor_and_optional_cleanup() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write(
        "flow.vro",
        include_str!("../fixtures/borrowed_lease_affine_alternates/affine_alternates_preserve_constructor_and_optional_cleanup.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_affine_alternates/affine_alternates_preserve_constructor_and_optional_cleanup-2.vro"),
        "affine-alternate-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"909\n7\n9\n16\n7\n7\n9\n16\n37\n7\n9\n7\n9\n16\n",
        b"",
    );
}

#[test]
fn maybe_empty_pool_frontiers_survive_concrete_collection_forwarding() {
    let source = format!(
        "{}\n{}",
        include_str!("../../examples/resources/pool.vro"),
        r#"
fn make_pool[T](keep:bool,item:T)->Pool[T]{
    if keep{Pool{free:Ok(item)}}else{let _=item;Pool{free:Err(Unavailable.Empty)}}
}
fn forward[origin p,origin d](items:List[Lease[origin p,mut[d] i64]])->List[Lease[origin p,mut[d] i64]]{items}
fn exercise(first_present:bool,second_present:bool)->Result[i64,IoError]{
    var a=7;var b=9
    {
        var first=make_pool(first_present,mut a)
        var second=make_pool(second_present,mut b)
        {
            var items:List[Lease[mut i64]]=List[_].new()
            match first.checkout(){Ok(lease)=>{items.try_push(lease).unwrap()},Err(_)=>{}}
            match second.checkout(){Ok(lease)=>{items.try_push(lease).unwrap()},Err(_)=>{}}
            let forwarded=forward(items)
            let _=forwarded
        }
        {match first.checkout(){Ok(lease)=>{print_i64(deref deref lease.get())?},Err(_)=>{print_i64(0)?}}}
        {match second.checkout(){Ok(lease)=>{print_i64(deref deref lease.get())?},Err(_)=>{print_i64(0)?}}}
    }
    print_i64(a+b)?;Ok(0)
}
fn main()->Result[i64,IoError]{
    let _=exercise(true,true)?
    let _=exercise(false,true)?
    let _=exercise(true,false)?
    exercise(false,false)
}
"#,
    );
    vero::check_source(&source).expect("possible absence is not a phantom current receiver");
    for receiver in ["first", "second"] {
        let access = format!("let _={receiver}.checkout()");
        let invalid = source.replace(
            "            let _=forwarded",
            &format!("            {access}\n            let _=forwarded"),
        );
        let error = vero::check_source(&invalid)
            .err()
            .expect("a real retained receiver loan still blocks checkout");
        assert_eq!(error.code, "B002", "{error:?}");
        let start = invalid.rfind(&access).unwrap() + "let _=".len();
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(
            error.span.end,
            start + receiver.len() + ".checkout".len(),
            "{error:?}"
        );
    }
    let directory = Directory::new();
    let binary = directory.build(&source, "conditional-pool-frontiers");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n16\n0\n9\n16\n7\n0\n16\n0\n0\n16\n",
        b"",
    );
}
