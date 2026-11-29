// Appended to the staged runtime by the native Text allocation test. Only
// this fixture's 113-byte buffer and its subsequent metadata/growth are
// candidates. Each subprocess refuses one matching request, then allows retry.
struct TextTestAllocator;

#[global_allocator]
static TEXT_TEST_ALLOCATOR: TextTestAllocator = TextTestAllocator;

use std::sync::atomic::{AtomicPtr, AtomicU8, Ordering::Relaxed};

const TEST_CAPACITY: usize = 113;
const PAYLOAD: u8 = 1;
const BYTES_OWNER: u8 = 2;
const BACKING: u8 = 4;
const GROWTH: u8 = 8;
const FREEZE_RETRY: u8 = 16;
static SEEN: AtomicU8 = AtomicU8::new(0);
static ORIGINAL_DATA: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
static ORIGINAL_OWNER: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());

fn refusal_mode() -> u8 {
    unsafe extern "C" {
        fn getenv(name: *const c_char) -> *const c_char;
    }
    // The subprocess environment is fixed. Reading the selector must not
    // allocate or reenter the allocator.
    let value = unsafe { getenv(c"VERO_TEXT_TEST_REFUSAL".as_ptr()) };
    if value.is_null() {
        0
    } else {
        unsafe { value.read() as u8 }
    }
}

// SAFETY: successful operations delegate the caller's pointer/layout to System.
// Refusal returns null without freeing or changing the original allocation.
unsafe impl std::alloc::GlobalAlloc for TextTestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mode = refusal_mode();
        let seen = SEEN.load(Relaxed);
        let stage = if layout.size() == TEST_CAPACITY && layout.align() == 1 {
            PAYLOAD
        } else if seen & PAYLOAD != 0 && layout == Layout::new::<Vec<u8>>() {
            BYTES_OWNER
        } else if seen & BYTES_OWNER != 0 && layout == Layout::new::<TextBacking>() {
            BACKING
        } else {
            0
        };
        SEEN.fetch_or(stage, Relaxed);
        if stage != 0 && seen & stage == 0 {
            if matches!(
                (mode, stage),
                (b'p', PAYLOAD) | (b'b', BYTES_OWNER) | (b'f' | b'r', BACKING)
            ) {
                return ptr::null_mut();
            }
        } else if mode == b'r' && stage == BACKING {
            SEEN.fetch_or(FREEZE_RETRY, Relaxed);
        }
        let data = unsafe { std::alloc::GlobalAlloc::alloc(&std::alloc::System, layout) };
        if mode == b'r' && matches!(stage, PAYLOAD | BYTES_OWNER) {
            let original = if stage == PAYLOAD {
                &ORIGINAL_DATA
            } else {
                &ORIGINAL_OWNER
            };
            if !original.swap(data, Relaxed).is_null() {
                // Reject attempts to replace the original Bytes during recovery.
                std::process::abort();
            }
        }
        data
    }

    unsafe fn dealloc(&self, data: *mut u8, layout: Layout) {
        if (data == ORIGINAL_DATA.load(Relaxed) || data == ORIGINAL_OWNER.load(Relaxed))
            && SEEN.load(Relaxed) & FREEZE_RETRY == 0
        {
            std::process::abort();
        }
        unsafe { std::alloc::GlobalAlloc::dealloc(&std::alloc::System, data, layout) };
    }

    unsafe fn realloc(&self, data: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if layout.size() == TEST_CAPACITY && layout.align() == 1 {
            if data == ORIGINAL_DATA.load(Relaxed) && SEEN.load(Relaxed) & FREEZE_RETRY == 0 {
                std::process::abort();
            }
            if size == 2 * TEST_CAPACITY
                && refusal_mode() == b'g'
                && SEEN.fetch_or(GROWTH, Relaxed) & GROWTH == 0
            {
                return ptr::null_mut();
            }
        }
        unsafe { std::alloc::GlobalAlloc::realloc(&std::alloc::System, data, layout, size) }
    }
}
