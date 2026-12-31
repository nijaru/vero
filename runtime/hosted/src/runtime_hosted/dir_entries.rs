//! Incremental directory traversal. A successful step lends one name.

use super::{Error, open_dir, status_blocking};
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
unsafe extern "C" fn __vero_dir_entries_open(
    p: *const u8,
    n: usize,
    out: *mut *mut DirEntries,
) -> i32 {
    unsafe { open_cursor(p, n, out, false) }
}

unsafe fn open_cursor(p: *const u8, n: usize, out: *mut *mut DirEntries, raw: bool) -> i32 {
    status_blocking(|| {
        let entries = open_dir(unsafe { bytes(p, n) })?.fuse();
        let cursor = Box::write(
            super::host_storage()?,
            DirEntries {
                entries,
                name: OsString::new(),
                raw,
            },
        );
        unsafe { out.write(Box::into_raw(cursor)) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_next(
    cursor: &mut DirEntries,
    out: *mut View,
    kind: *mut i32,
) -> i32 {
    status_blocking(|| {
        let Some(entry) = cursor.entries.next() else {
            // Directory entry names cannot be empty, so this view signals EOF.
            unsafe { out.write(View::of(&[])) };
            return Ok(());
        };
        let entry = entry.map_err(|_| Error::Read)?;
        cursor.name = entry.file_name();
        let name = cursor.name.as_encoded_bytes();
        if !cursor.raw {
            std::str::from_utf8(name).map_err(|_| Error::InvalidUtf8)?;
        }
        if !kind.is_null() {
            // DirEntry::file_type never follows symlinks. Tags match fs.EntryKind.
            let tag = match entry.file_type() {
                Err(_) => 0,
                Ok(t) if t.is_file() => 1,
                Ok(t) if t.is_dir() => 2,
                Ok(t) if t.is_symlink() => 3,
                Ok(_) => 4,
            };
            // SAFETY: next_with_kind provides a separate i32 output slot.
            unsafe { kind.write(tag) };
        }
        // The checked visit must end before advancing or dropping this owner.
        unsafe { out.write(View::of(name)) };
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_bytes_open(
    p: *const u8,
    n: usize,
    out: *mut *mut DirEntries,
) -> i32 {
    unsafe { open_cursor(p, n, out, true) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_dir_entries_drop(cursor: *mut DirEntries) {
    crate::run_blocking(true, || drop(unsafe { Box::from_raw(cursor) }));
}
