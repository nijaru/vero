//! Hosted synchronization. Native mutexes protect short state transitions;
//! no native lock is held across a fiber park or a call to Vero drop glue.

use super::runtime_sched::{
    CancelContext, Wait, cooperate, current_cancel_context, pin_current, register_cancel_waiter,
    unpin_current, unregister_cancel_waiter,
};
use std::alloc::{Layout, alloc, dealloc};
use std::collections::VecDeque;
use std::ptr;
use std::sync::{Arc, Mutex};

// Native calls are emitted only for checked handles. The owning mutex backs
// every guard and each endpoint borrow covers the entire channel call.
// Payload pointers are monomorphic, aligned, and valid for the call; blocking
// operations keep that stack storage live until the completion is observed.
type DropFn = Option<unsafe extern "C" fn(*mut u8)>;

struct Storage {
    layout: Layout,
    offset: usize,
    size: usize,
    stride: usize,
    drop: DropFn,
}

impl Storage {
    fn new<H>(size: usize, align: usize, capacity: usize, drop: DropFn) -> Option<Self> {
        let stride = Layout::from_size_align(size, align)
            .ok()?
            .pad_to_align()
            .size();
        let payload = Layout::from_size_align(stride.checked_mul(capacity)?, align).ok()?;
        let (layout, offset) = Layout::new::<H>().extend(payload).ok()?;
        Some(Self {
            layout,
            offset,
            size,
            stride,
            drop,
        })
    }

    unsafe fn at<H>(&self, base: *mut H, index: usize) -> *mut u8 {
        // SAFETY: callers use the original allocation pointer and an index in its capacity.
        unsafe { base.cast::<u8>().add(self.offset + index * self.stride) }
    }
}

struct Lock {
    busy: bool,
    queue: VecDeque<Arc<Wait<()>>>,
}

pub(super) struct VeroMutex {
    state: Mutex<Lock>,
    storage: Storage,
}

// Linux's std estimate also parses cgroup files, which allocates. This
// non-allocating query estimates hardware parallelism from the calling
// thread's affinity; scheduler sizing still uses the quota-aware estimate.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub(super) extern "C" fn __vero_available_parallelism() -> i64 {
    unsafe extern "C" {
        fn sched_getaffinity(pid: i32, size: usize, mask: *mut usize) -> i32;
    }
    let mut mask = [0usize; 1024 / usize::BITS as usize];
    // SAFETY: pid zero selects the caller; the aligned mask is writable for
    // exactly the byte count passed. A larger kernel mask yields EINVAL.
    if unsafe { sched_getaffinity(0, size_of_val(&mask), mask.as_mut_ptr()) } != 0 {
        return 1;
    }
    mask.iter()
        .map(|word| i64::from(word.count_ones()))
        .sum::<i64>()
        .max(1)
}

#[cfg(not(target_os = "linux"))]
#[unsafe(no_mangle)]
pub(super) extern "C" fn __vero_available_parallelism() -> i64 {
    std::thread::available_parallelism()
        .map(|n| n.get() as i64)
        .unwrap_or(1)
        .max(1)
}

#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn __vero_mutex_new(
    size: usize,
    align: usize,
    drop: DropFn,
) -> *mut VeroMutex {
    let Some(storage) = Storage::new::<VeroMutex>(size, align, 1, drop) else {
        return ptr::null_mut();
    };
    // The caller initializes the payload before publishing the handle.
    #[cfg(feature = "qualification")]
    {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        if COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 2 {
            println!("refused mutex");
            return ptr::null_mut();
        }
    }
    let base = unsafe { alloc(storage.layout).cast::<VeroMutex>() };
    if !base.is_null() {
        unsafe {
            base.write(VeroMutex {
                state: Mutex::new(Lock {
                    busy: false,
                    queue: VecDeque::new(),
                }),
                storage,
            })
        };
    }
    base
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_mutex_payload(base: *mut VeroMutex) -> *mut u8 {
    unsafe { (*base).storage.at(base, 0) }
}

#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn __vero_mutex_lock(base: *mut VeroMutex, try_only: bool) -> bool {
    if !try_only {
        cooperate();
    }
    let mut state = unsafe { &*base }.state.lock().unwrap();
    if !state.busy {
        state.busy = true;
        drop(state);
    } else if try_only {
        return false;
    } else {
        let waiter = Wait::new();
        state.queue.push_back(waiter.clone());
        drop(state);
        waiter.wait(); // Release transfers the lock directly to the oldest waiter.
    }
    pin_current();
    true
}

