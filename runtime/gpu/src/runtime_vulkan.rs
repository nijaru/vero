//! Vulkan 1.1 compute ABI on 64-bit POSIX, loaded only when selected.
//! No loader, SDK, or shader compiler symbols are linked into the executable.
use super::gpu_abi::VULKAN_ARG_WORDS;
use super::{
    ADMISSION, ALLOCATION, Argument, EXECUTION, Id, OK, ShaderCache, UNAVAILABLE, evaluate,
};
const ARG_BYTES: usize = VULKAN_ARG_WORDS as usize * 4;
use std::ffi::{CStr, c_char, c_int};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex};

// Both Vulkan dispatchable and non-dispatchable handles have pointer ABI on
// the supported 64-bit targets. Allocator callbacks are always null.
type VkResult = i32;
type Proc = unsafe extern "system" fn(Id, *const c_char) -> Option<unsafe extern "system" fn()>;
const VK_1_1: u32 = (1 << 22) | (1 << 12);
const STORAGE_BUFFER: u32 = 7;
const COMPUTE_STAGE: u32 = 0x800;
const SHADER_READ: u32 = 0x20;
const SHADER_WRITE: u32 = 0x40;
const HOST_STAGE: u32 = 0x4000;
const HOST_READ: u32 = 0x2000;
const FLOAT64: usize = 39;
const INT64: usize = 40;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> Id;
    fn dlsym(handle: Id, name: *const c_char) -> Id;
    fn dlclose(handle: Id) -> c_int;
}
// Under x86-64 translation, a colliding MCJIT section hint can produce a
// mapping above bit 46, outside the x86-64 ASan application address space.
// Let the kernel place ordinary anonymous JIT pages instead. Keep fixed
// addresses, file mappings and ASan's own mmap interceptor intact.
#[cfg(all(vero_gpu_asan, target_os = "linux", target_arch = "x86_64"))]
#[unsafe(no_mangle)]
unsafe extern "C" fn mmap(hint: Id, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> Id {
    unsafe extern "C" {
        fn __interceptor_mmap(
            hint: Id,
            len: usize,
            prot: i32,
            flags: i32,
            fd: i32,
            offset: i64,
        ) -> Id;
    }
    const PRIVATE_ANON: i32 = 0x02 | 0x20;
    let address = if flags == PRIVATE_ANON && prot == 3 && fd == -1 && offset == 0 {
        null_mut()
    } else {
        hint
    };
    unsafe { __interceptor_mmap(address, len, prot, flags, fd, offset) }
}

struct Library(Id);
impl Library {
    fn open() -> Result<Self, i32> {
        // RTLD_NOW | RTLD_LOCAL (LOCAL is implicit on Linux).
        #[cfg(target_os = "linux")]
        let (paths, flags): (&[&CStr], _) = (&[c"libvulkan.so.1"], 2);
        #[cfg(target_os = "macos")]
        let (paths, flags): (&[&CStr], _) = (&[c"libvulkan.1.dylib", c"libMoltenVK.dylib"], 6);
        paths
            .iter()
            .find_map(|p| {
                let v = unsafe { dlopen(p.as_ptr(), flags) };
                (!v.is_null()).then(|| Self(v))
            })
            .ok_or(UNAVAILABLE)
    }
    fn resolver(&self) -> Result<Proc, i32> {
        let p = unsafe { dlsym(self.0, c"vkGetInstanceProcAddr".as_ptr()) };
        if p.is_null() {
            return Err(UNAVAILABLE);
        }
        Ok(unsafe { std::mem::transmute::<Id, Proc>(p) })
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            dlclose(self.0);
        }
    }
}

macro_rules! resolve {
    ($resolver:expr, $owner:expr, $name:literal, $type:ty) => {{
        let p = ($resolver)($owner, $name.as_ptr()).ok_or(UNAVAILABLE)?;
        std::mem::transmute::<unsafe extern "system" fn(), $type>(p)
    }};
}
macro_rules! api {
    ($api:ident { $($field:ident: $name:literal ($($arg:ty),*) -> $ret:ty;)* }) => {
        struct $api { $($field: unsafe extern "system" fn($($arg),*) -> $ret,)* }
        impl $api {
            unsafe fn load(resolve: Proc, owner: Id) -> Result<Self, i32> {
                unsafe { Ok(Self { $($field: resolve!(resolve, owner, $name, unsafe extern "system" fn($($arg),*) -> $ret),)* }) }
            }
        }
    };
}

