//! Strong-only ownership for the two fallible admission allocations.
//! Stable Rust has no fallible Arc constructor. Neither object needs weak refs.

use std::alloc::{Layout, alloc};
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};

// The ABI and worker slot borrow the first field's address, not a new count.
#[repr(C)]
struct Node<T> {
    value: T,
    refs: AtomicUsize,
}

pub(super) struct Strong<T>(NonNull<Node<T>>);

// SAFETY: only shared access is exposed; the final owner can drop T anywhere.
unsafe impl<T: Send + Sync> Send for Strong<T> {}
unsafe impl<T: Send + Sync> Sync for Strong<T> {}

impl<T> Strong<T> {
    pub(super) fn new(value: T) -> Option<Self> {
        let node = NonNull::new(unsafe { alloc(Layout::new::<Node<T>>()) }.cast::<Node<T>>())?;
        // SAFETY: fresh, aligned allocation; the count makes the layout nonzero.
        unsafe {
            node.write(Node {
                value,
                refs: AtomicUsize::new(1),
            })
        };
        Some(Self(node))
    }

    pub(super) fn as_ptr(&self) -> *const T {
        self.0.as_ptr().cast()
    }

    /// SAFETY: `value` must come from as_ptr with a live owner through this call.
    pub(super) unsafe fn retain(value: *const T) -> Self {
        // SAFETY: repr(C) places value at offset zero. The caller keeps it live.
        let node = unsafe { NonNull::new_unchecked(value.cast_mut().cast::<Node<T>>()) };
        if unsafe { node.as_ref() }
            .refs
            .fetch_add(1, Ordering::Relaxed)
            > isize::MAX as usize
        {
            std::process::abort();
        }
        Self(node)
    }
}

impl<T> Deref for Strong<T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: this owner keeps the initialized value alive.
        unsafe { &*self.as_ptr() }
    }
}

impl<T> Clone for Strong<T> {
    fn clone(&self) -> Self {
        unsafe { Self::retain(self.as_ptr()) }
    }
}

impl<T> Drop for Strong<T> {
    fn drop(&mut self) {
        // SAFETY: each owner releases once. The last release acquires prior
        // owners' writes before reclaiming the exact global allocation.
        let refs = unsafe { &self.0.as_ref().refs };
        if refs.fetch_sub(1, Ordering::Release) == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            unsafe { drop(Box::from_raw(self.0.as_ptr())) };
        }
    }
}
