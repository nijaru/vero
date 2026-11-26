use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn boolean_regions_finish_before_branches_and_later_operands() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!(
            "../fixtures/bool_regions/boolean_regions_finish_before_branches_and_later_operands.vro"
        ),
        "bool-regions",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n11\n20\n22\n30\n33\n31\n41\n42\n1000\n40\n50\n51\n52\n60\n62\n70\n71\n72\n80\n82\n90\n91\n92\n93\n101\n102\n103\n1000\n100\n110\n112\n120\n6\n130\n13\n140\n141\n14\n150\n151\n15\n",
        b"",
    );
}

#[test]
fn cleanup_releases_backing_without_retargeting_frozen_bits_or_losing_publication() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/bool_regions/cleanup_releases_backing_without_retargeting_frozen_bits_or_losing_publication.vro"),
        "bool-cleanup-effects",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n4\n200\n201\n202\n7\n7\n",
        b"",
    );
}

#[test]
fn ordinary_arguments_retain_their_owners_and_published_loans_stay_live() {
    let ordinary = "struct Counter[origin a]{count:mut[a] i64};impl[origin a] Drop for Counter[origin a]{fn drop(self:mut Counter[origin a])->void{deref self.count=deref self.count+1}};impl[origin a] Counter[origin a]{fn yes(self:ref Counter[origin a])->bool{true}};fn combine(flag:bool,n:i64)->i64{n};fn main()->i64{var n=0;combine((Counter{count:mut n}).yes(),n)}";
    let error = check_source(ordinary)
        .err()
        .expect("ordinary argument owner ended early");
    assert_eq!(error.code, "B002", "{error:?}");

    let declarations = "struct Publish[origin s,origin d]{sink:mut[s] Result[ref[d] i64,void],value:ref[d] i64};impl[origin s,origin d] Drop for Publish[origin s,origin d]{fn drop(self:mut Publish[origin s,origin d])->void{deref self.sink=Ok(self.value)}};fn yes[T](value:ref T)->bool{true}";
    for body in [
        "if yes(ref Publish{sink:mut out,value:ref n}){n=8}else{}",
        "let _=yes(ref Publish{sink:mut out,value:ref n}) and {n=8;true}",
    ] {
        let source = format!(
            r#"
{declarations}
fn main()->i64 {{
    var n=7
    var out:Result[ref i64,void]=Err(())
    {body}
    match out {{Ok(p)=>{{deref p}},Err(_)=>{{-1}}}}
}}
"#
        );
        let error = check_source(&source)
            .err()
            .expect("Drop erased a published loan");
        assert_eq!(error.code, "B002", "{error:?}");
    }
}