// These repr(C) types are the Vulkan wire ABI. Info structs start with their
// exact VkStructureType and null pNext unless explicitly populated.
macro_rules! vk {
    ($($name:ident { $($field:ident: $ty:ty),* $(,)? })*) => {
        $(#[repr(C)] struct $name { $($field: $ty,)* })*
    };
}
vk! {
    AppInfo { tag:u32, next:Id, app:*const c_char, app_version:u32, engine:*const c_char, engine_version:u32, api_version:u32 }
    InstanceInfo { tag:u32, next:Id, flags:u32, app:*const AppInfo, layers:u32, layer_names:*const *const c_char, extensions:u32, extension_names:*const *const c_char }
    Extension { name:[c_char;256], version:u32 }
    QueueFamily { flags:u32, count:u32, timestamp_bits:u32, min_transfer:[u32;3] }
    DeviceQueueInfo { tag:u32, next:Id, flags:u32, family:u32, count:u32, priorities:*const f32 }
    DeviceInfo { tag:u32, next:Id, flags:u32, queue_count:u32, queues:*const DeviceQueueInfo, layers:u32, layer_names:*const *const c_char, extensions:u32, extension_names:*const *const c_char, features:*const Features }
    MemoryType { flags:u32, heap:u32 }
    MemoryHeap { size:u64, flags:u32 }
    MemoryProperties { count:u32, types:[MemoryType;32], heap_count:u32, heaps:[MemoryHeap;16] }
    BufferInfo { tag:u32, next:Id, flags:u32, size:u64, usage:u32, sharing:u32, family_count:u32, families:*const u32 }
    MemoryRequirements { size:u64, align:u64, types:u32 }
    MemoryInfo { tag:u32, next:Id, size:u64, memory_type:u32 }
    ShaderInfo { tag:u32, next:Id, flags:u32, bytes:usize, code:*const u32 }
    Binding { binding:u32, kind:u32, count:u32, stages:u32, samplers:*const Id }
    SetLayoutInfo { tag:u32, next:Id, flags:u32, count:u32, bindings:*const Binding }
    PipelineLayoutInfo { tag:u32, next:Id, flags:u32, sets:u32, layouts:*const Id, ranges:u32, range_ptr:Id }
    StageInfo { tag:u32, next:Id, flags:u32, stage:u32, module:Id, name:*const c_char, specialization:Id }
    PipelineInfo { tag:u32, next:Id, flags:u32, stage:StageInfo, layout:Id, base:Id, base_index:i32 }
    PoolSize { kind:u32, count:u32 }
    DescriptorPoolInfo { tag:u32, next:Id, flags:u32, max_sets:u32, count:u32, sizes:*const PoolSize }
    DescriptorSetInfo { tag:u32, next:Id, pool:Id, count:u32, layouts:*const Id }
    DescriptorBuffer { buffer:Id, offset:u64, range:u64 }
    DescriptorWrite { tag:u32, next:Id, set:Id, binding:u32, first:u32, count:u32, kind:u32, image:Id, buffer:*const DescriptorBuffer, texel:Id }
    CommandPoolInfo { tag:u32, next:Id, flags:u32, family:u32 }
    CommandInfo { tag:u32, next:Id, pool:Id, level:u32, count:u32 }
    BeginInfo { tag:u32, next:Id, flags:u32, inheritance:Id }
    MemoryBarrier { tag:u32, next:Id, source:u32, dest:u32 }
    FenceInfo { tag:u32, next:Id, flags:u32 }
    SubmitInfo { tag:u32, next:Id, waits:u32, wait_semaphores:*const Id, wait_stages:*const u32, count:u32, commands:*const Id, signals:u32, signal_semaphores:*const Id }
    // Prefix of VkPhysicalDeviceLimits through the compute limits. Keep the
    // remaining C fields represented as aligned opaque storage.
    Limits { image_and_texel:[u32;7], storage_range:u32, push_and_allocations:[u32;3], granularity:u64, sparse:u64,
        stage_prefix:[u32;3], stage_storage:u32, stage_suffix:[u32;7], set_storage:u32, graphics:[u32;26],
        shared:u32, group_count:[u32;3], invocations:u32, group_size:[u32;3], unused:[u64;48] }
    Properties { version:u32, driver:u32, vendor:u32, device:u32, kind:u32, name:[c_char;256], uuid:[u8;16], limits:Limits }
}
type Features = [u32; 55];

api!(InstanceApi {
    destroy: c"vkDestroyInstance"(Id,Id) -> ();
    devices: c"vkEnumeratePhysicalDevices"(Id,*mut u32,*mut Id) -> VkResult;
    properties: c"vkGetPhysicalDeviceProperties"(Id,*mut Properties) -> ();
    queues: c"vkGetPhysicalDeviceQueueFamilyProperties"(Id,*mut u32,*mut QueueFamily) -> ();
    memory: c"vkGetPhysicalDeviceMemoryProperties"(Id,*mut MemoryProperties) -> ();
    features: c"vkGetPhysicalDeviceFeatures"(Id,*mut Features) -> ();
    extensions: c"vkEnumerateDeviceExtensionProperties"(Id,*const c_char,*mut u32,*mut Extension) -> VkResult;
    device: c"vkCreateDevice"(Id,*const DeviceInfo,Id,*mut Id) -> VkResult;
    device_proc: c"vkGetDeviceProcAddr"(Id,*const c_char) -> Option<unsafe extern "system" fn()>;
});
api!(DeviceApi {
    destroy: c"vkDestroyDevice"(Id,Id) -> ();
    queue: c"vkGetDeviceQueue"(Id,u32,u32,*mut Id) -> ();
    buffer: c"vkCreateBuffer"(Id,*const BufferInfo,Id,*mut Id) -> VkResult;
    destroy_buffer: c"vkDestroyBuffer"(Id,Id,Id) -> ();
    requirements: c"vkGetBufferMemoryRequirements"(Id,Id,*mut MemoryRequirements) -> ();
    allocate: c"vkAllocateMemory"(Id,*const MemoryInfo,Id,*mut Id) -> VkResult;
    free: c"vkFreeMemory"(Id,Id,Id) -> ();
    bind: c"vkBindBufferMemory"(Id,Id,Id,u64) -> VkResult;
    map: c"vkMapMemory"(Id,Id,u64,u64,u32,*mut Id) -> VkResult;
    unmap: c"vkUnmapMemory"(Id,Id) -> ();
    shader: c"vkCreateShaderModule"(Id,*const ShaderInfo,Id,*mut Id) -> VkResult;
    destroy_shader: c"vkDestroyShaderModule"(Id,Id,Id) -> ();
    set_layout: c"vkCreateDescriptorSetLayout"(Id,*const SetLayoutInfo,Id,*mut Id) -> VkResult;
    destroy_set_layout: c"vkDestroyDescriptorSetLayout"(Id,Id,Id) -> ();
    pipeline_layout: c"vkCreatePipelineLayout"(Id,*const PipelineLayoutInfo,Id,*mut Id) -> VkResult;
    destroy_pipeline_layout: c"vkDestroyPipelineLayout"(Id,Id,Id) -> ();
    pipeline: c"vkCreateComputePipelines"(Id,Id,u32,*const PipelineInfo,Id,*mut Id) -> VkResult;
    destroy_pipeline: c"vkDestroyPipeline"(Id,Id,Id) -> ();
    descriptors: c"vkCreateDescriptorPool"(Id,*const DescriptorPoolInfo,Id,*mut Id) -> VkResult;
    destroy_descriptors: c"vkDestroyDescriptorPool"(Id,Id,Id) -> ();
    descriptor_set: c"vkAllocateDescriptorSets"(Id,*const DescriptorSetInfo,*mut Id) -> VkResult;
    update: c"vkUpdateDescriptorSets"(Id,u32,*const DescriptorWrite,u32,Id) -> ();
    command_pool: c"vkCreateCommandPool"(Id,*const CommandPoolInfo,Id,*mut Id) -> VkResult;
    destroy_command_pool: c"vkDestroyCommandPool"(Id,Id,Id) -> ();
    command: c"vkAllocateCommandBuffers"(Id,*const CommandInfo,*mut Id) -> VkResult;
    begin: c"vkBeginCommandBuffer"(Id,*const BeginInfo) -> VkResult;
    end: c"vkEndCommandBuffer"(Id) -> VkResult;
    barrier: c"vkCmdPipelineBarrier"(Id,u32,u32,u32,u32,*const MemoryBarrier,u32,Id,u32,Id) -> ();
    bind_pipeline: c"vkCmdBindPipeline"(Id,u32,Id) -> ();
    bind_sets: c"vkCmdBindDescriptorSets"(Id,u32,Id,u32,u32,*const Id,u32,*const u32) -> ();
    dispatch: c"vkCmdDispatch"(Id,u32,u32,u32) -> ();
    fence: c"vkCreateFence"(Id,*const FenceInfo,Id,*mut Id) -> VkResult;
    destroy_fence: c"vkDestroyFence"(Id,Id,Id) -> ();
    submit: c"vkQueueSubmit"(Id,u32,*const SubmitInfo,Id) -> VkResult;
    wait: c"vkWaitForFences"(Id,u32,*const Id,u32,u64) -> VkResult;
    idle: c"vkQueueWaitIdle"(Id) -> VkResult;
});

fn check(value: VkResult, error: i32) -> Result<(), i32> {
    if value == 0 {
        return Ok(());
    }
    if std::env::var_os("VERO_VULKAN_DIAGNOSTICS").is_some() {
        eprintln!("Vulkan: VkResult {value}");
    }
    Err(match value {
        -1 | -2 => {
            if error == UNAVAILABLE {
                UNAVAILABLE
            } else {
                ALLOCATION
            }
        }
        -4 => EXECUTION,
        _ => error,
    })
}

// Failed Vulkan calls can leave undefined handles in their output slots.
// Do not expose those slots to owners whose Drop releases partial builds.
fn acquire(error: i32, call: impl FnOnce(*mut Id) -> VkResult) -> Result<Id, i32> {
    let mut id = null_mut();
    check(call(&mut id), error)?;
    Ok(id)
}

// The caller holds the queue lock. Only success and device loss establish
// that resources are no longer in use.
fn retire_queue(mut idle: impl FnMut() -> VkResult) {
    loop {
        match idle() {
            0 | -4 => return,
            -1 | -2 => std::thread::yield_now(),
            _ => std::process::abort(),
        }
    }
}

fn check_submit(result: VkResult, idle: impl FnMut() -> VkResult) -> Result<(), i32> {
    // DEVICE_LOST counts as submission for resource lifetime, but must not
    // publish a ticket or a successful readback.
    if result == -4 {
        retire_queue(idle);
    }
    check(result, EXECUTION)
}

#[test]
fn failures_do_not_publish_handles_or_skip_retirement() {
    let sentinel = std::ptr::dangling_mut::<u8>().cast();
    for error in [ALLOCATION, ADMISSION] {
        let mut owned = null_mut();
        let result = acquire(error, |out| {
            unsafe { *out = sentinel };
            -3
        })
        .map(|handle| owned = handle);
        assert_eq!(result, Err(error));
        assert!(owned.is_null());
    }
    let mut status = [-1, -2, -4].into_iter();
    assert_eq!(check_submit(-4, || status.next().unwrap()), Err(EXECUTION));
    assert_eq!(status.next(), None);
    assert_eq!(check_submit(-2, || unreachable!()), Err(ALLOCATION));
    assert_eq!(check_submit(0, || unreachable!()), Ok(()));
}

fn enumerate<T>(call: impl Fn(*mut u32, *mut T) -> VkResult) -> Result<Vec<T>, i32> {
    loop {
        let mut count = 0;
        check(call(&mut count, null_mut()), UNAVAILABLE)?;
        if count == 0 {
            return Ok(vec![]);
        }
        let mut items = Vec::new();
        items
            .try_reserve_exact(count as usize)
            .map_err(|_| UNAVAILABLE)?;
        let code = call(&mut count, items.as_mut_ptr());
        if code == 5 {
            continue;
        } // VK_INCOMPLETE
        check(code, UNAVAILABLE)?;
        unsafe {
            items.set_len(count as usize);
        }
        return Ok(items);
    }
}

struct Instance {
    raw: Id,
    api: InstanceApi,
    _lib: Library,
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            (self.api.destroy)(self.raw, null_mut());
        }
    }
}
impl Instance {
    fn open() -> Result<Arc<Self>, i32> {
        let lib = Library::open()?;
        let resolve = lib.resolver()?;
        unsafe {
            let create = resolve!(
                resolve,
                null_mut(),
                c"vkCreateInstance",
                unsafe extern "system" fn(*const InstanceInfo, Id, *mut Id) -> VkResult
            );
            let enumerate_extensions = resolve!(
                resolve,
                null_mut(),
                c"vkEnumerateInstanceExtensionProperties",
                unsafe extern "system" fn(*const c_char, *mut u32, *mut Extension) -> VkResult
            );
            let extensions = enumerate(|n, p| enumerate_extensions(null(), n, p))?;
            let portability = extensions
                .iter()
                .any(|e| CStr::from_ptr(e.name.as_ptr()) == c"VK_KHR_portability_enumeration");
            let ext = c"VK_KHR_portability_enumeration".as_ptr();
            let app = AppInfo {
                tag: 0,
                next: null_mut(),
                app: c"Vero".as_ptr(),
                app_version: 0,
                engine: null(),
                engine_version: 0,
                api_version: VK_1_1,
            };
            let info = InstanceInfo {
                tag: 1,
                next: null_mut(),
                flags: u32::from(portability),
                app: &app,
                layers: 0,
                layer_names: null(),
                extensions: u32::from(portability),
                extension_names: &ext,
            };
            let mut raw = null_mut();
            check(create(&info, null_mut(), &mut raw), UNAVAILABLE)?;
            let api = match InstanceApi::load(resolve, raw) {
                Ok(api) => api,
                Err(e) => {
                    let destroy = resolve!(
                        resolve,
                        raw,
                        c"vkDestroyInstance",
                        unsafe extern "system" fn(Id, Id)
                    );
                    destroy(raw, null_mut());
                    return Err(e);
                }
            };
            Ok(Arc::new(Self {
                raw,
                api,
                _lib: lib,
            }))
        }
    }
}

