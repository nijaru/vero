//! Shared observation state. Only the test entry enables instrumentation.
use std::io::Write;
use std::sync::{Mutex, OnceLock, atomic::AtomicU64};
pub static FAIL_AT: AtomicU64 = AtomicU64::new(0);
pub static BLOCKING_REFUSALS: AtomicU64 = AtomicU64::new(0);

pub fn refuse_blocking_start() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    BLOCKING_REFUSALS
        .try_update(Relaxed, Relaxed, |n| n.checked_sub(1))
        .is_ok()
}

#[derive(Clone, Copy)]
pub enum Release {
    Cancel,
    Drain,
}

pub struct EntryHold {
    pub at: u64,
    pub release: Release,
    pub receipt: std::path::PathBuf,
    pub admissions: AtomicU64,
    pub hits: AtomicU64,
}

pub static HOLD: OnceLock<EntryHold> = OnceLock::new();
pub struct Probe {
    pub file: std::fs::File,
    pub identity: Option<String>,
    pub hold: Option<(&'static str, &'static str)>,
    pub fault: String,
    pub attempts: usize,
    pub reads: usize,
    pub kernels: usize,
    pub copies: usize,
    pub live: usize,
    pub last: usize,
    pub gates: usize,
    pub faults: usize,
    pub exits: usize,
}
pub static GPU_PROBE_INIT: OnceLock<fn()> = OnceLock::new();
pub static PROBE: OnceLock<Mutex<Probe>> = OnceLock::new();
pub fn probe() -> Option<&'static Mutex<Probe>> {
    PROBE.get()
}
impl Probe {
    pub fn line(&self, text: String) {
        writeln!(&self.file, "{text}").unwrap();
    }
    pub fn device(&mut self, name: String) {
        if let Some(old) = &self.identity {
            assert_eq!(old, &name);
        } else {
            self.line(name.clone());
            self.identity = Some(name);
        }
    }
    pub fn hit(&mut self, fault: String) {
        self.faults += 1;
        self.line(format!("fault={fault} hits={}", self.faults));
    }
}