#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn __vero_mutex_unlock(base: *mut VeroMutex) {
    let mut state = unsafe { &*base }.state.lock().unwrap();
    unpin_current();
    if let Some(waiter) = state.queue.pop_front() {
        waiter.complete(());
    } else {
        state.busy = false;
    }
}

#[unsafe(no_mangle)]
pub(super) unsafe extern "C" fn __vero_mutex_drop(base: *mut VeroMutex) {
    // Checked guard dependencies keep the backing owner alive through unlock/drop.
    let storage = unsafe { &(*base).storage };
    if let Some(drop) = storage.drop {
        unsafe { drop(storage.at(base, 0)) };
    }
    let layout = storage.layout;
    unsafe {
        ptr::drop_in_place(base);
        dealloc(base.cast(), layout);
    }
}

const OK: u8 = 0;
const CLOSED: u8 = 1;
const CANCELLED: u8 = 2;

struct Pending {
    item: *mut u8,
    ready: Arc<Wait<u8>>,
    context: Option<Arc<CancelContext>>,
}

// The pointer references the suspended call's storage, which stays live until
// the operation is removed from the queue. Only the serialized commit action
// may access it. Cancellation never accesses it, even if notification is late.
unsafe impl Send for Pending {}

impl Pending {
    fn new(item: *mut u8) -> Self {
        Self {
            item,
            ready: Wait::new(),
            context: current_cancel_context(),
        }
    }

    // Select an outcome and finish copying bytes before publishing completion.
    // The same cancellation lock marks the context before notifying its waits.
    fn complete(self, status: u8, commit: impl FnOnce(*mut u8)) -> bool {
        let action = || {
            commit(self.item);
            self.ready.complete(status);
        };
        if let Some(context) = &self.context {
            if !context.complete_if_active(action) {
                self.ready.complete(CANCELLED);
                return false;
            }
        } else {
            action();
        }
        true
    }
}

#[derive(PartialEq, Eq)]
enum Consumer {
    Open,
    Closed,
    Dropped,
}

struct Queue {
    head: usize,
    len: usize,
    senders: usize,
    consumer: Consumer,
    // A queued sender found a full ring. Each pop admits the oldest
    // non-cancelled sender before exposing the empty slot to newcomers.
    waiting_senders: VecDeque<Pending>,
    // Each shared borrow may park with its own output slot.
    waiting_receivers: VecDeque<Pending>,
}

impl Queue {
    fn closed(&self) -> bool {
        self.consumer != Consumer::Open || self.senders == 0
    }

    fn close(&mut self) {
        for sender in self.waiting_senders.drain(..) {
            sender.complete(CLOSED, |_| {});
        }
        for receiver in self.waiting_receivers.drain(..) {
            debug_assert_eq!(self.len, 0);
            receiver.complete(CLOSED, |_| {});
        }
    }
}

struct Channel {
    state: Mutex<Queue>,
    storage: Storage,
    capacity: usize,
}

impl Channel {
    fn park(
        &self,
        mut queue: std::sync::MutexGuard<'_, Queue>,
        item: *mut u8,
        waiters: impl Fn(&mut Queue) -> &mut VecDeque<Pending>,
    ) -> u8 {
        let pending = Pending::new(item);
        let ready = pending.ready.clone();
        let context = pending.context.clone();
        waiters(&mut queue).push_back(pending);
        drop(queue);

        let cancel = context.as_ref().and_then(|context| {
            let ready = ready.clone();
            register_cancel_waiter(context, Box::new(move || ready.complete(CANCELLED)))
        });
        let result = ready.wait();
        unregister_cancel_waiter(cancel);
        if result == CANCELLED {
            // Retire this call's storage before returning to LLVM. A racing
            // commit may already have skipped us; never unlink a peer.
            let mut queue = self.state.lock().unwrap();
            let pending = waiters(&mut queue);
            if let Some(index) = pending.iter().position(|p| Arc::ptr_eq(&p.ready, &ready)) {
                pending.remove(index);
            }
        }
        result
    }

    unsafe fn push(&self, base: *mut Self, queue: &mut Queue, item: *const u8) {
        let index = (queue.head + queue.len) % self.capacity;
        if self.storage.size != 0 {
            unsafe {
                ptr::copy_nonoverlapping(item, self.storage.at(base, index), self.storage.size)
            };
        }
        queue.len += 1;
    }