struct Queue {
    _instance: Arc<Instance>,
    raw: Id,
    api: DeviceApi,
    queue: Id,
    lock: Mutex<()>,
    family: u32,
    mem: MemoryProperties,
    storage_range: u32,
    descriptors: u32,
    groups: [u32; 3],
    group_size: [u32; 3],
    invocations: u32,
    features: Features,
}
// The instance, physical device properties and function pointers are immutable.
// The shared VkQueue is externally synchronized by lock. All other objects
// that need external synchronization (pools, command buffers, host writes)
// belong to one admission call or the checked buffer owner.
unsafe impl Send for Queue {}
unsafe impl Sync for Queue {}
impl Queue {
    fn open() -> Result<Arc<Self>, i32> {
        let instance = Instance::open()?;
        let devices = enumerate(|n, p| unsafe { (instance.api.devices)(instance.raw, n, p) })?;
        devices
            .into_iter()
            .find_map(|physical| Self::create(&instance, physical).ok())
            .ok_or(UNAVAILABLE)
    }
    fn create(instance: &Arc<Instance>, physical: Id) -> Result<Arc<Self>, i32> {
        let api = &instance.api;
        unsafe {
            let mut properties: Properties = std::mem::zeroed();
            (api.properties)(physical, &mut properties);
            if properties.version < VK_1_1 {
                return Err(UNAVAILABLE);
            }
            let families = enumerate(|n, p| {
                (api.queues)(physical, n, p);
                0
            })?;
            let family = families
                .iter()
                .position(|q| q.count != 0 && q.flags & 2 != 0)
                .ok_or(UNAVAILABLE)? as u32;
            let mut mem = std::mem::zeroed();
            (api.memory)(physical, &mut mem);
            let mut available = [0; 55];
            (api.features)(physical, &mut available);
            let mut features = [0; 55];
            features[INT64] = available[INT64];
            features[FLOAT64] = available[FLOAT64];
            if features[INT64] == 0 {
                return Err(UNAVAILABLE);
            }
            let extensions = enumerate(|n, p| (api.extensions)(physical, null(), n, p))?;
            let portability = extensions
                .iter()
                .any(|e| CStr::from_ptr(e.name.as_ptr()) == c"VK_KHR_portability_subset");
            let ext = c"VK_KHR_portability_subset".as_ptr();
            let priority = 1.0;
            let queue_info = DeviceQueueInfo {
                tag: 2,
                next: null_mut(),
                flags: 0,
                family,
                count: 1,
                priorities: &priority,
            };
            let info = DeviceInfo {
                tag: 3,
                next: null_mut(),
                flags: 0,
                queue_count: 1,
                queues: &queue_info,
                layers: 0,
                layer_names: null(),
                extensions: u32::from(portability),
                extension_names: &ext,
                features: &features,
            };
            let mut raw = null_mut();
            check(
                (api.device)(physical, &info, null_mut(), &mut raw),
                UNAVAILABLE,
            )?;
            let dev = match DeviceApi::load(api.device_proc, raw) {
                Ok(api) => api,
                Err(e) => {
                    let destroy = resolve!(
                        api.device_proc,
                        raw,
                        c"vkDestroyDevice",
                        unsafe extern "system" fn(Id, Id)
                    );
                    destroy(raw, null_mut());
                    return Err(e);
                }
            };
            let mut queue = null_mut();
            (dev.queue)(raw, family, 0, &mut queue);
            let limits = properties.limits;
            let queue = Arc::new(Self {
                _instance: instance.clone(),
                raw,
                api: dev,
                queue,
                lock: Mutex::new(()),
                family,
                mem,
                storage_range: limits.storage_range,
                descriptors: limits.stage_storage.min(limits.set_storage),
                groups: limits.group_count,
                group_size: limits.group_size,
                invocations: limits.invocations,
                features,
            });
            // Verify coherent storage really can be allocated on this device.
            Memory::new(&queue, 4).map_err(|_| UNAVAILABLE)?;
            if let Some(probe) = super::probe() {
                let kind = match properties.kind {
                    1 => "integrated",
                    2 => "discrete",
                    4 => "cpu",
                    _ => "other",
                };
                let name = CStr::from_ptr(properties.name.as_ptr()).to_string_lossy();
                let name = if properties.kind == 4 && name.starts_with("llvmpipe (") {
                    "llvmpipe"
                } else {
                    &name
                };
                probe
                    .lock()
                    .unwrap()
                    .device(format!("vulkan {kind} {name}"));
            }
            Ok(queue)
        }
    }
}
impl Drop for Queue {
    fn drop(&mut self) {
        unsafe {
            (self.api.destroy)(self.raw, null_mut());
        }
    }
}

