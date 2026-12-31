//! Hosted stackful scheduler. A worker owns a fiber's machine context until
//! it has switched back to its own stack, including during the park handshake.

#[cfg(test)]
mod refusal;
mod strong;
use strong::Strong;

use super::readiness::Readiness;
use std::alloc::{Layout, alloc, dealloc};
use std::arch::naked_asm;
use std::cell::{Cell, RefCell, UnsafeCell};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::ffi::{c_int, c_void};
use std::mem::MaybeUninit;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak, mpsc};
use std::thread::{self, Thread};
use std::time::Duration;
use vero_hosted::{
    __vero_instant_now_ns as now,
    qualification::{EntryHold, FAIL_AT, HOLD, Release},
};

fn trap(message: &str) -> ! {
    let file = b"<scheduler>";
    unsafe {
        vero_core::__vero_trap(
            message.as_ptr(),
            message.len(),
            file.as_ptr(),
            file.len(),
            0,
            0,
        )
    }
}

// The switch is an ordinary call boundary for volatile registers. Preserve
// the ABI's nonvolatile registers, stack/return address, and FP control.
#[cfg(target_arch = "aarch64")]
#[repr(C)]
struct Registers {
    x19_x30: [usize; 12],
    sp: usize,
    d8_d15: [u64; 8],
    fpcr: u64,
}

#[cfg(target_arch = "aarch64")]
#[unsafe(naked)]
unsafe extern "C" fn switch(_save: *mut Registers, _load: *const Registers) {
    naked_asm!(
        "stp x19, x20, [x0, #0]",
        "stp x21, x22, [x0, #16]",
        "stp x23, x24, [x0, #32]",
        "stp x25, x26, [x0, #48]",
        "stp x27, x28, [x0, #64]",
        "stp x29, x30, [x0, #80]",
        "mov x2, sp",
        "str x2, [x0, #96]",
        "stp d8, d9, [x0, #104]",
        "stp d10, d11, [x0, #120]",
        "stp d12, d13, [x0, #136]",
        "stp d14, d15, [x0, #152]",
        "mrs x2, fpcr",
        "str x2, [x0, #168]",
        "ldp x19, x20, [x1, #0]",
        "ldp x21, x22, [x1, #16]",
        "ldp x23, x24, [x1, #32]",
        "ldp x25, x26, [x1, #48]",
        "ldp x27, x28, [x1, #64]",
        "ldp x29, x30, [x1, #80]",
        "ldr x2, [x1, #96]",
        "mov sp, x2",
        "ldp d8, d9, [x1, #104]",
        "ldp d10, d11, [x1, #120]",
        "ldp d12, d13, [x1, #136]",
        "ldp d14, d15, [x1, #152]",
        "ldr x2, [x1, #168]",
        "msr fpcr, x2",
        "ret",
    )
}

#[cfg(target_arch = "x86_64")]
#[repr(C)]
struct Registers {
    callee_saved: [usize; 6],
    rsp: usize,
    mxcsr: u32,
    x87_cw: u16,
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn switch(_save: *mut Registers, _load: *const Registers) {
    naked_asm!(
        "mov [rdi], rbx",
        "mov [rdi + 8], rbp",
        "mov [rdi + 16], r12",
        "mov [rdi + 24], r13",
        "mov [rdi + 32], r14",
        "mov [rdi + 40], r15",
        "mov [rdi + 48], rsp",
        "stmxcsr [rdi + 56]",
        "fnstcw [rdi + 60]",
        "mov rbx, [rsi]",
        "mov rbp, [rsi + 8]",
        "mov r12, [rsi + 16]",
        "mov r13, [rsi + 24]",
        "mov r14, [rsi + 32]",
        "mov r15, [rsi + 40]",
        "ldmxcsr [rsi + 56]",
        "fldcw [rsi + 60]",
        "mov rsp, [rsi + 48]",
        "ret",
    )
}

impl Registers {
    fn initial(stack: &Stack) -> Self {
        let top = unsafe { stack.base.as_ptr().add(stack.len - stack.page) };
        #[cfg(target_arch = "aarch64")]
        {
            let mut registers = Self {
                x19_x30: [0; 12],
                sp: top.addr(),
                d8_d15: [0; 8],
                fpcr: 0,
            };
            registers.x19_x30[11] = fiber_start as *const () as usize;
            registers
        }
        #[cfg(target_arch = "x86_64")]
        {
            // ret pops the entry address, leaving the usual SysV 8-mod-16 rsp.
            let frame = unsafe { top.cast::<usize>().sub(2) };
            unsafe {
                frame.write(fiber_start as *const () as usize);
                frame.add(1).write(0);
            }
            Self {
                callee_saved: [0; 6],
                rsp: frame.addr(),
                mxcsr: 0x1f80,
                x87_cw: 0x037f,
            }
        }
    }
}

unsafe extern "C" {
    fn getpagesize() -> c_int;
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        off: i64,
    ) -> *mut c_void;
    fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
    fn munmap(addr: *mut c_void, len: usize) -> c_int;
}

struct Stack {
    base: NonNull<u8>,
    len: usize,
    page: usize,
}

// The mapping is exclusively owned by one fiber or by the pool.
unsafe impl Send for Stack {}
unsafe impl Sync for Stack {}

impl Stack {
    fn allocate() -> Option<Self> {
        const MAP_PRIVATE: c_int = 2;
        #[cfg(target_os = "macos")]
        const MAP_ANON: c_int = 0x1000;
        #[cfg(target_os = "linux")]
        const MAP_ANON: c_int = 0x20;
        const PROT_READ_WRITE: c_int = 3;
        static PAGE: OnceLock<usize> = OnceLock::new();
        let page = *PAGE.get_or_init(|| unsafe { getpagesize() as usize });
        let usable = (256 * 1024_usize).next_multiple_of(page);
        let len = usable + 2 * page;
        unsafe {
            let addr = mmap(ptr::null_mut(), len, 0, MAP_PRIVATE | MAP_ANON, -1, 0);
            if addr.addr() == usize::MAX {
                return None;
            }
            let Some(base) = NonNull::new(addr.cast()) else {
                // mmap can technically succeed at address zero, which cannot
                // back a Rust stack pointer. Release the mapping and refuse.
                munmap(addr, len);
                return None;
            };
            let stack = Self { base, len, page };
            (mprotect(
                stack.base.as_ptr().add(page).cast(),
                usable,
                PROT_READ_WRITE,
            ) == 0)
                .then_some(stack)
        }
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        unsafe { munmap(self.base.as_ptr().cast(), self.len) };
    }
}

#[derive(PartialEq, Eq)]
enum RunState {
    Queued,
    Running,
    Notified,
    Parking,
    ParkingNotified,
    Parked,
    Finished,
}

struct FiberState {
    run: RunState,
    worker: usize,
    pins: u32,
}

struct Fiber {
    scheduler: Arc<Scheduler>,
    state: Mutex<FiberState>,
    registers: UnsafeCell<Registers>,
    stack: Option<Stack>,
    job: Cell<Option<Job>>,
    context: Mutex<Option<Arc<CancelContext>>>,
}

// Only the running worker and that fiber may access the registers; queue
// publication transfers this right after the save on the worker stack.
// The producer sets job before publication; only the first dispatch takes it.
unsafe impl Sync for Fiber {}

