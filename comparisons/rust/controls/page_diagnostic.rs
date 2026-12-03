use std::io::{self, Write};

struct BadTag {
    offset: usize,
    found: u8,
}

const EXPECTED: u8 = b'P';
const LINE: &[u8] = b"invalid page at byte 12: expected 0x50, found 0x0a\n";

impl std::fmt::Display for BadTag {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "invalid page at byte {}: expected 0x{EXPECTED:02x}, found 0x{:02x}",
            self.offset, self.found
        )
    }
}

struct RefusingSink {
    bytes: [u8; LINE.len()],
    used: usize,
    capacity: usize,
    refused: bool,
}

impl Write for RefusingSink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        assert!(!self.refused, "replayed after refusal");
        let n = bytes.len().min(self.capacity - self.used);
        if n == 0 {
            self.refused = true;
            return Err(io::Error::from_raw_os_error(32));
        }
        self.bytes[self.used..self.used + n].copy_from_slice(&bytes[..n]);
        self.used += n;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        panic!("formatting must not flush");
    }
}

fn main() {
    let mut tag = 0x0a;
    let diagnostic = BadTag {
        offset: 12,
        found: tag,
    };
    tag = EXPECTED;
    assert_eq!(tag, b'P');

    let mut sink = RefusingSink {
        bytes: [0; LINE.len()],
        used: 0,
        capacity: LINE.len() - 2,
        refused: false,
    };
    assert_eq!(
        writeln!(sink, "{diagnostic}").unwrap_err().raw_os_error(),
        Some(32)
    );
    assert!(sink.refused);
    assert_eq!(&sink.bytes[..sink.used], &LINE[..LINE.len() - 2]);

    let owned = format!("scan failed: {diagnostic}");
    assert_eq!(
        owned,
        "scan failed: invalid page at byte 12: expected 0x50, found 0x0a"
    );
    assert_eq!(format!("{:02x}", 0x100), "100");
    assert_eq!(format!("{:0255x}", u64::MAX).len(), 255);
    println!(
        "same diagnostic streamed and owned; refusal kept the actual error and accepted prefix"
    );
}