struct Memory {
    queue: Arc<Queue>,
    buffer: Id,
    memory: Id,
    mapped: Id,
    size: usize,
}
// A mapped allocation's logical access is guarded by the checked GPU loans;
// command submissions retain it and use device/host memory dependencies.
unsafe impl Send for Memory {}
unsafe impl Sync for Memory {}
impl Memory {
    fn new(queue: &Arc<Queue>, size: usize) -> Result<Arc<Self>, i32> {
        let size = size.checked_add(3).ok_or(ALLOCATION)?.max(4) & !3;
        if size > queue.storage_range as usize {
            return Err(ALLOCATION);
        }
        let mut data = Self {
            queue: queue.clone(),
            buffer: null_mut(),
            memory: null_mut(),
            mapped: null_mut(),
            size,
        };
        let info = BufferInfo {
            tag: 12,
            next: null_mut(),
            flags: 0,
            size: size as u64,
            usage: 0x20,
            sharing: 0,
            family_count: 0,
            families: null(),
        };
        let mut req: MemoryRequirements = unsafe { std::mem::zeroed() };
        let q = queue.raw;
        let a = &queue.api;
        unsafe {
            data.buffer = acquire(ALLOCATION, |out| (a.buffer)(q, &info, null_mut(), out))?;
            (a.requirements)(q, data.buffer, &mut req);
            let memory_type = (0..queue.mem.count)
                .filter(|i| req.types & (1 << i) != 0)
                .filter(|i| queue.mem.types[*i as usize].flags & 6 == 6)
                .max_by_key(|i| queue.mem.types[*i as usize].flags & 1)
                .ok_or(ALLOCATION)?;
            let info = MemoryInfo {
                tag: 5,
                next: null_mut(),
                size: req.size,
                memory_type,
            };
            data.memory = acquire(ALLOCATION, |out| (a.allocate)(q, &info, null_mut(), out))?;
            check((a.bind)(q, data.buffer, data.memory, 0), ALLOCATION)?;
            data.mapped = acquire(ALLOCATION, |out| {
                (a.map)(q, data.memory, 0, size as u64, 0, out)
            })?;
            std::ptr::write_bytes(data.mapped.cast::<u8>(), 0, size);
        }
        Ok(Arc::new(data))
    }
    fn descriptor(&self) -> DescriptorBuffer {
        DescriptorBuffer {
            buffer: self.buffer,
            offset: 0,
            range: self.size as u64,
        }
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        let q = self.queue.raw;
        let a = &self.queue.api;
        unsafe {
            if !self.mapped.is_null() {
                (a.unmap)(q, self.memory);
            }
            if !self.buffer.is_null() {
                (a.destroy_buffer)(q, self.buffer, null_mut());
            }
            if !self.memory.is_null() {
                (a.free)(q, self.memory, null_mut());
            }
        }
    }
}

