mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn boolean_regions_finish_before_branches_and_later_operands() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Trace { n: I64 }
impl Drop for Trace {
    fn drop(self: &mut Trace) -> Unit { let _ = print_i64(self.n) }
}
impl Trace { fn choose(self: &Trace, value: Bool) -> Bool { value } }
fn combine(owner: Trace, value: I64) -> I64 {
    let _ = print_i64(1000)
    let _ = owner
    value
}
fn set(slot: &mut I64, value: I64) -> Unit { *slot = value }
fn prepare(owner: Trace, value: Bool) -> Bool { let _ = owner; value }
fn head_return(exit: Bool) -> I64 {
    if prepare(Trace { n: 130 }, if exit { return 13 } else { false }) { 0 } else { 1 }
}
fn operand_return() -> I64 {
    let _ = (Trace { n: 140 }).choose(true) && prepare(Trace { n: 141 }, { return 14 })
    0
}
fn fail() -> Result[Bool, I64] { Err(15) }
fn operand_error() -> Result[I64, I64] {
    let _ = (Trace { n: 150 }).choose(true) && prepare(Trace { n: 151 }, fail()?)
    Ok(0)
}
fn main() -> I64 {
    if (Trace { n: 10 }).choose(true) { let _ = print_i64(11) } else { let _ = print_i64(12) }
    if (Trace { n: 20 }).choose(false) { let _ = print_i64(21) } else { let _ = print_i64(22) }
    let result = if (Trace { n: 30 }).choose(true) { Trace { n: 31 } } else { Trace { n: 32 } }
    let _ = print_i64(33)
    let _ = result
    let _ = combine(Trace { n: 40 }, if (Trace { n: 41 }).choose(true) {
        let _ = print_i64(42)
        7
    } else { 0 })
    let _ = (Trace { n: 50 }).choose(true) && (Trace { n: 51 }).choose(true)
    let _ = print_i64(52)
    let _ = (Trace { n: 60 }).choose(false) && (Trace { n: 61 }).choose(true)
    let _ = print_i64(62)
    let _ = (Trace { n: 70 }).choose(false) || (Trace { n: 71 }).choose(true)
    let _ = print_i64(72)
    let _ = (Trace { n: 80 }).choose(true) || (Trace { n: 81 }).choose(false)
    let _ = print_i64(82)
    let _ = ((Trace { n: 90 }).choose(true) && (Trace { n: 91 }).choose(false)) || (Trace { n: 92 }).choose(true)
    let _ = print_i64(93)
    let _ = combine(Trace { n: 100 }, if (Trace { n: 101 }).choose(true) && (Trace { n: 102 }).choose(true) {
        let _ = print_i64(103)
        7
    } else { 0 })
    while (Trace { n: 110 }).choose(false) { let _ = print_i64(111) }
    let _ = print_i64(112)
    var n = 5
    set(&mut n, if (Trace { n: 120 }).choose(true) { n + 1 } else { 0 })
    let _ = print_i64(n)
    let _ = print_i64(head_return(true))
    let _ = print_i64(operand_return())
    let _ = print_i64(match operand_error() { Ok(n) | Err(n) => { n } })
    0
}
"#,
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
        r#"
struct Counter['a] { count: &'a mut I64 }
impl['a] Drop for Counter['a] {
    fn drop(self: &mut Counter['a]) -> Unit { *self.count = *self.count + 1 }
}
impl['a] Counter['a] { fn choose(self: &Counter['a], value: Bool) -> Bool { value } }
struct Flip['a] { flag: &'a mut Bool }
impl['a] Drop for Flip['a] { fn drop(self: &mut Flip['a]) -> Unit { *self.flag = false } }
struct Publish['s, 'd] { sink: &'s mut Result[&'d I64, Unit], value: &'d I64 }
impl['s, 'd] Drop for Publish['s, 'd] {
    fn drop(self: &mut Publish['s, 'd]) -> Unit { *self.sink = Ok(self.value) }
}
fn yes[T](value: &T) -> Bool { true }
fn main() -> I64 {
    var count = 0
    if (Counter { count: &mut count }).choose(true) { let _ = print_i64(count) } else {}
    let _ = (Counter { count: &mut count }).choose(true) && { let _ = print_i64(count); true }
    let _ = (Counter { count: &mut count }).choose(false) || { let _ = print_i64(count); true }
    while (Counter { count: &mut count }).choose(true) { let _ = print_i64(count); break }
    var flag = true
    if *(Flip { flag: &mut flag }).flag {
        let _ = print_i64(if flag { 100 } else { 200 })
    } else { let _ = print_i64(300) }
    flag = true
    let _ = *(Flip { flag: &mut flag }).flag && { let _ = print_i64(if flag { 101 } else { 201 }); false }
    flag = true
    while *(Flip { flag: &mut flag }).flag { let _ = print_i64(if flag { 102 } else { 202 }); break }
    let n = 7
    var out: Result[&I64, Unit] = Err(())
    if yes(&Publish { sink: &mut out, value: &n }) {
        let _ = print_i64(match out { Ok(p) => { *p }, Err(_) => { -1 } })
    } else {}
    out = Err(())
    let _ = yes(&Publish { sink: &mut out, value: &n }) && {
        let _ = print_i64(match out { Ok(p) => { *p }, Err(_) => { -1 } })
        true
    }
    0
}
"#,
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
    let ordinary = "struct Counter['a]{count:&'a mut I64};impl['a] Drop for Counter['a]{fn drop(self:&mut Counter['a])->Unit{*self.count=*self.count+1}};impl['a] Counter['a]{fn yes(self:&Counter['a])->Bool{true}};fn combine(flag:Bool,n:I64)->I64{n};fn main()->I64{var n=0;combine((Counter{count:&mut n}).yes(),n)}";
    let error = check_source(ordinary)
        .err()
        .expect("ordinary argument owner ended early");
    assert_eq!(error.code, "B002", "{error:?}");

    let declarations = "struct Publish['s,'d]{sink:&'s mut Result[&'d I64,Unit],value:&'d I64};impl['s,'d] Drop for Publish['s,'d]{fn drop(self:&mut Publish['s,'d])->Unit{*self.sink=Ok(self.value)}};fn yes[T](value:&T)->Bool{true}";
    for body in [
        "if yes(&Publish{sink:&mut out,value:&n}){n=8}else{}",
        "let _=yes(&Publish{sink:&mut out,value:&n}) && {n=8;true}",
    ] {
        let source = format!(
            r#"
{declarations}
fn main()->I64 {{
    var n=7
    var out:Result[&I64,Unit]=Err(())
    {body}
    match out {{Ok(p)=>{{*p}},Err(_)=>{{-1}}}}
}}
"#
        );
        let error = check_source(&source)
            .err()
            .expect("Drop erased a published loan");
        assert_eq!(error.code, "B002", "{error:?}");
    }
}
