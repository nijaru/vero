use super::runtime_sched::{Wait, current_cancel_context, fd_reactor, register_cancel_waiter};
use crate::poll;
use poll::{Interest, Poller};
use std::collections::HashMap;
use std::io;
use std::os::fd::RawFd;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Copy)]
pub enum Wake {
    Ready,
    Failed,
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
    by_direction: HashMap<(RawFd, Interest), u64>,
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
            .filter(|&next| next != u64::MAX)
            .ok_or_else(|| io::Error::other("fd token overflow"))?;
        pending.by_token.try_reserve(1).map_err(io::Error::other)?;
        pending
            .by_direction
            .try_reserve(1)
            .map_err(io::Error::other)?;
        pending.last_token = token;
        // Each direction admits one operation. Holding the lock across ADD
        // makes even immediately-ready events observable.
        self.poll.add(fd, interest, token)?;
        pending
            .by_token
            .insert(token, Registration { fd, interest, wait });
        // A successful ADD after descriptor reuse supersedes the closed socket.
        // Retire its token now so a late callback cannot remove the new filter.
        if let Some(old) = pending.by_direction.insert((fd, interest), token) {
            let previous = pending.by_token.remove(&old).unwrap();
            drop(pending);
            previous.wait.complete(Wake::Failed);
        }
        Ok(token)
    }

    pub(super) fn fail_pending(&self) {
        let mut pending = self.pending.lock().unwrap();
        pending.by_direction.clear();
        for (_, registration) in pending.by_token.drain() {
            let _ = self.poll.remove(registration.fd, registration.interest);
            registration.wait.complete(Wake::Failed);
        }
    }

    fn finish(&self, token: u64, wake: Wake) {
        // Either readiness or cancellation removes the token. Late events
        // and callbacks identify the old registration, never a reused fd.
        let mut pending = self.pending.lock().unwrap();
        if let Some(registration) = pending.by_token.remove(&token) {
            pending
                .by_direction
                .remove(&(registration.fd, registration.interest));
            // A delivered one-shot (ENOENT) or a closed socket (EBADF)
            // already has no kernel registration on either supported host.
            let wake = match self.poll.remove(registration.fd, registration.interest) {
                Ok(()) => wake,
                Err(err) if matches!(err.raw_os_error(), Some(2 | 9)) => wake,
                Err(_) => Wake::Failed,
            };
            drop(pending);
            // Never publish a result until kernel deregistration has ended.
            registration.wait.complete(wake);
        }
    }
}

#[cfg(test)]
#[test]
fn duplex_delivery_and_cancellation_are_directional() {
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    let reactor = Readiness::new().unwrap();
    let (mut socket, mut peer) = UnixStream::pair().unwrap();
    let fd = socket.as_raw_fd();
    // Bound each wait even when a regression loses the event.
    let deliver = |token, wait: Arc<Wait<Wake>>| {
        reactor.dispatch(Some(Duration::from_millis(200))).unwrap();
        reactor.finish(token, Wake::Failed);
        assert!(matches!(wait.wait(), Wake::Ready));
    };
    let read = Wait::new();
    let r = reactor.arm(fd, Interest::Read, read.clone()).unwrap();
    let write = Wait::new();
    let w = reactor.arm(fd, Interest::Write, write.clone()).unwrap();
    deliver(w, write);
    assert!(reactor.pending.lock().unwrap().by_token.contains_key(&r));

    let write = Wait::new();
    let w2 = reactor.arm(fd, Interest::Write, write.clone()).unwrap();
    reactor.finish(w, Wake::Ready); // late callback after rearm
    reactor.finish(w2, Wake::Cancelled);
    assert!(matches!(write.wait(), Wake::Cancelled));
    peer.write_all(b"x").unwrap();
    deliver(r, read);
    socket.read_exact(&mut [0]).unwrap();

    let write = Wait::new();
    let w = reactor.arm(fd, Interest::Write, write.clone()).unwrap();
    let read = Wait::new();
    let r = reactor.arm(fd, Interest::Read, read.clone()).unwrap();
    reactor.finish(r, Wake::Cancelled);
    assert!(matches!(read.wait(), Wake::Cancelled));
    deliver(w, write);
    let pending = reactor.pending.lock().unwrap();
    assert!(pending.by_token.is_empty());
    assert!(pending.by_direction.is_empty());
}