impl Drop for Fiber {
    fn drop(&mut self) {
        if let Some(stack) = self.stack.take() {
            let mut pool = self.scheduler.stacks.lock().unwrap();
            if pool.len() < 128 && pool.try_reserve(1).is_ok() {
                pool.push(stack);
            }
        }
    }
}

#[derive(Default)]
struct Queues {
    local: Mutex<VecDeque<Strong<Fiber>>>,
    pinned: Mutex<VecDeque<Strong<Fiber>>>,
}

// A claimed sleeper owes the publishing worker one scan of its local queue.
// Encode that source in the same word as the sleep handshake so the claim
// cannot outlive the transition back to running.
const ACTIVE: usize = 0;
const IDLE: usize = 1;
const CLAIMED: usize = 2;

struct Worker {
    queues: Queues,
    wake: AtomicUsize,
    thread: Thread,
}

struct Scheduler {
    workers: Vec<Worker>,
    inject: Mutex<VecDeque<Strong<Fiber>>>,
    stacks: Mutex<Vec<Stack>>,
    next_wake: AtomicUsize,
}

struct WorkerSlot {
    id: usize,
    saved: UnsafeCell<MaybeUninit<Registers>>,
    running: Cell<*const Fiber>,
    budget: Cell<u32>,
}

thread_local! {
    static WORKER: Cell<*const WorkerSlot> = const { Cell::new(ptr::null()) };
    static HOST_CONTEXT: RefCell<Option<Arc<CancelContext>>> = const { RefCell::new(None) };
}

// A suspension may resume on a different OS thread. Do not inline/cache TLS
// addresses across switch(), or hold a reference to a worker slot across it.
#[inline(never)]
fn worker_slot() -> *const WorkerSlot {
    WORKER.with(Cell::get)
}

fn worker_id() -> Option<usize> {
    unsafe { worker_slot().as_ref().map(|slot| slot.id) }
}

pub(super) fn in_fiber() -> bool {
    current_fiber().is_some()
}

fn current_fiber() -> Option<Strong<Fiber>> {
    let fiber = unsafe { worker_slot().as_ref()? }.running.get();
    if fiber.is_null() {
        return None;
    }
    // The worker's dispatch frame holds a strong reference until switch-back.
    Some(unsafe { Strong::retain(fiber) })
}

// Publish only successful starts. Serialize the slow path so competing
// callers cannot start duplicate worker groups or reactor threads.
fn start_once<'a, T, Q>(
    cell: &'a OnceLock<T>,
    lock: &Mutex<Q>,
    start: impl FnOnce() -> Option<T>,
) -> Option<&'a T> {
    if let Some(value) = cell.get() {
        return Some(value);
    }
    let _guard = lock.lock().unwrap();
    if let Some(value) = cell.get() {
        return Some(value);
    }
    let value = start()?;
    Some(cell.get_or_init(|| value))
}

impl Scheduler {
    fn get() -> Option<&'static Arc<Self>> {
        static SCHEDULER: OnceLock<Arc<Scheduler>> = OnceLock::new();
        static START: Mutex<()> = Mutex::new(());
        start_once(&SCHEDULER, &START, Self::start)
    }

    fn start() -> Option<Arc<Self>> {
        let count = std::env::var("VERO_WORKERS")
            .ok()
            .and_then(|value| value.parse().ok())
            .filter(|n| (1..=256).contains(n))
            .unwrap_or_else(|| {
                thread::available_parallelism()
                    .map_or(2, usize::from)
                    .clamp(2, 8)
            });
        let mut workers = Vec::new();
        let mut starters = Vec::new();
        for id in 0..count {
            let (send, recv) = mpsc::channel::<Arc<Self>>();
            let worker = thread::Builder::new()
                .name(format!("vero-worker-{id}"))
                .spawn(move || {
                    if let Ok(scheduler) = recv.recv() {
                        scheduler.run(id);
                    }
                });
            let Ok(worker) = worker else { break };
            workers.push(Worker {
                queues: Queues::default(),
                wake: AtomicUsize::new(ACTIVE),
                thread: worker.thread().clone(),
            });
            starters.push(send);
        }
        if workers.is_empty() {
            return None;
        }
        let scheduler = Arc::new(Self {
            workers,
            inject: Mutex::default(),
            stacks: Mutex::default(),
            next_wake: AtomicUsize::new(0),
        });
        for starter in starters {
            starter.send(scheduler.clone()).ok().unwrap();
        }
        Some(scheduler)
    }

    fn take_stack(&self) -> Option<Stack> {
        let cached = self.stacks.lock().unwrap().pop();
        cached.or_else(Stack::allocate)
    }

    fn enqueue(&self, fiber: Strong<Fiber>, pin: Option<usize>) {
        if let Some(id) = pin {
            let worker = &self.workers[id];
            worker.queues.pinned.lock().unwrap().push_back(fiber);
            worker.thread.unpark();
            return;
        }
        let mut queue = self.ready_queue().lock().unwrap();
        queue.push_back(fiber);
        let single = queue.len() == 1;
        drop(queue);
        if single && let Some(id) = worker_id() {
            self.wake_thief(id);
        } else {
            self.wake_worker();
        }
    }

    fn ready_queue(&self) -> &Mutex<VecDeque<Strong<Fiber>>> {
        match worker_id() {
            Some(id) => &self.workers[id].queues.local,
            None => &self.inject,
        }
    }

    // A lone local resumption often runs here before a thief can wake (e.g.
    // channel ping-pong). Reuse an outstanding wake for this queue, but never
    // assume this worker will yield: it may block immediately after sending.
    fn wake_thief(&self, id: usize) {
        let claim = CLAIMED + id;
        for offset in 1..self.workers.len() {
            let worker = &self.workers[(id + offset) % self.workers.len()];
            match worker
                .wake
                .compare_exchange(IDLE, claim, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    worker.thread.unpark();
                    return;
                }
                Err(source) if source == claim => return,
                _ => {}
            }
        }
    }

    fn wake_worker(&self) {
        let first = self.next_wake.fetch_add(1, Ordering::Relaxed);
        for offset in 0..self.workers.len() {
            let worker = &self.workers[first.wrapping_add(offset) % self.workers.len()];
            if worker
                .wake
                .compare_exchange(IDLE, ACTIVE, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                worker.thread.unpark();
                break;
            }
        }
    }

    fn next(&self, id: usize, tick: usize) -> Option<Strong<Fiber>> {
        let here = &self.workers[id].queues;
        // Periodically service FIFO queues before depth-first local work.
        if tick % 32 == 0 {
            if let Some(task) = self.inject.lock().unwrap().pop_front() {
                return Some(task);
            }
        }
        // A steady stream of local wakeups can otherwise starve older tasks
        // forever on one worker. Use a different tick from injection fairness.
        if tick % 32 == 16 {
            if let Some(task) = here.local.lock().unwrap().pop_front() {
                return Some(task);
            }
        }
        if let Some(task) = here.pinned.lock().unwrap().pop_front() {
            return Some(task);
        }
        if let Some(task) = here.local.lock().unwrap().pop_back() {
            return Some(task);
        }
        if let Some(task) = self.inject.lock().unwrap().pop_front() {
            return Some(task);
        }
        for offset in 1..self.workers.len() {
            let other = (id + offset) % self.workers.len();
            if let Some(task) = self.workers[other].queues.local.lock().unwrap().pop_front() {
                return Some(task);
            }
        }
        None
    }

    fn run(&self, id: usize) -> ! {
        let slot = WorkerSlot {
            id,
            saved: UnsafeCell::new(MaybeUninit::uninit()),
            running: Cell::new(ptr::null()),
            budget: Cell::new(0),
        };
        WORKER.with(|tls| tls.set(&slot));
        let worker = &self.workers[id];
        let mut tick = 0_usize;
        loop {
            let fiber = self.next(id, tick).or_else(|| {
                // Advertise idle before the second scan; a publication either
                // precedes that scan or leaves an OS unpark token for us.
                worker.wake.store(IDLE, Ordering::Release);
                let found = self.next(id, tick);
                if found.is_none() {
                    thread::park();
                }
                // Retire the claim *before* checking the source: a later
                // publication must arrange its own wake. If the second scan
                // already found work, pass any remaining work to another thief.
                let source = worker.wake.swap(ACTIVE, Ordering::AcqRel);
                if source >= CLAIMED {
                    let queue = &self.workers[source - CLAIMED].queues.local;
                    if found.is_none() {
                        return queue.lock().unwrap().pop_front();
                    }
                    if !queue.lock().unwrap().is_empty() {
                        self.wake_worker();
                    }
                }
                found
            });
            let Some(fiber) = fiber else {
                continue;
            };
            tick = tick.wrapping_add(1);
            {
                let mut state = fiber.state.lock().unwrap();
                assert!(state.run == RunState::Queued && (state.pins == 0 || state.worker == id));
                state.worker = id;
                state.run = RunState::Running;
            }
            slot.budget.set(32);
            slot.running.set(fiber.as_ptr());
            unsafe { switch(slot.saved.get().cast(), fiber.registers.get()) };
            slot.running.set(ptr::null());
            let mut state = fiber.state.lock().unwrap();
            match state.run {
                RunState::Parking => state.run = RunState::Parked,
                RunState::ParkingNotified => {
                    state.run = RunState::Queued;
                    let pin = (state.pins != 0).then_some(state.worker);
                    drop(state);
                    self.enqueue(fiber, pin);
                }
                RunState::Finished => {}
                _ => trap("invalid switch-back"),
            }
        }
    }
}