    unsafe fn pop(&self, base: *mut Self, queue: &mut Queue, out: *mut u8) {
        if self.storage.size != 0 {
            unsafe {
                ptr::copy_nonoverlapping(self.storage.at(base, queue.head), out, self.storage.size)
            };
        }
        queue.head = (queue.head + 1) % self.capacity;
        queue.len -= 1;
    }

    unsafe fn free(base: *mut Self) {
        let layout = unsafe { (*base).storage.layout };
        unsafe {
            ptr::drop_in_place(base);
            dealloc(base.cast(), layout);
        }
    }
}

// Status codes for construction are separate from those for send/recv.
#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_channel_bounded(
    capacity: i64,
    size: usize,
    align: usize,
    drop: DropFn,
    out: *mut *mut Channel,
) -> u8 {
    if capacity <= 0 {
        return 1; // InvalidCapacity
    }
    let capacity = capacity as usize;
    let Some(storage) = Storage::new::<Channel>(size, align, capacity, drop) else {
        return 2; // Allocation (including an unrepresentable ring layout)
    };
    let base = unsafe { alloc(storage.layout).cast::<Channel>() };
    if base.is_null() {
        return 2;
    }
    unsafe {
        base.write(Channel {
            state: Mutex::new(Queue {
                head: 0,
                len: 0,
                senders: 1,
                consumer: Consumer::Open,
                waiting_senders: VecDeque::new(),
                waiting_receivers: VecDeque::new(),
            }),
            storage,
            capacity,
        });
        out.write(base);
    }
    OK
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_channel_send(base: *mut Channel, item: *mut u8, try_only: bool) -> u8 {
    if !try_only {
        cooperate();
    }
    let channel = unsafe { &*base };
    let mut queue = channel.state.lock().unwrap();
    if queue.closed() {
        return CLOSED;
    }
    if queue.len < channel.capacity {
        unsafe { channel.push(base, &mut queue, item) };
        while let Some(receiver) = queue.waiting_receivers.pop_front() {
            if receiver.complete(OK, |out| unsafe { channel.pop(base, &mut queue, out) }) {
                break;
            }
        }
        return OK;
    }
    if try_only {
        return CANCELLED;
    }
    channel.park(queue, item, |q| &mut q.waiting_senders)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_channel_recv(base: *mut Channel, out: *mut u8, try_only: bool) -> u8 {
    if !try_only {
        cooperate();
    }
    let channel = unsafe { &*base };
    let mut queue = channel.state.lock().unwrap();
    if queue.len != 0 {
        unsafe { channel.pop(base, &mut queue, out) };
        while let Some(sender) = queue.waiting_senders.pop_front() {
            if sender.complete(OK, |item| unsafe { channel.push(base, &mut queue, item) }) {
                break;
            }
        }
        return OK;
    }
    if queue.closed() {
        return CLOSED;
    }
    if try_only {
        return CANCELLED;
    }
    channel.park(queue, out, |q| &mut q.waiting_receivers)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_sender_clone(base: *mut Channel) {
    let mut queue = unsafe { &*base }.state.lock().unwrap();
    queue.senders = queue.senders.checked_add(1).expect("sender count overflow");
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_sender_close(base: *mut Channel) {
    let mut queue = unsafe { &*base }.state.lock().unwrap();
    queue.senders -= 1;
    if queue.senders == 0 {
        queue.close();
        if queue.consumer == Consumer::Dropped {
            drop(queue);
            unsafe { Channel::free(base) };
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_receiver_close(base: *mut Channel) {
    let mut queue = unsafe { &*base }.state.lock().unwrap();
    queue.consumer = Consumer::Closed;
    queue.close();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_receiver_drop(base: *mut Channel) {
    let channel = unsafe { &*base };
    let (head, len) = {
        let mut queue = channel.state.lock().unwrap();
        queue.consumer = Consumer::Closed;
        queue.close();
        (queue.head, std::mem::take(&mut queue.len))
    };
    // No consumer can read these slots and no producer can commit after close.
    // Keep the receiver reference alive while calling external drop glue.
    if let Some(drop) = channel.storage.drop {
        for i in 0..len {
            unsafe { drop(channel.storage.at(base, (head + i) % channel.capacity)) };
        }
    }
    let mut queue = channel.state.lock().unwrap();
    queue.consumer = Consumer::Dropped;
    if queue.senders == 0 {
        drop(queue);
        unsafe { Channel::free(base) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn send_skips_cancelled_receivers_and_close_releases_every_remaining_waiter() {
        unsafe {
            let mut channel = ptr::null_mut();
            assert_eq!(__vero_channel_bounded(1, 1, 1, None, &mut channel), OK);
            let cancelled = CancelContext::new(None, u64::MAX);
            let mut outputs = [0_u8; 4];
            let waits = outputs.each_mut().map(|out| {
                let ready = Wait::new();
                let mut queue = (*channel).state.lock().unwrap();
                let first = queue.waiting_receivers.is_empty();
                queue.waiting_receivers.push_back(Pending {
                    item: out,
                    ready: ready.clone(),
                    context: first.then(|| cancelled.clone()),
                });
                ready
            });
            cancelled.cancel();
            assert_eq!(__vero_channel_send(channel, &mut 42, true), OK);
            __vero_receiver_close(channel);
            assert_eq!(waits.map(|w| w.wait()), [CANCELLED, OK, CLOSED, CLOSED]);
            assert_eq!(outputs, [0, 42, 0, 0]);
            __vero_sender_close(channel);
            __vero_receiver_drop(channel);
        }
    }

    #[test]
    fn cancellation_and_commit_leave_only_the_winning_effect() {
        unsafe {
            let mut channel = ptr::null_mut();
            assert_eq!(__vero_channel_bounded(1, 1, 1, None, &mut channel), OK);
            let channel_ref = &*channel;
            let mut item = 42_u8;
            let mut out = 0_u8;

            // Cancel the parked receiver, then send before it can remove
            // itself. The stale receiver must not take the newly queued byte.
            let cancelled = CancelContext::new(None, u64::MAX);
            let ready = Wait::new();
            channel_ref
                .state
                .lock()
                .unwrap()
                .waiting_receivers
                .push_back(Pending {
                    item: &mut out,
                    ready: ready.clone(),
                    context: Some(cancelled.clone()),
                });
            cancelled.cancel();
            assert_eq!(__vero_channel_send(channel, &mut item, false), OK);
            assert_eq!(ready.wait(), CANCELLED);
            assert_eq!(out, 0);

            // Non-blocking send reports full without parking.
            let mut extra = 7_u8;
            assert_eq!(__vero_channel_send(channel, &mut extra, true), CANCELLED);

            // Commit a parked sender when recv frees a slot, then cancel
            // before its notification is consumed. The committed byte stays.
            let late = CancelContext::new(None, u64::MAX);
            let ready = Wait::new();
            let notify = ready.clone();
            let cancel =
                register_cancel_waiter(&late, Box::new(move || notify.complete(CANCELLED)));
            item = 99;
            channel_ref
                .state
                .lock()
                .unwrap()
                .waiting_senders
                .push_back(Pending {
                    item: &mut item,
                    ready: ready.clone(),
                    context: Some(late.clone()),
                });
            assert_eq!(__vero_channel_recv(channel, &mut out, false), OK);
            assert_eq!(out, 42);
            late.cancel();
            assert_eq!(ready.wait(), OK);
            unregister_cancel_waiter(cancel);
            assert_eq!(__vero_channel_recv(channel, &mut out, true), OK);
            assert_eq!(out, 99);
            assert_eq!(__vero_channel_recv(channel, &mut out, true), CANCELLED);
            __vero_sender_close(channel);
            assert_eq!(__vero_channel_recv(channel, &mut out, false), CLOSED);
            __vero_receiver_drop(channel);
        }
    }

    #[test]
    fn zero_sized_items_have_aligned_drop_storage_and_individual_ownership() {
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn destroy(ptr: *mut u8) {
            assert!(!ptr.is_null() && ptr.addr().is_multiple_of(64));
            DROPS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe {
            let zst = ptr::without_provenance_mut(64);
            let mut channel = ptr::null_mut();
            assert_eq!(
                __vero_channel_bounded(3, 0, 64, Some(destroy), &mut channel),
                OK
            );
            for _ in 0..3 {
                assert_eq!(__vero_channel_send(channel, zst, false), OK);
            }
            assert_eq!(__vero_channel_recv(channel, zst, false), OK);
            assert_eq!(DROPS.load(Ordering::Relaxed), 0);
            destroy(zst);
            assert_eq!(__vero_channel_send(channel, zst, false), OK); // Wrap the ring.
            __vero_receiver_drop(channel);
            assert_eq!(DROPS.load(Ordering::Relaxed), 4);
            assert_eq!(__vero_channel_send(channel, zst, false), CLOSED);
            destroy(zst); // Still owned by the rejected sender.
            __vero_sender_close(channel);
            assert_eq!(DROPS.load(Ordering::Relaxed), 5);
        }
    }
}