struct Pipeline {
    queue: Arc<Queue>,
    shader: Id,
    set: Id,
    layout: Id,
    pipe: Id,
    bindings: Vec<u32>,
    shape: [u32; 3],
}
// Vulkan pipelines and layouts are immutable after creation.
unsafe impl Send for Pipeline {}
unsafe impl Sync for Pipeline {}
impl Drop for Pipeline {
    fn drop(&mut self) {
        let a = &self.queue.api;
        let d = self.queue.raw;
        unsafe {
            if !self.pipe.is_null() {
                (a.destroy_pipeline)(d, self.pipe, null_mut());
            }
            if !self.layout.is_null() {
                (a.destroy_pipeline_layout)(d, self.layout, null_mut());
            }
            if !self.set.is_null() {
                (a.destroy_set_layout)(d, self.set, null_mut());
            }
            if !self.shader.is_null() {
                (a.destroy_shader)(d, self.shader, null_mut());
            }
        }
    }
}
impl Pipeline {
    fn compile(queue: &Arc<Queue>, source: &[u8], shape: [u32; 3]) -> Result<Arc<Self>, i32> {
        // LLVM IR embeds byte strings, which need not be aligned as uint32_t.
        let (bytes, rest) = source.as_chunks::<4>();
        if !rest.is_empty() {
            return Err(ADMISSION);
        }
        let words: Vec<u32> = bytes.iter().map(|w| u32::from_le_bytes(*w)).collect();
        if !matches!(words.as_slice(), [0x0723_0203, 0x0001_0300, _, _, 0, ..]) {
            return Err(ADMISSION);
        }
        let mut bindings = Vec::new();
        let mut local = None;
        let mut ins = &words[5..];
        while let Some(&first) = ins.first() {
            let width = (first >> 16) as usize;
            if width == 0 || width > ins.len() {
                return Err(ADMISSION);
            }
            let args = &ins[1..width];
            match (first & 0xffff, args) {
                (17, [10]) if queue.features[FLOAT64] == 0 => return Err(ADMISSION),
                (16, [_, 17, x, y, z]) => local = Some([*x, *y, *z]), // LocalSize
                (71, [_, 33, binding]) => bindings.push(*binding),    // Binding
                _ => {}
            }
            ins = &ins[width..];
        }
        bindings.sort_unstable();
        if bindings.len() > queue.descriptors as usize
            || local != Some(shape)
            || bindings.windows(2).any(|pair| pair[0] == pair[1])
        {
            return Err(ADMISSION);
        }
        let a = &queue.api;
        let q = queue.raw;
        let mut p = Self {
            queue: queue.clone(),
            shader: null_mut(),
            set: null_mut(),
            layout: null_mut(),
            pipe: null_mut(),
            bindings,
            shape,
        };
        let shader = ShaderInfo {
            tag: 16,
            next: null_mut(),
            flags: 0,
            bytes: source.len(),
            code: words.as_ptr(),
        };
        let slots: Vec<_> = p
            .bindings
            .iter()
            .map(|&binding| Binding {
                binding,
                kind: STORAGE_BUFFER,
                count: 1,
                stages: 0x20,
                samplers: null(),
            })
            .collect();
        let set = SetLayoutInfo {
            tag: 32,
            next: null_mut(),
            flags: 0,
            count: slots.len() as u32,
            bindings: slots.as_ptr(),
        };
        unsafe {
            p.shader = acquire(ADMISSION, |out| (a.shader)(q, &shader, null_mut(), out))?;
            p.set = acquire(ADMISSION, |out| (a.set_layout)(q, &set, null_mut(), out))?;
            let layout = PipelineLayoutInfo {
                tag: 30,
                next: null_mut(),
                flags: 0,
                sets: 1,
                layouts: &p.set,
                ranges: 0,
                range_ptr: null_mut(),
            };
            p.layout = acquire(ADMISSION, |out| {
                (a.pipeline_layout)(q, &layout, null_mut(), out)
            })?;
            let stage = StageInfo {
                tag: 18,
                next: null_mut(),
                flags: 0,
                stage: 0x20,
                module: p.shader,
                name: c"vero_kernel".as_ptr(),
                specialization: null_mut(),
            };
            let pipe = PipelineInfo {
                tag: 29,
                next: null_mut(),
                flags: 0,
                stage,
                layout: p.layout,
                base: null_mut(),
                base_index: -1,
            };
            p.pipe = acquire(ADMISSION, |out| {
                (a.pipeline)(q, null_mut(), 1, &pipe, null_mut(), out)
            })?;
        }
        Ok(Arc::new(p))
    }
}