extern "C" fn fiber_start() -> ! {
    let fiber = current_fiber().unwrap();
    let job = fiber.job.take().unwrap();
    if let Some(hold) = job.hold {
        hold.wait(&job.scope.context);
    }
    run_task(job.scope, job.task, job.env, job.entry, job.env_drop);
    replace_context(None);
    fiber.state.lock().unwrap().run = RunState::Finished;
    let registers = fiber.registers.get();
    drop(fiber); // This stack will never resume; release its reference.
    unsafe { switch(registers, (*worker_slot()).saved.get().cast()) };
    trap("resumed a finished fiber")
}

/// Charge a potentially parking operation before it takes any runtime lock
/// or publishes a waiter. Share the budget across nested calls; only an
/// actual trip through the scheduler earns another turn.
pub fn cooperate() {
    let Some(slot) = (unsafe { worker_slot().as_ref() }) else {
        return;
    };
    let left = slot.budget.get();
    if left > 1 {
        slot.budget.set(left - 1);
        return;
    }
    let Some(fiber) = current_fiber() else { return };
    {
        let mut state = fiber.state.lock().unwrap();
        // No outstanding waiter here. A late notification from a previous
        // wait is harmless. Publish the fiber only *after* saving its stack,
        // using the same affinity-aware path as a wake racing with a park.
        assert!(matches!(state.run, RunState::Running | RunState::Notified));
        state.run = RunState::ParkingNotified;
    }
    unsafe { switch(fiber.registers.get(), slot.saved.get().cast()) };
}

#[unsafe(no_mangle)]
extern "C" fn __vero_checkpoint() -> bool {
    cooperate();
    current_cancel_context().is_none_or(|ctx| !ctx.is_cancelled())
}

/// Park after publishing a waiter. Wakes may be early or spurious; callers
/// must recheck their predicate and not hold native locks across this call.
pub(super) fn park_current() {
    let fiber = current_fiber().expect("park_current requires a fiber");
    {
        let mut state = fiber.state.lock().unwrap();
        match state.run {
            RunState::Notified => {
                state.run = RunState::Running;
                return;
            }
            RunState::Running => state.run = RunState::Parking,
            _ => trap("invalid park"),
        }
    }
    unsafe { switch(fiber.registers.get(), (*worker_slot()).saved.get().cast()) };
}

fn unpark_fiber(fiber: &Strong<Fiber>) {
    let mut state = fiber.state.lock().unwrap();
    match state.run {
        RunState::Running => state.run = RunState::Notified,
        RunState::Parking => state.run = RunState::ParkingNotified,
        RunState::Parked => {
            state.run = RunState::Queued;
            let pin = (state.pins != 0).then_some(state.worker);
            drop(state);
            fiber.scheduler.enqueue(fiber.clone(), pin);
        }
        _ => {}
    }
}

pub(super) fn pin_current() {
    if let Some(fiber) = current_fiber() {
        let mut state = fiber.state.lock().unwrap();
        state.pins = state.pins.checked_add(1).expect("fiber pin overflow");
    }
}

pub(super) fn unpin_current() {
    if let Some(fiber) = current_fiber() {
        let mut state = fiber.state.lock().unwrap();
        state.pins = state.pins.checked_sub(1).expect("unbalanced fiber unpin");
    }
}

#[unsafe(no_mangle)]
extern "C" fn __vero_sched_pin() {
    pin_current();
}
#[unsafe(no_mangle)]
extern "C" fn __vero_sched_unpin() {
    unpin_current();
}
#[unsafe(no_mangle)]
extern "C" fn __vero_sched_worker_id() -> usize {
    worker_id().unwrap_or(usize::MAX)
}

// One-shot predicate plus wakeup, usable by both a fiber and an external
// caller. A wake before the waiter is installed just leaves the value ready.
pub(super) struct Wait<T> {
    state: Mutex<(Option<T>, Option<Strong<Fiber>>)>,
    host: Condvar,
}

impl<T: Copy> Wait<T> {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((None, None)),
            host: Condvar::new(),
        })
    }

    pub(super) fn complete(&self, value: T) {
        let mut state = self.state.lock().unwrap();
        if state.0.is_none() {
            state.0 = Some(value);
            if let Some(fiber) = state.1.take() {
                unpark_fiber(&fiber);
            } else {
                self.host.notify_one();
            }
        }
    }

    pub(super) fn wait(&self) -> T {
        let mut state = self.state.lock().unwrap();
        if let Some(fiber) = current_fiber() {
            while state.0.is_none() {
                state.1 = Some(fiber.clone());
                drop(state);
                park_current();
                state = self.state.lock().unwrap();
            }
        } else {
            state = self.host.wait_while(state, |s| s.0.is_none()).unwrap();
        }
        state.0.unwrap()
    }
}

// Each cancellation family has one linearization lock. Cancellation marks
// the whole subtree before dispatching notifications outside that lock.
type Notify = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct CancelNode {
    children: HashSet<u64>,
    cancelled: bool,
    waiters: HashMap<u64, Notify>,
}

#[derive(Default)]
struct CancelTree {
    next: u64,
    nodes: HashMap<u64, CancelNode>,
}

