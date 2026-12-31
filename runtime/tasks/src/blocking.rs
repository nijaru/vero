//! Bounded blocking-I/O thread pool for hosted fiber workers.
//!
//! Calls outside a hosted fiber execute inline with zero thread-pool overhead.
//! Fiber calls offload onto a lazily spawned bounded pool so blocking OS calls
//! cannot starve M:N fiber workers. Saturation parks the calling fiber and
//! honors cancellation while queued; mandatory retirement work uses a priority
//! lane with a reserved worker slot and is never abandoned on cancellation.

use crate::runtime_sched::{
    Wait, current_cancel_context, in_fiber, register_cancel_waiter, unregister_cancel_waiter,
};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread;

const FLAG_CANCELLABLE: u8 = 1;
const FLAG_RETIREMENT: u8 = 2;

const STATE_QUEUED: u8 = 0;
const STATE_CLAIMED: u8 = 1;
const STATE_CANCELLED: u8 = 2;

struct Job {
    run: unsafe fn(*mut u8),
    data: *mut u8,
    wait: Arc<Wait<bool>>,
    state: AtomicU8,
}

// SAFETY: The calling fiber stays parked on `wait` until either:
// - `state` atomically transitions QUEUED -> CANCELLED (no worker touches `data`), or
// - a worker transitions QUEUED -> CLAIMED, executes `run(data)`, and completes `wait`.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

struct PoolState {
    retirement_queue: VecDeque<Arc<Job>>,
    normal_queue: VecDeque<Arc<Job>>,
    normal_workers: usize,
    idle_normal: usize,
    max_normal: usize,
    retirement_worker_spawned: bool,
}

struct BlockingPool {
    state: Mutex<PoolState>,
    normal_cv: Condvar,
    retirement_cv: Condvar,
}

fn default_max_normal() -> usize {
    if let Ok(value) = std::env::var("VERO_BLOCKING_THREADS")
        && let Ok(parsed) = value.trim().parse::<usize>()
    {
        return parsed.clamp(1, 256);
    }
    let cpus = thread::available_parallelism().map_or(4, usize::from);
    (cpus.saturating_mul(4)).clamp(4, 32)
}

impl BlockingPool {
    fn global() -> &'static Arc<Self> {
        static POOL: OnceLock<Arc<BlockingPool>> = OnceLock::new();
        POOL.get_or_init(|| {
            Arc::new(BlockingPool {
                state: Mutex::new(PoolState {
                    retirement_queue: VecDeque::new(),
                    normal_queue: VecDeque::new(),
                    normal_workers: 0,
                    idle_normal: 0,
                    max_normal: default_max_normal(),
                    retirement_worker_spawned: false,
                }),
                normal_cv: Condvar::new(),
                retirement_cv: Condvar::new(),
            })
        })
    }

    fn spawn_normal(pool: &Arc<Self>) {
        let pool = pool.clone();
        let _ = thread::Builder::new()
            .name("vero-blocking".into())
            .spawn(move || pool.normal_worker_loop());
    }

    fn spawn_retirement(pool: &Arc<Self>) {
        let pool = pool.clone();
        let _ = thread::Builder::new()
            .name("vero-blocking-retire".into())
            .spawn(move || pool.retirement_worker_loop());
    }

    fn normal_worker_loop(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            let job = state
                .retirement_queue
                .pop_front()
                .or_else(|| state.normal_queue.pop_front());
            let Some(job) = job else {
                state.idle_normal += 1;
                state = self.normal_cv.wait(state).unwrap();
                state.idle_normal -= 1;
                continue;
            };
            drop(state);
            execute_job(&job);
            state = self.state.lock().unwrap();
        }
    }

    /// Reserved lane for mandatory retirement (e.g. File.close/drop, ProcessStream.stop/drop).
    /// Guarantees cleanup can progress even if every normal worker is wedged on a slow FIFO.
    fn retirement_worker_loop(&self) {
        let mut state = self.state.lock().unwrap();
        loop {
            let Some(job) = state.retirement_queue.pop_front() else {
                state = self.retirement_cv.wait(state).unwrap();
                continue;
            };
            drop(state);
            execute_job(&job);
            state = self.state.lock().unwrap();
        }
    }

    fn submit(self: &Arc<Self>, job: Arc<Job>, retirement: bool) {
        let mut state = self.state.lock().unwrap();
        if retirement {
            state.retirement_queue.push_back(job);
            if state.idle_normal > 0 {
                self.normal_cv.notify_one();
            } else {
                if !state.retirement_worker_spawned {
                    state.retirement_worker_spawned = true;
                    Self::spawn_retirement(self);
                }
                self.retirement_cv.notify_one();
            }
            return;
        }
        state.normal_queue.push_back(job);
        if state.idle_normal > 0 {
            self.normal_cv.notify_one();
        } else if state.normal_workers < state.max_normal {
            state.normal_workers += 1;
            Self::spawn_normal(self);
        }
    }
}

fn execute_job(job: &Job) {
    if job
        .state
        .compare_exchange(
            STATE_QUEUED,
            STATE_CLAIMED,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
    {
        unsafe { (job.run)(job.data) };
        job.wait.complete(true);
    }
}

pub(super) fn run_on_pool(run: unsafe fn(*mut u8), data: *mut u8, flags: u8) -> bool {
    // Sequential calls outside a hosted fiber run inline with zero pool overhead.
    if !in_fiber() {
        unsafe { run(data) };
        return true;
    }

    let cancellable = (flags & FLAG_CANCELLABLE) != 0;
    let retirement = (flags & FLAG_RETIREMENT) != 0;

    let cancel_ctx = if cancellable && !retirement {
        current_cancel_context()
    } else {
        None
    };

    if let Some(ctx) = &cancel_ctx
        && ctx.is_cancelled()
    {
        return false;
    }

    let wait = Wait::new();
    let job = Arc::new(Job {
        run,
        data,
        wait: wait.clone(),
        state: AtomicU8::new(STATE_QUEUED),
    });

    let cancel_waiter = cancel_ctx.as_ref().and_then(|ctx| {
        let cancel_job = job.clone();
        register_cancel_waiter(
            ctx,
            Box::new(move || {
                if cancel_job
                    .state
                    .compare_exchange(
                        STATE_QUEUED,
                        STATE_CANCELLED,
                        Ordering::AcqRel,
                        Ordering::Acquire,
                    )
                    .is_ok()
                {
                    cancel_job.wait.complete(false);
                }
            }),
        )
    });

    // If cancellation fired synchronously during registration, skip queuing.
    if job.state.load(Ordering::Acquire) == STATE_CANCELLED {
        unregister_cancel_waiter(cancel_waiter);
        return false;
    }

    BlockingPool::global().submit(job, retirement);
    let ran = wait.wait();
    unregister_cancel_waiter(cancel_waiter);
    ran
}
