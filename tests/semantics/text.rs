use crate::support;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn owning_text_is_a_private_library_record_with_ordinary_moves_and_loans() {
    for source in [
        r#"import std.text
fn lend[origin a](value:ref[a] text.TextBuilder)->TextView[origin a]{value.view()}
fn main()->i64{var value=text.TextBuilder.new();value.append("é");let part=lend(ref value);let n=part.count_scalars();value.append("🌍");let raw=value.into_bytes();i64.from(n+raw.len())}"#,
        r#"import std.text as words
fn main()->Result[i64,words.TextError]{var raw=Bytes.new();raw.push(195).unwrap();raw.push(169).unwrap();let value=words.Text.from_bytes(move raw)?;Ok(i64.from(value.count_scalars()))}"#,
        r#"import std.text
struct Row[origin a]{part:TextView[origin a]}
fn main()->Result[i64,SliceError]{let value=text.Text.from_view("Aé");let row=Row{part:value.try_slice(1,3)?};var saved:List[TextView]=List[_].new();saved.try_push(row.part).unwrap();Ok(i64.from(saved[0].count_scalars()))}"#,
        r#"import std.text
fn main()->i64{var value=text.TextBuilder.new();value.append("A");let copy=text.Text.from_view(value.view());value.append(copy.view());let raw=value.into_bytes();i64.from(raw.len())}"#,
        r#"import std.text
fn main()->i64{match text.Text.from_bytes(Bytes.new()){Ok(value)=>{let raw=value.try_into_bytes().unwrap();i64.from(raw.len())},Err(error)=>{let text.TextError{bytes,cause}=error;let _=cause;i64.from(bytes.len())}}}"#,
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for source in [
        r#"import std.text
fn main()->i64{var value=text.TextBuilder.new();value.append("A");let part=value.view();value.append("é");i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{let value=text.Text.from_view("A");let part=value.view();let raw=value.try_into_bytes().unwrap();let _=raw;i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{let part={let value=text.Text.from_view("A");value.view()};i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{let part=text.Text.from_view("A").view();i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{var value=text.TextBuilder.new();value.append("A");value.try_append(value.view());0}"#,
        r#"import std.text
fn main()->i64{let value=text.Text.from_view("A");let again=value;i64.from(value.len()+again.len())}"#,
    ] {
        assert!(
            vero::check_source(source).is_err_and(|error| error.code.starts_with('B')),
            "must preserve ownership and borrowing: {source}"
        );
    }
    for source in [
        r#"import std.text
fn main()->i64{let value=text.Text{storage:.Static("A")};let _=value;0}"#,
        r#"import std.text
fn main()->i64{let value=text.Text.new();let _=value.storage;0}"#,
        r#"import std.text
fn main()->i64{let _=text.Text.from_view(b"\xff");0}"#,
        r#"import std.text
fn main()->i64{var value=text.TextBuilder.new();value.append(b"\xff");0}"#,
        r#"import std.text
fn main()->i64{var value=text.Text.new();value.append("A");0}"#,
        r#"import std.text
fn main()->i64{let _=text.Text.new().into_bytes();0}"#,
        r#"import std.text
fn forge(value:_TextBacking){}"#,
        r#"fn main()->i64{let _=_text_freeze(Bytes.new());0}"#,
        r#"import std.text
fn main()->i64{var bytes=Bytes.new();let _=text._text_try_append_within(mut bytes,0,0);0}"#,
        r#"fn main()->i64{let _=_text_view(ref Bytes.new());0}"#,
        r#"import std.text
fn main()->i64{let _=text._text_view(ref Bytes.new());0}"#,
    ] {
        assert!(vero::check_source(source).is_err(), "{source}");
    }
    crate::rejected_at(
        r#"import std.text
fn main()->i64{let _=text.Text.from_view("é").unwrap();0}"#,
        "N002",
        "unknown method unwrap",
        "text.Text.from_view(\"é\").unwrap()",
    );
}

#[test]
fn native_text_transfers_bytes_returns_invalid_owners_and_appends_valid_text() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/text/native_text_transfers_bytes_returns_invalid_owners_and_appends_valid_text.vro"),
        "owning-text",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        1,
        b"2\n1\n\xc3\xa918\n9\n\xc3\xa9\xf0\x9f\x8c\x8d\0e\xcc\x81\xf0\x9f\x8c\x8d\0e\xcc\x8118\n4\n\xf0\x9f\x8c\x8d\0e\xcc\x810\nA\xff1\n99\n",
        b"std::text.TextError\n",
    );
}

#[test]
fn native_text_allocation_policy_preserves_refusals_and_never_unwinds_hosted_calls() {
    let directory = Directory::new();
    let source = directory.write(
        "allocation-policy.vro",
        include_str!("../fixtures/text/allocation_policy.vro"),
    );
    let allocator = directory.write(
        "allocator.rs",
        include_str!("../fixtures/text/fail_text_allocation.rs"),
    );
    // Compile the unmodified staged runtime with a test-only global allocator.
    let wrapper = directory.write(
        "rustc",
        "#!/bin/sh\nset -eu\nfor source; do :; done\nprintf '\\n' >> \"$source\"\ncat \"$TEXT_TEST_ALLOCATOR_FILE\" >> \"$source\"\nexec \"$REAL_RUSTC\" \"$@\"\n",
    );
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let binary = directory.as_ref().join("allocation-policy");
    support::compiler::expect_build(
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("build")
            .arg(source)
            .arg("-o")
            .arg(&binary)
            .env("TEXT_TEST_ALLOCATOR_FILE", allocator)
            .env(
                "REAL_RUSTC",
                std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()),
            )
            .env("RUSTC", wrapper)
            .output()
            .unwrap(),
    );
    let run = |operation: &str, refusal: &str| {
        Command::new(&binary)
            .arg(operation)
            .env("VERO_TEXT_TEST_REFUSAL", refusal)
            .output()
            .unwrap()
    };

    for stage in ["p", "b", "f"] {
        for operation in ["V", "C"] {
            expect(&run(operation, stage), 0, b"", b"");
        }
    }
    for operation in ["F", "B"] {
        expect(&run(operation, "r"), 0, b"", b"");
    }
    for operation in ["R", "A", "W"] {
        expect(&run(operation, "g"), 0, b"", b"");
    }

    for (operation, refusal, diagnostic) in [
        ("v", "p", "out of memory"),
        ("v", "b", "out of memory"),
        ("v", "f", "out of memory"),
        ("c", "p", "out of memory"),
        ("r", "p", "out of memory"),
        ("a", "b", "out of memory"),
        ("w", "g", "out of memory"),
        ("f", "r", "out of memory"),
        ("o", "", "capacity overflow"),
        ("n", "", "negative capacity request"),
        ("s", "", "text slice boundary invalid"),
        ("d", "", "slice bounds invalid"),
    ] {
        let output = run(operation, refusal);
        assert_eq!(
            output.status.code(),
            Some(70),
            "{operation}/{refusal}: {output:?}"
        );
        // Only the statement preceding the operation runs, not its continuation
        // or the caller's Drop hook. For hosted freeze the allocator also checks
        // the refused builder was not released before termination.
        assert_eq!(output.stdout, b"40\n", "{operation}/{refusal}: {output:?}");
        assert!(
            output
                .stderr
                .starts_with(format!("vero trap: {diagnostic}\n").as_bytes()),
            "{operation}/{refusal}: {output:?}"
        );
    }
}

#[test]
fn native_frozen_text_can_be_shared_and_recovers_bytes_only_when_unique() {
    let source = include_str!("../fixtures/text/freeze_recovery.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "freeze-recovery");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"one=\xc3\xa96\n",
        b"",
    );

    let conflict = source
        .replace(
            "    let published = publish(output)",
            "    let part = output.view()\n    let published = publish(output)",
        )
        .replace(
            "    let alias = published.share()",
            "    let _ = print_view(part.as_bytes())\n    let alias = published.share()",
        );
    crate::rejected_at(
        &conflict,
        "B002",
        "live loan",
        "publish(output) catch refused",
    );
}

#[test]
fn native_append_within_reuses_generated_utf8_and_reports_entry_range_errors() {
    let source = include_str!("../fixtures/text/append_within.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "append-within");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\none=\xc3\xa9&amp;|two=\xc3\xa9&amp;\xc3\xa9\xc3\xa9\xc3\xa9e\xcc\x81\0\xcc\x81\0",
        b"",
    );

    let conflict = r#"import std.text
fn main()->i64 {
    var output = text.TextBuilder.new()
    output.append("é")
    let held = output.view()
    output.append_within(0,2)
    i64.from(held.len())
}"#;
    crate::rejected_at(conflict, "B002", "live loan", "output.append_within(0,2)");
}

#[test]
fn native_owning_ranges_retain_old_text_without_borrowing_the_replaced_owner() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/text/owning_ranges.vro"),
        "owning-ranges",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"\xc3\xa9oldolda=fresh\n\xc3\xa9",
        b"",
    );

    let conflict = r#"import std.text
fn main()->i64 {
    let original = text.Text.from_view("[é]")
    let range = original.range(1, 3)
    let _ = original
    let held = range.view()
    let _ = range.try_into_bytes()
    i64.from(held.len())
}"#;
    crate::rejected_at(conflict, "B002", "live loan", "range.try_into_bytes()");

    let trap = directory.build(
        r#"import std.text
fn main()->i64 {
    let original = text.Text.from_view("[é]")
    let selected = original.range(1, 3)
    let _ = selected.range(1, 1)
    0
}"#,
        "range-boundary",
    );
    let output = Command::new(trap).output().unwrap();
    assert_eq!(output.status.code(), Some(70));
    assert!(output.stdout.is_empty());
    assert!(
        output
            .stderr
            .starts_with(b"vero trap: text slice boundary invalid\n")
    );
}

