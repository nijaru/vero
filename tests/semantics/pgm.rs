use crate::support::{Directory, expect};
use std::{
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

#[test]
fn pgm_project_reports_real_rasters_and_typed_input_failures() {
    let directory = Directory::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/pgm-inspect");
    let bin = directory.as_ref().join("pgm-inspect");
    let built = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.as_ref())
        .arg("build")
        .arg(root.join("cli"))
        .arg("-o")
        .arg(&bin)
        .output()
        .unwrap();
    expect(&built, 0, b"", b"");

    for (file, raster, stdout) in [
        (
            "whitespace.pgm",
            b"P5\n# Six pixels\n3 2\n127\n \n#yAB".as_slice(),
            b"3x2\nmin 10\nmax 121\nhighlights 3\nmode 10\n".as_slice(),
        ),
        (
            "repeated.pgm",
            b"P5\t2 2\n255\n\xff\x00\xff\x7f",
            b"2x2\nmin 0\nmax 255\nhighlights 2\nmode 255\n",
        ),
        (
            "lowest-depth.pgm",
            b"P5 1 1 1 \x01",
            b"1x1\nmin 1\nmax 1\nhighlights 1\nmode 1\n",
        ),
    ] {
        let path = directory.write(file, raster);
        expect(
            &Command::new(&bin).arg(path).output().unwrap(),
            0,
            stdout,
            b"",
        );
    }
    for (file, raster, stderr) in [
        (
            "ascii.pgm",
            b"P2 1 1 2 0".as_slice(),
            b"expected binary PGM (P5)\n".as_slice(),
        ),
        (
            "comment.pgm",
            b"P5 # hi",
            b"invalid header number at byte 7\n",
        ),
        (
            "decimal-overflow.pgm",
            b"P5 9223372036854775808 1 1 0",
            b"invalid header number at byte 21\n",
        ),
        (
            "area-overflow.pgm",
            b"P5 9223372036854775807 2 1 0",
            b"invalid image dimensions\n",
        ),
        ("zero.pgm", b"P5 0 1 1 ", b"invalid image dimensions\n"),
        (
            "wide-sample.pgm",
            b"P5 1 1 256\n\x00\xff",
            b"maxval must be 1..255; found 256\n",
        ),
        (
            "missing-separator.pgm",
            b"P5 1 1 127",
            b"missing raster separator at byte 10\n",
        ),
        (
            "short.pgm",
            b"P5 3 1 127\nAB",
            b"expected 3 pixels, found 2\n",
        ),
        (
            "trailing.pgm",
            b"P5 1 1 127\nAB",
            b"expected 1 pixels, found 2\n",
        ),
        (
            "bad-sample.pgm",
            b"P5 2 1 127\nA\x80",
            b"pixel exceeds maxval at index 1\n",
        ),
    ] {
        let path = directory.write(file, raster);
        expect(
            &Command::new(&bin).arg(path).output().unwrap(),
            2,
            b"",
            stderr,
        );
    }
    expect(
        &Command::new(&bin).output().unwrap(),
        2,
        b"",
        b"usage: pgm-inspect FILE.pgm\n",
    );
}

#[test]
fn streaming_pgm_refills_and_confirms_eof_before_reporting() {
    let directory = Directory::new();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/pgm-inspect");
    let build = |entry, name| {
        let bin = directory.as_ref().join(name);
        let result = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(directory.as_ref())
            .arg("build")
            .arg(root.join(entry))
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        expect(&result, 0, b"", b"");
        bin
    };
    let stream = build("stream", "pgm-stream");
    let whole = build("cli", "pgm-whole");
    let run = |input: &[u8]| {
        let mut child = Command::new(&stream)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    };
    let small = b"P5\n# Six pixels\n03 2\n255\n \n#yAB";
    let low_max = b"P5\x0b# Six pixels\r03# width\r2\x0c127\n \n#yAB";
    let minimum_max = b"P5 1 1 1 \x01";
    let header = b"P5 4082 1 255\n";
    let mut aligned = header.to_vec();
    aligned.resize(4096, 255);
    assert_eq!(header.len() + 4082, aligned.len());
    for (image, stdout) in [
        (
            small.as_slice(),
            b"3x2\nmin 10\nmax 121\nhighlights 0\nmode 10\n".as_slice(),
        ),
        (
            low_max.as_slice(),
            b"3x2\nmin 10\nmax 121\nhighlights 3\nmode 10\n",
        ),
        (
            minimum_max.as_slice(),
            b"1x1\nmin 1\nmax 1\nhighlights 1\nmode 1\n",
        ),
        (
            aligned.as_slice(),
            b"4082x1\nmin 255\nmax 255\nhighlights 4082\nmode 255\n",
        ),
    ] {
        let path = directory.write("matched.pgm", image);
        expect(
            &Command::new(&whole).arg(path).output().unwrap(),
            0,
            stdout,
            b"",
        );
        expect(&run(image), 0, stdout, b"");
        let trailing = [image, b"!"].concat();
        let error = format!("trailing bytes at byte {}\n", image.len());
        expect(&run(&trailing), 2, b"", error.as_bytes());
    }
    expect(&run(&small[..30]), 2, b"", b"truncated raster at byte 30\n");
    for (image, stderr) in [
        (
            b"P5 1 1 0\n\x00".as_slice(),
            b"maxval must be 1..255 at byte 8\n".as_slice(),
        ),
        (
            b"P5 1 1 256\n\x01\x00",
            b"maxval must be 1..255 at byte 10\n",
        ),
        (b"P5 2 1 127\nA\x80", b"pixel exceeds maxval at byte 12\n"),
        (b"P5 1 1 1\r\n", b"pixel exceeds maxval at byte 9\n"),
        (b"P5 1 1 1#\n\x00", b"invalid header at byte 8\n"),
    ] {
        expect(&run(image), 2, b"", stderr);
    }
    expect(
        &run(b"P5\n# pending"),
        2,
        b"",
        b"truncated header at byte 12\n",
    );
    let at_limit = [b"P5\n#".as_slice(), &vec![b'x'; 1_048_572]].concat();
    let path = directory.write("limit.pgm", &at_limit);
    let from_file = || {
        Command::new(&stream)
            .stdin(std::fs::File::open(&path).unwrap())
            .output()
            .unwrap()
    };
    expect(&from_file(), 2, b"", b"truncated header at byte 1048576\n");
    std::fs::write(&path, [at_limit.as_slice(), b"x"].concat()).unwrap();
    expect(
        &from_file(),
        2,
        b"",
        b"image exceeds input limit at byte 1048576\n",
    );

    let unreadable = std::fs::File::options().write(true).open(&path).unwrap();
    expect(
        &Command::new(&stream).stdin(unreadable).output().unwrap(),
        1,
        b"",
        b"IoError.Read\n",
    );
    let tested = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.as_ref())
        .args(["test", "--project"])
        .arg(root.join("vero.toml"))
        .output()
        .unwrap();
    expect(
        &tested,
        0,
        format!(
            "ok {0}/tests/summary\nok {0}/tests/incremental\n",
            root.display()
        )
        .as_bytes(),
        b"",
    );
}
