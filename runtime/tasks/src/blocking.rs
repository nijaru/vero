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
use vero_hosted::{BlockingError, BlockingMode};

const STATE_QUEUED: u8 = 0;
const STATE_CLAIMED: u8 = 1;
const STATE_STOPPED: u8 = 2;

struct Job {
    run: unsafe fn(*mut u8),
    data: *mut u8,
    wait: Arc<Wait<Result<(), BlockingError>>>,
    state: AtomicU8,
}

// SAFETY: The caller keeps its stack slot live until either:
// - cancellation or refusal wins QUEUED -> STOPPED (no worker touches `data`), or
// - a worker transitions QUEUED -> CLAIMED, executes `run(data)`, and completes `wait`.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    fn stop(&self, error: BlockingError) {
        if self
            .state
            .compare_exchange(
                STATE_QUEUED,
                STATE_STOPPED,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            self.wait.complete(Err(error));
        }
    }
}

struct PoolState {
    retirement_queue: VecDeque<Arc<Job>>,
    normal_queue: VecDeque<Arc<Job>>,
    normal_workers: usize,
    idle_normal: usize,
    max_normal: usize,
    retirement_worker_spawned: bool,
}

#[derive(Debug, PartialEq)]
enum Worker {
    Normal,
    Retirement,
}

impl PoolState {
    fn worker_to_start(&self) -> Option<Worker> {
        // A notified worker still counts as idle until it retakes the lock.
        // It can serve only one queued job, and it takes retirement work first.
        if self.normal_queue.len() + self.retirement_queue.len() <= self.idle_normal {
            return None;
        }
        if !self.normal_queue.is_empty() && self.normal_workers < self.max_normal {
            return Some(Worker::Normal);
        }
        if !self.retirement_queue.is_empty() && !self.retirement_worker_spawned {
            return Some(Worker::Retirement);
        }
        None
    }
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

    fn start(self: &Arc<Self>, worker: Worker, state: &mut PoolState) -> std::io::Result<()> {
        if vero_hosted::qualification::refuse_blocking_start() {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        let pool = self.clone();
        match worker {
            Worker::Normal => {
                thread::Builder::new()
                    .name("vero-blocking".into())
                    .spawn(move || pool.normal_worker_loop())?;
                state.normal_workers += 1;
            }
            Worker::Retirement => {
                thread::Builder::new()
                    .name("vero-blocking-retire".into())
                    .spawn(move || pool.retirement_worker_loop())?;
                state.retirement_worker_spawned = true;
            }
        }
        Ok(())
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
        } else {
            state.normal_queue.push_back(job);
        }
        if let Some(worker) = state.worker_to_start()
            && self.start(worker, &mut state).is_err()
        {
            // No worker could claim this submission while we held the lock.
            // Roll back only this caller, regardless of which lane needed help.
            let job = if retirement {
                state.retirement_queue.pop_back()
            } else {
                state.normal_queue.pop_back()
            }
            .unwrap();
            drop(state);
            if retirement {
                // A consumed descriptor or child must still be retired exactly once.
                execute_job(&job);
            } else {
                job.stop(BlockingError::Unavailable);
            }
            return;
        }
        if state.idle_normal > 0 {
            self.normal_cv.notify_one();
        }
        if retirement && state.retirement_worker_spawned {
            self.retirement_cv.notify_one();
        }
    }
}

#[test]
fn a_notified_worker_cannot_cover_two_pending_jobs() {
    let job = Arc::new(Job {
        run: |_| unreachable!(),
        data: std::ptr::null_mut(),
        wait: Wait::new(),
        state: AtomicU8::new(STATE_QUEUED),
    });
    let mut state = PoolState {
        normal_queue: VecDeque::new(),
        retirement_queue: VecDeque::new(),
        normal_workers: 1,
        idle_normal: 1,
        max_normal: 2,
        retirement_worker_spawned: false,
    };
    // Two submissions before the sleeping worker can claim the first job.
    state.normal_queue.push_back(job.clone());
    assert_eq!(state.worker_to_start(), None);
    state.normal_queue.push_back(job.clone());
    assert_eq!(state.worker_to_start(), Some(Worker::Normal));
    state.normal_workers += 1;
    assert_eq!(state.worker_to_start(), None);

    // At the cap, queued cleanup can still use the reserved worker.
    state.normal_queue.pop_back();
    state.retirement_queue.push_back(job);
    assert_eq!(state.worker_to_start(), Some(Worker::Retirement));
    state.retirement_worker_spawned = true;
    assert_eq!(state.worker_to_start(), None);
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
        job.wait.complete(Ok(()));
    }
}

pub(super) fn run_on_pool(
    run: unsafe fn(*mut u8),
    data: *mut u8,
    mode: BlockingMode,
) -> Result<(), BlockingError> {
    // Sequential calls outside a hosted fiber run inline with zero pool overhead.
    if !in_fiber() {
        unsafe { run(data) };
        return Ok(());
    }

    let cancel_ctx = if mode == BlockingMode::Request {
        current_cancel_context()
    } else {
        None
    };

    if let Some(ctx) = &cancel_ctx
        && ctx.is_cancelled()
    {
        return Err(BlockingError::Cancelled);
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
            Box::new(move || cancel_job.stop(BlockingError::Cancelled)),
        )
    });

    // Cancellation during registration already completed the wait.
    if job.state.load(Ordering::Acquire) != STATE_STOPPED {
        BlockingPool::global().submit(job, mode == BlockingMode::Retirement);
    }
    let ran = wait.wait();
    unregister_cancel_waiter(cancel_waiter);
    ran
}
