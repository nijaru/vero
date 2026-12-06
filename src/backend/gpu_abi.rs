//! Constants shared between native Vulkan shader lowering and the staged runtime.

// Vulkan 1.1 guarantees at least 128 invocations in the X dimension.
pub(super) const VULKAN_COMPUTE_WIDTH: u32 = 128;
// Binding zero begins with (length, scalar byte offset) per argument. Both
// fields are little-endian u64; scalar offsets address the same buffer.
pub(super) const VULKAN_ARG_WORDS: u32 = 4;
