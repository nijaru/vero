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

    fn large_document() -> Vec<u8> {
        let mut input = b"a=old\nb=keep\npadding=".to_vec();
        input.resize(8191, b'x');
        input.push(b'\n');
        input
    }

    #[test]
    fn copied_cache_survives_failed_reload_and_old_document_release() {
        let mut current = Index::parse(large_document()).unwrap();
        let cached = [
            current.find(b"a").unwrap().value.to_vec(),
            current.find(b"b").unwrap().value.to_vec(),
        ];
        assert_eq!(cached.iter().map(Vec::len).sum::<usize>(), 7);

        // Parse before publication. The existing parser returns only the cause,
        // not the malformed input owner.
        assert_eq!(
            Index::parse(b"a=broken".to_vec())
                .map(|next| std::mem::replace(&mut current, next))
                .unwrap_err(),
            ParseError {
                reason: "missing newline",
                offset: 8,
            }
        );
        assert_eq!(current.find(b"a").unwrap().value, b"old");
        assert_eq!(cached[1], b"keep");

        let old = Index::parse(b"a=new\nb=fresh\n".to_vec())
            .map(|next| std::mem::replace(&mut current, next))
            .unwrap();
        // Recover and release the old input; the cache holds only seven copied
        // payload bytes, not this 8 KiB document or its index.
        assert_eq!(old.into_bytes().len(), 8192);
        assert_eq!(cached[0], b"old");
        assert_eq!(cached[1], b"keep");
        assert_eq!(current.find(b"a").unwrap().value, b"new");
        assert_eq!(current.find(b"b").unwrap().value, b"fresh");
        drop(cached);
        assert_eq!(current.find(b"a").unwrap().value, b"new");
    }

    #[test]
    fn retained_versions_survive_reload_and_release_after_last_cache_owner() {
        use std::rc::Rc;

        let mut current = Rc::new(Index::parse(large_document()).unwrap());
        let old_version = Rc::downgrade(&current);
        let first = Rc::clone(&current);
        let second = Rc::clone(&current);

        assert_eq!(
            Index::parse(b"a=broken".to_vec())
                .map(Rc::new)
                .map(|next| std::mem::replace(&mut current, next))
                .unwrap_err(),
            ParseError {
                reason: "missing newline",
                offset: 8,
            }
        );
        assert_eq!(current.find(b"a").unwrap().value, b"old");
        assert_eq!(first.find(b"a").unwrap().value, b"old");
        assert_eq!(second.find(b"b").unwrap().value, b"keep");

        let old = Index::parse(b"a=new\nb=fresh\n".to_vec())
            .map(Rc::new)
            .map(|next| std::mem::replace(&mut current, next))
            .unwrap();
        drop(old);
        assert!(old_version.upgrade().is_some());
        assert_eq!(first.find(b"a").unwrap().value, b"old");
        assert_eq!(second.find(b"b").unwrap().value, b"keep");
        assert_eq!(current.find(b"a").unwrap().value, b"new");
        assert_eq!(current.find(b"b").unwrap().value, b"fresh");

        drop(first);
        assert!(old_version.upgrade().is_some());
        assert_eq!(second.input.len(), 8192);
        assert_eq!(second.find(b"b").unwrap().value, b"keep");
        drop(second);
        assert!(old_version.upgrade().is_none());
        assert_eq!(current.find(b"a").unwrap().value, b"new");
    }

    #[test]
    fn shared_version_recovery_refuses_actual_owner_until_unique() {
        use std::rc::Rc;

        let input = b"a=old\n".to_vec();
        let address = input.as_ptr();
        let version = Rc::new(Index::parse(input).unwrap());
        let cached = Rc::clone(&version);
        let actual = Rc::try_unwrap(version).unwrap_err();
        assert!(Rc::ptr_eq(&actual, &cached));
        assert_eq!(cached.find(b"a").unwrap().value, b"old");

        drop(cached);
        let mut input = Rc::try_unwrap(actual).unwrap().into_bytes();
        assert_eq!(input.as_ptr(), address);
        input[2] = b'n';
        assert_eq!(
            Index::parse(input).unwrap().find(b"a").unwrap().value,
            b"nld"
        );
    }

    fn observe_twice<T>(item: &T, read: impl Fn(&T) -> u8) -> [u8; 2] {
        [read(item), read(item)]
    }

    fn cache_and_keep<T: Clone>(
        cache: &mut crate::store::Bounded<T>,
        item: T,
        report: impl FnOnce(Result<(), crate::store::Refused<T>>),
    ) -> T {
        use crate::store::Store;

        report(cache.insert(item.clone()));
        item
    }

    fn deferred_read<T>(item: T, read: impl Fn(&T) -> u8) -> impl Fn() -> u8 {
        move || read(&item)
    }

    #[test]
    fn generic_snapshot_fanout_and_deferred_reads() {
        use crate::store::{Bounded, Cause};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        // Index is neither Copy nor Clone. Observation and repeated invocation
        // of an owning reader do not require duplicating that owner.
        let index = Index::parse(b"a=old\n".to_vec()).unwrap();
        assert_eq!(
            observe_twice(&index, |index| index.find(b"a").unwrap().value[0]),
            [b'o', b'o']
        );
        let read = deferred_read(index, |index| index.find(b"a").unwrap().value[0]);
        assert_eq!([read(), read()], [b'o', b'o']);
        drop(read);

        for limit in [0, 1] {
            let snapshot = Rc::new(Index::parse(b"a=old\n".to_vec()).unwrap());
            let weak = Rc::downgrade(&snapshot);
            let mut cache = Bounded::new(limit);
            let refused = RefCell::new(None);
            let reports = Cell::new(0);
            let for_job = cache_and_keep(&mut cache, snapshot, |result| {
                reports.set(reports.get() + 1);
                match result {
                    Ok(()) => assert_eq!(limit, 1),
                    Err(actual) => {
                        assert_eq!(limit, 0);
                        assert!(matches!(actual.cause, Cause::Policy));
                        assert!(Rc::ptr_eq(&actual.item, &weak.upgrade().unwrap()));
                        *refused.borrow_mut() = Some(actual.item);
                    }
                }
            });
            let job = deferred_read(for_job, |index| index.find(b"a").unwrap().value[0]);
            assert_eq!(reports.get(), 1);
            assert_eq!(cache.items().len(), limit);
            for item in cache.items() {
                assert!(Rc::ptr_eq(item, &weak.upgrade().unwrap()));
            }
            if let Some(item) = refused.borrow().as_ref() {
                assert_eq!(item.find(b"a").unwrap().value, b"old");
            }
            drop(cache);
            drop(refused.borrow_mut().take());
            assert!(weak.upgrade().is_some());
            assert_eq!([job(), job()], [b'o', b'o']);
            drop(job);
            assert!(weak.upgrade().is_none());
        }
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
