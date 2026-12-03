use std::cell::Cell;
use std::fmt::{self, Write as _};

#[derive(Debug, PartialEq)]
enum Refusal {
    TooLong,
    NonPrintable,
}

#[derive(Default)]
struct Field {
    data: [u8; 12],
    len: usize,
}

impl fmt::Write for Field {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        if text.len() > self.data.len() - self.len {
            return Err(fmt::Error);
        }
        let end = self.len + text.len();
        self.data[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

struct Tag<'a> {
    value: u8,
    detail: &'a str,
    calls: &'a Cell<u32>,
}

impl fmt::Display for Tag<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.calls.update(|n| n + 1);
        write!(f, "0x{:02x}", self.value)?;
        // Split after the first scalar to exercise different fragment boundaries.
        let split = self
            .detail
            .char_indices()
            .nth(1)
            .map_or(self.detail.len(), |(i, _)| i);
        f.write_str(&self.detail[..split])?;
        f.write_str(&self.detail[split..])
    }
}

fn right_aligned(tag: &Tag<'_>) -> Result<[u8; 12], Refusal> {
    let mut scratch = Field::default();
    write!(scratch, "{tag}").map_err(|_| Refusal::TooLong)?;
    if !scratch.data[..scratch.len]
        .iter()
        .all(|b| matches!(b, b' '..=b'~'))
    {
        return Err(Refusal::NonPrintable);
    }
    let pad = scratch.data.len() - scratch.len;
    scratch.data.copy_within(..scratch.len, pad);
    scratch.data[..pad].fill(b' ');
    Ok(scratch.data)
}

fn main() {
    let mut page = [0x0a, 0, 0];
    let found = page[0];
    assert_ne!(found, b'P');
    page[0] = b'P';
    assert_eq!(page[0], b'P');
    let calls = Cell::new(0);
    let mut tag = Tag {
        value: found,
        detail: "",
        calls: &calls,
    };
    // An outer width does not automatically apply to a custom Display.
    assert_eq!(format!("{tag:>12}"), "0x0a");
    assert_eq!(format!("{found:#06x}"), "0x000a");
    calls.set(0);

    assert_eq!(right_aligned(&tag).unwrap(), *b"        0x0a");
    tag.detail = " (fixed!)";
    assert_eq!(right_aligned(&tag), Err(Refusal::TooLong));
    tag.detail = "é1234567";
    assert_eq!(right_aligned(&tag), Err(Refusal::TooLong));
    tag.detail = " é";
    assert_eq!(right_aligned(&tag), Err(Refusal::NonPrintable));
    tag.detail = " (fixed)";
    assert_eq!(right_aligned(&tag).unwrap(), *b"0x0a (fixed)");
    assert_eq!(calls.get(), 5);
}
