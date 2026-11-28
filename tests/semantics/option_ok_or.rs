use crate::{
    rejected_at,
    support::{Directory, expect, trap},
};
use std::process::Command;

const POOL: &str = include_str!("../fixtures/option_resources/pool.vro");

#[test]
fn native_ok_or_is_eager_affine_and_preserves_cleanup_publication() {
    let directory = Directory::new();
    directory.write("pool.vro", POOL);
    let source = directory.write(
        "main.vro",
        include_str!("../fixtures/option_resources/ok-or.vro"),
    );
    let binary = directory.build_file(&source, "option-ok-or");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n1\n0\n1\n1\n41\n7\n42\n41\n9\n41\n77\n11\n11\n23\n99\n44\n5\n45\n43\n",
        b"",
    );
    let binary = directory.build(
        "struct Marker{n:int};impl Drop for Marker{fn drop(self:mut Marker)->void{let _=print_int(self.n)}};fn receiver()->Option[Marker]{let _=print_int(1);Some(Marker{n:41})};fn main()->i64{let _=receiver().ok_or({let _=print_int(2);assert(false);Marker{n:42}});0}",
        "ok-or-argument-trap",
    );
    let stderr = trap::source_message(
        "<std/core.vro>",
        include_str!("../../std/core.vro"),
        "_trap()\n    }",
        "precondition failed",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        70,
        b"1\n2\n",
        stderr.as_bytes(),
    );
}

#[test]
fn ok_or_acquires_the_error_even_when_the_receiver_is_some() {
    rejected_at(
        "fn main()->i64{let error=Bytes.new();let selected=Some(Bytes.new()).ok_or(error);let _=error;let _=selected;0}",
        "B001",
        "moved",
        "let _=error",
    );
    rejected_at(
        "fn main()->i64{var value=Some(7);let selected=value.as_mut().ok_or(0);value=None;let _=match selected{Ok(n)=>{deref n},Err(n)=>{n}};0}",
        "B002",
        "live loan",
        "value=None",
    );
}

#[test]
fn ok_or_error_and_unused_error_publication_keep_actual_backings_borrowed() {
    rejected_at(
        "fn main()->i64{var data=Bytes.new();let selected=None[int].ok_or(data.view());data.push(1).unwrap();let _=match selected{Ok(n)=>{n},Err(view)=>{view.len()}};0}",
        "B002",
        "live loan",
        "data.push(1)",
    );
    let source = format!(
        "{POOL}fn main()->i64{{var backing=7;var pool=Pool.new(mut backing);let selected=Some(1).ok_or(pool.checkout().unwrap());match selected{{Ok(_)=>{{}},Err(lease)=>{{let _=lease}}}};backing=9;let lease=pool.checkout().unwrap();let _=deref deref lease.get();0}}"
    );
    rejected_at(&source, "B002", "live loan", "backing=9");
}

#[test]
fn closed_ok_or_function_values_and_impossible_payloads_use_ordinary_types() {
    vero::check_source("type Maybe[T]=Option[T];fn main()->i64{let convert:fnptr(Option[int],Bytes)->Result[int,Bytes]=Maybe[int].ok_or[Bytes];let _=convert(Some(7),Bytes.new());let absent:Option[never]=None;let _=absent.ok_or(Bytes.new());0}").unwrap();
    rejected_at(
        "fn main()->i64{let absent:Option[int]=Option.None[int];0}",
        "T001",
        "application arguments must follow",
        "Option.None[int]",
    );
    rejected_at(
        "fn bad()->Result[int,ByteView[origin static]]{var data=Bytes.new();None[int].ok_or(data.view())}",
        "B003",
        "origin",
        "None[int].ok_or(data.view())",
    );
}
