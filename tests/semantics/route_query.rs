use crate::support::{Directory, expect};
use std::{path::Path, process::Command};

#[test]
fn route_query_reads_a_fixed_topology_and_preserves_the_owned_path() {
    let scratch = Directory::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/route-query");
    let vero = env!("CARGO_BIN_EXE_vero");
    let bin = scratch.as_ref().join("route-query");
    let build = Command::new(vero)
        .current_dir(scratch.as_ref())
        .arg("build")
        .arg(root.join("app"))
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    expect(&build, 0, b"", b"");

    let sample = root.join("connections.txt");
    let query = |file: &Path, start, goal| {
        Command::new(&bin)
            .arg(file)
            .args([start, goal])
            .output()
            .unwrap()
    };
    expect(&query(&sample, "A", "E"), 0, b"A B D E\n", b"");
    expect(&query(&sample, "D", "B"), 0, b"D A B\n", b"");
    expect(&query(&sample, "F", "F"), 0, b"F\n", b"");
    expect(&query(&sample, "A", "F"), 3, b"", b"no route\n");
    expect(&query(&sample, "A", "Z"), 2, b"", b"unknown node Z\n");
    expect(
        &query(&sample, "A", "ff"),
        2,
        b"",
        b"use one uppercase letter per endpoint\n",
    );
    let invalid = scratch.write("invalid.txt", b"A E\nE\tA\n");
    expect(
        &query(&invalid, "A", "E"),
        2,
        b"",
        b"invalid edge list at line 2\n",
    );

    let mut at_limit = b"A E\n".repeat(1024);
    let exact = scratch.write("exact.txt", &at_limit);
    expect(&query(&exact, "A", "E"), 0, b"A E\n", b"");
    at_limit.push(b'A');
    let excess = scratch.write("excess.txt", at_limit);
    expect(&query(&excess, "A", "E"), 1, b"", b"IoError.TooLarge\n");
    let missing = scratch.as_ref().join("missing.txt");
    expect(&query(&missing, "A", "E"), 1, b"", b"IoError.Open\n");

    let tests = Command::new(vero)
        .current_dir(scratch.as_ref())
        .args(["test", "--project"])
        .arg(root.join("vero.toml"))
        .output()
        .unwrap();
    assert!(tests.status.success(), "{tests:?}");
}
