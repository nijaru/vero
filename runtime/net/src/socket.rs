//! Nonblocking TCP/UDP syscalls and the native ABI of std.net's private fields.

use super::poll::{Interest, check, retry};
use super::{FAILED, OK, nonblocking, wait_ready};
use std::ffi::c_void;
use std::io::{self, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::{mem, ptr, slice};

const AF_INET: i32 = 2;
const SOCK_STREAM: i32 = 1;
const SOCK_DGRAM: i32 = 2;
#[cfg(target_os = "macos")]
const AF_INET6: i32 = 30;
#[cfg(target_os = "linux")]
const AF_INET6: i32 = 10;
#[cfg(target_os = "linux")]
const SOCK_FLAGS: i32 = 0o4000 | 0o2000000; // NONBLOCK | CLOEXEC
#[cfg(target_os = "macos")]
const SOCK_FLAGS: i32 = 0;
#[cfg(target_os = "macos")]
const MSG_NOSIGNAL: i32 = 0x80000;
#[cfg(target_os = "linux")]
const MSG_NOSIGNAL: i32 = 0x4000;
#[cfg(target_os = "macos")]
const CONNECT: (i32, i32, i32) = (36, 37, 56); // EINPROGRESS, EALREADY, EISCONN
#[cfg(target_os = "linux")]
const CONNECT: (i32, i32, i32) = (115, 114, 106);
#[cfg(target_os = "macos")]
const SOL_SOCKET: i32 = 0xffff;
#[cfg(target_os = "linux")]
const SOL_SOCKET: i32 = 1;
#[cfg(target_os = "macos")]
const SO_ERROR: i32 = 0x1007;
#[cfg(target_os = "linux")]
const SO_ERROR: i32 = 4;

unsafe extern "C" {
    fn socket(domain: i32, kind: i32, protocol: i32) -> RawFd;
    fn bind(fd: RawFd, addr: *const RawAddr, len: u32) -> i32;
    fn listen(fd: RawFd, backlog: i32) -> i32;
    #[cfg(target_os = "macos")]
    fn accept(fd: RawFd, addr: *mut RawAddr, len: *mut u32) -> RawFd;
    #[cfg(target_os = "linux")]
    fn accept4(fd: RawFd, addr: *mut RawAddr, len: *mut u32, flags: i32) -> RawFd;
    fn connect(fd: RawFd, addr: *const RawAddr, len: u32) -> i32;
    fn getsockname(fd: RawFd, addr: *mut RawAddr, len: *mut u32) -> i32;
    fn getpeername(fd: RawFd, addr: *mut RawAddr, len: *mut u32) -> i32;
    fn getsockopt(fd: RawFd, level: i32, name: i32, opt: *mut c_void, len: *mut u32) -> i32;
    fn recv(fd: RawFd, buf: *mut u8, len: usize, flags: i32) -> isize;
    fn send(fd: RawFd, buf: *const u8, len: usize, flags: i32) -> isize;
    fn recvfrom(
        fd: RawFd,
        buf: *mut u8,
        len: usize,
        flags: i32,
        addr: *mut RawAddr,
        addrlen: *mut u32,
    ) -> isize;
    fn sendto(
        fd: RawFd,
        buf: *const u8,
        len: usize,
        flags: i32,
        addr: *const RawAddr,
        addrlen: u32,
    ) -> isize;
    fn close(fd: RawFd) -> i32;
}

#[repr(C)]
struct Addr {
    hi: u64,
    lo: u64,
    // Port (16 bits), IPv6 scope ID (32 bits), IPv6 discriminator (1 bit).
    meta: u64,
}

impl Addr {
    const V6: u64 = 1 << 48;

    fn get(&self) -> SocketAddr {
        if self.meta & Self::V6 == 0 {
            SocketAddr::from((Ipv4Addr::from_bits(self.lo as u32), self.meta as u16))
        } else {
            let ip = Ipv6Addr::from_bits((u128::from(self.hi) << 64) | u128::from(self.lo));
            SocketAddrV6::new(ip, self.meta as u16, 0, (self.meta >> 16) as u32).into()
        }
    }
}

impl From<SocketAddr> for Addr {
    fn from(addr: SocketAddr) -> Self {
        match addr {
            SocketAddr::V4(addr) => Self {
                hi: 0,
                lo: addr.ip().to_bits().into(),
                meta: addr.port().into(),
            },
            SocketAddr::V6(addr) => {
                let bits = addr.ip().to_bits();
                Self {
                    hi: (bits >> 64) as u64,
                    lo: bits as u64,
                    meta: Self::V6 | (u64::from(addr.scope_id()) << 16) | u64::from(addr.port()),
                }
            }
        }
    }
}

// sockaddr_in (16 bytes) and sockaddr_in6 (28), including Darwin's leading
// length byte. IP and port are in network order; scope ID is in host order.
#[repr(C, align(4))]
#[derive(Default)]
struct RawAddr([u8; 28]);

impl RawAddr {
    fn encode(addr: &Addr) -> (Self, u32, i32) {
        let mut raw = Self::default();
        let (len, family) = match addr.get() {
            SocketAddr::V4(addr) => {
                raw.0[4..8].copy_from_slice(&addr.ip().octets());
                (16, AF_INET)
            }
            SocketAddr::V6(addr) => {
                raw.0[8..24].copy_from_slice(&addr.ip().octets());
                raw.0[24..28].copy_from_slice(&addr.scope_id().to_ne_bytes());
                (28, AF_INET6)
            }
        };
        raw.0[2..4].copy_from_slice(&(addr.meta as u16).to_be_bytes());
        #[cfg(target_os = "macos")]
        raw.0[..2].copy_from_slice(&[len as u8, family as u8]);
        #[cfg(target_os = "linux")]
        raw.0[..2].copy_from_slice(&(family as u16).to_ne_bytes());
        (raw, len, family)
    }

    fn decode(&self, len: u32) -> Result<Addr, i32> {
        #[cfg(target_os = "macos")]
        let family = i32::from(self.0[1]);
        #[cfg(target_os = "linux")]
        let family = i32::from(u16::from_ne_bytes(self.0[..2].try_into().unwrap()));
        let port = u16::from_be_bytes(self.0[2..4].try_into().unwrap());
        let addr = match family {
            AF_INET if len >= 16 => {
                let ip: [u8; 4] = self.0[4..8].try_into().unwrap();
                SocketAddr::from((ip, port))
            }
            AF_INET6 if len >= 28 => {
                let ip: [u8; 16] = self.0[8..24].try_into().unwrap();
                let scope = u32::from_ne_bytes(self.0[24..28].try_into().unwrap());
                SocketAddrV6::new(ip.into(), port, 0, scope).into()
            }
            _ => return Err(FAILED),
        };
        Ok(addr.into())
    }
}

fn own(fd: RawFd) -> io::Result<OwnedFd> {
    // SAFETY: callers pass a fresh socket descriptor or a syscall failure.
    let fd = unsafe { OwnedFd::from_raw_fd(check(fd)?) };
    #[cfg(target_os = "macos")]
    {
        use super::poll::{cloexec, fcntl};
        let raw = fd.as_raw_fd();
        cloexec(raw)?;
        // F_GETFL, F_SETFL, O_NONBLOCK.
        let flags = retry(|| check(unsafe { fcntl(raw, 3) }))?;
        retry(|| check(unsafe { fcntl(raw, 4, flags | 4) }))?;
    }
    Ok(fd)
}

fn with_status(action: impl FnOnce() -> Result<(), i32>) -> i32 {
    match action() {
        Ok(()) => OK,
        Err(status) => status,
    }
}

fn count(result: isize) -> io::Result<usize> {
    usize::try_from(result).map_err(|_| io::Error::last_os_error())
}

// Generated callers pass live storage matching these types. All output
// slots are initialized; on error they remain unchanged unless documented.
#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_net_parse(data: *const u8, len: usize, addr: &mut Addr) -> i32 {
    if len == 0 {
        return FAILED;
    }
    // SAFETY: the checked Str supplies len initialized bytes for the call.
    let text = unsafe { slice::from_raw_parts(data, len) };
    if let Ok(text) = std::str::from_utf8(text)
        && let Ok(parsed) = text.parse::<SocketAddr>()
    {
        *addr = parsed.into();
        OK
    } else {
        FAILED
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_net_format(addr: &Addr, data: *mut u8, len: usize) -> usize {
    // SAFETY: the builtin Display body supplies an initialized 64-byte array
    // (enough even for full IPv6, numeric scope and port).
    let bytes = unsafe { slice::from_raw_parts_mut(data, len) };
    let mut output = io::Cursor::new(bytes);
    write!(output, "{}", addr.get()).expect("SocketAddr display buffer");
    output.position() as usize
}

#[unsafe(no_mangle)]
extern "C" fn __vero_net_bind(addr: &Addr, tcp: bool, out: &mut RawFd) -> i32 {
    with_status(|| {
        let (addr, len, family) = RawAddr::encode(addr);
        let kind = if tcp { SOCK_STREAM } else { SOCK_DGRAM };
        let fd =
            retry(|| own(unsafe { socket(family, kind | SOCK_FLAGS, 0) })).map_err(|_| FAILED)?;
        retry(|| check(unsafe { bind(fd.as_raw_fd(), &addr, len) })).map_err(|_| FAILED)?;
        if tcp {
            retry(|| check(unsafe { listen(fd.as_raw_fd(), 128) })).map_err(|_| FAILED)?;
        }
        *out = fd.into_raw_fd();
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn __vero_net_connect(addr: &Addr, out: &mut RawFd) -> i32 {
    vero_tasks::cooperate();
    with_status(|| {
        let (addr, len, family) = RawAddr::encode(addr);
        let fd = retry(|| own(unsafe { socket(family, SOCK_STREAM | SOCK_FLAGS, 0) }))
            .map_err(|_| FAILED)?;
        let raw = fd.as_raw_fd();
        let (in_progress, already, connected) = CONNECT;
        if let Err(err) = retry(|| check(unsafe { connect(raw, &addr, len) })) {
            match err.raw_os_error() {
                Some(code) if code == connected => (),
                Some(code) if code == in_progress || code == already => {
                    wait_ready(raw, Interest::Write)?;
                    let mut error = 0_i32;
                    let mut size = size_of::<i32>() as u32;
                    retry(|| {
                        check(unsafe {
                            getsockopt(
                                raw,
                                SOL_SOCKET,
                                SO_ERROR,
                                ptr::from_mut(&mut error).cast(),
                                &mut size,
                            )
                        })
                    })
                    .map_err(|_| FAILED)?;
                    if error != 0 {
                        return Err(FAILED);
                    }
                }
                _ => return Err(FAILED),
            }
        }
        *out = fd.into_raw_fd();
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn __vero_net_addr(fd: RawFd, peer: bool, out: &mut Addr) -> i32 {
    with_status(|| {
        let mut addr = RawAddr::default();
        let mut len = size_of::<RawAddr>() as u32;
        let name = if peer { getpeername } else { getsockname };
        retry(|| check(unsafe { name(fd, &mut addr, &mut len) })).map_err(|_| FAILED)?;
        *out = addr.decode(len)?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn __vero_net_accept(fd: RawFd, out: &mut RawFd, peer: &mut Addr) -> i32 {
    with_status(|| {
        let mut addr = RawAddr::default();
        let mut len = 0;
        let stream = nonblocking(fd, Interest::Read, || {
            len = size_of::<RawAddr>() as u32;
            #[cfg(target_os = "macos")]
            let stream = unsafe { accept(fd, &mut addr, &mut len) };
            #[cfg(target_os = "linux")]
            let stream = unsafe { accept4(fd, &mut addr, &mut len, SOCK_FLAGS) };
            own(stream)
        })?;
        *peer = addr.decode(len)?;
        *out = stream.into_raw_fd();
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_net_read(fd: RawFd, buf: *mut u8, len: usize, out: &mut usize) -> i32 {
    with_status(|| {
        if fd < 0 {
            return Err(FAILED);
        }
        if len != 0 {
            *out = nonblocking(fd, Interest::Read, || {
                count(unsafe { recv(fd, buf, len, 0) })
            })?;
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_net_write(
    fd: RawFd,
    data: *const u8,
    len: usize,
    all: bool,
    out: &mut usize,
) -> i32 {
    with_status(|| {
        if fd < 0 {
            return Err(FAILED);
        }
        *out = 0;
        while *out < len {
            // SAFETY: the caller retains its checked Span loan through each
            // retry; out is exactly the prefix accepted by earlier syscalls.
            let (suffix, left) = (unsafe { data.add(*out) }, len - *out);
            let accepted = nonblocking(fd, Interest::Write, || {
                count(unsafe { send(fd, suffix, left, MSG_NOSIGNAL) })
            })?;
            *out += accepted;
            if !all {
                break;
            }
            if accepted == 0 {
                return Err(FAILED);
            }
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_net_send_to(
    fd: RawFd,
    data: *const u8,
    len: usize,
    addr: &Addr,
    out: &mut usize,
) -> i32 {
    with_status(|| {
        let (addr, addrlen, _) = RawAddr::encode(addr);
        *out = nonblocking(fd, Interest::Write, || {
            count(unsafe { sendto(fd, data, len, MSG_NOSIGNAL, &addr, addrlen) })
        })?;
        Ok(())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_net_recv_from(
    fd: RawFd,
    buf: *mut u8,
    len: usize,
    out: &mut usize,
    peer: &mut Addr,
) -> i32 {
    with_status(|| {
        let mut addr = RawAddr::default();
        let mut addrlen = 0;
        let received = nonblocking(fd, Interest::Read, || {
            addrlen = size_of::<RawAddr>() as u32;
            count(unsafe { recvfrom(fd, buf, len, 0, &mut addr, &mut addrlen) })
        })?;
        *peer = addr.decode(addrlen)?;
        *out = received;
        Ok(())
    })
}

#[unsafe(no_mangle)]
extern "C" fn __vero_net_close(fd: &mut RawFd) -> i32 {
    let fd = mem::replace(fd, -1);
    // Do not retry close: another worker could already have reused the fd.
    if fd < 0 || unsafe { close(fd) } == 0 {
        OK
    } else {
        FAILED
    }
}
