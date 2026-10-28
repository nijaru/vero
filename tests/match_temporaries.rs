mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn selected_heads_finish_before_bodies_without_dropping_outer_or_named_owners() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Trace { n: I64 }
impl Drop for Trace {
    fn drop(self: &mut Trace) -> Unit { let _ = print_i64(self.n) }
}
impl Trace { fn flag(self: &Trace) -> Bool { true } }
fn reject() -> Bool { let _ = print_i64(24); false }
fn combine(owner: Trace, value: I64) -> I64 {
    let _ = print_i64(1000)
    let _ = owner
    value
}
fn early() -> I64 {
    match (Trace { n: 80 }).flag() { true if { return 9 } => { 0 }, _ => { 0 } }
}
fn fail() -> Result[Bool, I64] { Err(91) }
fn set_to(slot: &mut I64, value: I64) -> Unit { *slot = value }
fn prepare(owner: Trace, flag: Bool) -> Bool { let _ = owner; flag }
fn head_return(exit: Bool) -> I64 {
    match prepare(Trace { n: 120 }, if exit { return 10 } else { true }) {
        true => { 0 }, false => { 0 }
    }
}
fn head_error() -> Result[I64, I64] {
    match prepare(Trace { n: 130 }, fail()?) { true => { Ok(0) }, false => { Ok(1) } }
}
fn guard_error() -> Result[I64, I64] {
    match (Trace { n: 90 }).flag() { true if fail()? => { Ok(0) }, _ => { Ok(1) } }
}
fn main() -> I64 {
    match (Trace { n: 10 }).flag() { true => { let _ = print_i64(11) }, false => {} }
    match (Trace { n: 20 }).flag() {
        true if reject() => { let _ = print_i64(21) },
        true => { let _ = print_i64(22) },
        false => {}
    }
    match (Trace { n: 30 }) { owner => { let _ = print_i64(31); let _ = owner } }
    match (&Trace { n: 40 }) { Trace { .. } => { let _ = print_i64(41) } }
    let result = match (Trace { n: 60 }).flag() {
        true => { Trace { n: 61 } }, false => { Trace { n: 62 } }
    }
    let _ = print_i64(63)
    let _ = result
    let _ = combine(Trace { n: 70 }, match (Trace { n: 71 }).flag() {
        true => { let _ = print_i64(72); 7 }, false => { 0 }
    })
    let _ = print_i64(early())
    let _ = print_i64(match guard_error() { Ok(n) | Err(n) => { n } })
    var n = 5
    set_to(&mut n, match (Trace { n: 110 }).flag() { true => { n + 1 }, false => { 0 } })
    let _ = print_i64(n)
    let _ = print_i64(head_return(true))
    let _ = print_i64(match head_error() { Ok(n) | Err(n) => { n } })
    match (match (Trace { n: 140 }).flag() {
        true => { Trace { n: 141 } }, false => { Trace { n: 143 } }
    }).flag() { true => { let _ = print_i64(142) }, false => {} }
    var i = 0
    while i < 2 {
        i = i + 1
        match (Trace { n: 100 + i }).flag() { true if { continue } => {}, _ => {} }
    }
    0
}
"#,
        "match-head-order",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n11\n24\n20\n22\n31\n30\n40\n41\n60\n63\n61\n71\n72\n1000\n70\n80\n9\n90\n91\n110\n6\n120\n10\n130\n91\n140\n141\n142\n101\n102\n",
        b"",
    );
}

#[test]
fn independent_copies_survive_head_cleanup_and_cleanup_does_not_reselect() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct ViewGuard['v, 'c] { value: &'v I64, count: &'c mut I64 }
impl['v, 'c] Drop for ViewGuard['v, 'c] {
    fn drop(self: &mut ViewGuard['v, 'c]) -> Unit { *self.count = *self.count + 1 }
}
struct Flip['a] { flag: &'a mut Bool }
impl['a] Drop for Flip['a] { fn drop(self: &mut Flip['a]) -> Unit { *self.flag = false } }
impl['a] Flip['a] { fn read(self: &Flip['a]) -> Bool { *self.flag } }
fn main() -> I64 {
    let value = 7
    var count = 0
    match ((ViewGuard { value: &value, count: &mut count }).value) {
        view => { let _ = print_i64(*view + count) }
    }
    var flag = true
    match (Flip { flag: &mut flag }).read() {
        true => { let _ = print_i64(if flag { 100 } else { 200 }) },
        false => { let _ = print_i64(300) }
    }
    0
}
"#,
        "match-head-copies",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"8\n200\n", b"");
}

#[test]
fn retained_views_cannot_keep_match_head_temporaries_alive() {
    for source in [
        "struct Pair{left:I64};fn f()->I64{match (&Pair{left:1}){Pair{left}=>{*left}}}",
        "struct Pair{left:I64};struct Guard['a]{pair:&'a mut Pair};impl['a] Drop for Guard['a]{fn drop(self:&mut Guard['a])->Unit{self.pair.left=2}};fn f()->I64{var pair=Pair{left:1};match (&Guard{pair:&mut pair}){Guard{pair:Pair{left}}=>{*left}}}",
    ] {
        let error = check_source(source)
            .err()
            .expect("temporary owner survived into arm");
        assert!(matches!(error.code, "B002" | "B003"), "{error:?}");
        assert!(
            error
                .related
                .iter()
                .any(|note| note.message.contains("before the selected arm")),
            "{error:?}"
        );
    }
}