#[cfg(test)]
#[test]
fn closed_and_failed_registrations_wake_once() {
    use std::os::fd::AsRawFd;
    use std::os::unix::net::UnixStream;

    let reactor = Readiness::new().unwrap();
    let (a, b) = UnixStream::pair().unwrap();
    let cancelled = Wait::new();
    let token = reactor
        .arm(a.as_raw_fd(), Interest::Read, cancelled.clone())
        .unwrap();
    drop(a);
    reactor.finish(token, Wake::Cancelled);
    reactor.finish(token, Wake::Ready);
    assert!(matches!(cancelled.wait(), Wake::Cancelled));
    let failed = Wait::new();
    let token = reactor
        .arm(b.as_raw_fd(), Interest::Read, failed.clone())
        .unwrap();
    reactor.fail_pending();
    reactor.finish(token, Wake::Ready);
    assert!(matches!(failed.wait(), Wake::Failed));
    assert!(reactor.pending.lock().unwrap().by_token.is_empty());

    // Closing an fd and reusing its numeric descriptor before the old token
    // finishes must not remove the newer registration from the kernel poller.
    let (old_a, _old_b) = UnixStream::pair().unwrap();
    let old_fd = old_a.as_raw_fd();
    let old_wait = Wait::new();
    let old_token = reactor
        .arm(old_fd, Interest::Read, old_wait.clone())
        .unwrap();
    let old_write = Wait::new();
    let old_write_token = reactor
        .arm(old_fd, Interest::Write, old_write.clone())
        .unwrap();
    let (new_a, mut new_b) = UnixStream::pair().unwrap();
    unsafe extern "C" {
        fn dup2(old: RawFd, new: RawFd) -> RawFd;
    }
    // Both sockets are private to this test. Atomically replace old_a's fd
    // so parallel tests cannot take it between close and open.
    assert_eq!(unsafe { dup2(new_a.as_raw_fd(), old_fd) }, old_fd);
    let new_wait = Wait::new();
    let new_token = reactor
        .arm(old_fd, Interest::Read, new_wait.clone())
        .unwrap();
    let new_write = Wait::new();
    let new_write_token = reactor
        .arm(old_fd, Interest::Write, new_write.clone())
        .unwrap();
    reactor.finish(old_token, Wake::Cancelled);
    reactor.finish(old_write_token, Wake::Ready);
    assert!(matches!(old_wait.wait(), Wake::Failed));
    assert!(matches!(old_write.wait(), Wake::Failed));
    use std::io::Write;
    new_b.write_all(b"x").unwrap();
    reactor.dispatch(Some(Duration::from_millis(200))).unwrap();
    // The two filters need not fire in the same batch.
    if !reactor.pending.lock().unwrap().by_token.is_empty() {
        reactor.dispatch(Some(Duration::from_millis(200))).unwrap();
    }
    reactor.finish(new_token, Wake::Cancelled);
    reactor.finish(new_write_token, Wake::Cancelled);
    assert!(matches!(new_wait.wait(), Wake::Ready));
    assert!(matches!(new_write.wait(), Wake::Ready));
    assert!(reactor.pending.lock().unwrap().by_token.is_empty());
}

pub fn wait_ready(fd: RawFd, interest: Interest) -> Wake {
    let context = current_cancel_context();
    if context.as_ref().is_some_and(|ctx| ctx.is_cancelled()) {
        return Wake::Cancelled;
    }
    let Some(reactor) = fd_reactor() else {
        return Wake::Failed;
    };
    let wait = Wait::new();
    let Ok(token) = reactor.arm(fd, interest, wait.clone()) else {
        return Wake::Failed;
    };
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
    if context.as_ref().is_some_and(|ctx| ctx.is_cancelled()) {
        Wake::Cancelled
    } else {
        wake
    }
}
