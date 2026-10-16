use std::io::{self, Read};
use std::ops::Range;

pub const LIMIT: usize = 1024 * 1024;

#[derive(Debug)]
pub enum InputError {
    Io(io::Error),
    TooLarge,
}

/// Reads at most the limit and one sentinel, even from a non-file reader.
pub fn read_bounded(reader: impl Read) -> Result<Vec<u8>, InputError> {
    let mut input = Vec::new();
    reader
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut input)
        .map_err(InputError::Io)?;
    if input.len() > LIMIT {
        return Err(InputError::TooLarge);
    }
    Ok(input)
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError {
    pub reason: &'static str,
    pub offset: usize,
}

#[derive(Debug)]
struct Offsets {
    key: Range<usize>,
    value: Range<usize>,
}

#[derive(Debug)]
pub struct Index {
    input: Vec<u8>,
    rows: Vec<Offsets>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub key: &'a [u8],
    pub value: &'a [u8],
}

impl Index {
    pub fn parse(input: Vec<u8>) -> Result<Self, ParseError> {
        let mut rows = Vec::new();
        let mut start = 0;
        while start < input.len() {
            let end = input[start..]
                .iter()
                .position(|&b| b == b'\n')
                .map(|n| start + n)
                .unwrap_or(input.len());
            let equals = input[start..end]
                .iter()
                .position(|&b| b == b'=')
                .map(|n| start + n);
            if equals == Some(start) {
                return Err(ParseError {
                    reason: "invalid byte",
                    offset: start,
                });
            }
            for (offset, &byte) in input.iter().enumerate().take(end).skip(start) {
                let valid = if offset < equals.unwrap_or(end) {
                    byte.is_ascii_alphanumeric() || byte == b'_'
                } else {
                    (b' '..=b'~').contains(&byte)
                };
                if !valid {
                    return Err(ParseError {
                        reason: "invalid byte",
                        offset,
                    });
                }
            }
            if end == input.len() {
                return Err(ParseError {
                    reason: "missing newline",
                    offset: input.len(),
                });
            }
            let equals = equals.ok_or(ParseError {
                reason: "missing equals",
                offset: start,
            })?;
            rows.push(Offsets {
                key: start..equals,
                value: equals + 1..end,
            });
            start = end + 1;
        }
        Ok(Self { input, rows })
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn entry(&self, row: usize) -> Entry<'_> {
        let offsets = &self.rows[row];
        Entry {
            key: &self.input[offsets.key.clone()],
            value: &self.input[offsets.value.clone()],
        }
    }

    pub fn find(&self, key: &[u8]) -> Option<Entry<'_>> {
        (0..self.len())
            .map(|row| self.entry(row))
            .find(|entry| entry.key == key)
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_key_and_original_owner_recovery() {
        let bytes = b"a=old\na=other\n".to_vec();
        let address = bytes.as_ptr();
        let index = Index::parse(bytes).unwrap();
        let entry = {
            let key = *b"a";
            index.find(&key).unwrap()
        };
        assert_eq!(entry.value, b"old");
        let mut bytes = index.into_bytes();
        assert_eq!(address, bytes.as_ptr());
        bytes[2] = b'n';
        assert_eq!(Index::parse(bytes).unwrap().entry(0).value, b"nld");
    }

    #[test]
    fn invalid_bytes_precede_missing_delimiter_errors() {
        for (input, offset) in [(b"bad-".as_slice(), 3), (b"bad-\n", 3), (b"k=\0", 2)] {
            assert_eq!(
                Index::parse(input.to_vec()).unwrap_err(),
                ParseError {
                    reason: "invalid byte",
                    offset,
                }
            );
        }
    }

    #[test]
    fn bounded_reader_consumes_only_one_sentinel() {
        let mut input = io::Cursor::new(vec![0; LIMIT + 10]);
        assert!(matches!(
            read_bounded(&mut input),
            Err(InputError::TooLarge)
        ));
        assert_eq!(input.position(), (LIMIT + 1) as u64);
    }
}
