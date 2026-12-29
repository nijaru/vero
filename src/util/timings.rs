//! One report per compiler CLI invocation. Worker threads share the collector.
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static SESSION: OnceLock<Session> = OnceLock::new();
struct Session {
    json: bool,
    start: Instant,
    cpu_start: Option<f64>,
    data: Mutex<Timings>,
}

#[derive(Default, serde::Serialize)]
pub(crate) struct Timings {
    phases: BTreeMap<String, f64>,
    pub stdlib_fns: usize,
    pub user_fns: usize,
    pub check_cache_hit: bool,
    pub native_cache_hit: bool,
    pub cgu_cache_hits: usize,
    pub cgu_cache_misses: usize,
    pub db_hits: usize,
    pub db_misses: usize,
    pub changed_cgus: usize,
    pub total_cgus: usize,
    pub emitted_bytes: usize,
    pub sysroot_components: Vec<String>,
    #[serde(skip)]
    reported: bool,
}

impl Timings {
    pub fn phase(&mut self, name: &str, ms: f64) {
        *self.phases.entry(name.into()).or_default() += ms;
    }
}

// SELF includes all Rust threads. CHILDREN includes waited clang processes
// and LLVM's internal ThinLTO workers, without counting blocked wait time.
#[cfg(unix)]
fn cpu_ms() -> Option<f64> {
    let mut total = 0.;
    for who in [libc::RUSAGE_SELF, libc::RUSAGE_CHILDREN] {
        let mut usage = std::mem::MaybeUninit::uninit();
        // SAFETY: getrusage writes one aligned rusage on success and does not retain the pointer.
        let usage = unsafe {
            if libc::getrusage(who, usage.as_mut_ptr()) != 0 {
                return None;
            }
            usage.assume_init()
        };
        for time in [usage.ru_utime, usage.ru_stime] {
            total += time.tv_sec as f64 * 1000. + time.tv_usec as f64 / 1000.;
        }
    }
    Some(total)
}
#[cfg(not(unix))]
fn cpu_ms() -> Option<f64> {
    None
}

pub fn start_timings(enabled: bool, json: bool) {
    if enabled || std::env::var_os("VERO_TIMINGS").as_deref() == Some("1".as_ref()) {
        SESSION.get_or_init(|| Session {
            json,
            start: Instant::now(),
            cpu_start: cpu_ms(),
            data: Mutex::default(),
        });
    }
}
pub(crate) fn timings_enabled() -> bool {
    SESSION.get().is_some()
}
pub(crate) fn timing(record: impl FnOnce(&mut Timings)) {
    if let Some(s) = SESSION.get() {
        record(&mut s.data.lock().unwrap());
    }
}
pub(crate) fn before_execution() {
    report_timings();
}

pub fn report_timings() {
    let Some(s) = SESSION.get() else { return };
    let mut t = s.data.lock().unwrap();
    if std::mem::replace(&mut t.reported, true) {
        return;
    }
    let wall = s.start.elapsed().as_secs_f64() * 1000.;
    let cpu = s
        .cpu_start
        .zip(cpu_ms())
        .map_or(wall, |(start, end)| end - start);
    if s.json {
        let mut record = serde_json::to_value(&*t).unwrap();
        record["schema_version"] = 1.into();
        record["event"] = "timing".into();
        record["wall_ms"] = wall.into();
        record["worker_cpu_ms"] = cpu.into();
        eprintln!("{record}");
        return;
    }
    for (name, ms) in &t.phases {
        eprintln!("[vero-timing] {name:<28} {ms:7.2} ms");
    }
    if !t.sysroot_components.is_empty() && t.phases.contains_key("backend::sysroot") {
        eprintln!("[vero-sysroot] {}", t.sysroot_components.join(" "));
    }
    eprintln!(
        "[vero-timing] backend::cgu_cache {} hits, {} misses; {}/{} CGUs changed, {} bytes emitted",
        t.cgu_cache_hits, t.cgu_cache_misses, t.changed_cgus, t.total_cgus, t.emitted_bytes
    );
    eprintln!(
        "[vero-timing] wall {wall:.2} ms, worker CPU {cpu:.2} ms; DB {} hits, {} misses; check_cache_hit={} native_cache_hit={}",
        t.db_hits, t.db_misses, t.check_cache_hit, t.native_cache_hit
    );
}
