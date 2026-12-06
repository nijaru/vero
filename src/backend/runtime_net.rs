//! Hosted socket ABI and readiness registrations. Only the calling fiber
//! touches buffers, using nonblocking syscalls; the reactor holds only an fd,
//! a token and a wakeup, never a buffer or a pointer into a fiber stack.

mod poll;
mod socket;

use super::runtime_sched::{Wait, current_cancel_context, register_cancel_waiter, socket_reactor};
use poll::{Interest, Poller};
use std::collections::HashMap;
use std::io;
use std::os::fd::RawFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const OK: i32 = 0;
const FAILED: i32 = 1;
const CANCELLED: i32 = 2;

#[derive(Clone, Copy)]
enum Wake {
    Ready,
    Cancelled,
}

struct Registration {
    fd: RawFd,
    interest: Interest,
    wait: Arc<Wait<Wake>>,
}

#[derive(Default)]
struct Registrations {
    last_token: u64,
    by_token: HashMap<u64, Registration>,
}

pub(super) struct Readiness {
    poll: Poller,
    pending: Mutex<Registrations>,
}

impl Readiness {
    pub(super) fn new() -> io::Result<Self> {
        Ok(Self {
            poll: Poller::new()?,
            pending: Mutex::default(),
        })
    }

    pub(super) fn signal(&self) -> io::Result<()> {
        self.poll.signal()
    }

    pub(super) fn dispatch(&self, delay: Option<Duration>) -> io::Result<()> {
        self.poll
            .wait(delay, |token| self.finish(token, Wake::Ready))
    }

    fn arm(&self, fd: RawFd, interest: Interest, wait: Arc<Wait<Wake>>) -> io::Result<u64> {
        let mut pending = self.pending.lock().unwrap();
        let token = pending
            .last_token
            .checked_add(1)
            .expect("fd token overflow");
        pending.last_token = token;
        // A single operation can wait on an affine socket at a time. Holding
        // the lock across ADD makes even immediately-ready events observable.
        self.poll.add(fd, interest, token)?;
        pending
            .by_token
            .insert(token, Registration { fd, interest, wait });
        Ok(token)
    }

    fn finish(&self, token: u64, wake: Wake) {
        // Either readiness or cancellation removes the token. Late events
        // and callbacks identify the old registration, never a reused fd.
        let mut pending = self.pending.lock().unwrap();
        if let Some(registration) = pending.by_token.remove(&token) {
            self.poll
                .remove(registration.fd, registration.interest)
                .expect("cannot deregister live socket waiter");
            drop(pending);
            // Never publish a result until kernel deregistration has ended.
            registration.wait.complete(wake);
        }
    }
}

fn wait_ready(fd: RawFd, interest: Interest) -> Result<(), i32> {
    let context = current_cancel_context();
    if context.as_ref().is_some_and(|ctx| ctx.is_cancelled()) {
        return Err(CANCELLED);
    }
    let reactor = socket_reactor().ok_or(FAILED)?;
    let wait = Wait::new();
    let token = reactor
        .arm(fd, interest, wait.clone())
        .map_err(|_| FAILED)?;
    let cancel = context.as_ref().and_then(|ctx| {
        register_cancel_waiter(
            ctx,
            Box::new(move || reactor.finish(token, Wake::Cancelled)),
        )
    });
    let wake = wait.wait();
    drop(cancel);
    // Readiness is permission to retry, not completion of the I/O. If it
    // raced with cancellation, observe the request before touching the fd again.
    if matches!(wake, Wake::Cancelled) || context.as_ref().is_some_and(|ctx| ctx.is_cancelled()) {
        Err(CANCELLED)
    } else {
        Ok(())
    }
}

fn nonblocking<T>(
    fd: RawFd,
    interest: Interest,
    mut operation: impl FnMut() -> io::Result<T>,
) -> Result<T, i32> {
    loop {
        match poll::retry(&mut operation) {
            Ok(value) => return Ok(value),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => wait_ready(fd, interest)?,
            Err(_) => return Err(FAILED),
        }
    }
}