pub(super) struct CancelContext {
    tree: Arc<Mutex<CancelTree>>,
    id: u64,
    parent: Option<Arc<CancelContext>>,
    deadline: u64,
    timer: OnceLock<Timer>,
}

impl CancelContext {
    pub(super) fn new(parent: Option<Arc<Self>>, deadline: u64) -> Arc<Self> {
        let tree = parent
            .as_ref()
            .map_or_else(Arc::default, |p| p.tree.clone());
        let inherited = parent.as_ref().map_or(u64::MAX, |p| p.deadline);
        let deadline = deadline.min(inherited);
        let id = {
            let mut tree = tree.lock().unwrap();
            let id = tree.next;
            tree.next += 1;
            let cancelled = parent.as_ref().is_some_and(|p| {
                let parent = tree.nodes.get_mut(&p.id).unwrap();
                parent.children.insert(id);
                parent.cancelled
            });
            tree.nodes.insert(
                id,
                CancelNode {
                    cancelled,
                    ..Default::default()
                },
            );
            id
        };
        let scope = Arc::new(Self {
            tree,
            id,
            parent,
            deadline,
            timer: OnceLock::new(),
        });
        scope.refresh_deadline();
        if deadline < inherited && !scope.is_cancelled() {
            let weak = Arc::downgrade(&scope);
            scope
                .timer
                .set(Reactor::schedule(
                    deadline,
                    Box::new(move || {
                        if let Some(scope) = weak.upgrade() {
                            scope.cancel();
                        }
                    }),
                ))
                .ok()
                .unwrap();
        }
        scope
    }

    fn expired(&self) -> bool {
        self.deadline != u64::MAX && now() >= self.deadline
    }

    fn refresh_deadline(&self) {
        if self.expired() {
            let mut owner = self;
            while let Some(parent) = owner
                .parent
                .as_deref()
                .filter(|p| p.deadline == self.deadline)
            {
                owner = parent;
            }
            owner.cancel();
        }
    }

    pub(super) fn is_cancelled(&self) -> bool {
        self.refresh_deadline();
        self.tree.lock().unwrap().nodes[&self.id].cancelled
    }

    /// Arbitrate completion of a registered wait against cancellation. The
    /// action must not park or reenter cancellation while holding this lock.
    pub(super) fn complete_if_active(&self, action: impl FnOnce()) -> bool {
        let tree = self.tree.lock().unwrap();
        if tree.nodes[&self.id].cancelled {
            return false;
        }
        // Take the deadline reading at the arbitration point even if the
        // timer's notification has not run yet.
        if self.expired() {
            drop(tree);
            self.refresh_deadline();
            return false;
        }
        action();
        true
    }

    pub(super) fn cancel(&self) {
        let mut tree = self.tree.lock().unwrap();
        if tree.nodes[&self.id].cancelled {
            return;
        }
        let mut stack = vec![self.id];
        let mut waiters = Vec::new();
        while let Some(id) = stack.pop() {
            let node = tree.nodes.get_mut(&id).unwrap();
            if !node.cancelled {
                node.cancelled = true;
                stack.extend(node.children.iter().copied());
                waiters.extend(node.waiters.drain().map(|(_, callback)| callback));
            }
        }
        drop(tree);
        for notify in waiters {
            notify();
        }
    }
}

impl Drop for CancelContext {
    fn drop(&mut self) {
        let mut tree = self.tree.lock().unwrap();
        if let Some(parent) = &self.parent {
            tree.nodes
                .get_mut(&parent.id)
                .unwrap()
                .children
                .remove(&self.id);
        }
        let node = tree.nodes.remove(&self.id).unwrap();
        drop(tree);
        // Also drop any callback captures outside the tree lock.
        drop(node);
    }
}

pub(super) struct CancelWaiter {
    context: Arc<CancelContext>,
    id: u64,
}

impl Drop for CancelWaiter {
    fn drop(&mut self) {
        let notify = self
            .context
            .tree
            .lock()
            .unwrap()
            .nodes
            .get_mut(&self.context.id)
            .unwrap()
            .waiters
            .remove(&self.id);
        drop(notify);
    }
}

pub(super) fn current_cancel_context() -> Option<Arc<CancelContext>> {
    if let Some(fiber) = current_fiber() {
        fiber.context.lock().unwrap().clone()
    } else {
        HOST_CONTEXT.with(|context| context.borrow().clone())
    }
}

fn replace_context(next: Option<Arc<CancelContext>>) -> Option<Arc<CancelContext>> {
    if let Some(fiber) = current_fiber() {
        std::mem::replace(&mut *fiber.context.lock().unwrap(), next)
    } else {
        HOST_CONTEXT.with(|context| context.replace(next))
    }
}

/// The notification may run synchronously during registration, or race with
/// unregistration once cancellation has claimed it. It must not block or
/// retain any borrowed pointer to a waiter that might already have returned.
pub(super) fn register_cancel_waiter(
    context: &Arc<CancelContext>,
    notify: Notify,
) -> Option<CancelWaiter> {
    context.refresh_deadline();
    let mut tree = context.tree.lock().unwrap();
    if tree.nodes[&context.id].cancelled {
        drop(tree);
        notify();
        return None;
    }
    let id = tree.next;
    tree.next += 1;
    tree.nodes
        .get_mut(&context.id)
        .unwrap()
        .waiters
        .insert(id, notify);
    Some(CancelWaiter {
        context: context.clone(),
        id,
    })
}

pub(super) fn unregister_cancel_waiter(waiter: Option<CancelWaiter>) {
    drop(waiter);
}

#[derive(Default)]
struct TimerQueue {
    next: u64,
    heap: BinaryHeap<Reverse<(u64, u64)>>,
    callbacks: HashMap<u64, Notify>,
}

struct Reactor {
    queue: Mutex<TimerQueue>,
    changed: Condvar,
    readiness: OnceLock<Readiness>,
}

struct Timer {
    reactor: &'static Reactor,
    id: u64,
}

impl Drop for Timer {
    fn drop(&mut self) {
        let mut queue = self.reactor.queue.lock().unwrap();
        let callback = queue.callbacks.remove(&self.id);
        // Cancelled timers are tombstones, but far-future tombstones cannot
        // accumulate in proportion to all timers ever scheduled.
        if queue.heap.len() > queue.callbacks.len().saturating_mul(2) + 64 {
            let TimerQueue {
                heap, callbacks, ..
            } = &mut *queue;
            heap.retain(|Reverse((_, id))| callbacks.contains_key(id));
        }
        drop(queue);
        drop(callback);
    }
}

