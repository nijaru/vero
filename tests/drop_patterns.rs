mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn copy_pattern_destroys_the_consumed_owner_before_the_next_statement() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Tagged['a] { value: I64, count: &'a mut I64 }
impl['a] Drop for Tagged['a] {
    fn drop(self: &mut Tagged['a]) -> Unit { *self.count = *self.count + 1 }
}
struct Scalar { n: I64 }
impl Drop for Scalar {
    fn drop(self: &mut Scalar) -> Unit {
        self.n = self.n + 1
        let _ = print_i64(self.n)
    }
}
struct Empty {}
impl Drop for Empty {
    fn drop(self: &mut Empty) -> Unit { let _ = print_i64(11) }
}
fn observe(count: &mut I64) -> I64 {
    let Tagged { value, .. } = Tagged { value: 7, count: &mut *count }
    value + *count
}
fn main() -> I64 {
    var count = 0
    let _ = print_i64(observe(&mut count))
    let _ = print_i64(count)
    let Scalar { n } = Scalar { n: 4 }
    let _ = print_i64(n)
    let Scalar { .. } = Scalar { n: 9 }
    let Empty {} = Empty {}
    0
}
"#,
        "copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"8\n1\n5\n4\n10\n11\n",
        b"",
    );
}

#[test]
fn nested_residual_owners_use_field_order_and_post_hook_contents_in_a_loop() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Mark { n: I64 }
impl Drop for Mark {
    fn drop(self: &mut Mark) -> Unit { let _ = print_i64(self.n) }
}
enum Choice { Full(Mark), Empty }
struct Owner { tag: I64, child: Mark, choice: Choice }
impl Drop for Owner {
    fn drop(self: &mut Owner) -> Unit {
        let _ = print_i64(self.tag)
        self.child = Mark { n: self.tag + 20 }
        self.choice = Choice.Empty
        let _ = print_i64(8)
    }
}
struct Plain { before: Mark, owner: Owner, after: Mark }
fn main() -> I64 {
    var iteration = 0
    while iteration < 2 {
        let Plain { owner: Owner { tag, .. }, .. } = Plain {
            before: Mark { n: 1 },
            owner: Owner { tag: 2, child: Mark { n: 3 }, choice: Choice.Full(Mark { n: 5 }) },
            after: Mark { n: 4 }
        }
        let _ = print_i64(tag)
        iteration = iteration + 1
    }
    0
}
"#,
        "nested-copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n5\n8\n22\n4\n2\n1\n2\n3\n5\n8\n22\n4\n2\n",
        b"",
    );
}

#[test]
fn enum_guards_retry_without_disposal_and_borrowed_patterns_keep_the_owner() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Mark { n: I64 }
impl Drop for Mark {
    fn drop(self: &mut Mark) -> Unit { let _ = print_i64(self.n) }
}
struct Payload { n: I64, child: Mark }
enum Event { Full(Payload), Empty }
impl Drop for Event {
    fn drop(self: &mut Event) -> Unit {
        let _ = print_i64(9)
        match self {
            Event.Full(payload) => { payload.child.n = payload.child.n + 20 },
            Event.Empty => {}
        }
    }
}
fn select(event: Event) -> I64 {
    match event {
        Event.Empty => { 0 },
        Event.Full(Payload { n: 0, .. }) => { 0 },
        Event.Full(Payload { n, .. }) | Event.Full(Payload { n, .. }) if { let _ = print_i64(80); false } => { n },
        Event.Full(Payload { n, .. }) => { let _ = print_i64(n); n }
    }
}
fn main() -> I64 {
    let _ = print_i64(select(Event.Full(Payload { n: 7, child: Mark { n: 3 } })))
    let _ = print_i64(select(Event.Empty))
    {
        let event = Event.Full(Payload { n: 6, child: Mark { n: 4 } })
        match &event {
            Event.Full(Payload { n, .. }) => { let _ = print_i64(*n) },
            Event.Empty => {}
        }
        let _ = print_i64(70)
    }
    0
}
"#,
        "enum-copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"80\n80\n9\n23\n7\n7\n9\n0\n6\n70\n9\n24\n",
        b"",
    );
}

