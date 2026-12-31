//! Hosted socket ABI and readiness registrations. Only the calling fiber
//! touches buffers, using nonblocking syscalls; the reactor holds only an fd,
//! a token and a wakeup, never a buffer or a pointer into a fiber stack.

mod socket;
use std::{io, os::fd::RawFd};
use vero_tasks::{
    Wake,
    poll::{self, Interest},
};
const OK: i32 = 0;
const FAILED: i32 = 1;
const CANCELLED: i32 = 2;

fn wait_ready(fd: RawFd, interest: Interest) -> Result<(), i32> {
    match vero_tasks::wait_ready(fd, interest) {
        Wake::Ready => Ok(()),
        Wake::Failed => Err(FAILED),
        Wake::Cancelled => Err(CANCELLED),
    }
}

fn nonblocking<T>(
    fd: RawFd,
    interest: Interest,
    mut operation: impl FnMut() -> io::Result<T>,
) -> Result<T, i32> {
    vero_tasks::cooperate();
    loop {
        match poll::retry(&mut operation) {
            Ok(value) => return Ok(value),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => wait_ready(fd, interest)?,
            Err(err) => return Err(vero_hosted::os_status(&err).unwrap_or(FAILED)),
        }
    }
}