const PARSED_RELOAD: &str = include_str!("../fixtures/text/parsed_reload/main.vro");

fn parsed_reload_directory() -> Directory {
    let directory = Directory::new();
    directory.write(
        "text/parsed_reload/document.vro",
        include_str!("../../examples/text-records/document/lib.vro"),
    );
    directory.write(
        "text/parsed_reload/conversion.vro",
        include_str!("../fixtures/text/parsed_reload/conversion.vro"),
    );
    directory.write(
        "conversion_relay.vro",
        include_str!("../fixtures/conversion_relay.vro"),
    );
    directory
}

#[test]
fn native_parsed_reload_repairs_actual_bytes_and_keeps_a_compact_cache() {
    let directory = parsed_reload_directory();
    let binary = directory.build(PARSED_RELOAD, "text/parsed_reload/reload");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn parsed_reload_cannot_publish_with_a_live_view() {
    // Keep the staged parse; move only the last old-view use past publication.
    let last_read = "    assert(byte_ops.equal(previous.as_bytes(), b\"old\"))";
    let publish = "    let old = replace(mut current, next)";
    let staged = PARSED_RELOAD.replace(
        &format!("{last_read}\n{publish}"),
        &format!("{publish}\n{last_read}"),
    );
    // Even a candidate that will fail parsing requires exclusive call entry.
    let extracted = format!(
        "{PARSED_RELOAD}\n{}",
        r#"fn helper_with_live_view() {
    var current = original()
    let previous = current.find("a").unwrap()
    let _ = reload(mut current, malformed(current))
    assert(previous.len() == 3)
}"#
    );
    let directory = parsed_reload_directory();
    for (source, operation) in [
        (staged, "replace(mut current, next)"),
        (extracted, "reload(mut current, malformed(current))"),
    ] {
        let path = directory.write("text/parsed_reload/conflict.vro", source);
        let error = vero::compile(&path)
            .err()
            .expect("live old view must block exclusive acquisition");
        assert!(error.contains("B002: live loan"), "{error}");
        assert!(error.contains(operation), "{error}");
        assert!(
            error.contains("this use keeps the conflicting loan live"),
            "{error}"
        );
    }
}