struct Pending {
    queue: Arc<Queue>,
    commands: Id,
    descriptors: Id,
    fence: Id,
    submitted: bool,
    pipe: Option<Arc<Pipeline>>,
    buffers: Vec<Arc<Memory>>,
    readback: Option<Readback>,
}
struct Readback {
    source: Arc<Memory>,
    dest: *mut u8,
    size: usize,
}
impl Pending {
    fn new(queue: &Arc<Queue>) -> Self {
        Self {
            queue: queue.clone(),
            commands: null_mut(),
            descriptors: null_mut(),
            fence: null_mut(),
            submitted: false,
            pipe: None,
            buffers: vec![],
            readback: None,
        }
    }
    fn begin(&mut self) -> Result<Id, i32> {
        let a = &self.queue.api;
        let q = self.queue.raw;
        let pool = CommandPoolInfo {
            tag: 39,
            next: null_mut(),
            flags: 1,
            family: self.queue.family,
        };
        let mut cmd = null_mut();
        unsafe {
            self.commands = acquire(ALLOCATION, |out| {
                (a.command_pool)(q, &pool, null_mut(), out)
            })?;
            let alloc = CommandInfo {
                tag: 40,
                next: null_mut(),
                pool: self.commands,
                level: 0,
                count: 1,
            };
            check((a.command)(q, &alloc, &mut cmd), ALLOCATION)?;
            let begin = BeginInfo {
                tag: 42,
                next: null_mut(),
                flags: 1,
                inheritance: null_mut(),
            };
            check((a.begin)(cmd, &begin), EXECUTION)?;
        }
        Ok(cmd)
    }
    fn submit(&mut self, cmd: Id) -> Result<(), i32> {
        let a = &self.queue.api;
        let q = self.queue.raw;
        let fence = FenceInfo {
            tag: 8,
            next: null_mut(),
            flags: 0,
        };
        let info = SubmitInfo {
            tag: 4,
            next: null_mut(),
            waits: 0,
            wait_semaphores: null(),
            wait_stages: null(),
            count: u32::from(!cmd.is_null()),
            commands: &cmd,
            signals: 0,
            signal_semaphores: null(),
        };
        unsafe {
            if !cmd.is_null() {
                check((a.end)(cmd), EXECUTION)?;
            }
            self.fence = acquire(ALLOCATION, |out| (a.fence)(q, &fence, null_mut(), out))?;
            let _guard = self.queue.lock.lock().unwrap();
            check_submit((a.submit)(self.queue.queue, 1, &info, self.fence), || {
                (a.idle)(self.queue.queue)
            })?;
            self.submitted = true;
        }
        Ok(())
    }
    fn dispatch(
        &mut self,
        pipe: Arc<Pipeline>,
        args: &[Argument],
        lengths: &[i64],
        gx: u32,
        gy: u32,
    ) -> Result<(), i32> {
        let a = &self.queue.api;
        let q = self.queue.raw;
        self.buffers = pipe
            .bindings
            .iter()
            .map(|&i| {
                if i == 0 {
                    return self.metadata(args, lengths);
                }
                let arg = args
                    .get(i as usize - 1)
                    .filter(|a| !a.buffer.is_null())
                    .ok_or(ADMISSION)?;
                Ok(unsafe { (*arg.buffer.cast::<Buffer>()).data.clone() })
            })
            .collect::<Result<_, _>>()?;
        let count = self.buffers.len() as u32;
        let mut set = null_mut();
        if count != 0 {
            let size = PoolSize {
                kind: STORAGE_BUFFER,
                count,
            };
            let pool = DescriptorPoolInfo {
                tag: 33,
                next: null_mut(),
                flags: 0,
                max_sets: 1,
                count: 1,
                sizes: &size,
            };
            unsafe {
                self.descriptors =
                    acquire(ALLOCATION, |out| (a.descriptors)(q, &pool, null_mut(), out))?;
                let info = DescriptorSetInfo {
                    tag: 34,
                    next: null_mut(),
                    pool: self.descriptors,
                    count: 1,
                    layouts: &pipe.set,
                };
                check((a.descriptor_set)(q, &info, &mut set), ALLOCATION)?;
            }
            let buffers: Vec<_> = self.buffers.iter().map(|buf| buf.descriptor()).collect();
            let writes: Vec<_> = pipe
                .bindings
                .iter()
                .zip(&buffers)
                .map(|(&binding, buffer)| DescriptorWrite {
                    tag: 35,
                    next: null_mut(),
                    set,
                    binding,
                    first: 0,
                    count: 1,
                    kind: STORAGE_BUFFER,
                    image: null_mut(),
                    buffer,
                    texel: null_mut(),
                })
                .collect();
            unsafe {
                (a.update)(q, count, writes.as_ptr(), 0, null_mut());
            }
        }
        let cmd = self.begin()?;
        // Queue order alone does not make shader writes visible to a later
        // shader. The host-coherent allocations also need a device->host
        // memory dependency before a successful fence can publish readback.
        let before = MemoryBarrier {
            tag: 46,
            next: null_mut(),
            source: SHADER_READ | SHADER_WRITE,
            dest: SHADER_READ | SHADER_WRITE,
        };
        let after = MemoryBarrier {
            tag: 46,
            next: null_mut(),
            source: SHADER_WRITE,
            dest: HOST_READ,
        };
        let a = &self.queue.api;
        unsafe {
            (a.barrier)(
                cmd,
                COMPUTE_STAGE,
                COMPUTE_STAGE,
                0,
                1,
                &before,
                0,
                null_mut(),
                0,
                null_mut(),
            );
            (a.bind_pipeline)(cmd, 1, pipe.pipe);
            if count != 0 {
                (a.bind_sets)(cmd, 1, pipe.layout, 0, 1, &set, 0, null());
            }
            (a.dispatch)(cmd, gx, gy, 1);
            (a.barrier)(
                cmd,
                COMPUTE_STAGE,
                HOST_STAGE,
                0,
                1,
                &after,
                0,
                null_mut(),
                0,
                null_mut(),
            );
        }
        self.pipe = Some(pipe);
        self.submit(cmd)
    }
    fn metadata(&self, args: &[Argument], lengths: &[i64]) -> Result<Arc<Memory>, i32> {
        let header = args.len() * ARG_BYTES;
        let size = args
            .iter()
            .filter(|a| a.buffer.is_null())
            .fold(header, |n, a| n + (a.extent as usize).next_multiple_of(8));
        let buf = Memory::new(&self.queue, size)?;
        let p = buf.mapped.cast::<u8>();
        let mut offset = header;
        unsafe {
            for (i, arg) in args.iter().enumerate() {
                let entry = p.add(i * ARG_BYTES).cast::<u64>();
                entry.write((lengths[i] as u64).to_le());
                if arg.buffer.is_null() {
                    entry.add(1).write((offset as u64).to_le());
                    std::ptr::copy_nonoverlapping(arg.scalar, p.add(offset), arg.extent as usize);
                    offset += (arg.extent as usize).next_multiple_of(8);
                }
            }
        }
        Ok(buf)
    }
    fn wait(&mut self) -> Result<(), i32> {
        if !self.submitted {
            return Ok(());
        }
        let a = &self.queue.api;
        let result = loop {
            let result = unsafe { (a.wait)(self.queue.raw, 1, &self.fence, 1, u64::MAX) };
            if result != 2 {
                break result;
            } // VK_TIMEOUT is not terminal.
        };
        if result != 0 && result != -4 {
            // VK_ERROR_DEVICE_LOST is terminal.
            let _lock = self.queue.lock.lock().unwrap();
            retire_queue(|| unsafe { (a.idle)(self.queue.queue) });
        }
        self.submitted = false;
        check(result, EXECUTION)?;
        if let Some(read) = self.readback.take() {
            unsafe {
                std::ptr::copy_nonoverlapping(
                    read.source.mapped.cast::<u8>(),
                    read.dest,
                    read.size,
                );
            }
        }
        Ok(())
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        let _ = self.wait();
        let a = &self.queue.api;
        let q = self.queue.raw;
        unsafe {
            if !self.fence.is_null() {
                (a.destroy_fence)(q, self.fence, null_mut());
            }
            if !self.commands.is_null() {
                (a.destroy_command_pool)(q, self.commands, null_mut());
            }
            if !self.descriptors.is_null() {
                (a.destroy_descriptors)(q, self.descriptors, null_mut());
            }
        }
    }
}