impl Reactor {
    fn get() -> Option<&'static Self> {
        static REACTOR: OnceLock<Reactor> = OnceLock::new();
        static START: Mutex<()> = Mutex::new(());
        static THREAD: OnceLock<()> = OnceLock::new();
        let reactor = REACTOR.get_or_init(|| Self {
            queue: Mutex::default(),
            changed: Condvar::new(),
            readiness: OnceLock::new(),
        });
        start_once(&THREAD, &START, || {
            thread::Builder::new()
                .name("vero-reactor".into())
                .spawn(move || reactor.run())
                .ok()?;
            Some(())
        })?;
        Some(reactor)
    }

    fn poller(&self, create: impl FnOnce() -> std::io::Result<Readiness>) -> Option<&Readiness> {
        // Switch the timer thread from its condvar to kernel polling under
        // the same lock as the wait decision. A failed open leaves it usable.
        start_once(&self.readiness, &self.queue, || {
            let ready = create().ok()?;
            self.changed.notify_one();
            Some(ready)
        })
    }

    fn schedule(deadline: u64, notify: Notify) -> Timer {
        // Deadline registration has no refusal channel; silently missing a
        // deadline would violate the cancellation contract.
        let reactor = Self::get().unwrap_or_else(|| trap("cannot start hosted reactor"));
        let mut queue = reactor.queue.lock().unwrap();
        let id = queue.next;
        queue.next += 1;
        let first = queue.heap.peek().is_none_or(|entry| deadline < (entry.0).0);
        queue.callbacks.insert(id, notify);
        queue.heap.push(Reverse((deadline, id)));
        if first {
            if let Some(readiness) = reactor.readiness.get() {
                readiness
                    .signal()
                    .unwrap_or_else(|_| trap("cannot signal hosted reactor"));
            } else {
                reactor.changed.notify_one();
            }
        }
        Timer { reactor, id }
    }

    fn run(&self) -> ! {
        loop {
            let mut queue = self.queue.lock().unwrap();
            let mut delay = None;
            while let Some(&Reverse((deadline, id))) = queue.heap.peek() {
                if !queue.callbacks.contains_key(&id) {
                    queue.heap.pop();
                    continue;
                }
                let left = deadline.saturating_sub(now());
                if left != 0 {
                    // Keep extremely long user durations within OS timeout limits.
                    delay = Some(Duration::from_nanos(left).min(Duration::from_secs(86_400)));
                    break;
                }
                queue.heap.pop();
                let callback = queue.callbacks.remove(&id).unwrap();
                drop(queue);
                callback();
                queue = self.queue.lock().unwrap();
            }
            if let Some(readiness) = self.readiness.get() {
                drop(queue);
                if let Err(err) = readiness.dispatch(delay)
                    && err.kind() != std::io::ErrorKind::Interrupted
                {
                    readiness.fail_pending();
                    // Avoid a tight loop on persistent kernel resource errors.
                    thread::sleep(Duration::from_millis(1));
                }
                continue;
            }
            if let Some(delay) = delay {
                drop(self.changed.wait_timeout(queue, delay).unwrap());
            } else {
                drop(self.changed.wait(queue).unwrap());
            }
        }
    }
}

pub(super) fn fd_reactor() -> Option<&'static Readiness> {
    Reactor::get()?.poller(Readiness::new)
}

pub(super) fn sleep_until(deadline: u64) -> bool {
    cooperate();
    let context = current_cancel_context();
    let left = if let Some(ctx) = &context {
        ctx.refresh_deadline();
        let tree = ctx.tree.lock().unwrap();
        let clock = now();
        if tree.nodes[&ctx.id].cancelled || (ctx.deadline != u64::MAX && clock >= ctx.deadline) {
            return false;
        }
        deadline.saturating_sub(clock)
    } else {
        deadline.saturating_sub(now())
    };
    if left == 0 {
        return true;
    }
    if context.is_none() && current_fiber().is_none() {
        thread::sleep(Duration::from_nanos(left));
        return true;
    }
    let wait = Wait::new();
    let cancel = context.as_ref().and_then(|ctx| {
        let wait = wait.clone();
        register_cancel_waiter(ctx, Box::new(move || wait.complete(false)))
    });
    let timer = {
        let wait = wait.clone();
        let context = context.clone();
        Reactor::schedule(
            deadline,
            Box::new(move || {
                if let Some(ctx) = context {
                    ctx.refresh_deadline();
                    // Commit timer success before releasing the same lock
                    // that commits cancellation of this context.
                    let tree = ctx.tree.lock().unwrap();
                    wait.complete(!tree.nodes[&ctx.id].cancelled && !ctx.expired());
                } else {
                    wait.complete(true);
                }
            }),
        )
    };
    let result = wait.wait();
    drop(timer);
    unregister_cancel_waiter(cancel);
    result
}

// All current native Vero layouts have alignment <= 8. The size-only ABI
// reserves 16-byte alignment for both payloads, including zero-sized ones.
struct Buffer {
    data: NonNull<MaybeUninit<u8>>,
    size: usize,
}

// Ownership and access to initialized bytes follow the task protocol, not
// the Arc's reference count. A published result has a single consumer.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

impl Buffer {
    const ALIGN: usize = 16;

    fn new(size: usize) -> Option<Self> {
        let layout = Layout::from_size_align(size, Self::ALIGN).ok()?;
        let data = if size == 0 {
            NonNull::new(ptr::without_provenance_mut(Self::ALIGN)).unwrap()
        } else {
            NonNull::new(unsafe { alloc(layout).cast() })?
        };
        Some(Self { data, size })
    }

    fn ptr(&self) -> *mut u8 {
        self.data.as_ptr().cast()
    }

    unsafe fn copy_from(&self, source: *const u8) {
        if self.size != 0 {
            // Untyped move: preserves padding/uninitialized variant bytes
            // without reading them as byte values. The caller transfers only
            // the payload's initialized fields and must not drop them again.
            unsafe { ptr::copy_nonoverlapping(source.cast(), self.data.as_ptr(), self.size) };
        }
    }

    unsafe fn move_to(&self, dest: *mut u8) {
        if self.size != 0 {
            unsafe { ptr::copy_nonoverlapping(self.data.as_ptr(), dest.cast(), self.size) };
        }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        if self.size != 0 {
            let layout = Layout::from_size_align(self.size, Self::ALIGN).unwrap();
            unsafe { dealloc(self.ptr(), layout) };
        }
    }
}

type Entry = unsafe extern "C" fn(*mut u8, *mut u8);
type DropPayload = unsafe extern "C" fn(*mut u8);

struct Task {
    scope: Weak<Scope>,
    result: Buffer,
    result_drop: Option<DropPayload>,
}

enum ResultState {
    Running(Option<Arc<Wait<()>>>),
    // A producer of a nontrivial result stays pinned until join/abandon.
    // true transfers ownership to join; false runs Drop on the producer.
    Ready(Arc<Wait<bool>>),
    // Drain claimed the payload. Retain the handle allocation: another
    // abandoned payload may itself own this handle and drop it.
    Abandoning,
    Done,
}

struct Record {
    _task: Strong<Task>, // keeps the ABI's affine borrowed handle alive
    result: ResultState,
}

#[derive(Default)]
struct ScopeState {
    closed: bool,
    active: usize,
    ready: usize,
    handles: HashMap<usize, Record>,
    drain: Option<Arc<Wait<()>>>,
    draining: bool,
    held_entry: Option<Arc<Wait<Release>>>,
}

impl ScopeState {
    fn notify_drain(&mut self) {
        if self.active == self.ready {
            if let Some(drain) = self.drain.take() {
                drain.complete(());
            }
        }
    }
}

struct Scope {
    context: Arc<CancelContext>,
    state: Mutex<ScopeState>,
}

struct ScopeFrame {
    explicit_cancel: AtomicBool,
    scope: Arc<Scope>,
    previous: Option<Arc<CancelContext>>,
}

struct CleanupFrame {
    previous: Option<Arc<CancelContext>>,
}

