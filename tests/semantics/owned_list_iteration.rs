use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

fn run(source: &str, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "owned-iteration");
    expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
}

#[test]
fn owning_for_moves_items_and_drops_only_the_unvisited_suffix_on_exit() {
    let source = r#"
struct Record { id: int }
impl Drop for Record {
    fn drop(self) { let _ = print_int(self.id + 100) }
}
fn batch() -> List[Record] {
    var records = List[Record].new()
    records.push(Record {id: 10})
    records.push(Record {id: 20})
    records.push(Record {id: 30})
    records
}
fn stop(records: List[Record]) -> Result[void, Record] {
    for record in records {
        if record.id == 10 {
            continue
        }
        return Err(record)
    }
    Ok(())
}
fn main() -> Result[void, IoError] {
    for record in batch() {
        print_int(record.id)?
        break
    }
    print_int(1)?
    let Err(record) = stop(batch()) else { assert(false); return Ok(()) }
    print_int(record.id)?;
    drop(record);
    for record in List[Record].new() {
        assert(false)
    }
    print_int(2)
}
"#;
    run(source, b"10\n110\n120\n130\n1\n110\n130\n20\n120\n2\n");
    let moved = source.replace("    Ok(())\n}", "    let _ = records.len()\n    Ok(())\n}");
    let error = check_source(&moved).err().expect("for consumes the list");
    assert_eq!(error.code, "B001", "{error:?}");

    let primitive =
        check_source("fn take(list: mut List[int]) -> Option[int] { _pop_list_front(move list) }")
            .err()
            .expect("front extraction is not a user-visible intrinsic");
    assert_eq!(primitive.code, "N002", "{primitive:?}");
    assert!(
        primitive.message.contains("_pop_list_front"),
        "{primitive:?}"
    );
}

#[test]
fn borrowed_for_break_keeps_the_original_affine_cursor_and_its_suffix() {
    let source = r#"
import std.iter.{IntoIterator, Iterator}

struct Record { id: int, data: Bytes }
impl Drop for Record {
    fn drop(self: mut Self) { print_int(self.id + 100).unwrap() }
}
fn row(id: int, marker: u8) -> Record {
    var data = Bytes.new()
    data.push(marker).unwrap()
    Record {id, data}
}
fn main() -> Result[void, IoError] {
    var pending: List[Record] = List.new()
    pending.push(row(1, b'A'))
    pending.push(row(2, b'B'))
    pending.push(row(3, b'C'))
    var cursor = pending.into_iter()
    var starts = 0
    for item in { starts += 1; mut cursor } {
        print_int(item.id)?
        assert(item.data.at(0) == if item.id == 1 { b'A' } else { b'B' })
        if item.id == 2 { break }
    }
    assert(starts == 1)
    let rest = {
        let reference = mut cursor
        reference.next().unwrap()
    }
    assert(rest.data.at(0) == b'C')
    print_int(rest.id)?
    drop(rest)
    match cursor.next() {
        .Some(_) => assert(false),
        .None => {},
    }
    Ok(())
}
"#;
    let manual = source.replace(
        "for item in { starts += 1; mut cursor }",
        "while let Some(item) = { if starts == 0 { starts += 1 }; cursor.next() }",
    );
    let trace = b"1\n101\n2\n102\n3\n103\n";
    run(&manual, trace);
    run(source, trace);
}

#[test]
fn borrowed_for_retains_exclusive_slice_items_past_cursor_cleanup() {
    let source = r#"
import std.iter.{IntoIterator, Iterator}

fn main() {
    var list: List[int] = List.new()
    list.push(10)
    list.push(20)
    list.push(30)
    let (first, second) = {
        var cursor = list.view_mut().into_iter()
        var result = None
        for value in mut cursor {
            result = Some(value)
            break
        }
        (result.unwrap(), cursor.next().unwrap())
    }
    deref first += 1
    deref second += 2
    assert(list[0] == 11)
    assert(list[1] == 22)
    assert(list[2] == 30)
}
"#;
    run(source, b"");
    let early = source.replace(
        "    deref first += 1",
        "    list.push(40)\n    deref first += 1",
    );
    crate::rejected_at(&early, "B002", "live loan", "list.push(40)");
}

#[test]
fn a_cursor_step_through_a_generic_requirement_retains_the_extracted_owner() {
    let source = r#"
import std.io.{stdout, Write}
import std.iter.{IntoIterator, Iterator}

struct Row[origin data] { content: ByteView[origin data], code: int }

fn first[I: Iterator](items: mut I) -> Option[I.Item] {
    items.next()
}

fn peel[origin backing](rows: List[Row[origin backing]]) -> Row[origin backing] {
    var cursor = IntoIterator.into_iter(rows)
    first(mut cursor).unwrap()
}

fn main() -> Result[void, IoError] {
    var a = Bytes.new()
    var b = Bytes.new()
    a.push(b'A').unwrap()
    b.push(b'B').unwrap()
    var rows = List[Row].new()
    rows.push(Row {content: a.view(), code: 1})
    rows.push(Row {content: b.view(), code: 2})
    let saved = peel(rows)
    print_int(saved.code)?
    var output = stdout()
    output.write_all(saved.content)?
    a.push(b'a').unwrap()
    b.push(b'b').unwrap()
    output.write_all(a.view())?
    output.write_all(b.view())
}
"#;
    run(source, b"1\nAAaBb");
    let early = source.replace(
        "    output.write_all(saved.content)?\n    a.push(b'a').unwrap()",
        "    a.push(b'a').unwrap()\n    output.write_all(saved.content)?",
    );
    let error = check_source(&early)
        .err()
        .expect("the actual owner's loan survives cursor cleanup");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(error.message.contains("live loan"), "{error:?}");
}
