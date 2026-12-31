use std::{
    io::Write,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use vero_core::bytes;
use vero_hosted::qualification::*;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __vero_test_confirm(status: i32, err_ptr: *const u8, err_len: usize) {
    finish_probe();
    if let Some(path) = std::env::var_os("VERO_TEST_CONFIRM_PATH") {
        // The runner supplies a fresh path. A complete, length-framed record is required.
        let Ok(mut file) = std::fs::File::create(path) else {
            return;
        };
        let _ = file
            .write_all(b"VERO\x01")
            .and_then(|()| file.write_all(&status.to_le_bytes()))
            .and_then(|()| file.write_all(&(err_len as u64).to_le_bytes()))
            .and_then(|()| file.write_all(unsafe { bytes(err_ptr, err_len) }));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_test_index() -> u64 {
    std::env::var("VERO_TEST_INDEX")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(u64::MAX)
}

#[unsafe(no_mangle)]
pub extern "C" fn __vero_test_enable_faults() {
    vero_core::set_confirmation(__vero_test_confirm);
    GPU_PROBE_INIT.get_or_init(|| enable_probe);
    let at = std::env::var("VERO_FAIL_SPAWN_AT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    FAIL_AT.store(at, Ordering::Relaxed);
    let starts = std::env::var("VERO_FAIL_BLOCKING_STARTS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    BLOCKING_REFUSALS.store(starts, Ordering::Relaxed);
    let Some(at) = std::env::var("VERO_HOLD_ENTRY_AT")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&n| n > 0)
    else {
        return;
    };
    let release = match std::env::var("VERO_HOLD_ENTRY_RELEASE").as_deref() {
        Ok("cancel") => Release::Cancel,
        Ok("drain") => Release::Drain,
        _ => return,
    };
    let receipt = std::env::var_os("VERO_HOLD_ENTRY_RECEIPT").expect("missing entry hold receipt");
    HOLD.get_or_init(|| EntryHold {
        at,
        release,
        receipt: receipt.into(),
        admissions: AtomicU64::new(0),
        hits: AtomicU64::new(0),
    });
}

fn enable_probe() {
    let Some(path) = std::env::var_os("VERO_GATE4_RECEIPT") else {
        return;
    };
    assert!(std::path::Path::new(&path).is_absolute());
    let hold = std::env::var("VERO_GATE4_HOLD").ok().map(|s| {
        let mut parts = s.split(':');
        assert_eq!(parts.next(), Some("1"));
        let requested = parts.next().unwrap();
        let phase = ["hardware", "publish"]
            .into_iter()
            .find(|v| *v == requested)
            .unwrap();
        let why = parts.next().unwrap();
        let release = ["drain", "wait", "error", "cancel"]
            .into_iter()
            .find(|v| *v == why)
            .unwrap();
        assert!(parts.next().is_none());
        (phase, release)
    });
    let fault = std::env::var("VERO_GATE4_FAULT").unwrap_or_default();
    assert!(matches!(
        fault.as_str(),
        "" | "strict:1" | "late:1" | "late:2" | "refuse:2"
    ));
    let file = std::fs::OpenOptions::new()
        .create_new(true)
        .append(true)
        .open(path)
        .unwrap();
    assert!(
        PROBE
            .set(Mutex::new(Probe {
                file,
                identity: None,
                hold,
                fault,
                attempts: 0,
                reads: 0,
                kernels: 0,
                copies: 0,
                live: 0,
                last: 0,
                gates: 0,
                faults: 0,
                exits: 0
            }))
            .is_ok()
    );
}
fn finish_probe() {
    if let Some(p) = probe() {
        let p = p.lock().unwrap();
        assert_eq!(p.live, 0);
        assert_eq!(p.gates, usize::from(p.hold.is_some()));
        assert_eq!(p.faults, usize::from(!p.fault.is_empty()));
        p.line(format!(
            "kernels={} copies={} live={}",
            p.kernels, p.copies, p.live
        ));
    }
}

#[cfg(feature = "qualification")]
mod ledger;
