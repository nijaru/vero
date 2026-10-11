#[path = "support/trap.rs"]
mod trap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "kero-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
    fn build(&self, source: &Path, name: &str) -> PathBuf {
        let binary = self.0.join(name);
        let output = cli()
            .arg("build")
            .arg(source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        expect(&output, 0, b"", b"");
        binary
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_kero"))
}
fn expect(output: &Output, status: i32, stdout: &[u8], stderr: &[u8]) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(output.stdout, stdout, "{output:?}");
    assert_eq!(output.stderr, stderr, "{output:?}");
}

#[test]
fn owned_record_parser_cli_handles_real_files_and_typed_failures() {
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/records/main.kero");
    let checked = cli().arg("check").arg(&source).output().unwrap();
    expect(&checked, 0, b"checked 2 source file(s)\n", b"");
    let binary = directory.build(&source, "records");
    for (name, input, status, expected) in [
        (
            "valid",
            b"name=Kero\nmode=cpu\nlimit=1024\n".as_slice(),
            0,
            b"3\nname\nmode\nlimit\n".as_slice(),
        ),
        ("empty", b"".as_slice(), 0, b"0\n".as_slice()),
        (
            "value",
            b"k=\nx=a=b\n".as_slice(),
            0,
            b"2\nk\nx\n".as_slice(),
        ),
        (
            "equals",
            b"key\n".as_slice(),
            2,
            b"missing equals at 0\n".as_slice(),
        ),
        (
            "empty-key",
            b"=value\n".as_slice(),
            2,
            b"invalid byte at 0\n".as_slice(),
        ),
        (
            "truncated",
            b"k=v".as_slice(),
            2,
            b"missing newline at 3\n".as_slice(),
        ),
        (
            "raw-byte",
            b"k=\xff\n".as_slice(),
            2,
            b"invalid byte at 2\n".as_slice(),
        ),
    ] {
        let path = directory.write(name, input);
        let output = Command::new(&binary).arg(path).output().unwrap();
        expect(&output, status, expected, b"");
    }
    let mut exact_limit = vec![b'x'; 1048576];
    exact_limit[..2].copy_from_slice(b"k=");
    *exact_limit.last_mut().unwrap() = b'\n';
    let path = directory.write("exact-limit", exact_limit);
    expect(
        &Command::new(&binary).arg(path).output().unwrap(),
        0,
        b"1\nk\n",
        b"",
    );
    let oversize = directory.write("oversize", vec![b'x'; 1048577]);
    let output = Command::new(&binary).arg(oversize).output().unwrap();
    expect(&output, 1, b"", b"IoError.TooLarge\n");
    let output = Command::new(&binary)
        .arg(directory.0.join("absent"))
        .output()
        .unwrap();
    expect(&output, 1, b"", b"IoError.Open\n");
    let output = Command::new(&binary).arg(&directory.0).output().unwrap();
    expect(&output, 1, b"", b"IoError.Read\n");
    expect(
        &Command::new(&binary).output().unwrap(),
        1,
        b"",
        b"IoError.Argument\n",
    );
    let valid = directory.write("cli-input", b"one=1\n");
    let output = Command::new(&binary)
        .arg(&valid)
        .stdout(fs::File::open(&valid).unwrap())
        .output()
        .unwrap();
    expect(&output, 1, b"", b"IoError.Write\n");
    // A socket with no reader produces SIGPIPE unless native main establishes
    // the runtime policy; it must remain a typed Write failure, not a signal.
    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    let output = Command::new(&binary)
        .arg(&valid)
        .stdout(std::os::fd::OwnedFd::from(writer))
        .output()
        .unwrap();
    expect(&output, 1, b"", b"IoError.Write\n");
    for (path, status, stdout) in [
        (valid, 0, b"1\none\n".as_slice()),
        (
            directory.0.join("empty-key"),
            2,
            b"invalid byte at 0\n".as_slice(),
        ),
    ] {
        let output = cli()
            .arg("run")
            .arg(&source)
            .arg("--")
            .arg(path)
            .output()
            .unwrap();
        expect(&output, status, stdout, b"");
    }
}

#[test]
fn native_evaluation_and_affine_transfers_preserve_checked_meaning() {
    let directory = Directory::new();
    let source = directory.write(
        "main.kero",
        r#"
struct Pair { left: I64, right: I64 }
fn bump(mut n: I64) -> I64 { n = n + 1
n }
fn combine(a: I64, b: I64) -> I64 { a * 10 + b }
fn both(mut a: I64, mut b: I64) -> I64 { a = a + 1
b = b + 1
a + b }
fn owned(move input: Bytes) -> Bytes { input }
fn taken(move input: ByteView) -> I64 { I64.from(input.len()) }
fn success(move input: Bytes) -> Result[Bytes, IoError] { Ok(move input) }
fn forward(move input: Bytes) -> Result[Bytes, IoError] {
    let output = success(move input)?
    Ok(move output)
}
fn main() -> Result[I64, IoError] {
    var count = 0
    print_i64(combine(bump(count), bump(count)))?
    if false && bump(count) > 0 { return Ok(99) }
    if true || bump(count) > 0 {} else { return Ok(99) }
    print_i64(count)?
    let arranged = Pair { right: bump(count), left: bump(count) }
    print_i64(combine(arranged.left, arranged.right))?
    print_i64(I64.from(b"é".len()))?
    var pair = Pair { left: 1, right: 2 }
    print_i64(both(pair.left, pair.right))?
    var input = bytes()
    input.push(0)
    input.set(0, 65)
    let data = owned(move input)
    print_i64(taken(data.view()))?
    match move forward(move data) {
        Ok(output) => { print_view(output.view())?
print_view(b"\n")? },
        Err(error) => { return Err(error) }
    }
    let initial = bytes()
    var storage = bytes()
    var view = initial.view()
    var i = 0
    while i < 2 {
        let n = view.len()
        view = initial.view()
        storage.push(1)
        view = storage.view()
        i = i + 1
    }
    print_i64(I64.from(view.len()))?
    var trimmed = b"abcd"
    var j = 0
    while j < 3 {
        trimmed = trimmed.slice(1, trimmed.len())
        j = j + 1
    }
    print_i64(I64.from(trimmed.len()))?
    var left = b"a"
    var right = b"bb"
    var k = 0
    while k < 2 {
        left = right.slice(0, right.len())
        right = left.slice(0, left.len())
        k = k + 1
    }
    print_i64(I64.from(left.len() + right.len()))?
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "evaluation");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"12\n2\n43\n2\n5\n1\nA\n2\n1\n4\n",
        b"",
    );
}

#[test]
fn value_arguments_snapshot_before_later_argument_mutation() {
    let directory = Directory::new();
    let source = directory.write(
        "main.kero",
        r#"
struct Counter { value: I64 }
fn bump(mut counter: Counter) -> I64 {
    counter.value = counter.value + 1
    counter.value
}
fn read(before: Counter, later: I64) -> I64 { before.value * 10 + later }
fn take(move before: Counter, later: I64) -> I64 { before.value * 10 + later }
fn scalar(before: I64, later: I64) -> I64 { before * 10 + later }
fn descriptor(before: ByteView, ignored: I64) -> I64 { I64.from(before.len()) }
fn main() -> Result[I64, IoError] {
    var counter = Counter { value: 1 }
    print_i64(read(counter, bump(counter)))?
    print_i64(take(counter, bump(counter)))?
    print_i64(scalar(counter.value, bump(counter)))?
    print_i64(counter.value)?
    var view = b"ab"
    print_i64(descriptor(view, { view = b"longer"
0 }))?
    print_i64(I64.from(view.len()))?
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "value-snapshots");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"12\n23\n34\n4\n2\n6\n",
        b"",
    );
}

#[test]
fn acquired_copies_are_independent_of_borrowed_storage() {
    let directory = Directory::new();
    let source = directory.write(
        "main.kero",
        r#"
struct Row { count: I64 }
struct Flags { enabled: Bool }
struct Packet { data: Bytes, count: I64 }
enum Choice { Value(Row), Empty }
fn and_flag(mut flag: Bool) -> Bool { true && flag }
fn or_field(flags: Flags) -> Bool { false || flags.enabled }
fn packet() -> Packet { Packet { data: bytes(), count: 4 } }
fn copy_row(mut source: Row) -> Row {
    let copy = source
    source.count = 9
    copy
}
fn copy_choice(mut source: Choice) -> Choice {
    let copy = move source
    source = Choice.Empty
    copy
}
fn main() -> Result[I64, IoError] {
    var row = Row { count: 3 }
    let before = copy_row(row)
    print_i64(before.count)?
    print_i64(row.count)?
    var rows: List[Row] = list()
    rows.push(before)
    let element = rows.at(0)
    rows.push(Row { count: 7 })
    print_i64(element.count)?
    print_i64(packet().count)?
    var choice = Choice.Value(Row { count: 5 })
    let copied = copy_choice(choice)
    match copied {
        Choice.Value(value) => { print_i64(value.count)? },
        Choice.Empty => { return Ok(99) }
    }
    match choice {
        Choice.Value(value) => { return Ok(99) },
        Choice.Empty => { print_i64(0)? }
    }
    var enabled = true
    if and_flag(enabled) && or_field(Flags { enabled: true }) { print_i64(1)? }
    else { return Ok(99) }
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "acquired-copies");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n9\n3\n4\n5\n0\n1\n",
        b"",
    );
}