#[unsafe(no_mangle)]
extern "C" fn __vero_scope_enter(deadline: u64) -> *mut ScopeFrame {
    let _ = vero_hosted::SLEEP.set(sleep_until);
    let _ = vero_hosted::BLOCKING.set(crate::blocking::run_on_pool);
    let context = CancelContext::new(current_cancel_context(), deadline);
    let previous = replace_context(Some(context.clone()));
    Box::into_raw(Box::new(ScopeFrame {
        explicit_cancel: AtomicBool::new(false),
        scope: Arc::new(Scope {
            context,
            state: Mutex::default(),
        }),
        previous,
    }))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_scope_drain(frame: *mut ScopeFrame) {
    cooperate();
    // Keep the registrar pointer valid until the last descendant is done.
    let scope = unsafe { &*frame }.scope.clone();
    loop {
        let mut state = scope.state.lock().unwrap();
        if state.active == 0 {
            state.closed = true;
            // Trivial unobserved results have no user Drop to run.
            state.handles.clear();
            break;
        }
        if state.active == state.ready {
            // Only result producers are left. No running task can still
            // consume these handles; abandon them, but wait for their Drop
            // callbacks before closing the registrar.
            for record in state.handles.values_mut() {
                if matches!(record.result, ResultState::Ready(_)) {
                    let old = std::mem::replace(&mut record.result, ResultState::Abandoning);
                    let ResultState::Ready(disposition) = old else {
                        unreachable!()
                    };
                    disposition.complete(false);
                }
            }
            state.ready = 0;
        }
        let wait = Wait::new();
        state.drain = Some(wait.clone());
        state.draining = true;
        let held = state.held_entry.take();
        drop(state);
        if let Some(gate) = held {
            gate.complete(Release::Drain);
        }
        wait.wait();
    }
    let ScopeFrame { previous, .. } = *unsafe { Box::from_raw(frame) };
    replace_context(previous);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_scope_cancel(frame: *const ScopeFrame) {
    unsafe { &*frame }.scope.context.cancel();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_scope_request_cancel(frame: *const ScopeFrame) {
    unsafe {
        (*frame).explicit_cancel.store(true, Ordering::Release);
        __vero_scope_cancel(frame);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_scope_requested_cancel(frame: *const ScopeFrame) -> bool {
    unsafe { (*frame).explicit_cancel.load(Ordering::Acquire) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_scope_is_cancelled(frame: *const ScopeFrame) -> bool {
    unsafe { &*frame }.scope.context.is_cancelled()
}

#[unsafe(no_mangle)]
extern "C" fn __vero_cleanup_enter(deadline: u64) -> *mut CleanupFrame {
    let _ = vero_hosted::SLEEP.set(sleep_until);
    let _ = vero_hosted::BLOCKING.set(crate::blocking::run_on_pool);
    let previous = replace_context(Some(CancelContext::new(None, deadline)));
    Box::into_raw(Box::new(CleanupFrame { previous }))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_cleanup_exit(frame: *mut CleanupFrame) {
    let CleanupFrame { previous } = *unsafe { Box::from_raw(frame) };
    replace_context(previous);
}

struct Job {
    scope: Arc<Scope>,
    task: Strong<Task>,
    env: Buffer,
    entry: Option<Entry>,
    env_drop: Option<DropPayload>,
    hold: Option<HeldEntry>,
}

struct HeldEntry {
    hook: &'static EntryHold,
    admission: u64,
    gate: Arc<Wait<Release>>,
    draining: bool,
}

fn select_entry(hook: &'static EntryHold, state: &mut ScopeState) -> Option<HeldEntry> {
    let admission = hook.admissions.fetch_add(1, Ordering::Relaxed) + 1;
    if admission != hook.at {
        return None;
    }
    let gate = Wait::new();
    let draining = state.draining;
    if matches!(hook.release, Release::Drain) && !draining {
        state.held_entry = Some(gate.clone());
    }
    Some(HeldEntry {
        hook,
        admission,
        gate,
        draining,
    })
}

impl HeldEntry {
    fn wait(self, context: &Arc<CancelContext>) {
        let Self {
            hook,
            admission,
            gate,
            draining,
        } = self;
        use std::io::Write;
        // Registration observes cancellation even if it preceded dispatch.
        let cancel = match hook.release {
            Release::Cancel => {
                let wake = gate.clone();
                register_cancel_waiter(context, Box::new(move || wake.complete(Release::Cancel)))
            }
            Release::Drain => {
                if draining {
                    gate.complete(Release::Drain);
                }
                None
            }
        };
        let mode = match gate.wait() {
            Release::Cancel => "cancel",
            Release::Drain => "drain",
        };
        unregister_cancel_waiter(cancel);
        let hits = hook.hits.fetch_add(1, Ordering::Relaxed) + 1;
        let line = format!("admission={admission} mode={mode} hits={hits}\n");
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&hook.receipt)
            .and_then(|mut file| file.write_all(line.as_bytes()))
            .expect("write entry hold receipt");
    }
}

fn injected_refusal() -> bool {
    static ATTEMPTS: AtomicU64 = AtomicU64::new(0);
    let at = FAIL_AT.load(Ordering::Relaxed);
    at != 0 && ATTEMPTS.fetch_add(1, Ordering::Relaxed) == at - 1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_scope_spawn(
    frame: *const ScopeFrame,
    source: *const u8,
    env_size: usize,
    env_drop: Option<DropPayload>,
    entry: Option<Entry>,
    result_size: usize,
    result_drop: Option<DropPayload>,
) -> *const Task {
    let scope = &unsafe { &*frame }.scope;
    if injected_refusal() || scope.context.is_cancelled() {
        return ptr::null();
    }
    let Some(scheduler) = Scheduler::get() else {
        return ptr::null();
    };
    let (Some(env), Some(result), Some(stack)) = (
        Buffer::new(env_size),
        Buffer::new(result_size),
        scheduler.take_stack(),
    ) else {
        return ptr::null();
    };
    let Some(task) = Strong::new(Task {
        scope: Arc::downgrade(scope),
        result,
        result_drop,
    }) else {
        return ptr::null();
    };
    let handle = task.as_ptr();
    let Some(fiber) = Strong::new(Fiber {
        scheduler: scheduler.clone(),
        state: Mutex::new(FiberState {
            run: RunState::Queued,
            worker: 0,
            pins: 0,
        }),
        registers: UnsafeCell::new(Registers::initial(&stack)),
        stack: Some(stack),
        job: Cell::new(None),
        context: Mutex::new(Some(scope.context.clone())),
    }) else {
        return ptr::null();
    };
    let mut state = scope.state.lock().unwrap();
    if state.closed || state.handles.try_reserve(1).is_err() {
        return ptr::null();
    }
    let tree = scope.context.tree.lock().unwrap();
    if tree.nodes[&scope.context.id].cancelled {
        return ptr::null();
    }
    // Reserve the last slot under the queue lock: another producer must
    // not consume it between admission and publication. Consumers release
    // this lock before inspecting a fiber or touching its scope.
    let mut queue = scheduler.ready_queue().lock().unwrap();
    if queue.try_reserve(1).is_err() {
        return ptr::null();
    }
    // Time spent waiting for the queue counts against the deadline even
    // if the reactor has not dispatched the timer yet.
    if scope.context.expired() {
        drop(queue);
        drop(tree);
        drop(state);
        scope.context.refresh_deadline();
        return ptr::null();
    }
    let hold = HOLD.get().and_then(|hook| select_entry(hook, &mut state));
    state.active += 1;
    state.handles.insert(
        handle.addr(),
        Record {
            _task: task.clone(),
            result: ResultState::Running(None),
        },
    );
    drop(tree);
    drop(state);
    // From this point admission cannot fail. Only now transfer the payload.
    unsafe { env.copy_from(source) };
    fiber.job.set(Some(Job {
        scope: scope.clone(),
        task,
        env,
        entry,
        env_drop,
        hold,
    }));
    queue.push_back(fiber);
    drop(queue);
    scheduler.wake_worker();
    handle
}

fn run_task(
    scope: Arc<Scope>,
    task: Strong<Task>,
    env: Buffer,
    entry: Option<Entry>,
    env_drop: Option<DropPayload>,
) {
    if let Some(entry) = entry {
        unsafe { entry(env.ptr(), task.result.ptr()) };
    } else if task.result.size != 0 {
        // A null entry is a no-op; it cannot leave a nonempty result uninitialized.
        trap("missing entry for a nonempty task result");
    }
    if let Some(env_drop) = env_drop {
        unsafe { env_drop(env.ptr()) };
    }
    drop(env);
    let id = task.as_ptr().addr();
    if let Some(result_drop) = task.result_drop {
        pin_current();
        let disposition = {
            let mut state = scope.state.lock().unwrap();
            if let Some(record) = state.handles.get_mut(&id) {
                let disposition = Wait::new();
                let before =
                    std::mem::replace(&mut record.result, ResultState::Ready(disposition.clone()));
                let ResultState::Running(join) = before else {
                    unreachable!()
                };
                if let Some(join) = join {
                    join.complete(());
                }
                state.ready += 1;
                state.notify_drain();
                Some(disposition)
            } else {
                None
            }
        };
        if !disposition.is_some_and(|wait| wait.wait()) {
            unsafe { result_drop(task.result.ptr()) };
        }
        unpin_current();
    }
    let mut state = scope.state.lock().unwrap();
    if let Some(record) = state.handles.get_mut(&id) {
        let before = std::mem::replace(&mut record.result, ResultState::Done);
        match before {
            ResultState::Running(Some(join)) => join.complete(()),
            ResultState::Running(None) | ResultState::Abandoning => {}
            _ => unreachable!(),
        }
    }
    state.active -= 1;
    state.notify_drain();
}

// Handle pointers are valid until consumed or until their registrar drains.
unsafe fn task_ref(task: *const Task) -> Strong<Task> {
    unsafe { Strong::retain(task) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_task_join(task: *const Task, result: *mut u8) {
    cooperate();
    let id = task.addr();
    let task = unsafe { task_ref(task) };
    let scope = task.scope.upgrade().unwrap();
    let mut state = scope.state.lock().unwrap();
    if let ResultState::Running(waiter) = &mut state.handles.get_mut(&id).unwrap().result {
        let wait = Wait::new();
        assert!(waiter.replace(wait.clone()).is_none());
        drop(state);
        wait.wait();
        state = scope.state.lock().unwrap();
    }
    let record = state.handles.remove(&id).unwrap();
    unsafe { task.result.move_to(result) };
    match record.result {
        ResultState::Ready(disposition) => {
            state.ready -= 1;
            disposition.complete(true);
        }
        ResultState::Done => {}
        ResultState::Running(_) | ResultState::Abandoning => unreachable!(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_task_drop(task: *const Task) {
    if task.is_null() {
        return;
    }
    let id = task.addr();
    let task = unsafe { task_ref(task) };
    let scope = task.scope.upgrade().unwrap();
    let mut state = scope.state.lock().unwrap();
    let record = state.handles.remove(&id).unwrap();
    if let ResultState::Ready(disposition) = record.result {
        state.ready -= 1;
        disposition.complete(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn spawn<E>(
        scope: *const ScopeFrame,
        env: &E,
        env_drop: Option<DropPayload>,
        entry: Entry,
        result_size: usize,
        result_drop: Option<DropPayload>,
    ) -> *const Task {
        let task = unsafe {
            __vero_scope_spawn(
                scope,
                ptr::from_ref(env).cast(),
                size_of::<E>(),
                env_drop,
                Some(entry),
                result_size,
                result_drop,
            )
        };
        assert!(!task.is_null());
        task
    }

    #[test]
    fn descendants_park_join_and_keep_pins() {
        unsafe extern "C" fn leaf(env: *mut u8, result: *mut u8) {
            let n = unsafe { env.cast::<usize>().read() };
            assert!(sleep_until(now() + 100_000));
            unsafe { result.cast::<usize>().write(n + 1) };
        }

        unsafe extern "C" fn parent(env: *mut u8, result: *mut u8) {
            let scope = unsafe { env.cast::<*const ScopeFrame>().read() };
            pin_current();
            let worker = __vero_sched_worker_id();
            assert_ne!(worker, usize::MAX);
            // Exercise both a fiber drain and join to the same registrar
            // while the host is already draining it.
            let inner = __vero_scope_enter(u64::MAX);
            let inner_task =
                unsafe { spawn(inner, &42_usize, None, leaf, size_of::<usize>(), None) };
            unsafe {
                __vero_task_drop(inner_task);
                __vero_scope_drain(inner);
            }
            let task = unsafe { spawn(scope, &42_usize, None, leaf, size_of::<usize>(), None) };
            unsafe { __vero_task_join(task, result) };
            assert_eq!(__vero_sched_worker_id(), worker);
            unpin_current();
            assert_eq!(unsafe { result.cast::<usize>().read() }, 43);
        }

        unsafe {
            let scope = __vero_scope_enter(u64::MAX);
            let tasks = (0..512)
                .map(|_| spawn(scope, &scope, None, parent, size_of::<usize>(), None))
                .collect::<Vec<_>>();
            for &task in &tasks[..256] {
                let mut result = 0_usize;
                __vero_task_join(task, ptr::from_mut(&mut result).cast());
                assert_eq!(result, 43);
            }
            __vero_scope_drain(scope);
        }
    }

    #[test]
    fn mutex_guards_pin_only_successful_acquisitions() {
        use super::super::runtime_sync::*;

        unsafe extern "C" fn body(_env: *mut u8, _result: *mut u8) {
            let fiber = current_fiber().unwrap();
            let pins = || fiber.state.lock().unwrap().pins;
            let worker = __vero_sched_worker_id();
            assert_ne!(worker, usize::MAX);
            assert_eq!(pins(), 0);
            unsafe {
                let first = __vero_mutex_new(0, 1, None);
                let second = __vero_mutex_new(0, 1, None);
                assert!(!first.is_null() && !second.is_null());
                assert!(__vero_mutex_lock(first, false));
                assert!(!__vero_mutex_lock(first, true));
                assert_eq!(pins(), 1);
                assert!(__vero_mutex_lock(second, true));
                assert_eq!(pins(), 2);
                assert!(sleep_until(now() + 2_000_000));
                assert_eq!(__vero_sched_worker_id(), worker);
                __vero_mutex_unlock(first);
                assert_eq!(pins(), 1);
                __vero_mutex_unlock(second);
                assert_eq!(pins(), 0);
                __vero_mutex_drop(first);
                __vero_mutex_drop(second);
            }
        }

        unsafe {
            let scope = __vero_scope_enter(u64::MAX);
            spawn(scope, &(), None, body, 0, None);
            __vero_scope_drain(scope);
        }
    }

    #[test]
    fn reactor_has_kernel_polling() {
        let reactor = Reactor {
            queue: Mutex::default(),
            changed: Condvar::new(),
            readiness: OnceLock::new(),
        };
        assert!(
            reactor
                .poller(|| Err(std::io::Error::other("no descriptors")))
                .is_none()
        );
        assert!(reactor.poller(Readiness::new).is_some());
        assert!(fd_reactor().is_some());
    }

    #[test]
    fn observes_cancellation_and_fresh_cleanup() {
        unsafe extern "C" fn body(env: *mut u8, _result: *mut u8) {
            let scope = unsafe { env.cast::<*const ScopeFrame>().read() };
            assert!(sleep_until(now() + 2_000_000));
            unsafe { __vero_scope_cancel(scope) };
        }
        unsafe {
            let parent = __vero_scope_enter(u64::MAX);
            let child = __vero_scope_enter(now() + 1_000_000);
            let grandchild = __vero_scope_enter(u64::MAX);
            assert!(!sleep_until(u64::MAX));
            assert!(__vero_scope_is_cancelled(child));
            assert!(__vero_scope_is_cancelled(grandchild));
            assert!(!__vero_scope_is_cancelled(parent));
            __vero_scope_drain(grandchild);
            __vero_scope_drain(child);
            let task = spawn(parent, &parent, None, body, 0, None);
            assert!(!sleep_until(u64::MAX));
            assert!(__vero_scope_spawn(parent, ptr::null(), 0, None, None, 0, None).is_null());
            let cleanup = __vero_cleanup_enter(now() + 1_000_000_000);
            assert!(sleep_until(now() + 100_000));
            __vero_cleanup_exit(cleanup);
            assert!(!sleep_until(now()));
            __vero_task_join(task, ptr::null_mut());
            __vero_scope_drain(parent);
            assert!(sleep_until(now()));
        }
    }

    #[test]
    fn cancellation_wakes_parked_fibers_without_moving_pinned_waiters() {
        unsafe extern "C" fn linger(env: *mut u8, _result: *mut u8) {
            let arrived = unsafe { &*env.cast::<*const AtomicUsize>().read() };
            pin_current();
            let worker = __vero_sched_worker_id();
            arrived.fetch_add(1, Ordering::Release);
            assert!(!sleep_until(u64::MAX));
            assert_eq!(__vero_sched_worker_id(), worker);
            unpin_current();
        }
        let arrived = AtomicUsize::new(0);
        let env = &arrived as *const AtomicUsize;
        unsafe {
            let scope = __vero_scope_enter(u64::MAX);
            for _ in 0..128 {
                let task = spawn(scope, &env, None, linger, 0, None);
                __vero_task_drop(task);
            }
            let deadline = now() + 5_000_000_000;
            while arrived.load(Ordering::Acquire) != 128 {
                assert!(now() < deadline, "fiber admission stalled");
                thread::sleep(Duration::from_micros(100));
            }
            __vero_scope_cancel(scope);
            __vero_scope_drain(scope);
        }
    }

    #[test]
    fn abandoned_results_drop_on_their_worker_before_drain_returns() {
        #[derive(Copy, Clone)]
        struct Payload {
            env_drops: *const AtomicUsize,
            result_drops: *const AtomicUsize,
            worker: usize,
        }
        unsafe extern "C" fn body(env: *mut u8, result: *mut u8) {
            assert_eq!(env.addr() % 16, 0);
            assert_eq!(result.addr() % 16, 0);
            let mut payload = unsafe { env.cast::<Payload>().read() };
            payload.worker = __vero_sched_worker_id();
            unsafe { result.cast::<Payload>().write(payload) };
        }
        unsafe extern "C" fn on_env_drop(env: *mut u8) {
            let drops = unsafe { &*(*env.cast::<Payload>()).env_drops };
            drops.fetch_add(1, Ordering::Relaxed);
        }
        unsafe extern "C" fn on_result_drop(result: *mut u8) {
            let payload = unsafe { result.cast::<Payload>().read() };
            assert_eq!(payload.worker, __vero_sched_worker_id());
            unsafe { &*payload.result_drops }.fetch_add(1, Ordering::Relaxed);
        }
        let env_drops = AtomicUsize::new(0);
        let result_drops = AtomicUsize::new(0);
        let payload = Payload {
            env_drops: &env_drops,
            result_drops: &result_drops,
            worker: usize::MAX,
        };
        unsafe {
            let scope = __vero_scope_enter(u64::MAX);
            for i in 0..512 {
                let task = spawn(
                    scope,
                    &payload,
                    Some(on_env_drop),
                    body,
                    size_of::<Payload>(),
                    Some(on_result_drop),
                );
                match i % 3 {
                    0 => __vero_task_drop(task),
                    1 => {
                        let mut result = MaybeUninit::<Payload>::uninit();
                        __vero_task_join(task, result.as_mut_ptr().cast());
                        assert_ne!(result.assume_init().worker, usize::MAX);
                    }
                    _ => {} // drain claims a live unobserved result
                }
            }
            __vero_scope_drain(scope);
        }
        assert_eq!(env_drops.load(Ordering::Relaxed), 512);
        assert_eq!(result_drops.load(Ordering::Relaxed), 341);
    }

    #[test]
    fn abandoned_result_can_own_another_abandoned_handle() {
        unsafe extern "C" fn leaf(_env: *mut u8, _result: *mut u8) {}
        unsafe extern "C" fn move_handle(env: *mut u8, result: *mut u8) {
            unsafe {
                result
                    .cast::<*const Task>()
                    .write(env.cast::<*const Task>().read())
            };
        }
        unsafe extern "C" fn drop_handle(result: *mut u8) {
            unsafe { __vero_task_drop(result.cast::<*const Task>().read()) };
        }
        unsafe extern "C" fn drop_zst(_result: *mut u8) {}
        unsafe {
            let scope = __vero_scope_enter(u64::MAX);
            let inner = spawn(scope, &(), None, leaf, 0, Some(drop_zst));
            spawn(
                scope,
                &inner,
                None,
                move_handle,
                size_of::<*const Task>(),
                Some(drop_handle),
            );
            __vero_scope_drain(scope);
        }
    }

    #[test]
    #[ignore = "run alone with VERO_FAIL_SPAWN_AT=2"]
    fn second_spawn_refuses_without_taking_env() {
        vero_test::__vero_test_enable_faults();
        unsafe extern "C" fn counted_drop(env: *mut u8) {
            let drops = unsafe { &*env.cast::<*const AtomicUsize>().read() };
            drops.fetch_add(1, Ordering::Relaxed);
        }
        let drops = AtomicUsize::new(0);
        let env = &drops as *const AtomicUsize;
        let scope = __vero_scope_enter(u64::MAX);
        let attempt = || unsafe {
            __vero_scope_spawn(
                scope,
                ptr::from_ref(&env).cast(),
                size_of_val(&env),
                Some(counted_drop),
                None,
                0,
                None,
            )
        };
        assert!(!attempt().is_null());
        assert!(attempt().is_null());
        assert!(!attempt().is_null());
        unsafe { __vero_scope_drain(scope) };
        assert_eq!(drops.load(Ordering::Relaxed), 2);
    }
}
