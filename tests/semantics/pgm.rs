use crate::support::{Directory, expect};
use std::{path::Path, process::Command};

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
