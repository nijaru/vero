use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const SOURCE: &str = include_str!("../fixtures/function_values/indexed_refusal/main.vro");

#[test]
fn actual_error_owner_retains_older_backing_after_the_shared_slice_ends() {
    let directory = Directory::new();
    let binary = directory.build(SOURCE, "indexed-refusal");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"XY\nB\n7\nABC",
        b"",
    );

    let early = SOURCE.replace(
        "    print_view(error.key)?\n    print_view(b\"\\n\")?\n    drop(error)\n    keys.push(67).unwrap()",
        "    keys.push(67).unwrap()\n    print_view(error.key)?\n    print_view(b\"\\n\")?\n    drop(error)",
    );
    assert_ne!(early, SOURCE);
    let error = check_source(&early)
        .err()
        .expect("older error backing remains borrowed");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(error.span.start, early.find("keys.push(67)").unwrap());
}

#[test]
fn the_shared_sort_check_compares_adjacent_affine_rows_and_propagates_the_actual_error() {
    let directory = Directory::new();
    let algorithm = include_str!("../../examples/basics/sort_algorithm.vro");
    directory.write("algorithm.vro", algorithm);
    let source = SOURCE.replace(
        "    compare_at(rows.view(), 1, 0, before)",
        "    algorithm.try_is_sorted(rows.view(), before)",
    );
    assert_ne!(source, SOURCE);
    let path = directory.write(
        "runner.vro",
        format!("import \"algorithm.vro\" as algorithm\n{source}"),
    );
    let binary = directory.build_file(&path, "loop-refusal");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"XY\nB\n7\nABC",
        b"",
    );
}

#[test]
fn the_mutable_sort_keeps_the_actual_after_swap_row_and_its_backing() {
    let source = include_str!("../fixtures/function_values/indexed_refusal/retained_peer.vro");
    let directory = Directory::new();
    directory.write(
        "algorithm.vro",
        include_str!("../../examples/basics/sort_algorithm.vro"),
    );
    let file = directory.write("peer.vro", source);
    let binary = directory.build_file(&file, "retained-peer");
    expect(&Command::new(binary).output().unwrap(), 0, b"BACBD", b"");

    for (owner, char) in [("first", 67), ("second", 68)] {
        let grow = format!("    {owner}.push({char}).unwrap()\n");
        let early = source.replace(&grow, "").replace(
            "    print_view(smallest.data)?\n",
            &format!("{grow}    print_view(smallest.data)?\n"),
        );
        assert_ne!(early, source);
        let file = directory.write("early.vro", &early);
        let result = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("check")
            .arg(file)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty());
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(
            message.contains("B002: live loan prevents conflicting storage access")
                && message.contains(grow.trim()),
            "{message}"
        );
    }
}

#[test]
fn the_mutable_sort_can_stop_retry_and_dispose_the_actual_affine_elements() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/function_values/borrowed_sort/main.vro");
    let concrete = include_str!("../fixtures/function_values/borrowed_sort/algorithm.vro");
    let start = concrete.find("pub fn try_insertion_sort").unwrap();
    let generic = &concrete[start..]
        .replace("[origin data, T]", "[T, E]")
        .replace("Refusal[origin data]", "E");
    directory.write("algorithm.vro", format!("{}{generic}", &concrete[..start]));
    let file = directory.write("main.vro", source);
    let binary = directory.build_file(&file, "generic-mutable-sort");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"40\n30\n11\nC\nABC!",
        b"",
    );
}

#[test]
fn a_second_shared_input_cannot_masquerade_as_the_published_source_population() {
    let invalid = r#"
fn invalid[T,E](rows: ref Slice[T], peer: ref T, before: fnptr(ref T, ref T) -> Result[bool,E]) -> Result[bool,E] {
    before(ref rows[0], peer)
}
"#;
    let error = check_source(invalid)
        .err()
        .expect("input outside published slice");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("original shared slice"), "{error:?}");
    assert_eq!(error.span.start, invalid.rfind("before(ref").unwrap());
}

#[test]
fn a_concrete_exclusive_error_is_not_a_shared_population_projection() {
    let invalid = format!(
        r#"{SOURCE}
fn exclusive[origin data](left: ref Row[origin data], right: ref Row[origin data])
    -> Result[bool, mut[static] int] {{ Ok(left.rank < right.rank) }}
fn unsupported[origin data](rows: ref Slice[Row[origin data]]) {{
    let _ = compare_at(rows, 0, 1, exclusive)
}}"#
    );
    let error = check_source(&invalid)
        .err()
        .expect("exclusive actual layout");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error.message.contains("closed shared caller population"),
        "{error:?}"
    );
    assert_eq!(error.span.start, invalid.rfind("compare_at").unwrap());
}

#[test]
fn a_fresh_row_address_cannot_be_the_fixed_error_type() {
    let invalid = format!(
        r#"{SOURCE}
fn bad_compare[origin slot, origin data](left: ref[slot] Row[origin data], right: ref Row[origin data]) -> Result[bool,ref[slot] int] {{
    Err(ref left.rank)
}}
fn cannot_escape[origin data](rows: ref Slice[Row[origin data]]) {{
    let _ = compare_at(rows, 0, 1, bad_compare)
}}"#
    );
    let error = check_source(&invalid)
        .err()
        .expect("no fresh row reference in error");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(error.message.contains("fnptr"), "{error:?}");
    assert_eq!(error.span.start, invalid.rfind("bad_compare").unwrap());
}