struct Device {
    queue: Arc<Queue>,
    shaders: ShaderCache<Arc<Pipeline>>,
}
struct Buffer {
    data: Arc<Memory>,
    count: i64,
    stride: usize,
}
fn result<T>(value: Result<T, i32>, out: *mut i32) -> Id {
    match value {
        Ok(v) => {
            unsafe { *out = OK };
            Box::into_raw(Box::new(v)).cast()
        }
        Err(e) => {
            unsafe { *out = e };
            null_mut()
        }
    }
}
fn extent(count: i64, stride: usize) -> Result<usize, i32> {
    usize::try_from(count)
        .ok()
        .and_then(|n| n.checked_mul(stride))
        .filter(|n| *n <= isize::MAX as usize)
        .ok_or(ADMISSION)
}
fn conforms(dev: &Device, buffer: &Buffer, count: i64) -> bool {
    Arc::ptr_eq(&dev.queue, &buffer.data.queue) && buffer.count == count
}

pub(super) unsafe fn __vero_gpu_open(status: *mut i32) -> Id {
    result(
        Queue::open().map(|queue| Device {
            queue,
            shaders: ShaderCache::new(),
        }),
        status,
    )
}
pub(super) unsafe fn __vero_gpu_buffer(
    dev: Id,
    count: i64,
    stride: usize,
    initial: *const u8,
    mode: i32,
    status: *mut i32,
) -> Id {
    result(
        (|| unsafe {
            let dev = &*dev.cast::<Device>();
            let size = extent(count, stride)?;
            let data = Memory::new(&dev.queue, size)?;
            if size != 0 {
                let dest = data.mapped.cast::<u8>();
                match mode {
                    0 => {}
                    1 => std::ptr::copy_nonoverlapping(initial, dest, size),
                    2 => {
                        for i in 0..count as usize {
                            std::ptr::copy_nonoverlapping(initial, dest.add(i * stride), stride);
                        }
                    }
                    _ => return Err(ADMISSION),
                }
            }
            Ok(Buffer {
                data,
                count,
                stride,
            })
        })(),
        status,
    )
}
pub(super) unsafe fn __vero_gpu_download(
    dev: Id,
    src: Id,
    count: i64,
    dst: *mut u8,
    dst_len: i64,
    status: *mut i32,
) -> Id {
    result(
        (|| unsafe {
            let dev = &*dev.cast::<Device>();
            let src = &*src.cast::<Buffer>();
            if count != dst_len || !conforms(dev, src, count) {
                return Err(ADMISSION);
            }
            let size = extent(count, src.stride)?;
            let mut pending = Pending::new(&dev.queue);
            if size != 0 {
                pending.readback = Some(Readback {
                    source: src.data.clone(),
                    dest: dst,
                    size,
                });
                // A fence-only submission waits for all earlier commands on the
                // queue, including their device-to-host memory dependencies.
                pending.submit(null_mut())?;
            }
            Ok(pending)
        })(),
        status,
    )
}
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn __vero_gpu_submit(
    dev: Id,
    gx: i64,
    gy: i64,
    rows: i64,
    cols: i64,
    raw_args: *const Argument,
    count: usize,
    source: *const u8,
    source_len: usize,
    predicate: *const u8,
    predicate_len: usize,
    partitioned: u64,
    status: *mut i32,
) -> Id {
    result(
        (|| unsafe {
            let dev = &*dev.cast::<Device>();
            let q = &dev.queue;
            let [Ok(gx32), Ok(gy32), Ok(x), Ok(y)] = [gx, gy, cols, rows].map(u32::try_from) else {
                return Err(ADMISSION);
            };
            let threads = x
                .checked_mul(y)
                .filter(|n| (1..=q.invocations).contains(n))
                .ok_or(ADMISSION)?;
            if count > 30
                || x > q.group_size[0]
                || y > q.group_size[1]
                || gx32 > q.groups[0]
                || gy32 > q.groups[1]
            {
                return Err(ADMISSION);
            }
            let lanes = gx
                .checked_mul(gy)
                .and_then(|n| n.checked_mul(i64::from(threads)))
                .ok_or(ADMISSION)?;
            let args = std::slice::from_raw_parts(raw_args, count);
            let mut lengths = [0_i64; 30];
            for (i, arg) in args.iter().enumerate() {
                if arg.buffer.is_null() {
                    if !(1..=4096).contains(&arg.extent) || arg.scalar.is_null() {
                        return Err(ADMISSION);
                    }
                } else {
                    let buf = &*arg.buffer.cast::<Buffer>();
                    if !conforms(dev, buf, arg.extent)
                        || (lanes == 0 && arg.extent != 0 && partitioned & (1 << i) != 0)
                    {
                        return Err(ADMISSION);
                    }
                    lengths[i] = arg.extent;
                }
            }
            let mut pred = std::slice::from_raw_parts(predicate, predicate_len);
            if evaluate(&mut pred, [gx, gy], &lengths, true, 0) != Some(1) || !pred.is_empty() {
                return Err(ADMISSION);
            }
            let mut pending = Pending::new(&dev.queue);
            if lanes != 0 {
                let source = std::slice::from_raw_parts(source, source_len);
                let shape = [x, y, 1];
                let pipe = dev
                    .shaders
                    .pipeline(source, || Pipeline::compile(q, source, shape))?;
                if pipe.shape != shape {
                    return Err(ADMISSION);
                }
                pending.dispatch(pipe, args, &lengths, gx32, gy32)?;
            }
            Ok(pending)
        })(),
        status,
    )
}
pub(super) unsafe fn __vero_gpu_wait(value: Id) -> i32 {
    let mut value = unsafe { Box::from_raw(value.cast::<Pending>()) };
    value.wait().map_or_else(|e| e, |()| OK)
}
pub(super) unsafe fn __vero_gpu_drop(value: Id, kind: i32) {
    unsafe {
        match kind {
            0 => drop(Box::from_raw(value.cast::<Device>())),
            1 => drop(Box::from_raw(value.cast::<Buffer>())),
            2 => drop(Box::from_raw(value.cast::<Pending>())),
            _ => unreachable!(),
        }
    }
}
