use std::cell::Cell;
use std::io::Write as _;
use std::{fmt, io};

#[derive(Debug)]
struct Fault(u8);
impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "refusal {}", self.0)
    }
}
impl std::error::Error for Fault {}

struct Port {
    bytes: [u8; 2],
    used: usize,
    refused: bool,
}
impl io::Write for Port {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        assert!(!self.refused);
        if self.used == self.bytes.len() {
            self.refused = true;
            return Err(io::Error::other(Fault(19)));
        }
        let n = input.len().min(self.bytes.len() - self.used);
        self.bytes[self.used..self.used + n].copy_from_slice(&input[..n]);
        self.used += n;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        panic!("unexpected flush")
    }
}

struct Notice<'a> {
    label: &'a str,
    past_label: &'a Cell<bool>,
}
impl fmt::Display for Notice<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[")?;
        f.write_str(self.label)?;
        self.past_label.set(true);
        f.write_str("] 0x0a")
    }
}

fn main() {
    let past_label = Cell::new(false);
    let mut port = Port {
        bytes: [0; 2],
        used: 0,
        refused: false,
    };
    let error = write!(
        port,
        "{}",
        Notice {
            label: "é",
            past_label: &past_label
        }
    )
    .unwrap_err();
    assert_eq!(error.downcast::<Fault>().unwrap().0, 19);
    assert!(port.refused);
    assert_eq!(port.bytes, *b"[\xc3");
    assert!(!past_label.get());
}
