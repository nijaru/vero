//! Incremental directory traversal. A successful step lends one validated name.

use super::{Error, open_dir, status};
use crate::runtime_text::{View, bytes};
use std::ffi::OsString;
use std::fs::ReadDir;
use std::iter::Fuse;

struct DirEntries {
    entries: Fuse<ReadDir>,
    name: OsString,
    /// Raw cursors yield the OS-encoded name bytes without UTF-8 validation;
    /// text cursors reject a non-UTF-8 name with `InvalidUtf8` instead.
    raw: bool,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_open(p: *const u8, n: usize, out: *mut *mut DirEntries) -> i32 {
    status((|| {
        let entries = open_dir(unsafe { bytes(p, n) })?.fuse();
        let cursor = Box::new(DirEntries {
            entries,
            name: OsString::new(),
            raw: false,
        });
        unsafe { out.write(Box::into_raw(cursor)) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_next(cursor: &mut DirEntries, out: *mut View) -> i32 {
    status((|| {
        let Some(entry) = cursor.entries.next() else {
            // Directory entry names cannot be empty, so this view signals EOF.
            unsafe { out.write(View::of(&[])) };
            return Ok(());
        };
        cursor.name = entry.map_err(|_| Error::Read)?.file_name();
        let name = cursor.name.as_encoded_bytes();
        if !cursor.raw {
            std::str::from_utf8(name).map_err(|_| Error::InvalidUtf8)?;
        }
        // The checked visit must end before advancing or dropping this owner.
        unsafe { out.write(View::of(name)) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_bytes_open(
    p: *const u8,
    n: usize,
    out: *mut *mut DirEntries,
) -> i32 {
    status((|| {
        let entries = open_dir(unsafe { bytes(p, n) })?.fuse();
        let cursor = Box::new(DirEntries {
            entries,
            name: OsString::new(),
            raw: true,
        });
        unsafe { out.write(Box::into_raw(cursor)) };
        Ok(())
    })())
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_bytes_next(
    cursor: &mut DirEntries,
    out: *mut View,
) -> i32 {
    // The raw cursor carries the same step logic without UTF-8 validation.
    debug_assert!(cursor.raw);
    unsafe { __vero_dir_entries_next(cursor, out) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_drop(cursor: *mut DirEntries) {
    drop(unsafe { Box::from_raw(cursor) });
}
