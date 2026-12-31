//! Publish a fully written file by renaming within one opened directory.

use super::{Error, path, retry, write_payload};
use crate::runtime_text::bytes;
use std::ffi::{CStr, CString, OsStr, c_char, c_int};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;

unsafe extern "C" {
    fn openat(dir: RawFd, name: *const c_char, flags: c_int, ...) -> RawFd;
    fn renameat(from_dir: RawFd, from: *const c_char, to_dir: RawFd, to: *const c_char) -> c_int;
    fn unlinkat(dir: RawFd, name: *const c_char, flags: c_int) -> c_int;
    #[cfg(target_os = "macos")]
    fn arc4random_buf(buf: *mut u8, len: usize);
    #[cfg(target_os = "linux")]
    fn getrandom(buf: *mut u8, len: usize, flags: u32) -> isize;
}

// O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC on the supported runtime targets.
#[cfg(target_os = "macos")]
const CREATE: c_int = 0x0001 | 0x0200 | 0x0800 | 0x01000000;
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
const CREATE: c_int = 0o1 | 0o100 | 0o200 | 0o2000000;

// Pin the directory without asking for permission to read its entries.
#[cfg(target_os = "macos")]
const OPEN_PARENT: c_int = 0x40100000; // O_SEARCH (O_EXEC | O_DIRECTORY)
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
const OPEN_PARENT: c_int = 0o10000000; // O_PATH

const PREFIX: &[u8] = b".vero-atomic-";
const NONCE_BYTES: usize = 16;
type StageName = [u8; PREFIX.len() + 2 * NONCE_BYTES + 1];

fn random_name() -> Result<StageName, Error> {
    let mut nonce = [0; NONCE_BYTES];
    #[cfg(target_os = "macos")]
    unsafe {
        arc4random_buf(nonce.as_mut_ptr(), nonce.len());
    }
    #[cfg(target_os = "linux")]
    {
        let mut left = nonce.as_mut_slice();
        while !left.is_empty() {
            let got = retry(|| {
                let n = unsafe { getrandom(left.as_mut_ptr(), left.len(), 0) };
                usize::try_from(n).map_err(|_| io::Error::last_os_error())
            })
            .map_err(|_| Error::Open)?;
            if got == 0 {
                return Err(Error::Open);
            }
            left = &mut left[got..];
        }
    }
    let mut name = [0; PREFIX.len() + 2 * NONCE_BYTES + 1];
    name[..PREFIX.len()].copy_from_slice(PREFIX);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (pair, byte) in name[PREFIX.len()..].chunks_exact_mut(2).zip(nonce) {
        pair.copy_from_slice(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 15)]]);
    }
    Ok(name)
}

struct Stage<'a> {
    parent: &'a File,
    name: StageName,
    committed: bool,
}

impl<'a> Stage<'a> {
    fn create(parent: &'a File, destination: &CStr) -> Result<(Self, File), Error> {
        for _ in 0..16 {
            let name = random_name()?;
            // Staging never creates the destination itself, even on a collision.
            if name == destination.to_bytes_with_nul() {
                continue;
            }
            let fd = retry(|| {
                let fd =
                    unsafe { openat(parent.as_raw_fd(), name.as_ptr().cast(), CREATE, 0o600u32) };
                if fd < 0 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(fd)
                }
            });
            match fd {
                Ok(fd) => {
                    let stage = Self {
                        parent,
                        name,
                        committed: false,
                    };
                    return Ok((stage, unsafe { File::from_raw_fd(fd) }));
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(_) => return Err(Error::Open),
            }
        }
        Err(Error::Open)
    }

    fn publish(mut self, destination: &CStr) -> Result<(), Error> {
        let dir = self.parent.as_raw_fd();
        // Do not retry publication on an uncertain result, and do not report
        // a later cleanup error after the rename has committed.
        let result = unsafe { renameat(dir, self.name.as_ptr().cast(), dir, destination.as_ptr()) };
        if result != 0 {
            return Err(Error::Write);
        }
        self.committed = true;
        Ok(())
    }
}

impl Drop for Stage<'_> {
    fn drop(&mut self) {
        if !self.committed {
            unsafe { unlinkat(self.parent.as_raw_fd(), self.name.as_ptr().cast(), 0) };
        }
    }
}

fn publish(path: &OsStr, data: &[u8]) -> Result<(), Error> {
    let path = path.as_bytes();
    // Keep the parent's final slash: opening requires a directory rather than
    // accidentally blocking on a FIFO at that path. Don't normalize symlinks
    // or parent components before the host resolves them.
    let (parent, name) = match path.iter().rposition(|&b| b == b'/') {
        Some(i) => path.split_at(i + 1),
        None => (b"./".as_slice(), path),
    };
    if matches!(name, b"" | b"." | b"..") {
        return Err(Error::InvalidPath);
    }
    let destination = CString::new(name).map_err(|_| Error::InvalidPath)?;
    let parent = retry(|| {
        OpenOptions::new()
            .read(true)
            .custom_flags(OPEN_PARENT)
            .open(OsStr::from_bytes(parent))
    })
    .map_err(|_| Error::Open)?;
    let (stage, output) = Stage::create(&parent, &destination)?;
    write_payload(output, data)?;
    stage.publish(&destination)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_fs_write_atomic(
    p: *const u8,
    n: usize,
    data: *const u8,
    len: usize,
) -> i32 {
    super::status_blocking(|| {
        path(unsafe { bytes(p, n) }).and_then(|p| publish(p, unsafe { bytes(data, len) }))
    })
}