const ROW_CURSOR: &str = include_str!("../fixtures/text/parsed_reload/row_cursor.vro");

fn bound_row_cursor() -> String {
    let (head, projected) = ROW_CURSOR
        .split_once("    let first = relay.step[")
        .unwrap();
    let (_, tail) = projected.split_once("\n}\n\nfn verify(").unwrap();
    let tail = tail.replace(
        "relay.step[conversion.Selection[origin _]](mut cursor)",
        "pull(mut cursor)",
    );
    format!("{head}    pull_pair(mut cursor)\n}}\n\nfn verify({tail}")
}

fn concrete_row_cursor(bound: &str) -> String {
    let (head, helper) = bound.split_once("fn pull[I: Iterator]").unwrap();
    let (_, body) = helper.split_once("fn pull_pair").unwrap();
    format!(
        "{head}fn pull_pair{}",
        body.replace("pull(cursor)", "cursor.next()")
            .replace("pull(mut cursor)", "cursor.next()")
    )
}

#[test]
fn native_row_cursor_returns_document_views_past_cursor_cleanup() {
    let directory = parsed_reload_directory();
    let bound = bound_row_cursor();
    let concrete = concrete_row_cursor(&bound);
    let inherent = concrete
        .replace("import document.Iterator\n", "")
        .replace("cursor.next()", "cursor.next_row()");
    for (name, source) in [
        ("projected", ROW_CURSOR),
        ("bound", &bound),
        ("concrete", &concrete),
        ("inherent", &inherent),
    ] {
        let binary = directory.build(source, &format!("text/parsed_reload/{name}"));
        expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    }
}

