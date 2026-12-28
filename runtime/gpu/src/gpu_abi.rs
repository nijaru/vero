//! Constants shared between native GPU lowering and the staged runtime.

pub(super) const GRADUAL_F32: u32 = 1;
const SEPARATE_ROUNDING: u32 = 2;
const NO_CONTRACTION: u32 = 4;
const NO_REASSOCIATION: u32 = 8;
pub(super) const STRICT_F32: u32 =
    GRADUAL_F32 | SEPARATE_ROUNDING | NO_CONTRACTION | NO_REASSOCIATION;

// Vulkan 1.1 guarantees at least 128 invocations in the X dimension.
pub(super) const VULKAN_COMPUTE_WIDTH: u32 = 128;
// Binding zero begins with (length, scalar byte offset) per argument. Both
// fields are little-endian u64; scalar offsets address the same buffer.
pub(super) const VULKAN_ARG_WORDS: u32 = 4;