#[test]
fn generic_copy_acquisition_and_declaration_alternatives_keep_whole_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Tagged[T] { value: T }
impl[T] Drop for Tagged[T] {
    fn drop(self: &mut Tagged[T]) -> Unit { let _ = print_i64(9) }
}
fn extract[T: Copy](owner: Tagged[T]) -> T {
    let Tagged { value } = owner
    value
}
enum Single { Value(I64) }
impl Drop for Single {
    fn drop(self: &mut Single) -> Unit { let _ = print_i64(8) }
}
fn main() -> I64 {
    let _ = print_i64(extract(Tagged { value: 4 }))
    var data = bytes()
    data.push(65)
    let view = extract(Tagged { value: data.view() })
    let _ = print_view(view)
    data.push(66)
    let _ = print_u64(data.len())
    let Single.Value(n) | Single.Value(n) = Single.Value(6)
    let _ = print_i64(n)
    0
}
"#,
        "generic-copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n4\n9\nA2\n8\n6\n",
        b"",
    );
}

#[test]
fn lending_declarations_handoff_the_owner_before_projection_and_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Pair { flag: Bool, left: I64, right: I64 }
struct Guard['a] { pair: &'a mut Pair }
impl['a] Drop for Guard['a] {
    fn drop(self: &mut Guard['a]) -> Unit {
        self.pair.left = self.pair.left + 10
        let _ = print_i64(self.pair.left)
    }
}
fn select(pair: &mut Pair) -> Unit {
    let Guard { pair: Pair { flag: true, .. } } | Guard { pair: Pair { flag: false, .. } } = Guard { pair: &mut *pair }
    let _ = print_i64(pair.left)
}
fn early(pair: &mut Pair) -> I64 {
    let Guard { pair: Pair { flag: true, .. } } = Guard { pair: &mut *pair } else { return pair.left }
    pair.left
}
fn main() -> I64 {
    var pair = Pair { flag: true, left: 1, right: 2 }
    let Guard { pair: Pair { .. } } = Guard { pair: &mut pair }
    let _ = print_i64(pair.left)
    let Guard { pair: Pair { left: _, .. } } = Guard { pair: &mut pair }
    let _ = print_i64(pair.left)
    match (Guard { pair: &mut pair }) {
        Guard { pair: Pair { .. } } => { let _ = print_i64(80) }
    }
    let _ = print_i64(pair.left)
    select(&mut pair)
    pair.flag = false
    select(&mut pair)
    let _ = print_i64(early(&mut pair))
    pair.flag = true
    let _ = print_i64(early(&mut pair))
    0
}
"#,
        "lending-pattern-handoff",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n11\n21\n21\n31\n80\n31\n41\n41\n51\n51\n61\n61\n71\n71\n",
        b"",
    );
}

#[test]
fn copy_patterns_do_not_allow_affine_extraction_source_reuse_or_loan_erasure() {
    for (source, code, message) in [
        (
            "struct R{value:Bytes};impl Drop for R{fn drop(self:&mut R)->Unit{}};fn f(owner:R)->Bytes{let R{value}=owner;value}",
            "B001",
            "custom Drop",
        ),
        (
            "enum E{Value(Bytes)};impl Drop for E{fn drop(self:&mut E)->Unit{}};fn f(owner:E)->Bytes{match owner{E.Value(value)=>{value}}}",
            "B001",
            "custom Drop",
        ),
        (
            "struct R[T]{value:T};impl[T] Drop for R[T]{fn drop(self:&mut R[T])->Unit{}};fn extract[T](owner:R[T])->T{let R{value}=owner;value};fn main()->I64{extract(R{value:7})}",
            "B001",
            "custom Drop",
        ),
        (
            "struct R{value:I64};impl Drop for R{fn drop(self:&mut R)->Unit{}};fn f(owner:R)->I64{let R{value}=owner;let _=owner;value}",
            "B001",
            "moved",
        ),
        (
            "struct R['a]{view:ByteView['a]};impl['a] Drop for R['a]{fn drop(self:&mut R['a])->Unit{let _=self.view.len()}};fn f()->U64{var owner=bytes();let R{view}=R{view:owner.view()};owner.push(65);view.len()}",
            "B002",
            "",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("invalid ownership accepted");
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}