#[test]
fn blanket_conversion_keeps_real_document_rows_after_the_cursor_ends() {
    let source = include_str!("../fixtures/text/parsed_reload/blanket_cursor.vro");
    let directory = parsed_reload_directory();
    let binary = directory.build(source, "text/parsed_reload/blanket-cursor");
    expect(&Command::new(binary).output().unwrap(), 0, b"oakelm", b"");

    let write = "    let old = replace(mut doc, parse(b\"name=yew\\n\"))";
    for row in ["first", "second"] {
        let observe = format!("    out.write_all({row}.value.as_bytes())?");
        assert!(source.contains(write) && source.contains(&observe));
        let invalid =
            source
                .replacen(write, "", 1)
                .replacen(&observe, &format!("{write}\n{observe}"), 1);
        let path = directory.write(
            &format!("text/parsed_reload/blanket-early-{row}.vro"),
            invalid,
        );
        let error = vero::compile(&path)
            .err()
            .expect("retained row must block publication");
        assert!(
            error.contains("B002: live loan") && error.contains(write.trim()),
            "{error}"
        );
    }
}

#[test]
fn borrowed_for_and_nested_step_preserve_the_real_document_backing() {
    let source = include_str!("../fixtures/text/parsed_reload/resume_cursor.vro");
    let directory = parsed_reload_directory();
    directory.write(
        "traits/once/cursor.vro",
        include_str!("../fixtures/traits/once/cursor.vro"),
    );
    let binary = directory.build(source, "text/parsed_reload/resume-cursor");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"oakelmyew",
        b"",
    );

    let write = "    doc = parse(b\"name=yew\\n\")";
    for row in ["first", "second"] {
        let use_row = format!("    out.write_all({row}.value.as_bytes())?");
        assert!(source.contains(&use_row));
        let invalid =
            source
                .replacen(write, "", 1)
                .replacen(&use_row, &format!("{write}\n{use_row}"), 1);
        let path = directory.write("text/parsed_reload/resume-early.vro", invalid);
        let error = vero::compile(&path)
            .err()
            .expect("live row still borrows the document");
        assert!(
            error.contains("B002: live loan") && error.contains(write.trim()),
            "{error}"
        );
    }
}

#[test]
fn for_can_return_a_row_but_does_not_end_the_documents_loan() {
    let source = include_str!("../fixtures/text/parsed_reload/for_loop.vro");
    let directory = parsed_reload_directory();
    let binary = directory.build(source, "text/parsed_reload/row-for");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let read = r#"    assert(byte_ops.equal(row.value.as_bytes(), b"\xc3\xa9"))"#;
    let replace = r#"    let old = replace(mut current, parse(b"a=new\n"))"#;
    let after_read = format!("{read}\n{replace}");
    assert!(source.contains(&after_read));
    let live = source.replace(&after_read, &format!("{replace}\n{read}"));
    let path = directory.write("text/parsed_reload/live-loop-row.vro", live);
    let error = vero::compile(&path)
        .err()
        .expect("row must keep its document borrowed after returning from the loop");
    assert!(error.contains("B002: live loan"), "{error}");
    assert!(error.contains(replace.trim()), "{error}");
    assert!(
        error.contains("this use keeps the conflicting loan live"),
        "{error}"
    );
}