#[test]
fn explicit_references_forward_and_resume_checked_capabilities() {
    let directory = Directory::new();
    let source = directory.write(
        "references.kero",
        r#"
struct Row { left: I64, right: I64, data: Bytes }
fn read(value: &I64) -> I64 { *value }
fn edit(move value: &mut I64) -> Unit { *value = *value + 1 }
fn field(row: &Row) -> &Bytes { &row.data }
fn left(move row: &mut Row) -> &mut I64 { &mut row.left }
fn choose['a, 'b, 'out](a: &'a I64, b: &'b I64, first: Bool) -> &'out I64
where 'a: 'out, 'b: 'out { if first { a } else { b } }
fn prefix(view: ByteView, end: I64) -> ByteView { view.slice(0, U64.from(end)) }
fn shared_child(mut parent: &mut I64) -> &I64 { &*parent }
fn exclusive_child(mut parent: &mut I64) -> &mut I64 { &mut *parent }
fn snapshot(value: &I64, ignored: I64) -> I64 { *value }
fn save['a](mut target: ByteView['a], source: ByteView['a]) -> Unit { target = source }
fn save_child['a](mut target: &'a I64, source: &'a mut I64) -> Unit { target = &*source }
fn choose_taken['a](move a:&'a mut I64,move b:&'a mut I64,first:Bool)->&'a mut I64{
    if first {return forward_taken(move a)}
    move b
}
fn roundtrip(move mut value:&mut I64)->&mut I64{
    var i=0
    while i<2 {value=relay_taken(move value);i=i+1}
    move value
}
fn forward_taken(move value:&mut I64)->&mut I64{relay_taken(move value)}
fn relay_taken(move value:&mut I64)->&mut I64{move value}
fn correlated(first:Bool)->I64{
    var a=1
    var b=2
    var parent=&mut a
    let replacement=&mut b
    let selected=if first{
        let old=&mut *parent
        parent=move replacement
        move old
    }else{&mut *replacement}
    let child=relay_taken(move selected)
    *parent=10
    *child=20
    *parent
}
enum Side{Left,Right}
fn correlated_match(side:Side)->I64{
    var a=1
    var b=2
    var parent=&mut a
    let replacement=&mut b
    let child=match side{
        Side.Left=>{let old=&mut *parent
            parent=move replacement
            move old},
        Side.Right=>{&mut *replacement}}
    *parent=30
    *child=40
    *parent
}
fn main() -> Result[I64, IoError] {
    var count = 1
    print_i64(read(&count))?
    edit(&mut count)
    let whole = &mut count
    let shared = &*whole
    print_i64(*shared)?
    let moved = move whole
    *moved = *moved + 3
    let child = &mut *moved
    *child = *child + 2
    *moved = *moved + 4
    print_i64(count)?
    var row = Row { left: 10, right: 20, data: bytes() }
    row.data.push(65)
    print_view(field(&row).view())?
    print_view(b"\n")?
    let parent = &mut row
    let a = &mut parent.left
    let b = &mut parent.right
    *a = *a + *b
    *b = *b + 1
    print_i64(parent.left + parent.right)?
    let selected = left(&mut *parent)
    *selected = *selected + 1
    print_i64(row.left)?
    print_i64(*choose(&row.left, &row.right, false))?
    print_view(prefix(b"hello", 2))?
    print_view(b"\n")?
    let one = 1
    let two = 2
    var selected_ref = &one
    print_i64(snapshot(selected_ref, { selected_ref = &two
0 }))?
    print_i64(*selected_ref)?
    var saved = b""
    save(saved, row.data.view())
    print_view(saved)?
    print_view(b"\n")?
    var datum = 7
    let exclusive = &mut datum
    var saved_child = &one
    save_child(saved_child, exclusive)
    print_i64(*saved_child)?
    print_i64(*exclusive)?
    *exclusive = 8
    print_i64(datum)?
    var data = bytes()
    data.push(65)
    let data_ref = &mut data
    *data_ref = bytes()
    data_ref.push(66)
    print_view(data_ref.view())?
    print_view(b"\n")?
    print_i64(read(&9))?
    var local = 1
    var local_parent = &mut local
    let local_shared = shared_child(local_parent)
    print_i64(*local_shared)?
    let local_exclusive = exclusive_child(local_parent)
    *local_exclusive = 3
    print_i64(*local_exclusive)?
    *local_parent = 4
    print_i64(local)?
    var first=10
    var second=20
    let parent_a=&mut first
    let parent_b=&mut second
    let first_child=&mut *parent_a
    let second_child=&mut *parent_b
    let owned_selected=choose_taken(move first_child,move second_child,true)
    *owned_selected=30
    print_i64(*parent_a+*parent_b)?
    let chosen_again=choose_taken(&mut *parent_a,&mut *parent_b,false)
    *chosen_again=40
    print_i64(*parent_a+*parent_b)?
    let next=roundtrip(&mut *parent_b)
    *next=50
    print_i64(*parent_a+*parent_b)?
    print_i64(correlated(true))?
    print_i64(correlated(false))?
    print_i64(correlated_match(Side.Left))?
    print_i64(correlated_match(Side.Right))?
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "references");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n11\nA\n51\n31\n21\nhe\n1\n2\nA\n7\n7\n8\nB\n9\n1\n3\n4\n50\n70\n80\n10\n10\n30\n30\n",
        b"",
    );
}

#[test]
fn taken_parameters_have_independent_storage_permissions() {
    let directory = Directory::new();
    let source = directory.write(
        "main.kero",
        r#"
struct Packet { data: Bytes, count: I64 }
fn grow(move mut data: Bytes) -> Bytes {
    data.push(65)
    data.push(66)
    if data.len() != 2 || data.at(1) != 66 { return bytes() }
    data.set(0, 67)
    data
}
fn consume(move data: Bytes) -> I64 { I64.from(data.len()) }
fn reset(move mut data: Bytes) -> Bytes {
    let previous = consume(move data)
    data = bytes()
    data.push(U8.from(previous))
    data
}
fn extend(move mut items: List[Bytes]) -> List[Bytes] {
    items.push(bytes())
    items
}
fn replace_field(move mut packet: Packet) -> Packet {
    packet.data = bytes()
    packet.data.push(68)
    packet.count = packet.count + 1
    packet
}
fn increment(move mut value: I64) -> I64 { value = value + 1
value }
fn rewrite(move mut view: ByteView) -> I64 {
    let prior = view.slice(0, view.len())
    view = b"changed"
    let before = I64.from(prior.len() * 10 + view.len())
    var owner = bytes()
    owner.push(68)
    view = owner.view()
    before + I64.from(view.at(0))
}
fn fail(move mut data: Bytes) -> Result[Bytes, IoError] {
    data.push(1)
    let unused = argument(9)?
    Ok(move data)
}
fn main() -> Result[I64, IoError] {
    let data = grow(bytes())
    print_view(data.view())?
    print_view(b"\n")?
    let replacement = reset(move data)
    print_i64(I64.from(replacement.at(0)))?
    let items: List[Bytes] = list()
    let extended = extend(move items)
    print_i64(I64.from(extended.len()))?
    let packet = Packet { data: bytes(), count: 4 }
    let replaced = replace_field(move packet)
    print_i64(replaced.count + I64.from(replaced.data.at(0)))?
    let count = 5
    print_i64(increment(count))?
    print_i64(count)?
    print_i64(rewrite(b"ab"))?
    match fail(bytes()) {
        Ok(_) => { return Ok(99) },
        Err(error) => { match error {
            IoError.Argument => { print_i64(9)? },
            IoError.Open => { return Ok(98) },
            IoError.Read => { return Ok(98) },
            IoError.TooLarge => { return Ok(98) },
            IoError.Write => { return Ok(98) }
        } }
    }
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "taken-writable");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"CB\n2\n1\n73\n6\n5\n95\n9\n",
        b"",
    );
}

#[test]
fn resolved_last_use_overwrites_and_reinitialization_execute_natively() {
    let directory = Directory::new();
    let source = directory.write(
        "flow.kero",
        r#"
fn append(n: I64, mut b: Bytes) -> I64 { b.push(65)
n + I64.from(b.len()) }
fn last_use() -> I64 {
    var b = bytes()
    let v = b.view()
    append(I64.from(v.len()), b)
}
fn branch(flag: Bool) -> I64 {
    var a = bytes()
    let b = bytes()
    var v = a.view()
    if flag { v = b.view() } else { v = b.view() }
    a.push(1)
    I64.from(v.len())
}
fn continuing(flag: Bool) -> I64 {
    var a = bytes()
    let b = bytes()
    var v = a.view()
    if flag { return 8 } else { v = b.view() }
    a.push(1)
    I64.from(v.len())
}
enum Switch { Left, Right }
fn matched() -> I64 {
    var a = bytes()
    let b = bytes()
    var v = a.view()
    match Switch.Left {
        Switch.Left => { v = b.view() },
        Switch.Right => { v = b.view() }
    }
    a.push(1)
    I64.from(v.len())
}
fn overwrite() -> I64 {
    var b = bytes()
    var v = b.view()
    v = { b.push(65)
b.view() }
    I64.from(v.len())
}
fn replace_owner() -> I64 {
    var b = bytes()
    b.push(65)
    let v = b.view()
    b = { let _ = v.len()
bytes() }
    I64.from(b.len())
}
fn initialized(flag: Bool) -> I64 {
    var b = bytes()
    let old = move b
    if flag { b = bytes() } else { b = bytes() }
    b.push(1)
    I64.from(b.len())
}
fn loop_body() -> I64 {
    var b = bytes()
    var i = 0
    while i < 2 { b = bytes()
b.push(1)
let _ = move b
i = i + 1 }
    i
}
fn consume(move b: Bytes) -> Bool { b.len() > 0 }
fn loop_condition() -> I64 {
    var b = bytes()
    b.push(1)
    while consume(move b) { b = bytes() }
    0
}
fn loop_overwrite() -> I64 {
    var a = bytes()
    let b = bytes()
    var v = a.view()
    var i = 0
    while i < 2 { v = b.view()
a.push(1)
let _ = v.len()
i = i + 1 }
    I64.from(a.len())
}
fn shadow() -> I64 {
    var b = bytes()
    let v = b.view()
    { let v = b"abc"
b.push(65)
let _ = v.len() }
    I64.from(b.len())
}
fn never_binding() -> I64 {
    if false { let unused = { return 7 } } else { let answer = 3
answer }
}
fn main() -> Result[I64, IoError] {
    print_i64(last_use())?
    print_i64(branch(true))?
    print_i64(branch(false))?
    print_i64(continuing(true))?
    print_i64(continuing(false))?
    print_i64(matched())?
    print_i64(overwrite())?
    print_i64(replace_owner())?
    print_i64(initialized(true))?
    print_i64(initialized(false))?
    print_i64(loop_body())?
    print_i64(loop_condition())?
    print_i64(loop_overwrite())?
    print_i64(shadow())?
    print_i64(never_binding())?
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "flow");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n0\n0\n8\n0\n0\n1\n0\n1\n1\n2\n0\n2\n1\n3\n",
        b"",
    );
}

#[test]
fn whole_record_destructuring_executes_transfer_rebinding_and_error_cleanup() {
    let directory = Directory::new();
    let source=directory.write("destructure.kero",r#"
struct Packet{bytes:Bytes,rows:List[Bytes],count:I64}
struct Both['a]{p:&'a mut I64,c:&'a mut I64}
struct Handle['a]{p:&'a mut I64}
fn packet()->Packet{var buffer=bytes();buffer.push(65);var rows:List[Bytes]=list();var row=bytes();row.push(66);rows.push(move row);Packet{bytes:move buffer,rows:move rows,count:5}}
fn split(move packet:Packet)->Bytes{let Packet{count:_,rows:_,bytes}=move packet;bytes}
fn early(move packet:Packet)->Result[I64,IoError]{let Packet{rows:_,bytes:_,count}=move packet;let arg=argument(999)?;Ok(count+I64.from(arg.len()))}
fn rebind['a](move h:Handle['a])->I64{var Handle{p}=move h;var n=7;p=&mut n;*p}
fn main()->Result[I64,IoError]{
    let bytes=split(packet())
    print_view(bytes.view())?
    match early(packet()){Ok(n)=>{print_i64(n)?},Err(e)=>{print_i64(5)?}}
    var n=1
    let p=&mut n
    let c=&mut *p
    let both=Both{p:move p,c:move c}
    let Both{c:child,p:parent}=move both
    *child=3
    print_i64(*parent)?
    print_i64(rebind(Handle{p:move parent}))?
    Ok(0)
}
"#);
    let binary = directory.build(&source, "destructure");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A5\n3\n7\n",
        b"",
    );
}

#[test]
fn marked_and_wrapped_results_keep_native_copy_semantics_across_modules() {
    let directory = Directory::new();
    directory.write(
        "library.kero",
        r#"
        #[must_use]
        pub struct Receipt{pub number:I64}
        #[must_use] pub enum Ack{Ready(Receipt),Empty}
        pub type Ticket=Receipt
        pub struct Envelope{pub result:Result[Ticket,IoError]}
        pub enum Carrier{Full(Envelope),Empty}
        pub struct Opaque{hidden:Result[I64,IoError]}
        pub fn issue(number:I64)->Ticket{Receipt{number:number}}
        pub fn identity(receipt:Receipt)->Receipt{receipt}
        pub fn opaque()->Opaque{Opaque{hidden:Ok(4)}}
    "#,
    );
    let source = directory.write(
        "main.kero",
        r#"
        import "library.kero" as lib
        fn main()->Result[I64,IoError]{
            let receipt=lib.issue(3)
            let copied=receipt
            let _=lib.identity(receipt)
            print_i64(receipt.number+copied.number)?
            let ack=lib.Ack.Ready(receipt)
            match ack{
                lib.Ack.Ready(ticket)=>{print_i64(ticket.number)?},
                lib.Ack.Empty=>{}
            }
            let envelope=lib.Envelope{result:Ok(copied)}
            let other=envelope
            let ticket=other.result?
            print_i64(ticket.number)?
            let _=lib.opaque()
            let _=lib.issue(9)
            Ok(0)
        }
    "#,
    );
    let check = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let binary = directory.build(&source, "must-use");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"6\n3\n3\n",
        b"",
    );
    for expression in [
        "lib.issue(1)",
        "lib.Ack.Empty",
        "lib.Carrier.Empty",
        "lib.opaque()",
        "lib.Envelope{result:Ok(lib.issue(1))}",
    ] {
        directory.write(
            "main.kero",
            format!("import \"library.kero\" as lib\nfn main()->I64{{{expression};0}}"),
        );
        let output = cli().arg("check").arg(&source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("T003"),
            "{output:?}"
        );
    }
}

#[test]
fn explicit_constructor_origins_preserve_native_patterns_and_owned_cleanup() {
    let directory = Directory::new();
    directory.write(
        "library.kero",
        r#"
        pub struct Packet['a,'unused]{pub tag:ByteView['a],pub data:Bytes}
        pub type Family['a,'unused]=Packet['a,'unused]
        pub enum Choice['a]{Full(Packet['a,'static]),Empty}
        pub type Selected['a]=Choice['a]
        pub type Answer['a]=Result[Packet['a,'static],IoError]
        pub type Count['a]=I64 where 'a:'static
        pub struct Handle['a]{pub p:&'a mut I64}
        pub struct Secret['a]{hidden:ByteView['a]}
        pub fn make['a](tag:ByteView['a])->Answer['a]{
            var data:Bytes=bytes()
            data.push(88)
            Answer['a].Ok(Family['a,'static]{tag:tag,data:move data})
        }
    "#,
    );
    let source = directory.write(
        "main.kero",
        r#"
        import "library.kero" as lib
        fn main()->Result[I64,IoError]{
            var input:Bytes=bytes()
            input.push(65)
            let family=lib.Family['_,'static]{tag:input.view(),data:bytes()}
            let lib.Packet['_,'static]{tag:first,data:_}=move family
            print_view(first)?
            let choice=lib.Selected['_].Full(lib.make['_](input.view())?)
            match move choice {
                lib.Selected['_].Full(packet)=>{
                    let lib.Family['_,'static]{tag,data}=move packet
                    print_view(tag)?
                    print_i64(I64.from(data.len()))?
                },
                lib.Choice['_].Empty=>{}
            }
            let literal=lib.Family['static,'static]{tag:b"B",data:bytes()}
            print_view(literal.tag)?
            print_view(b"\n")?
            print_i64(lib.Count['static].from(7))?
            var value=5
            let handle=lib.Handle['_]{p:&mut value}
            let lib.Handle['_]{p}=move handle
            *p=9
            print_i64(*p)?
            Ok(0)
        }
    "#,
    );
    let check = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let binary = directory.build(&source, "constructors");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"AA1\nB\n7\n9\n",
        b"",
    );
    for (program, code) in [
        (
            "import \"library.kero\" as lib\nfn main()->I64{let secret=lib.Secret['static]{hidden:missing};0}",
            "N003",
        ),
        (
            "import \"library.kero\" as lib\nfn main()->I64{var data:Bytes=bytes();data.push(65);let packet=lib.Family['static,'static]{tag:data.view(),data:bytes()};I64.from(packet.tag.len())}",
            "B003",
        ),
        (
            "import \"library.kero\" as lib\nfn f['a](p:lib.Packet['a,'static])->I64{let lib.Family['static,'static]{tag,data}=move p;0}\nfn main()->I64{0}",
            "B003",
        ),
    ] {
        directory.write("main.kero", program);
        let output = cli().arg("check").arg(&source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{output:?}"
        );
    }
}

#[test]
fn explicit_function_origins_use_native_calls_without_erasing_aliases_or_slots() {
    let directory = Directory::new();
    directory.write(
        "library.kero",
        r#"
        pub fn echo['a](v:ByteView['a])->ByteView['a]{v}
        pub fn forward['a](v:ByteView['a])->ByteView['a]{echo['a](v)}
        pub fn cleanup['a](move owner:Bytes,v:ByteView['a])->Result[ByteView['a],IoError]{Ok(echo['a](v))}
        pub fn bump['a](move p:&'a mut I64)->&'a mut I64{*p=*p+1;p}
        pub fn rebind['a](mut slot:&'a I64,next:&'a I64)->&'a I64{slot=next;slot}
        fn hidden['a](v:ByteView['a])->ByteView['a]{v}
    "#,
    );
    let source = directory.write(
        "main.kero",
        r#"
        import "library.kero" as lib
        fn main()->Result[I64,IoError]{
            print_view(lib.echo['static](b"A"))?
            var buffer:Bytes=bytes()
            buffer.push(66)
            print_view(lib.forward['_](buffer.view()))?
            print_view(lib.cleanup['_](bytes(),b"C")?)?
            var number=6
            let p=lib.bump['_](&mut number)
            print_i64(*p)?
            number=8
            print_i64(number)?
            let left=12
            let right=13
            var slot:&I64=&left
            let result=lib.rebind['_](slot,&right)
            print_i64(*result)?
            print_i64(*slot)?
            Ok(0)
        }
    "#,
    );
    let check = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let binary = directory.build(&source, "specialized");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"ABC7\n8\n13\n13\n",
        b"",
    );
    for (program, code) in [
        (
            "import \"library.kero\" as lib\nfn main()->I64{I64.from(lib.hidden['static](b\"A\").len())}",
            "N003",
        ),
        (
            "import \"library.kero\" as lib\nfn main()->I64{var data:Bytes=bytes();data.push(65);I64.from(lib.echo['static](data.view()).len())}",
            "B003",
        ),
    ] {
        directory.write("main.kero", program);
        let output = cli().arg("check").arg(&source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{output:?}"
        );
    }
}

#[test]
fn explicit_i64_conversions_preserve_values_effects_and_typed_success() {
    let directory = Directory::new();
    directory.write(
        "numbers.kero",
        r#"
        pub type Count=I64
        type Hidden=I64
        pub fn convert(move owned:Bytes,n:I64)->Result[I64,NumericError]{Ok(Count.try_from(n)?)}
        pub enum Wrapper{from(I64)}
        pub type Wrapped=Wrapper
    "#,
    );
    let mut text =
        String::from("import \"numbers.kero\" as numbers\nfn main()->Result[I64,IoError]{\n");
    let mut expected = String::new();
    for value in [i64::MIN, -1, 0, 1, i64::MAX] {
        for method in ["from", "wrapping_from", "saturating_from"] {
            text.push_str(&format!("print_i64(numbers.Count.{method}({value}))?\n"));
            expected.push_str(&format!("{value}\n"));
        }
        text.push_str(&format!("match numbers.convert(bytes(),{value}){{Ok(n)=>{{print_i64(n)?;()}},Err(e)=>{{print_i64(999)?;()}}}}\n"));
        expected.push_str(&format!("{value}\n"));
    }
    text.push_str(r#"
        var number=1
        print_i64(I64.from({print_i64(2)?;number=3;number}))?
        print_i64(number)?
        match I64.try_from({print_i64(4)?;5}){Ok(n)=>{print_i64(n)?;()},Err(e)=>{print_i64(999)?;()}}
        match numbers.Wrapped.from(6){numbers.Wrapped.from(n)=>{print_i64(n)?;()}}
        let dynamic=I64.from(argument(1)?.len())-1
        print_i64(I64.from(dynamic))?
        print_i64(I64.wrapping_from(dynamic))?
        print_i64(I64.saturating_from(dynamic))?
        match numbers.Count.try_from(dynamic){Ok(n)=>{print_i64(n)?;()},Err(e)=>{print_i64(999)?;()}}
        Ok(0)
    }
    "#);
    expected.push_str("2\n3\n3\n4\n5\n6\n");
    let source = directory.write("main.kero", &text);
    let binary = directory.build(&source, "conversions");
    for input in ["", "X", "ABCD"] {
        let number = input.len() as i64 - 1;
        let output = format!("{expected}{number}\n{number}\n{number}\n{number}\n");
        expect(
            &Command::new(&binary).arg(input).output().unwrap(),
            0,
            output.as_bytes(),
            b"",
        );
    }
    directory.write(
        "main.kero",
        "import \"numbers.kero\" as numbers\nfn main()->I64{numbers.Hidden.from(1)}",
    );
    let output = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("N003"),
        "{output:?}"
    );
}

#[test]
fn origin_aliases_elaborate_across_modules_and_preserve_native_cleanup() {
    let directory = Directory::new();
    directory.write(
        "library.kero",
        r#"
        import "main.kero" as app
        pub struct Packet['a]{pub tag:ByteView['a],pub owned:Bytes,pub values:List[Bytes]}
        pub enum Reply['a]{Full(ByteView['a]),None}
        pub type Family['a]=Packet['a]
        pub type Choice['a]=Reply['a]
        pub type Outcome['a]=Result[Family['a],IoError]
        pub type Gate['a]=I64 where 'a:'static
        pub type Relay['b]=Gate['b]
        pub type Ref['a]=&'a I64
        pub type Exclusive['a]=&'a mut I64
        pub fn make['a](tag:ByteView['a])->Outcome['a]{
            var owned=bytes()
            owned.push(88)
            var values:List[Bytes]=list()
            values.push(bytes())
            Ok(Family{tag:tag,owned:move owned,values:move values})
        }
        pub fn identity['a](p:Ref['a])->Ref['a]{p}
        pub fn mutate['a](move p:Exclusive['a])->Unit{*p=7}
        pub fn strict['a](tag:ByteView['a],token:Relay['a])->I64{I64.from(tag.len())+token+app.tick()}
    "#,
    );
    let source = directory.write(
        "main.kero",
        r#"
        import "library.kero" as lib
        pub fn tick()->I64{3}
        fn main()->Result[I64,IoError]{
            var data=bytes()
            data.push(65)
            let packet=lib.make(data.view())?
            let lib.Family{tag,owned,values}=move packet
            print_view(tag)?
            print_view(owned.view())?
            print_i64(I64.from(values.len()))?
            let choice:lib.Choice['_]=lib.Choice.Full(data.view())
            match choice{lib.Choice.Full(piece)=>{print_view(piece)?;()},lib.Choice.None=>{()}}
            var number=1
            let exclusive=&mut number
            lib.mutate(move exclusive)
            let shared:lib.Ref['_]=lib.identity(&number)
            print_i64(*shared)?
            print_i64(lib.strict(b"Q",4))?
            Ok(0)
        }
    "#,
    );
    expect(
        &cli().arg("check").arg(&source).output().unwrap(),
        0,
        b"checked 2 source file(s)\n",
        b"",
    );
    let binary = directory.build(&source, "origin-aliases");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"AX1\nA7\n8\n",
        b"",
    );
    directory.write(
        "main.kero",
        r#"
        import "library.kero" as lib
        pub fn tick()->I64{3}
        fn main()->I64{let data=bytes();lib.strict(data.view(),4)}
    "#,
    );
    let output = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("B003"),
        "{output:?}"
    );
}

#[test]
fn transparent_aliases_use_defining_modules_and_native_owned_layouts() {
    let directory = Directory::new();
    directory.write(
        "library.kero",
        r#"
        import "main.kero" as app
        pub type Count=app.Count
        pub struct Packet {pub data:Bytes,pub n:Count}
        pub type Bag=Packet
        pub enum Choice {Data(Bag),Empty}
        pub type Outcome=Choice
        pub type Label=ByteView['static]
        type Private=I64
        pub struct Opaque {secret:Count}
        pub type Token=Opaque
        pub fn make()->Bag {
            var b=bytes();b.push(65)
            Bag{data:move b,n:7}
        }
        pub fn label(v:Label)->ByteView {v}
    "#,
    );
    let source = directory.write(
        "main.kero",
        r#"
        import "library.kero" as library
        pub type Count=I64
        type Payload=library.Bag
        type Exit=Result[Count,IoError]
        fn main()->Exit {
            let Payload{data,n}=library.make()
            print_view(data.view())?
            print_i64(n)?
            print_i64(I64.from(library.label(b"hello").len()))?
            let choice=library.Outcome.Data(library.Bag{data:bytes(),n:8})
            match move choice {
                library.Outcome.Data(p)=>{
                    let Payload{data:_,n}=move p
                    print_i64(n)?
                },
                library.Outcome.Empty=>{}
            }
            Ok(0)
        }
    "#,
    );
    expect(
        &cli().arg("check").arg(&source).output().unwrap(),
        0,
        b"checked 2 source file(s)\n",
        b"",
    );
    let binary = directory.build(&source, "aliases");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A7\n5\n8\n",
        b"",
    );
    for (name, body, code) in [
        (
            "private-alias",
            "pub type Count=I64\ntype X=library.Private\nfn main()->I64{0}",
            "N003",
        ),
        (
            "private-field",
            "pub type Count=I64\nfn main()->I64{let token=library.Token{secret:7};0}",
            "N003",
        ),
        (
            "alias-cycle",
            "pub type Count=library.Count\nfn main()->I64{0}",
            "T001",
        ),
    ] {
        let source = directory.write(
            "main.kero",
            format!("import \"library.kero\" as library\n{body}"),
        );
        let output = cli().arg("check").arg(source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{name}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{name}: {output:?}"
        );
    }
}

#[test]
fn targeted_loops_transfer_values_and_unwind_only_crossed_regions() {
    let directory = Directory::new();
    let source = directory.write(
        "loops.kero",
        r#"
        fn unfinished(move b:Bytes,n:I64)->I64 { 999 }
        fn keep(b:Bytes,n:I64)->I64 { I64.from(b.len())+n }
        fn early()->Bytes {
            'done:loop {
                var discarded=bytes();discarded.push(90)
                var returned=bytes();returned.push(65)
                unfinished(move discarded,{break 'done returned})
            }
        }
        fn parts()->List[Bytes] {
            loop {
                var parts:List[Bytes]=list()
                var piece=bytes();piece.push(66)
                parts.push(move piece)
                break parts
            }
        }
        fn forward['a](move p:&'a mut I64)->&'a mut I64 { loop{break p} }
        fn run()->Result[Unit,IoError] {
            let returned=early();print_view(returned.view())?
            let pieces=parts();print_i64(I64.from(pieces.len()))?
            var prefix=bytes();prefix.push(67)
            print_i64(keep(prefix,loop{break 4}))?
            var n=0
            let found='outer:loop {
                n=n+1
                loop {
                    if n<3{continue 'outer}
                    break 'outer n
                }
            }
            print_i64(found)?
            n=0
            'scan:while {
                n=n+1
                if n<3{continue 'scan}
                if n==5{break 'scan}
                true
            } { n=n+1 }
            print_i64(n)?
            n=0
            let last=loop {
                var work=bytes();work.push(68)
                n=n+1
                if n<3{continue}
                break work.len()
            }
            print_i64(I64.from(last))?
            var x=1;var y=2;var p=&mut x
            let old=loop{let saved=move p;p=&mut y;break saved}
            *old=7;*p=8
            print_i64(x)?;print_i64(y)?
            let final_pointer=forward(&mut x)
            *final_pointer=9
            print_i64(x)?
            Ok(())
        }
        fn main()->I64{match run(){Ok(u)=>{0},Err(e)=>{1}}}
    "#,
    );
    let binary = directory.build(&source, "loops");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A1\n5\n3\n5\n1\n7\n8\n9\n",
        b"",
    );
}

#[test]
fn nonreturning_evaluation_has_no_phantom_continuation_or_invocation() {
    let directory = Directory::new();
    for (name, body, prefix) in [
        (
            "short-move",
            "let b = bytes()\nlet n = flag && { let _ = consume(move b)\nreturn 7 }\nI64.from(b.len())",
            "",
        ),
        (
            "short-origin",
            "let a = bytes()\nvar b = bytes()\nvar v = a.view()\nlet n = flag || { v = b.view()\nreturn 7 }\nb.push(1)\nI64.from(v.len())",
            "",
        ),
        (
            "assignment",
            "var b = bytes()\nlet v = b.view()\nif flag { b = { return 7 } }\nI64.from(v.len())",
            "",
        ),
        (
            "if-condition",
            "let b = bytes()\nif flag { if { let _ = consume(move b)\nreturn 7 } {} }\nI64.from(b.len())",
            "",
        ),
        (
            "while-condition",
            "let b = bytes()\nif flag { while { let _ = consume(move b)\nreturn 7 } {} }\nI64.from(b.len())",
            "",
        ),
        (
            "call",
            "let b = bytes()\nif flag { let n = number({ let _ = consume(move b)\nreturn 7 }) }\nI64.from(b.len())",
            "",
        ),
        (
            "unary",
            "let b = bytes()\nif flag { let n = -{ let _ = consume(move b)\nreturn 7 } }\nI64.from(b.len())",
            "",
        ),
        (
            "binary",
            "let b = bytes()\nif flag { let n = effect(3) + { let _ = consume(move b)\nreturn 7 } }\nI64.from(b.len())",
            "3\n",
        ),
        (
            "record",
            "let b = bytes()\nif flag { let n = Pending { data: bytes(), marker: effect(4), n: { let _ = consume(move b)\nreturn 7 } } }\nI64.from(b.len())",
            "4\n",
        ),
        (
            "variant",
            "let b = bytes()\nif flag { let n = Choice.Value({ let _ = consume(move b)\nreturn 7 }) }\nI64.from(b.len())",
            "",
        ),
        (
            "builtin",
            "let b = bytes()\nif flag { let _ = print_i64({ let _ = consume(move b)\nreturn 7 }) }\nI64.from(b.len())",
            "",
        ),
        (
            "mut-argument",
            "let b = bytes()\nif flag { let n = mutate({ let _ = consume(move b)\nreturn 7 }) }\nI64.from(b.len())",
            "",
        ),
    ] {
        // Both flags execute through the same checked function. The OR case
        // continues for true; the others continue for false.
        let returning_flag = if name == "short-origin" {
            "false"
        } else {
            "true"
        };
        let continuing_flag = if returning_flag == "true" {
            "false"
        } else {
            "true"
        };
        let source = directory.write(
            "never.kero",
            format!(
                r#"
struct Pending {{ data: Bytes, marker: I64, n: I64 }}
enum Choice {{ Value(I64) }}
fn consume(move b: Bytes) -> I64 {{ I64.from(b.len()) }}
fn number(n: I64) -> I64 {{ n }}
fn mutate(mut n: I64) -> I64 {{ n = n + 1
n }}
fn effect(n: I64) -> I64 {{ let _ = print_i64(n)
n }}
fn scenario(flag: Bool) -> I64 {{ {body} }}
fn main() -> Result[I64, IoError] {{
    print_i64(scenario({continuing_flag}))?
    print_i64(scenario({returning_flag}))?
    Ok(0)
}}
"#
            ),
        );
        let binary = directory.build(&source, name);
        let expected = format!("0\n{prefix}7\n");
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            expected.as_bytes(),
            b"",
        );
    }
    let source=directory.write("inhabitation.kero",r#"
enum Empty{}
struct Dead{bytes:Bytes,empty:Empty}
enum Choice{Missing(Dead),Present(Bytes)}
fn absurd(move n:Empty)->Never{match move n{}}
fn pointer(move p:&mut Empty)->I64{match p{}}
fn from_error(r:Result[Never,I64])->Result[I64,I64]{r?}
fn no_error(r:Result[I64,Never])->Result[I64,IoError]{Ok(r?)}
fn measure(move e:Choice)->I64{match move e{Choice.Missing(d)=>{let _=print_i64(999);true},Choice.Present(b)=>{I64.from(b.len())}}}
fn main()->Result[I64,IoError]{
    match from_error(Err(7)){Ok(n)=>{print_i64(n)?},Err(n)=>{print_i64(n)?}}
    print_i64(no_error(Ok(8))?)?
    var b=bytes()
    b.push(65)
    print_i64(measure(Choice.Present(move b)))?
    Ok(0)
}
"#);
    let binary = directory.build(&source, "inhabitation");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n8\n1\n",
        b"",
    );
    for (name, body) in [
        ("bottom-operand", "target(effect(),stop())"),
        (
            "bottom-suffix",
            "target({let _=effect();stop()},{return 9})",
        ),
        (
            "bottom-condition",
            "if {let _=effect();stop()}{target(9,9)}else{true}",
        ),
    ] {
        let source = directory.write(
            "bottom.kero",
            format!(
                r#"
fn stop()->Never{{let list:List[Never]=list();list.at(0)}}
fn target(a:I64,b:I64)->I64{{let _=print_i64(999);a+b}}
fn effect()->I64{{let _=print_i64(2);2}}
fn main()->I64{{{body}}}
"#
            ),
        );
        let binary = directory.build(&source, name);
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"2\n",
            trap::message(&source, "list.at(0)", "index out of bounds").as_bytes(),
        );
    }
}

#[cfg(unix)]
#[test]
fn cli_forwards_non_utf8_program_arguments_without_parsing_them() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let directory = Directory::new();
    let source = directory.write("main.kero", "fn main() -> Result[I64, IoError] { let data = argument(1)?\nprint_view(data.view())?\nOk(0) }");
    let argument = OsString::from_vec(b"-\xff".to_vec());
    let binary = directory.build(&source, "arguments");
    expect(
        &Command::new(binary).arg(&argument).output().unwrap(),
        0,
        b"-\xff",
        b"",
    );
    let output = cli()
        .arg("run")
        .arg(source)
        .arg("--")
        .arg(argument)
        .output()
        .unwrap();
    expect(&output, 0, b"-\xff", b"");
}

#[test]
fn inferred_applications_execute_constraints_without_freezing_descriptors() {
    let directory = Directory::new();
    let source = directory.write("inference.kero", r#"
fn same_result['a](x: Result[ByteView['a], I64], y: Result[ByteView['a], I64]) -> Unit {}
fn anchor_result['a](x: Result[ByteView['a], I64], witness: Result[ByteView['a], I64]) -> Unit {}
fn results['a, 'b](left: ByteView['a], right: ByteView['b], witness: Result[ByteView['b], I64]) -> I64 where 'a: 'b {
    let x: Result[ByteView, I64] = Ok(left)
    let y: Result[ByteView, I64] = Ok(right)
    var i = 0
    while i < 2 { same_result(x, y)
        i = i + 1 }
    anchor_result(x, witness)
    match x { Ok(v) => { I64.from(v.at(0)) }, Err(n) => { n } }
}
fn requires_result['a, 'b](x: Result[ByteView['a], I64], y: Result[ByteView['b], I64]) -> Unit where 'a: 'b {}
fn ordered['a, 'b](left: ByteView['a], right: ByteView['b], witness: Result[ByteView['b], I64]) -> I64 where 'a: 'b {
    let x: Result[ByteView, I64] = Ok(left)
    let y: Result[ByteView, I64] = Ok(right)
    var i = 0
    while i < 2 { requires_result(x, y)
        i = i + 1 }
    anchor_result(y, witness)
    match x { Ok(v) => { I64.from(v.at(0)) }, Err(n) => { n } }
}
fn same_list['a](x: List[ByteView['a]], y: List[ByteView['a]]) -> Unit {}
fn anchor_list['a](x: List[ByteView['a]], witness: List[ByteView['a]]) -> Unit {}
fn lists['a, 'b](left: ByteView['a], right: ByteView['b], witness: List[ByteView['b]]) -> I64 where 'a: 'b {
    var x: List[ByteView] = list()
    var y: List[ByteView] = list()
    x.push(left)
    y.push(right)
    same_list(x, y)
    anchor_list(x, witness)
    I64.from(y.at(0).at(0))
}
fn shorten_success['a, 'b](r: Result[ByteView['a], ByteView['b]]) -> Result[ByteView['b], ByteView['b]] where 'a: 'b { Ok(r?) }
fn shorten_error['a, 'b](r: Result[ByteView['b], ByteView['a]]) -> Result[ByteView['b], ByteView['b]] where 'a: 'b { Ok(r?) }
fn descriptor['a](input: ByteView['a], witness: Result[ByteView['a], I64]) -> I64 {
    var value = input
    let wrapped: Result[ByteView, I64] = Ok(value)
    anchor_result(wrapped, witness)
    var local = bytes()
    local.push(9)
    value = local.view()
    I64.from(value.at(0))
}
fn main() -> Result[I64, IoError] {
    let witness: Result[ByteView['static], I64] = Ok(b"B")
    var list_witness: List[ByteView['static]] = list()
    list_witness.push(b"B")
    print_i64(results(b"A", b"B", witness))?
    print_i64(lists(b"A", b"B", list_witness))?
    print_i64(descriptor(b"B", witness))?
    print_i64(ordered(b"A", b"B", witness))?
    let success: Result[ByteView['static], ByteView['static]] = Ok(b"C")
    let failure: Result[ByteView['static], ByteView['static]] = Err(b"D")
    print_i64(I64.from(match shorten_success(success) { Ok(v) => { v.at(0) }, Err(v) => { v.at(0) } }))?
    print_i64(I64.from(match shorten_error(failure) { Ok(v) => { v.at(0) }, Err(v) => { v.at(0) } }))?
    Ok(0)
}
"#);
    let binary = directory.build(&source, "inference");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"65\n66\n9\n65\n67\n68\n",
        b"",
    );
}

#[test]
fn stored_record_exclusives_execute_peers_replacement_and_cleanup() {
    let directory = Directory::new();
    for (name, source, expected) in [
        (
            "constructor",
            r#"
struct Handle['a] { p: &'a mut I64 }
fn make['a](move p: &'a mut I64)->Handle['a] { Handle {p:move p} }
fn read['a](h:Handle['a])->I64 {*h.p}
fn increment['a](move h:&mut Handle['a])->Unit {*h.p = *h.p + 1}
fn main()->Result[I64,IoError] {
 var x = 10
 var h = make(&mut x)
 print_i64(read(h))?
 increment(&mut h)
 print_i64(read(h))?
 let moved = move h
 print_i64(read(moved))?
 Ok(0)
}
"#,
            b"10\n11\n11\n".as_slice(),
        ),
        (
            "peers",
            r#"
struct Point { x:I64,y:I64 }
struct Pair['a] { left:&'a mut I64,right:&'a mut I64 }
fn split['a](move p:&'a mut Point)->Pair['a] {Pair{left:&mut p.x,right:&mut p.y}}
fn edit['a](p:Pair['a])->I64 {*p.left+*p.right}
fn main()->Result[I64,IoError]{
 var point=Point{x:1,y:2}
 let pair=split(&mut point)
 *pair.left=3
 *pair.right=4
 print_i64(edit(pair))?
 print_i64(point.x+point.y)?
 Ok(0)
}
"#,
            b"7\n7\n".as_slice(),
        ),
        (
            "replacement",
            r#"
struct Handle['a] { p: &'a mut I64 }
fn rebind_field['a](move h:&mut Handle['a], move n:&'a mut I64)->&'a mut I64 {
 h.p = move n
 &mut *h.p
}
fn rebind['outer,'a](move mut h:&'outer mut Handle['a], move n:&'outer mut Handle['a])->&'a mut I64 {
 h = move n
 &mut *h.p
}
fn main()->Result[I64,IoError] {
 var a=10
 var b=20
 var c=30
 var d=40
 var h=Handle {p:&mut a}
 let old=&*h.p
 h.p=&mut b
 *h.p=21
 print_i64(*old)?
 let child=rebind_field(&mut h,&mut c)
 *child=31
 print_i64(*child)?
 *h.p=32
 print_i64(*h.p)?
 var other=Handle {p:&mut d}
 let rebound=rebind(&mut h,&mut other)
 *rebound=41
 print_i64(*rebound)?
 *other.p=42
 print_i64(*other.p)?
 print_i64(*h.p)?
 Ok(0)
}
"#,
            b"10\n31\n32\n41\n42\n32\n".as_slice(),
        ),
        (
            "cleanup",
            r#"
struct Bundle['a] { p:&'a mut I64, data:Bytes }
fn bundle['a](move p:&'a mut I64, mark:I64)->Bundle['a] {
 var data=bytes()
 data.push(U8.from(mark))
 Bundle{p:move p,data:move data}
}
fn fail()->Result[Bytes,IoError]{Err(IoError.Open)}
fn attempt['a](mut b:Bundle['a],move replacement:&'a mut I64)->Result[I64,IoError]{
 b=Bundle{p:move replacement,data:fail()?}
 Ok(*b.p)
}
fn consume['a](move b:Bundle['a])->Result[Unit,IoError]{
 print_i64(*b.p)?
 print_view(b.data.view())?
 Ok(())
}
fn main()->Result[I64,IoError]{
 var x=5
 var y=6
 var b=bundle(&mut x,65)
 let moved=move b
 b=move moved
 match attempt(b,&mut y){Ok(n)=>{print_i64(n)?},Err(error)=>{print_i64(*b.p)?}}
 consume(move b)?
 print_i64(x)?
 print_i64(y)?
 Ok(0)
}
"#,
            b"5\n5\nA5\n6\n".as_slice(),
        ),
    ] {
        let source = directory.write("records.kero", source);
        let binary = directory.build(&source, name);
        expect(&Command::new(binary).output().unwrap(), 0, expected, b"");
    }
}

#[test]
fn modular_shifts_and_rotations_reduce_only_nonnegative_counts() {
    let operations = [
        ("wrapping_shl", i64::wrapping_shl as fn(i64, u32) -> i64),
        ("wrapping_shr", i64::wrapping_shr),
        ("rotate_left", i64::rotate_left),
        ("rotate_right", i64::rotate_right),
    ];
    let directory = Directory::new();
    let mut source = String::from("fn main()->Result[I64,IoError]{\n");
    let mut expected = String::new();
    for (method, reference) in operations {
        for value in [0, 1, -1, i64::MIN, i64::MAX, 0x1234_5678_9abc_def0] {
            for count in [0, 1, 63, 64, 65, 127, i64::MAX] {
                source.push_str(&format!("print_i64(({value}).{method}({count}))?\n"));
                expected.push_str(&format!("{}\n", reference(value, (count % 64) as u32)));
            }
        }
    }
    source.push_str("var value=1\nprint_i64(value.rotate_left({value=2;1}))?\nprint_i64(value)?\nlet reference=&value\nprint_i64(reference.wrapping_shr(65))?\nOk(0)\n}");
    expected.push_str("2\n2\n1\n");
    let source = directory.write("modular-bits.kero", source);
    let binary = directory.build(&source, "modular-bits");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );
    for (method, reference) in operations {
        let source = directory.write(
            &format!("{method}.kero"),
            format!(
                r#"
            fn left()->Result[I64,IoError]{{print_i64(1)?;Ok(-9223372036854775807)}}
            fn right()->Result[I64,IoError]{{print_i64(2)?;Ok(I64.from(argument(1)?.len())-1)}}
            fn main()->Result[I64,IoError]{{
                print_i64(left()?.{method}(right()?))?
                print_i64(999)?
                Ok(0)
            }}
        "#
            ),
        );
        let binary = directory.build(&source, method);
        for length in [1, 2, 64, 65, 66, 128] {
            let count = ((length - 1) % 64) as u32;
            let value = reference(i64::MIN + 1, count);
            let expected = format!("1\n2\n{value}\n999\n");
            expect(
                &Command::new(&binary)
                    .arg("x".repeat(length))
                    .output()
                    .unwrap(),
                0,
                expected.as_bytes(),
                b"",
            );
        }
        expect(
            &Command::new(&binary).arg("").output().unwrap(),
            70,
            b"1\n2\n",
            trap::message(
                &source,
                &format!("left()?.{method}(right()?)"),
                "negative wrapping shift or rotation count",
            )
            .as_bytes(),
        );
    }
}

#[test]
fn fallible_integer_operations_return_errors_without_poison_or_skipped_effects() {
    const HELPERS: &str = r#"
        type Fault=NumericError
        type Answer=Result[I64,Fault]
        fn classify(error:Fault)->I64 {
            match error {
                Fault.Overflow=>{0},Fault.ZeroDivisor=>{1},Fault.OutOfRange=>{2},
                Fault.InvalidShift=>{3},Fault.Inexact=>{4}
            }
        }
        fn show(answer:Answer)->Result[Unit,IoError] {
            match answer {
                Ok(value)=>{print_view(b"O")?;print_i64(value)?},
                Err(error)=>{print_view(b"E")?;print_i64(classify(error))?}
            }
            Ok(())
        }
        struct Owned {data:Bytes,nested:List[Bytes]}
        fn owned()->Owned {
            var nested:List[Bytes]=list()
            nested.push(bytes())
            Owned{data:bytes(),nested:move nested}
        }
        fn consume(move mut owner:Owned)->Result[Owned,Fault] {
            owner.data.push(10)
            let _scratch=bytes()
            let amount=(9223372036854775807).try_add(1)?
            owner.data.push(U8.from(amount))
            Ok(move owner)
        }
        fn caught()->I64 {
            match move consume(owned()) {
                Ok(value)=>{let _=move value;9},
                Err(error)=>{classify(error)}
            }
        }
    "#;
    fn remainder(left: i64, right: i64) -> Option<i64> {
        if right == -1 {
            Some(0)
        } else {
            left.checked_rem(right)
        }
    }
    fn shl(left: i64, right: i64) -> Option<i64> {
        u32::try_from(right)
            .ok()
            .and_then(|count| left.checked_shl(count))
    }
    fn shr(left: i64, right: i64) -> Option<i64> {
        u32::try_from(right)
            .ok()
            .and_then(|count| left.checked_shr(count))
    }
    let operations = [
        ("add", i64::checked_add as fn(i64, i64) -> Option<i64>),
        ("sub", i64::checked_sub),
        ("mul", i64::checked_mul),
        ("div", i64::checked_div),
        ("rem", remainder),
        ("shl", shl),
        ("shr", shr),
    ];
    let cases = [
        (i64::MAX, 1),
        (i64::MIN, -1),
        (i64::MIN, 1),
        (i64::MAX, -1),
        (i64::MAX, 2),
        (i64::MIN, 2),
        (i64::MAX, -2),
        (i64::MIN, i64::MIN),
        (-7, 3),
        (7, -3),
        (-2, 63),
        (-2, 64),
        (1, 99),
        (0, 0),
        (i64::MIN, 0),
        (1, 0),
    ];
    let expectation =
        |operation: &str, left: i64, right: i64, reference: fn(i64, i64) -> Option<i64>| {
            if let Some(value) = reference(left, right) {
                format!("O{value}\n")
            } else if matches!(operation, "div" | "rem") && right == 0 {
                "E1\n".to_owned()
            } else if matches!(operation, "shl" | "shr") {
                "E3\n".to_owned()
            } else {
                "E0\n".to_owned()
            }
        };
    let directory = Directory::new();
    let mut source = format!("{HELPERS}\nfn main()->Result[I64,IoError]{{\n");
    let mut expected = String::new();
    for (operation, reference) in operations {
        for (left, right) in cases {
            source.push_str(&format!("show(({left}).try_{operation}({right}))?\n"));
            expected.push_str(&expectation(operation, left, right, reference));
        }
    }
    for value in [i64::MIN, i64::MAX, -1, 0, 1] {
        source.push_str(&format!("show(({value}).try_neg())?\n"));
        expected.push_str(
            &value
                .checked_neg()
                .map_or_else(|| "E0\n".to_owned(), |value| format!("O{value}\n")),
        );
    }
    source.push_str(
        "show(Err(Fault.OutOfRange))?\nshow(Err(Fault.Inexact))?\nprint_i64(caught())?\nOk(0)\n}",
    );
    expected.push_str("E2\nE4\n0\n");
    let source = directory.write("try-numeric.kero", source);
    let binary = directory.build(&source, "try-numeric");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );

    let mut source = format!(
        r#"{HELPERS}
        fn left()->Result[I64,IoError]{{print_i64(1)?;Ok(-9223372036854775808)}}
        fn right()->Result[I64,IoError]{{print_i64(2)?;Ok(I64.from(argument(1)?.len())-1)}}
        fn main()->Result[I64,IoError]{{
    "#
    );
    for operation in ["div", "rem", "shl", "shr"] {
        source.push_str(&format!("show(left()?.try_{operation}(right()?))?\n"));
    }
    source.push_str("Ok(0)\n}");
    let source = directory.write("try-dynamic.kero", source);
    let binary = directory.build(&source, "try-dynamic");
    for length in [0, 1, 2, 64, 65, 100] {
        let count = length - 1;
        let mut expected = String::new();
        for (operation, reference) in operations {
            if matches!(operation, "div" | "rem" | "shl" | "shr") {
                expected.push_str("1\n2\n");
                expected.push_str(&expectation(operation, i64::MIN, count, reference));
            }
        }
        expect(
            &Command::new(&binary)
                .arg("x".repeat(length as usize))
                .output()
                .unwrap(),
            0,
            expected.as_bytes(),
            b"",
        );
    }
}

#[test]
fn integer_arithmetic_policies_match_fixed_width_reference_and_preserve_evaluation() {
    let directory = Directory::new();
    let mut source = String::from("fn main()->Result[I64,IoError]{\n");
    let mut expected = String::new();
    for (policy, operations) in [
        (
            "wrapping",
            [
                ("add", i64::wrapping_add as fn(i64, i64) -> i64),
                ("sub", i64::wrapping_sub),
                ("mul", i64::wrapping_mul),
                ("div", i64::wrapping_div),
            ],
        ),
        (
            "saturating",
            [
                ("add", i64::saturating_add as fn(i64, i64) -> i64),
                ("sub", i64::saturating_sub),
                ("mul", i64::saturating_mul),
                ("div", i64::saturating_div),
            ],
        ),
    ] {
        for (operation, reference) in operations {
            for (left, right) in [
                (i64::MAX, 1),
                (i64::MIN, -1),
                (i64::MIN, 1),
                (i64::MAX, -1),
                (i64::MAX, 2),
                (i64::MIN, 2),
                (i64::MAX, -2),
                (i64::MIN, i64::MIN),
                (i64::MAX, i64::MIN),
                (-3, -4),
                (-7, 3),
                (7, -3),
                (0, 1),
            ] {
                source.push_str(&format!(
                    "print_i64(({left}).{policy}_{operation}({right}))?\n"
                ));
                expected.push_str(&format!("{}\n", reference(left, right)));
            }
        }
        for left in [i64::MIN, i64::MAX, -1, 0, 1] {
            source.push_str(&format!("print_i64(({left}).{policy}_neg())?\n"));
            let result = if policy == "wrapping" {
                left.wrapping_neg()
            } else {
                left.saturating_neg()
            };
            expected.push_str(&format!("{result}\n"));
        }
    }
    // The receiver is copied before later arguments change its source slot.
    source.push_str("var x=7\nprint_i64(x.wrapping_add({x=9;1}))?\nprint_i64(x)?\nlet pointer=&x\nprint_i64(pointer.saturating_mul(2))?\nOk(0)\n}");
    expected.push_str("8\n9\n18\n");
    let source = directory.write("arithmetic.kero", &source);
    let binary = directory.build(&source, "arithmetic");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );

    for (policy, bound) in [("wrapping", i64::MIN), ("saturating", i64::MAX)] {
        let source = directory.write(
            &format!("{policy}-division.kero"),
            format!(
                r#"
            fn left()->Result[I64,IoError]{{ print_i64(1)?; Ok(-9223372036854775808) }}
            fn right()->Result[I64,IoError]{{ print_i64(2)?; Ok(I64.from(argument(1)?.len())-3) }}
            fn main()->Result[I64,IoError]{{
                print_i64(left()?.{policy}_div(right()?))?
                print_i64(999)?
                Ok(0)
            }}
        "#
            ),
        );
        let binary = directory.build(&source, &format!("{policy}-division"));
        for (argument, value) in [("xx", bound), ("xxxx", i64::MIN), ("xxxxx", i64::MIN / 2)] {
            expect(
                &Command::new(&binary).arg(argument).output().unwrap(),
                0,
                format!("1\n2\n{value}\n999\n").as_bytes(),
                b"",
            );
        }
        expect(
            &Command::new(&binary).arg("xxx").output().unwrap(),
            70,
            b"1\n2\n",
            trap::message(
                &source,
                &format!("left()?.{policy}_div(right()?)"),
                "integer arithmetic overflow or zero divisor",
            )
            .as_bytes(),
        );
    }
}

#[test]
fn integer_radices_and_parenthesized_minimum_literals_execute_without_casts() {
    let directory = Directory::new();
    let source = directory.write(
        "literals.kero",
        r#"
        fn main()->Result[I64,IoError]{
            print_i64(1_000)?
            print_i64(0xAB_cd)?
            print_i64(0b1010_1010)?
            print_i64(-(9_223_372_036_854_775_808))?
            print_i64(-((0x8000_0000_0000_0000)))?
            print_i64(-0x7fff_ffff_ffff_ffff)?
            print_i64(-0)?
            Ok(0)
        }
    "#,
    );
    let binary = directory.build(&source, "literals");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1000\n43981\n170\n-9223372036854775808\n-9223372036854775808\n-9223372036854775807\n0\n",
        b"",
    );
}

#[test]
fn integer_bits_and_comparisons_execute_with_fixed_width_and_checked_counts() {
    let directory = Directory::new();
    let source = directory.write(
        "bits.kero",
        r#"
        fn left()->Result[I64,IoError]{print_i64(1)?;Ok(0)}
        fn right()->Result[I64,IoError]{print_i64(2)?;Ok(3)}
        fn equal(a:Bool,b:Bool)->I64{if a==b {11} else {22}}
        fn flag(mark:I64,value:Bool)->Result[Bool,IoError]{print_i64(mark)?;Ok(value)}
        fn main()->Result[I64,IoError]{
            print_i64(~0)?
            print_i64(~-9223372036854775808)?
            print_i64(-9223372036854775808 & -1)?
            print_i64(-16 & 15)?
            print_i64(255 ^ 85)?
            print_i64(-9223372036854775808 | 1)?
            print_i64(1 << 0)?
            print_i64(1 << 63)?
            print_i64(9223372036854775807 << 1)?
            print_i64(-9223372036854775808 << 1)?
            print_i64(-1 >> 63)?
            print_i64(-9223372036854775808 >> 63)?
            print_i64(9223372036854775807 >> 63)?
            print_i64(-3 >> 1)?
            print_i64(8 >> 1 >> 1)?
            print_i64(1 << 2+1)?
            print_i64(1 | 2 ^ 3 & 6 << 1+2*1)?
            print_i64(equal(true,true))?
            print_i64(equal(true,false))?
            print_i64(if (1<2)!=false {1} else {0})?
            print_i64(left()? & right()?)?
            print_i64(if flag(5,false)?==flag(6,false)? {7} else {8})?
            if false && 1<<64==0 {return Ok(99)}
            if true || 1>>-1==0 {print_i64(4)?}
            Ok(0)
        }
    "#,
    );
    let binary = directory.build(&source, "bits");
    expect(&Command::new(binary).output().unwrap(),0,b"-1\n9223372036854775807\n-9223372036854775808\n0\n170\n-9223372036854775807\n1\n-9223372036854775808\n-2\n0\n-1\n-1\n0\n-2\n2\n8\n3\n11\n22\n1\n1\n2\n0\n5\n6\n7\n4\n",b"");

    for (name, operator, high_bit) in [
        ("left-shift", "<<", b"-9223372036854775808\n".as_slice()),
        ("right-shift", ">>", b"0\n".as_slice()),
    ] {
        let source = directory.write(
            "shift.kero",
            format!(
                r#"
            fn left()->Result[I64,IoError]{{print_i64(1)?;Ok(1)}}
            fn right(count:I64)->Result[I64,IoError]{{print_i64(2)?;Ok(count)}}
            fn main()->Result[I64,IoError]{{
                let count=I64.from(argument(1)?.len())-1
                print_i64(left()? {operator} right(count)?)?
                Ok(0)
            }}
        "#
            ),
        );
        let binary = directory.build(&source, name);
        for (length, tail) in [(1, b"1\n".as_slice()), (64, high_bit)] {
            let mut expected = b"1\n2\n".to_vec();
            expected.extend_from_slice(tail);
            expect(
                &Command::new(&binary)
                    .arg("x".repeat(length))
                    .output()
                    .unwrap(),
                0,
                &expected,
                b"",
            );
        }
        for length in [0, 65, 100] {
            expect(
                &Command::new(&binary)
                    .arg("x".repeat(length))
                    .output()
                    .unwrap(),
                70,
                b"1\n2\n",
                trap::message(
                    &source,
                    &format!("left()? {operator} right(count)?"),
                    "shift count outside the integer width",
                )
                .as_bytes(),
            );
        }
    }
}

#[test]
fn optimized_native_numeric_and_bounds_failures_are_defined_traps() {
    let directory = Directory::new();
    let source = directory.write(
        "remainder.kero",
        r#"
        fn main()->Result[I64,IoError] {
            let minus_one = if argument(0)?.len() > 0 {-1} else {-2}
            print_i64(-9223372036854775808 % minus_one)?
            print_i64(9223372036854775807 % minus_one)?
            print_i64(-7 % 3)?
            print_i64(7 % -3)?
            print_i64(-9223372036854775808 % 3)?
            Ok(0)
        }
    "#,
    );
    let binary = directory.build(&source, "remainder");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n-1\n1\n-2\n",
        b"",
    );
    for (name, body) in [
        ("add", "9223372036854775807 + 1"),
        ("sub", "-9223372036854775808 - 1"),
        ("mul", "9223372036854775807 * 2"),
        ("div", "1 / 0"),
        ("div-overflow", "-9223372036854775808 / -1"),
        ("rem-zero", "1 % 0"),
        ("neg", "let n = -9223372036854775808\n-n"),
        (
            "neg-parenthesized",
            "let n = -((0x8000_0000_0000_0000))\n-n",
        ),
        (
            "high-bit-index",
            "I64.from(b\"x\".at(0x8000_0000_0000_0000))",
        ),
        ("bounds", "I64.from(b\"x\".at(1))"),
        ("slice", "let v = b\"x\".slice(1, 0)\nI64.from(v.len())"),
        (
            "byte-conversion",
            "var b = bytes()\nb.push(U8.from(256))\n0",
        ),
        ("set", "var b = bytes()\nb.set(0, 1)\n0"),
        ("status", "256"),
    ] {
        let source = directory.write("trap.kero", format!("fn main() -> I64 {{ {body} }}"));
        let binary = directory.build(&source, name);
        let output = Command::new(binary).output().unwrap();
        assert_eq!(output.status.code(), Some(70), "{name}: {output:?}");
        assert!(output.stdout.is_empty(), "{name}: {output:?}");
        assert!(
            output.stderr.starts_with(b"kero trap: "),
            "{name}: {output:?}"
        );
    }
}

#[test]
fn aggregate_layout_and_owned_error_payloads_survive_scope_transfers() {
    let directory = Directory::new();
    let source = directory.write(
        "owners.kero",
        r#"
struct Bundle { mark: Bool, data: Bytes, spare: List[Bytes] }
enum Failure { Input(Bytes), Other }
fn make() -> Bundle {
    var data = bytes()
    data.push(65)
    var spare: List[Bytes] = list()
    spare.push(bytes())
    Bundle { mark: true, data: move data, spare: move spare }
}
fn choose(flag: Bool) -> Bundle { if flag { make() } else { make() } }
fn read(data: Bytes) -> I64 { I64.from(data.len()) }
fn fail(mut effects: I64) -> Result[List[Bytes], Failure] {
    effects = effects + 1
    Err(Failure.Input(bytes()))
}
fn partial(mut effects: I64) -> Result[Bundle, Failure] {
    Ok(Bundle { mark: true, data: bytes(), spare: fail(effects)? })
}
fn early(move keep: Bundle, mut effects: I64) -> Result[Bundle, Failure] {
    let _ = fail(effects)?
    Ok(move keep)
}
fn main() -> I64 {
    var sum = read(make().data)
    var bundles: List[Bundle] = list()
    var index = 0
    while index < 4 {
        bundles.push(choose(index % 2 == 0))
        if bundles.at(index).mark {
            sum = sum + I64.from(bundles.at(index).data.len())
        }
        index = index + 1
    }
    var units: List[Unit] = list()
    units.push(())
    units.push(())
    units.push(())
    sum = sum + I64.from(units.len())
    var effects = 0
    let result = partial(effects)
    sum = sum + match move result {
        Ok(value) => { I64.from(value.data.len()) },
        Err(error) => { match move error {
            Failure.Input(data) => { I64.from(data.len()) },
            Failure.Other => { 99 }
        } }
    }
    let _ = early(make(), effects)
    sum + effects
}
"#,
    );
    // One temporary read + four records + three zero-sized items + two effects.
    let binary = directory.build(&source, "owners");
    expect(&Command::new(binary).output().unwrap(), 10, b"", b"");
}

#[test]
fn checking_is_toolchain_independent_and_failed_builds_preserve_artifacts() {
    let directory = Directory::new();
    let source = directory.write("main.kero", "fn main() -> I64 { 0 }");
    let binary = directory.build(&source, "existing");
    let failed_toolchain = directory.write("failed-rustc", "#!/bin/sh\nexit 23\n");
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&failed_toolchain, fs::Permissions::from_mode(0o755)).unwrap();
    let failed = cli()
        .env("RUSTC", &failed_toolchain)
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let diagnostic = String::from_utf8(failed.stderr).unwrap();
    assert!(
        diagnostic.contains("runtime Rust compiler failed"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("exit status: 23"), "{diagnostic}");
    expect(&Command::new(&binary).output().unwrap(), 0, b"", b"");
    let missing_toolchain = directory.0.join("no-rustc");
    let output = cli()
        .env("RUSTC", &missing_toolchain)
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("overwrite a source file")
    );
    assert_eq!(
        fs::read_to_string(&source).unwrap(),
        "fn main() -> I64 { 0 }"
    );
    let output = cli()
        .env("RUSTC", &missing_toolchain)
        .arg("check")
        .arg(&source)
        .output()
        .unwrap();
    expect(&output, 0, b"checked 1 source file(s)\n", b"");
    for invalid in [false, true] {
        fs::write(
            &source,
            if invalid {
                "fn main() -> I64 { missing() }"
            } else {
                "fn main() -> I64 { 7 }"
            },
        )
        .unwrap();
        let output = cli()
            .env("RUSTC", &missing_toolchain)
            .arg("build")
            .arg(&source)
            .arg("--out")
            .arg(&binary)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(if invalid {
                "N002"
            } else {
                "cannot invoke runtime Rust compiler"
            }),
            "{error}"
        );
        expect(&Command::new(&binary).output().unwrap(), 0, b"", b"");
    }
    fs::write(&source, "fn main() -> I64 { 7 }").unwrap();
    let missing_llvm = directory.0.join("no-llvm");
    expect(
        &cli()
            .env("LLVM_BIN_DIR", &missing_llvm)
            .arg("check")
            .arg(&source)
            .output()
            .unwrap(),
        0,
        b"checked 1 source file(s)\n",
        b"",
    );
    let failed = cli()
        .env("LLVM_BIN_DIR", &missing_llvm)
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(
        String::from_utf8(failed.stderr)
            .unwrap()
            .contains("cannot invoke mlir-opt")
    );
    expect(&Command::new(&binary).output().unwrap(), 0, b"", b"");
    assert!(!fs::read_dir(&directory.0).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".kero-")
    }));
}

#[test]
fn file_graph_resolves_public_symbols_deduplicates_and_rejects_invalid_edges() {
    let directory = Directory::new();
    directory.write("shared.kero", "pub fn value() -> I64 { 4 }");
    directory.write(
        "left.kero",
        "import \"shared.kero\"\npub fn value() -> I64 { shared.value() }",
    );
    directory.write(
        "right.kero",
        "import \"./shared.kero\"\npub fn value() -> I64 { shared.value() }",
    );
    let main = directory.write("main.kero", "import \"left.kero\"\nimport \"right.kero\"\nfn main() -> I64 { left.value() + right.value() }");
    assert_eq!(kero::compile(&main).unwrap().source_count(), 4);
    fs::write(
        &main,
        "import \"shared.kero\"\nimport \"./shared.kero\"\nfn main() -> I64 { 0 }",
    )
    .unwrap();
    let error = kero::compile(&main).err().expect("invalid graph accepted");
    assert!(error.contains("duplicate import alias"), "{error}");
    directory.write("IoError.kero", "pub fn value() -> I64 { 4 }");
    fs::write(&main, "import \"IoError.kero\"\nfn main() -> I64 { 0 }").unwrap();
    assert!(
        kero::compile(&main)
            .err()
            .unwrap()
            .contains("reserved builtin name")
    );
    directory.write("types.kero", "pub fn exported() -> I64 { 4 }");
    for source in [
        "import \"types.kero\"\nstruct R { invalid: types.exported }\nfn main() -> I64 { 0 }",
        "import \"types.kero\"\nfn invalid(x: types.exported) -> I64 { 0 }\nfn main() -> I64 { 0 }",
    ] {
        fs::write(&main, source).unwrap();
        let error = kero::compile(&main).err().unwrap();
        assert!(
            error.contains("T001") && error.contains("function is not a type"),
            "{error}"
        );
    }
    directory.write("private.kero", "fn value() -> I64 { 4 }");
    fs::write(
        &main,
        "import \"private.kero\"\nfn main() -> I64 { private.value() }",
    )
    .unwrap();
    assert!(kero::compile(&main).err().unwrap().contains("N003"));

    directory.write(
        "worker-file.kero",
        "import \"main.kero\" as root\npub fn value()->I64{root.finish()}",
    );
    fs::write(&main, "import \"worker-file.kero\" as worker\npub fn finish()->I64{4}\nfn main()->I64{worker.value()}").unwrap();
    assert_eq!(kero::compile(&main).unwrap().source_count(), 2);
    let binary = directory.build(&main, "cycle");
    expect(&Command::new(binary).output().unwrap(), 4, b"", b"");
    for source in [
        "import \"worker-file.kero\" as I64\nfn main()->I64{0}",
        "import \"if.kero\"\nfn main()->I64{0}",
        "import \"worker-file.kero\" as worker\nimport \"worker-file.kero\" as worker\nfn main()->I64{0}",
    ] {
        fs::write(&main, source).unwrap();
        assert!(kero::compile(&main).err().unwrap().contains("N004"));
    }
}

#[test]
fn module_privacy_preserves_opaque_records_and_checks_external_access() {
    let directory = Directory::new();
    directory.write(
        "vault.kero",
        r#"
struct Hidden { value:I64 }
pub struct Token { secret:Hidden, pub count:I64 }
pub struct Open { pub value:I64 }
pub enum Event { Data(Token),Empty }
pub fn make(n:I64)->Token {Token{secret:Hidden{value:n},count:1}}
pub fn secret(token:Token)->I64 {token.secret.value}
pub fn borrow['a](move token:&'a Token)->&'a I64 {&token.secret.value}
"#,
    );
    let main = directory.write("main.kero", r#"
import "vault.kero"
fn main()->Result[I64,IoError] {
    var token=vault.make(7)
    token.count=3
    print_i64(token.count)?
    print_i64(vault.secret(token))?
    print_i64(*vault.borrow(&token))?
    let open=vault.Open{value:9}
    let vault.Open{value:opened}=open
    print_i64(opened)?
    match vault.Event.Data(token) {vault.Event.Data(value)=>{print_i64(value.count)?},vault.Event.Empty=>{}}
    Ok(0)
}
"#);
    let checked = cli().arg("check").arg(&main).output().unwrap();
    expect(&checked, 0, b"checked 2 source file(s)\n", b"");
    let binary = directory.build(&main, "privacy");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n7\n7\n9\n3\n",
        b"",
    );
    for body in [
        "let token=vault.make(1);token.secret.value",
        "var token=vault.make(1);token.secret.value=2;0",
        "let token=vault.make(1);let p=&token;p.secret.value",
        "var token=vault.make(1);let p=&mut token;p.secret.value=2;0",
        "vault.Token{count:3};0",
        "let vault.Token{count,secret:_}=vault.make(1);count",
        "let vault.Token{count}=vault.make(1);count",
    ] {
        fs::write(
            &main,
            format!("import \"vault.kero\"\nfn main()->I64{{{body}}}"),
        )
        .unwrap();
        let error = kero::compile(&main).err().expect("private field accepted");
        assert!(
            error.contains("N003") && error.contains("is private"),
            "{error}"
        );
    }
}

#[test]
fn shared_result_components_execute_acquisition_projection_and_propagation() {
    let directory = Directory::new();
    let source = directory.write("shared-result.kero", r#"
fn round['a, 'b](move mut r: Result[ByteView['a], ByteView['b]]) -> Result[ByteView['a], ByteView['b]] { let copy = r
copy }
fn unwrap['a, 'b](r: Result[ByteView['a], Unit]) -> Result[ByteView['b], Unit] where 'a: 'b { Ok(r?) }
fn pass_error['a](r: Result[I64, ByteView['a]]) -> Result[I64, ByteView['a]] { let n: I64 = r?
Ok(n + 1) }
fn reference(r: Result[&I64, Unit]) -> Result[&I64, Unit] { r }
fn mixed['a](move r: Result[ByteView['a], Bytes]) -> Result[ByteView['a], Bytes] { r }
fn save['a](mut r: Result[ByteView['a], Unit], v: ByteView['a]) -> Unit { r = Ok(v) }
fn main() -> Result[I64, IoError] {
var data = bytes()
data.push(65)
let r1: Result[ByteView, ByteView] = Ok(data.view())
match round(r1) { Ok(v) => { print_view(v)? }, Err(v) => { print_view(v)? } }
print_view(b"\n")?
let r2: Result[ByteView, ByteView] = Err(b"error\n")
match round(r2) { Ok(v) => { print_view(v)? }, Err(v) => { print_view(v)? } }
let r3: Result[ByteView, Unit] = Ok(b"short\n")
match unwrap(r3) { Ok(v) => { print_view(v)? }, Err(e) => { () } }
let r4: Result[I64, ByteView] = Err(b"propagated\n")
match pass_error(r4) { Ok(n) => { print_i64(n)? }, Err(v) => { print_view(v)? } }
let n = 7
let r5: Result[&I64, Unit] = Ok(&n)
match reference(r5) { Ok(p) => { print_i64(*p)? }, Err(e) => { () } }
let r6: Result[ByteView, Bytes] = Ok(b"affine\n")
match mixed(move r6) { Ok(v) => { print_view(v)? }, Err(e) => { print_i64(I64.from(e.len()))? } }
var r7: Result[ByteView, Unit] = Err(())
save(r7, b"stored\n")
match r7 { Ok(v) => { print_view(v)? }, Err(e) => { () } }
let nested: Result[Result[ByteView, Unit], Unit] = Ok(Ok(b"nested\n"))
match nested { Ok(payload) => { match payload { Ok(v) => { print_view(v)? }, Err(e) => { () } } }, Err(e) => { () } }
data.push(66)
print_i64(I64.from(data.len()))?
Ok(0)
}
"#);
    let binary = directory.build(&source, "shared-result");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A\nerror\nshort\npropagated\n7\naffine\nstored\nnested\n2\n",
        b"",
    );
}

#[test]
fn matching_modes_execute_payload_authority_and_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "matching.kero",
        r#"
enum Packet{Data(Bytes)}
struct Owned['a]{label:ByteView['a],data:Bytes}
enum Envelope['a]{Data(Owned['a])}
enum Choice['a]{Left(ByteView['a]),Right(ByteView['a])}
fn read(packet:&Packet)->&Bytes{match packet{Packet.Data(data)=>{data}}}
fn edit(move packet:&mut Packet)->&mut Bytes{match mut *packet{Packet.Data(data)=>{data}}}
fn inspect(data:&Bytes)->I64{I64.from(data.len())}
fn factory()->Packet{var data=bytes();data.push(67);Packet.Data(move data)}
fn envelope['a](label:ByteView['a])->Envelope['a]{Envelope.Data(Owned{label:label,data:bytes()})}
fn failed()->Result[I64,Unit]{
match factory(){Packet.Data(data)=>{let result:Result[I64,Unit]=Err(());let value=result?;Ok(value)}}
}
fn main()->Result[I64,IoError]{
var b=bytes()
b.push(65)
var packet=Packet.Data(move b)
print_i64(I64.from(match packet{Packet.Data(data)=>{data.len()}}))?
print_i64(I64.from(read(&packet).len()))?
let child=edit(&mut packet)
child.push(66)
print_i64(I64.from(child.len()))?
let owned=match move packet{Packet.Data(data)=>{move data}}
print_view(owned.view())?
print_view(b"\n")?
print_i64(inspect(match factory(){Packet.Data(data)=>{data}}))?
var n:Result[I64,Unit]=Ok(7)
match mut n{Ok(value)=>{*value=9},Err(unit)=>{()}}
print_i64(match n{Ok(value)=>{value},Err(unit)=>{0}})?
let copied=match envelope(owned.view()){Envelope.Data(payload)=>{payload.label}}
print_view(copied)?
print_view(b"\n")?
var released=bytes()
released.push(88)
var choice=Choice.Left(released.view())
match mut choice{Choice.Left(view)=>{*view=b"fixed"},Choice.Right(view)=>{*view=b"fixed"}}
released.push(89)
print_i64(I64.from(released.len()))?
var i=0
while i<3{
let second=match move factory(){Packet.Data(data)=>{move data}}
print_i64(I64.from(second.len()))?
match failed(){Ok(value)=>{print_i64(value)?},Err(unit)=>{()}}
i=i+1
}
Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "matching");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"1\n1\n2\nAB\n1\n9\nAB\n2\n1\n1\n1\n",
        b"",
    );
}

#[test]
fn exclusive_slots_execute_replacement_suspension_and_loop_transport() {
    let directory = Directory::new();
    let source = directory.write(
        "exclusive-slots.kero",
        r#"
struct Row['data]{piece:ByteView['data],payload:Bytes}
fn old_row['slot,'data](mut parent:&'slot mut Row['data],move next:&'slot mut Row['data])->&'slot ByteView['data]{
let previous=&parent.piece
parent=move next
previous
}
fn old_pointer['slot,'data](mut parent:&'slot mut &'data I64,move next:&'slot mut &'data I64)->&'slot &'data I64{
let previous=&*parent
parent=move next
previous
}
fn rebind['a](mut parent:&'a mut I64,move replacement:&'a mut I64)->&'a mut I64{
parent=move replacement
&mut *parent
}
fn old['a](mut parent:&'a mut I64,move replacement:&'a mut I64)->&'a mut I64{
let child=&mut *parent
parent=move replacement
move child
}
fn ancestor['a](mut slot:&'a mut I64,move parent:&'a mut I64)->&'a mut I64{
slot=&mut *parent
move parent
}
fn reset['a](mut slot:&'a mut I64,move parent:&'a mut I64)->Unit{
slot=move parent
}
fn write_pair(move left:&mut I64,move right:&mut I64)->Unit{
*left=31
*right=32
}
fn repeated(first:Bool)->I64{
var a=1
var b=2
var parent=&mut a
var replacement=&mut b
var i=0
while i<2{
let child=if first{
let previous=move parent
let child=&mut *previous
parent=move replacement
replacement=move previous
move child
}else{&mut *replacement}
*parent=10
*child=20
i=i+1
}
*parent
}
fn main()->Result[I64,IoError]{
var a=1
var b=2
var parent=&mut a
let child=rebind(parent,&mut b)
*child=12
print_i64(*child)?
*parent=13
print_i64(*parent)?
var c=3
var d=4
var peer=&mut c
let previous=old(peer,&mut d)
*previous=20
*peer=30
print_i64(*previous+*peer)?
write_pair(&mut *peer,&mut *previous)
print_i64(*previous+*peer)?
var e=5
var f=6
var slot=&mut e
let whole=ancestor(slot,&mut f)
*slot=40
print_i64(*slot)?
*whole=41
print_i64(*whole)?
var g=7
var h=8
var continuing=&mut g
let original=&mut h
reset(continuing,&mut *original)
*continuing=60
print_i64(*continuing)?
*original=61
print_i64(*original)?
print_i64(repeated(true))?
print_i64(repeated(false))?
var data_a=bytes()
data_a.push(65)
var data_b=bytes()
data_b.push(66)
let escaped={
var left=Row{piece:data_a.view(),payload:bytes()}
var right=Row{piece:data_b.view(),payload:bytes()}
right.payload.push(88)
var current=&mut left
let previous=old_row(current,&mut right)
*current=Row{piece:data_b.view(),payload:bytes()}
print_view(*previous)?
print_view(current.piece)?
*previous
}
print_view(escaped)?
print_view(b"\n")?
let n=7
let m=8
let replacement=9
var first=&n
var second=&m
var outer=&mut first
let old_inner=old_pointer(outer,&mut second)
*outer=&replacement
print_i64(* *old_inner)?
print_i64(* *outer)?
Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "exclusive-slots");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"12\n13\n50\n63\n40\n41\n60\n61\n10\n10\nABA\n7\n9\n",
        b"",
    );
}

#[test]
fn shared_list_components_execute_growth_transfer_and_nested_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "shared-lists.kero",
        r#"
fn append['a](mut saved:List[ByteView['a]], value:ByteView['a])->Unit{saved.push(value)}
fn first['a](saved:List[ByteView['a]])->ByteView['a]{saved.at(0)}
fn forward['a](move saved:List[ByteView['a]])->List[ByteView['a]]{move saved}
fn append_number(move saved:&mut List[I64])->Unit{saved.push(9)}
fn main()->Result[I64,IoError]{
var data=bytes()
data.push(65)
var saved:List[ByteView]=list()
append(saved,data.view())
let view=first(saved)
saved.push(b"second\n")
print_view(view)?
print_view(b"\n")?
let relocated=forward(move saved)
print_view(relocated.at(1))?
let after={var local:List[ByteView]=list()
local.push(data.view())
local.at(0)}
print_view(after)?
print_view(b"\n")?
let n=7
var refs:List[&I64]=list()
refs.push(&n)
print_i64(*refs.at(0))?
var wrapped:List[Result[ByteView,Unit]]=list()
wrapped.push(Ok(b"wrapped\n"))
wrapped.push(Err(()))
match wrapped.at(0){Ok(v)=>{print_view(v)?},Err(e)=>{()}}
var inner:List[ByteView]=list()
inner.push(data.view())
var outer:List[List[ByteView]]=list()
outer.push(move inner)
print_view(outer.at(0).at(0))?
print_view(b"\n")?
var numbers:List[I64]=list()
append_number(&mut numbers)
print_i64(numbers.at(0))?
Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "shared-lists");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A\nsecond\nA\n7\nwrapped\nA\n9\n",
        b"",
    );
}

#[test]
fn referenced_shared_contents_execute_alias_updates_forwarding_and_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "aliased.kero",
        r#"struct Row['a]{piece:ByteView['a], other:ByteView['a]}
struct Outer['a]{row:Row['a],count:I64}
struct Owned['a]{piece:ByteView['a],payload:Bytes}
fn copy['r,'a](row:&'r Row['a])->ByteView['a]{row.piece}
fn slot['r,'a](row:&'r Row['a])->&'r ByteView['a]{&row.piece}
fn project['r,'a](outer:&'r Outer['a])->&'r Row['a]{&outer.row}
fn save['r,'a](move row:&'r mut Row['a],piece:ByteView['a])->Unit{row.piece=piece}
fn add['r,'a](move values:&'r mut List[ByteView['a]],piece:ByteView['a])->Unit{values.push(piece)}
fn nested['r,'s,'a](row:&'r &'s Row['a])->ByteView['a]{row.piece}
fn equivalent['r,'a,'b](row:&'r Row['a])->&'r Row['b] where 'a:'b,'b:'a {row}
fn independent['a](piece:ByteView['a])->ByteView['a]{
    let owned=Owned{piece:piece,payload:bytes()}
    owned_piece(&owned)
}
fn owned_piece['r,'a](owned:&'r Owned['a])->ByteView['a]{owned.piece}
fn save_owned['a](move owned:&'a mut Owned['a],piece:ByteView['a])->Unit{owned.piece=piece}
fn reset_slot['a](move slot:&mut ByteView['a])->ByteView['static]{*slot=b"P";*slot}
fn reset_row['a](move row:&mut Row['a])->ByteView['static]{row.piece=b"Q";row.piece}
fn reset_branch['a](move slot:&mut ByteView['a],first:Bool)->ByteView['static]{
    if first {*slot=b"R"}else{*slot=b"S"}
    *slot
}
fn release_row['a](move row:&mut Row['a],move data:&'a mut Bytes)->Unit{
    row.piece=data.view()
    row.piece=b"T"
    data.set(0,85)
}
fn release_slot['a](mut slot:ByteView['a],move data:&'a mut Bytes)->Unit{
    slot=data.view()
    slot=b"V"
    data.set(0,87)
}
fn main()->Result[I64,IoError] {
    let escaped={let row=Row{piece:b"A",other:b"unused"}
copy(&row)}
    print_view(escaped)?
    let row:Row['static]=Row{piece:b"B",other:b"unused"}
    let pointer=&row
    print_view(nested(&pointer))?
    print_view(*slot(pointer))?
    let equal:&Row['static]=equivalent(pointer)
    print_view(equal.piece)?
    var left=bytes()
    left.push(67)
    var right=bytes()
    right.push(68)
    var pair=Row{piece:left.view(),other:right.view()}
    let alias=&mut pair
    alias.piece=b"E"
    left.push(70)
    print_view(alias.piece)?
    print_view(alias.other)?
    var target:Row['static]=Row{piece:b"old",other:b"unused"}
    save(&mut target,b"F")
    print_view(target.piece)?
    var values:List[ByteView['static]]=list()
    add(&mut values,b"G")
    print_view(values.at(0))?
    let temporary=(&Row{piece:b"H",other:b"unused"}).piece
    print_view(temporary)?
    var outer=Outer{row:Row{piece:b"I",other:b"unused"},count:0}
    let inside=project(&outer)
    outer.count=9
    print_view(inside.piece)?
    print_i64(outer.count)?
    var first=Row{piece:b"J",other:b"unused"}
    var second=Row{piece:b"K",other:b"unused"}
    var parent=&mut first
    let child=&*parent
    parent=&mut second
    print_view(child.piece)?
    parent.piece=b"L"
    print_view(parent.piece)?
    print_view(independent(b"M"))?
    let wrapped:Result[Row['static],Unit]=Ok(Row{piece:b"N",other:b"unused"})
    let reference=&wrapped
    let selected=match *reference {Ok(payload)=>{payload.piece},Err(error)=>{b"bad"}}
    print_view(selected)?
    var owned=Owned{piece:b"old",payload:bytes()}
    save_owned(&mut owned,b"O")
    print_view(owned.piece)?
    let static_piece={var data=bytes()
    data.push(65)
    var piece=data.view()
    reset_slot(&mut piece)}
    print_view(static_piece)?
    var data=bytes()
    data.push(66)
    var reset_target=Row{piece:data.view(),other:data.view()}
    print_view(reset_row(&mut reset_target))?
    print_view(reset_target.other)?
    var piece=data.view()
    print_view(reset_branch(&mut piece,true))?
    print_view(reset_branch(&mut piece,false))?
    var released_row=Row{piece:b"",other:b""}
    release_row(&mut released_row,&mut data)
    print_view(released_row.piece)?
    print_view(data.view())?
    var released_slot=b""
    release_slot(released_slot,&mut data)
    print_view(released_slot)?
    print_view(data.view())?
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "aliased");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"ABBBEDFGHI9\nJLMNOPQBRSTUVW",
        b"",
    );
}

#[test]
fn nominal_borrowed_components_execute_construction_replacement_and_nested_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "nominal.kero",
        r#"struct Link['a,'b] where 'a:'b {
    first:ByteView['a]
    second:ByteView['b]
}
struct Envelope['a] {
    link:Link['a,'a]
    payload:Bytes
}
struct Point['a] {
    value:&'a I64
    piece:ByteView['a]
}
struct Token['a] {}
enum Maybe['a] {
    Empty
    Found(Envelope['a])
}
fn forward['a,'b](link:Link['a,'b])->ByteView['b]{link.first}
fn rebind['a,'b](mut link:Link['a,'b],piece:ByteView['a])->Unit{link.first=piece}
fn take['a](move value:Maybe['a])->Result[I64,IoError] {
    match value {
        Maybe.Empty=>{Ok(0)},
        Maybe.Found(payload)=>{print_view(payload.link.second)?
Ok(I64.from(payload.payload.len()))}
    }
}
fn token_size['a,'r](token:&'r Token['a])->I64{9}
fn main()->Result[I64,IoError] {
    var link=Link{first:b"alpha",second:b"beta"}
    print_view(forward(link))?
    print_view(link.second)?
    rebind(link,b"gamma")
    print_view(link.first)?
    var left=bytes()
    left.push(65)
    var right=bytes()
    right.push(66)
    var pair=Link{first:left.view(),second:right.view()}
    pair.first=b"Z"
    left.push(67)
    print_view(pair.second)?
    let n=17
    let point=Point{value:&n,piece:b"point"}
    print_i64(*point.value)?
    let token:Token['static]=Token{}
    print_i64(token_size(&token))?
    var entries:List[Link]=list()
    entries.push(Link{first:b"list",second:b"element"})
    print_view(entries.at(0).first)?
    var data=bytes()
    data.push(1)
    let envelope=Envelope{link:Link{first:b"affine",second:b"owned"},payload:move data}
    let found=Maybe.Found(move envelope)
    print_i64(take(move found)?)?
    let empty:Maybe['static]=Maybe.Empty
    print_i64(take(move empty)?)?
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "nominal");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"alphabetagammaB17\n9\nlistowned1\n0\n",
        b"",
    );
}
