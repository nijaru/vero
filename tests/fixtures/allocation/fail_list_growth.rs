// Appended to the embedded runtime only by the native refusal test. Refuse
// the first growth from four 24-byte elements to eight; all other allocations
// and the retry go through the real system allocator.
struct FailListGrowth;

#[global_allocator]
static LIST_TEST_ALLOCATOR: FailListGrowth = FailListGrowth;

unsafe impl std::alloc::GlobalAlloc for FailListGrowth {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe { std::alloc::GlobalAlloc::alloc(&std::alloc::System, layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { std::alloc::GlobalAlloc::dealloc(&std::alloc::System, ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        use std::sync::atomic::{AtomicBool, Ordering};
        static REFUSED: AtomicBool = AtomicBool::new(false);
        if layout.size() == 96
            && layout.align() == 8
            && size == 192
            && !REFUSED.swap(true, Ordering::Relaxed)
        {
            return std::ptr::null_mut();
        }
        unsafe { std::alloc::GlobalAlloc::realloc(&std::alloc::System, ptr, layout, size) }
    }
}