#[test]
fn either_row_blocks_document_replacement_after_cursor_cleanup() {
    let operation = "let old = replace(mut current, replacement(current))";
    let after_rows = format!(
        "        verify(first, second)\n    }}\n    {operation}\n    verify_reuse(old, current)"
    );
    let bound = bound_row_cursor();
    let concrete = concrete_row_cursor(&bound);
    let directory = parsed_reload_directory();
    for (route, source) in [
        ("direct", ROW_CURSOR),
        ("concrete", concrete.as_str()),
        ("bound", bound.as_str()),
        ("projected", ROW_CURSOR),
    ] {
        let (direct, extracted) = source.split_once("fn extracted()").unwrap();
        for held in ["first", "second"] {
            // Move replace inside the row scope (not the cursor scope), with
            // exactly one row used after it. Check both result positions separately.
            let early = format!(
                "        verify(first, second)\n        {operation}\n        assert({held}.key.len() == 1)\n        verify_reuse(old, current)\n    }}"
            );
            let source = if route == "direct" {
                assert!(direct.contains(&after_rows));
                format!(
                    "{}fn extracted(){extracted}",
                    direct.replacen(&after_rows, &early, 1)
                )
            } else {
                assert!(extracted.contains(&after_rows));
                format!(
                    "{direct}fn extracted(){}",
                    extracted.replacen(&after_rows, &early, 1)
                )
            };
            let case = format!("text/parsed_reload/{route}-{held}.vro");
            let path = directory.write(&case, source);
            let error = vero::compile(&path)
                .err()
                .unwrap_or_else(|| panic!("{case}: either retained row must block replacement"));
            assert!(error.contains("B002: live loan"), "{case}: {error}");
            assert!(error.contains(operation), "{case}: {error}");
            assert!(
                error.contains("this use keeps the conflicting loan live"),
                "{case}: {error}"
            );
        }
    }
}

#[test]
fn document_conversion_cannot_claim_a_different_item_origin() {
    let directory = parsed_reload_directory();
    let source = directory.write(
        "text/parsed_reload/wrong-origin.vro",
        include_str!("../fixtures/text/parsed_reload/conversion_wrong_origin.vro"),
    );
    let error = vero::compile(&source)
        .err()
        .expect("different embedded origin");
    assert!(
        error.contains("B003: associated type Iter.Item does not match Self.Item"),
        "{error}"
    );
}

#[test]
fn relayed_row_backing_stays_live_for_drop_without_an_explicit_read() {
    let operation = "let old = replace(mut current, replacement(current))";
    let ready = format!("    let _ = observer\n    {operation}");
    let directory = parsed_reload_directory();
    let bound = bound_row_cursor();
    for (route, source) in [("bound", bound.as_str()), ("projected", ROW_CURSOR)] {
        assert!(source.contains(&ready));
        let early = source.replace(&ready, &format!("    {operation}\n    let _ = observer"));
        let path = directory.write(
            &format!("text/parsed_reload/live-in-drop-{route}.vro"),
            early,
        );
        let error = vero::compile(&path)
            .err()
            .expect("observer must keep its row live");
        assert!(error.contains("B002: live loan"), "{error}");
        assert!(error.contains(operation), "{error}");
    }
}

#[test]
fn native_static_text_can_share_and_replace_but_never_yields_writable_backing() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/text/static_backing.vro"),
        "static-backing",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"old \xc3\xa9 threshold\nnew threshold\n\xc3\xa9\0",
        b"",
    );

    // Text.view lends from the receiver, even if that Text happens to be static-backed.
    for constructor in ["from_view(\"é\")", "from_static(\"é\")"] {
        let source = format!(
            r#"import std.text
fn main()->i64 {{
    let seed = text.Text.{constructor}
    let again = text.Text.from_static(seed.view())
    i64.from(again.len())
}}"#
        );
        crate::rejected_at(&source, "B003", "required origin", "seed.view()");
    }
}

#[test]
fn standard_text_identity_is_shared_across_files_and_cannot_be_forged() {
    let directory = Directory::new();
    directory.write(
        "nested/writer.vro",
        r#"import std.text as words
pub fn make()->words.Text{words.Text.from_view("é")}"#,
    );
    let binary = directory.build(
        r#"import std.text
import "nested/writer.vro" as maker
fn main()->i64{let value:text.Text=maker.make();i64.from(value.count_scalars())}"#,
        "text-identity",
    );
    expect(&Command::new(binary).output().unwrap(), 1, b"", b"");
    directory.write(
        "std/text.vro",
        r#"pub struct Text{pub data:Bytes}
pub fn forge[origin a](raw:ref[a] Bytes)->TextView[origin a]{_text_view(raw)}"#,
    );
    let main = directory.write(
        "forged.vro",
        r#"import "std/text.vro" as text
fn main()->i64{0}"#,
    );
    let error = vero::compile(&main)
        .err()
        .expect("file names cannot grant trusted primitives");
    assert!(error.contains("N002"), "{error}");
    assert!(error.contains("_text_view"), "{error}");
    for source in [
        "import std.missing\nfn main()->i64{0}",
        "import std.text as Bytes\nfn main()->i64{0}",
        "import std.text\nimport std.text\nfn main()->i64{0}",
    ] {
        assert_eq!(
            vero::check_source(source)
                .err()
                .expect("invalid module import")
                .code,
            "N004"
        );
    }
}
