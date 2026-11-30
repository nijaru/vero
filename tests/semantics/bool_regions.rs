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
fn cleanup_releases_backing_without_retargeting_frozen_bits() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!(
            "../fixtures/bool_regions/cleanup_releases_backing_without_retargeting_frozen_bits.vro"
        ),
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
fn ordinary_arguments_retain_their_owners() {
    let ordinary = "struct Counter[origin a]{count:mut[a] i64};impl[origin a] Drop for Counter[origin a]{fn drop(self:mut Counter[origin a])->void{deref self.count=deref self.count+1}};impl[origin a] Counter[origin a]{fn yes(self:ref Counter[origin a])->bool{true}};fn combine(flag:bool,n:i64)->i64{n};fn main()->i64{var n=0;combine((Counter{count:mut n}).yes(),n)}";
    let error = check_source(ordinary)
        .err()
        .expect("ordinary argument owner ended early");
    assert_eq!(error.code, "B002", "{error:?}");
}

#[test]
fn explicit_publication_in_boolean_regions_keeps_the_loan_live() {
    const PUBLISH: &str = r#"
struct Publish[origin s, origin d] { sink: mut[s] Result[ref[d] i64, void], value: ref[d] i64 }
fn publish[origin s, origin d](input: Publish[origin s, origin d]) -> bool {
    deref input.sink = Ok(input.value)
    true
}
"#;
    let mut positive = PUBLISH.to_owned();
    for (name, expr) in [
        (
            "branch",
            "if publish(Publish {sink: mut out, value: ref n}) { BODY } else {return -2}",
        ),
        (
            "conjunction",
            "let continued=publish(Publish {sink: mut out, value: ref n}) and { BODY; true }; assert(continued)",
        ),
    ] {
        let function = |body: &str| {
            let expr = expr.replace("BODY", body);
            format!(
                r#"
fn {name}()->i64 {{
    var n: i64 = 7
    var out: Result[ref i64, void] = Err(())
    {expr}
    match out {{Ok(p)=>{{deref p}},Err(_)=>{{-1}}}}
}}
"#
            )
        };
        positive.push_str(&function("()"));
        crate::rejected_at(
            &format!("{PUBLISH}{}\nfn main()->i64{{{name}()}}", function("n = 8")),
            "B002",
            "live loan",
            "n = 8",
        );
    }
    positive.push_str(
        "fn main()->Result[i64,IoError]{print_i64(branch())?;print_i64(conjunction())?;Ok(0)}",
    );
    let directory = Directory::new();
    let binary = directory.build(&positive, "bool-explicit-publication");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n7\n", b"");
}
