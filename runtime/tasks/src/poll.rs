//! Kernel polling for the scheduler's combined deadline/readiness reactor.
//! Token zero signals a timer change. Linux also reserves u64::MAX for writes.

use std::io::{self, ErrorKind};
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::time::Duration;

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub enum Interest {
    Read,
    Write,
}

pub fn retry<T>(mut action: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        match action() {
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

pub fn check(value: i32) -> io::Result<i32> {
    if value < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(value)
    }
}

#[cfg(target_os = "macos")]
pub fn cloexec(fd: RawFd) -> io::Result<()> {
    // F_SETFD / FD_CLOEXEC, on both hosts.
    retry(|| check(unsafe { fcntl(fd, 2, 1_i32) })).map(|_| ())
}

#[cfg(target_os = "macos")]
unsafe extern "C" {
    pub fn fcntl(fd: RawFd, cmd: i32, ...) -> i32;
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::os::fd::AsRawFd;
    use std::ptr;

    const EV_ADD: u16 = 1;
    const EV_DELETE: u16 = 2;
    const EV_ONESHOT: u16 = 0x10;
    const EV_CLEAR: u16 = 0x20;
    const NOTE_TRIGGER: u32 = 0x0100_0000;
    const EVFILT_USER: i16 = -10;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Event {
        ident: u64,
        filter: i16,
        flags: u16,
        fflags: u32,
        data: i64,
        udata: u64,
        ext: [u64; 2],
    }

    #[repr(C)]
    struct Timespec {
        sec: i64,
        nsec: i64,
    }

    unsafe extern "C" {
        fn kqueue() -> RawFd;
        fn kevent64(
            fd: RawFd,
            change: *const Event,
            nchanges: i32,
            events: *mut Event,
            nevents: i32,
            flags: u32,
            timeout: *const Timespec,
        ) -> i32;
    }

    pub(crate) struct Poller(OwnedFd);

    impl Poller {
        pub(crate) fn new() -> io::Result<Self> {
            let fd = check(unsafe { kqueue() })?;
            // SAFETY: kqueue returned a fresh descriptor.
            let poll = Self(unsafe { OwnedFd::from_raw_fd(fd) });
            cloexec(fd)?;
            poll.change(Event {
                ident: 1,
                filter: EVFILT_USER,
                flags: EV_ADD | EV_CLEAR,
                ..Default::default()
            })?;
            Ok(poll)
        }

        fn change(&self, change: Event) -> io::Result<()> {
            // Only a registration change; zero output slots means no wait.
            retry(|| {
                check(unsafe {
                    kevent64(
                        self.0.as_raw_fd(),
                        &change,
                        1,
                        ptr::null_mut(),
                        0,
                        0,
                        ptr::null(),
                    )
                })
            })?;
            Ok(())
        }

        pub(crate) fn signal(&self) -> io::Result<()> {
            self.change(Event {
                ident: 1,
                filter: EVFILT_USER,
                fflags: NOTE_TRIGGER,
                ..Default::default()
            })
        }

        fn socket_event(fd: RawFd, interest: Interest) -> Event {
            Event {
                ident: fd as u64,
                filter: match interest {
                    Interest::Read => -1,  // EVFILT_READ
                    Interest::Write => -2, // EVFILT_WRITE
                },
                ..Default::default()
            }
        }

        pub(crate) fn add(&self, fd: RawFd, interest: Interest, token: u64) -> io::Result<()> {
            self.change(Event {
                flags: EV_ADD | EV_ONESHOT,
                udata: token,
                ..Self::socket_event(fd, interest)
            })
        }

        pub(crate) fn remove(&self, fd: RawFd, interest: Interest) -> io::Result<()> {
            match self.change(Event {
                flags: EV_DELETE,
                ..Self::socket_event(fd, interest)
            }) {
                Err(err) if err.kind() == ErrorKind::NotFound => Ok(()), // Delivered oneshot.
                result => result,
            }
        }

        pub(crate) fn wait(
            &self,
            delay: Option<Duration>,
            mut ready: impl FnMut(u64),
        ) -> io::Result<()> {
            let timeout = delay.map(|d| Timespec {
                sec: d.as_secs() as i64,
                nsec: d.subsec_nanos().into(),
            });
            let mut events = [Event::default(); 64];
            let count = check(unsafe {
                kevent64(
                    self.0.as_raw_fd(),
                    ptr::null(),
                    0,
                    events.as_mut_ptr(),
                    events.len() as i32,
                    0,
                    timeout.as_ref().map_or(ptr::null(), ptr::from_ref),
                )
            })?;
            for event in &events[..count as usize] {
                if event.udata != 0 {
                    ready(event.udata);
                }
            }
            Ok(())
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::os::fd::AsRawFd;
    use std::ptr;

    const EPOLL_CTL_ADD: i32 = 1;
    const EPOLL_CTL_DEL: i32 = 2;
    const EPOLLIN: u32 = 1;
    const EPOLLOUT: u32 = 4;
    const EPOLLONESHOT: u32 = 1 << 30;
    const CLOEXEC: i32 = 0o2000000;
    const NONBLOCK: i32 = 0o4000;

    // The kernel ABI packs epoll_event on x86_64 but not on AArch64.
    #[repr(C)]
    #[cfg_attr(target_arch = "x86_64", repr(packed))]
    #[derive(Clone, Copy, Default)]
    struct Event {
        events: u32,
        token: u64,
    }

    unsafe extern "C" {
        fn epoll_create1(flags: i32) -> RawFd;
        fn epoll_ctl(epfd: RawFd, op: i32, fd: RawFd, event: *const Event) -> i32;
        fn epoll_wait(epfd: RawFd, events: *mut Event, maxevents: i32, timeout: i32) -> i32;
        fn eventfd(initval: u32, flags: i32) -> RawFd;
        fn read(fd: RawFd, data: *mut c_void, len: usize) -> isize;
        fn write(fd: RawFd, data: *const c_void, len: usize) -> isize;
    }

    // EPOLLONESHOT disables an entire fd, not just the direction that fired.
    // Watch writes in a second epoll set, itself level-triggered in the first.
    // This costs one fd per reactor, keeps each operation's token independent,
    // and requires no rearm of the opposite direction on delivery or cancellation.
    const WRITES: u64 = u64::MAX;

    pub(crate) struct Poller {
        epoll: OwnedFd,
        writes: OwnedFd,
        wake: OwnedFd,
    }

    impl Poller {
        pub(crate) fn new() -> io::Result<Self> {
            // SAFETY: each successful call returns a fresh descriptor.
            let epoll = unsafe { OwnedFd::from_raw_fd(check(epoll_create1(CLOEXEC))?) };
            let wake = unsafe { OwnedFd::from_raw_fd(check(eventfd(0, CLOEXEC | NONBLOCK))?) };
            let writes = unsafe { OwnedFd::from_raw_fd(check(epoll_create1(CLOEXEC))?) };
            let poll = Self {
                epoll,
                writes,
                wake,
            };
            Self::add_event(&poll.epoll, poll.wake.as_raw_fd(), EPOLLIN, 0)?;
            Self::add_event(&poll.epoll, poll.writes.as_raw_fd(), EPOLLIN, WRITES)?;
            Ok(poll)
        }

        fn eventfd_io(&self, signal: bool) -> io::Result<()> {
            let mut counter = 1_u64;
            match retry(|| {
                let n = unsafe {
                    if signal {
                        write(self.wake.as_raw_fd(), ptr::from_ref(&counter).cast(), 8)
                    } else {
                        read(self.wake.as_raw_fd(), ptr::from_mut(&mut counter).cast(), 8)
                    }
                };
                check(n as i32)
            }) {
                Ok(_) => Ok(()),
                Err(err) if err.kind() == ErrorKind::WouldBlock => Ok(()),
                Err(err) => Err(err),
            }
        }

        pub(crate) fn signal(&self) -> io::Result<()> {
            self.eventfd_io(true)
        }

        fn add_event(set: &OwnedFd, fd: RawFd, events: u32, token: u64) -> io::Result<()> {
            retry(|| {
                check(unsafe {
                    epoll_ctl(set.as_raw_fd(), EPOLL_CTL_ADD, fd, &Event { events, token })
                })
            })?;
            Ok(())
        }

        fn direction(&self, interest: Interest) -> (&OwnedFd, u32) {
            match interest {
                Interest::Read => (&self.epoll, EPOLLIN),
                Interest::Write => (&self.writes, EPOLLOUT),
            }
        }

        pub(crate) fn add(&self, fd: RawFd, interest: Interest, token: u64) -> io::Result<()> {
            let (set, events) = self.direction(interest);
            Self::add_event(set, fd, events | EPOLLONESHOT, token)
        }

        pub(crate) fn remove(&self, fd: RawFd, interest: Interest) -> io::Result<()> {
            let (set, _) = self.direction(interest);
            match retry(|| {
                check(unsafe { epoll_ctl(set.as_raw_fd(), EPOLL_CTL_DEL, fd, ptr::null()) })
            }) {
                // Like kqueue EV_DELETE above, a missing entry already
                // satisfies deregistration; token gating ensures a reused
                // descriptor's new registration is never the one deleted.
                Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
                result => result.map(|_| ()),
            }
        }

        pub(crate) fn wait(
            &self,
            delay: Option<Duration>,
            mut ready: impl FnMut(u64),
        ) -> io::Result<()> {
            // Round up to avoid spinning before sub-millisecond deadlines.
            let timeout = delay.map_or(-1, |d| {
                d.as_nanos().div_ceil(1_000_000).min(i32::MAX as u128) as i32
            });
            let mut events = [Event::default(); 64];
            let count = check(unsafe {
                epoll_wait(
                    self.epoll.as_raw_fd(),
                    events.as_mut_ptr(),
                    events.len() as i32,
                    timeout,
                )
            })?;
            let mut writes = false;
            for event in &events[..count as usize] {
                match event.token {
                    0 => self.eventfd_io(false)?,
                    WRITES => writes = true,
                    token => ready(token),
                }
            }
            if writes {
                // A concurrent cancellation may already have drained the set.
                // Take at most one batch before servicing timers and reads again.
                let count = check(unsafe {
                    epoll_wait(
                        self.writes.as_raw_fd(),
                        events.as_mut_ptr(),
                        events.len() as i32,
                        0,
                    )
                })?;
                for event in &events[..count as usize] {
                    ready(event.token);
                }
            }
            Ok(())
        }
    }
}

pub(crate) use platform::Poller;
