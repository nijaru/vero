//! The native GPU ABI. Generated code owns the typed values and their lexical
//! loans; lexical registrations own commands independently of observers.
#[repr(C)]
#[derive(Clone, Copy)]
struct Argument {
    buffer: *mut std::ffi::c_void,
    scalar: *const u8,
    extent: i64, // elements for a buffer; bytes for an inline scalar
}

const UNAVAILABLE: i32 = 0;
const OK: i32 = -1;
const ALLOCATION: i32 = 1;
const ADMISSION: i32 = 2;
const EXECUTION: i32 = 3;

use std::ffi::c_void;
use std::ptr::{null, null_mut};
type Id = *mut c_void;

#[path = "gpu_abi.rs"]
mod gpu_abi;

// Reuse the pipeline across the passes of a reduction and consecutive
// submits of the same specialization. Tickets retain in-flight pipelines.
#[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
struct ShaderCache<T>(std::sync::Mutex<Option<(Vec<u8>, T)>>);

#[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
impl<T: Clone> ShaderCache<T> {
    fn new() -> Self {
        Self(std::sync::Mutex::new(None))
    }

    fn pipeline(&self, source: &[u8], compile: impl FnOnce() -> Result<T, i32>) -> Result<T, i32> {
        let mut cache = self.0.lock().unwrap();
        if let Some((key, shader)) = &*cache
            && key == source
        {
            return Ok(shader.clone());
        }
        let mut key = Vec::new();
        key.try_reserve_exact(source.len())
            .map_err(|_| ALLOCATION)?;
        key.extend_from_slice(source);
        let shader = compile()?;
        *cache = Some((key, shader.clone()));
        Ok(shader)
    }
}

// Arguments and artifacts are borrowed only for admission; each backend
// retains everything the device will need after submit returns.
#[repr(C)]
struct Artifacts {
    cuda_src: *const u8, // MSL instead on Apple targets
    cuda_len: usize,
    spirv_bytes: *const u8,
    spirv_len: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    #[cfg(target_os = "linux")]
    Cuda = 1,
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    Metal = 2,
    #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
    Vulkan = 3,
    #[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
    Unsupported = 4,
}

macro_rules! dispatch {
    ($backend:expr, $op:ident ($($arg:expr),* $(,)?)) => {
        match $backend {
            #[cfg(target_os = "linux")]
            Backend::Cuda => cuda::$op($($arg),*),
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            Backend::Metal => metal::$op($($arg),*),
            #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
            Backend::Vulkan => vulkan::$op($($arg),*),
            #[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
            Backend::Unsupported => platform::$op($($arg),*),
        }
    };
}

include!("runtime_retirement.rs");

struct Handle {
    backend: Backend,
    raw: Id,
    stride: Option<usize>,
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            dispatch!(
                self.backend,
                __vero_gpu_drop(self.raw, i32::from(self.stride.is_some()))
            )
        }
    }
}

fn wrap(backend: Backend, raw: Id, stride: Option<usize>) -> Id {
    if raw.is_null() {
        return raw;
    }
    Arc::into_raw(Arc::new(Handle {
        backend,
        raw,
        stride,
    }))
    .cast_mut()
    .cast()
}

fn open_backend(backend: Backend, status: &mut i32) -> Id {
    let raw = unsafe { dispatch!(backend, __vero_gpu_open(status)) };
    wrap(backend, raw, None)
}

fn open_selected(status: &mut i32) -> Id {
    let selection = std::env::var_os("VERO_GPU_BACKEND");
    let selection = selection
        .as_deref()
        .unwrap_or_else(|| std::ffi::OsStr::new("auto"));
    let backend = match selection.to_str() {
        #[cfg(target_os = "linux")]
        Some("cuda") => Backend::Cuda,
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        Some("metal") => Backend::Metal,
        #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
        Some("vulkan") => Backend::Vulkan,
        Some("auto") => {
            #[cfg(target_os = "linux")]
            {
                let raw = open_backend(Backend::Cuda, status);
                if !raw.is_null() {
                    return raw;
                }
                Backend::Vulkan
            }
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            {
                Backend::Metal
            }
            #[cfg(not(any(
                target_os = "linux",
                all(target_os = "macos", target_arch = "aarch64")
            )))]
            {
                Backend::Unsupported
            }
        }
        _ => {
            *status = UNAVAILABLE;
            return null_mut();
        }
    };
    open_backend(backend, status)
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_open(status: *mut i32) -> Id {
    if let Some(init) = vero_hosted::qualification::GPU_PROBE_INIT.get() {
        static INIT: std::sync::Once = std::sync::Once::new();
        INIT.call_once(*init);
    }
    open_selected(unsafe { &mut *status })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_buffer(
    dev: Id,
    len: i64,
    stride: usize,
    data: *const u8,
    mode: i32,
    status: *mut i32,
) -> Id {
    unsafe {
        let dev = &*dev.cast::<Handle>();
        let raw = dispatch!(
            dev.backend,
            __vero_gpu_buffer(dev.raw, len, stride, data, mode, status)
        );
        wrap(dev.backend, raw, Some(stride))
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_download(
    dev: Id,
    src: Id,
    count: i64,
    dst: *mut u8,
    dst_len: i64,
    head: *mut Id,
    status: *mut i32,
) -> Id {
    unsafe {
        let dev = &*dev.cast::<Handle>();
        let src = &*src.cast::<Handle>();
        if dev.backend != src.backend || count != dst_len || count < 0 {
            *status = ADMISSION;
            return null_mut();
        }
        let mut read = 0;
        let mut stage = None;
        let mut publish = false;
        let mut refuse = false;
        if let Some(lock) = probe() {
            let mut p = lock.lock().unwrap();
            p.reads += 1;
            read = p.reads;
            refuse = read == 2 && p.fault == "refuse:2";
            let hold = p.hold.filter(|_| read == 1).map(|(phase, _)| phase);
            publish = hold == Some("publish");
            if publish || p.fault == format!("late:{read}") {
                let Some(size) = (count as usize).checked_mul(src.stride.unwrap()) else {
                    *status = ADMISSION;
                    return null_mut();
                };
                stage = Some(Publication {
                    bytes: vec![0; size],
                    destination: dst,
                });
            }
            if hold == Some("hardware") {
                let retain = |h: &Handle| {
                    Arc::increment_strong_count(h);
                    Arc::from_raw(h)
                };
                let target = stage.as_mut().map_or(dst, |s| s.bytes.as_mut_ptr());
                let work = Work::Deferred(retain(dev), retain(src), count, target);
                *status = OK;
                drop(p);
                return register(head, dev.backend, read, stage, || Some(work));
            }
        }
        let target = stage.as_mut().map_or(dst, |s| s.bytes.as_mut_ptr());
        register(head, dev.backend, read, stage, || {
            if refuse {
                *status = ADMISSION;
                probe()
                    .unwrap()
                    .lock()
                    .unwrap()
                    .hit(format!("refuse:{read}"));
                return None;
            }
            let raw = dispatch!(
                dev.backend,
                __vero_gpu_download(dev.raw, src.raw, count, target, dst_len, status)
            );
            if raw.is_null() {
                return None;
            }
            if let Some(p) = probe() {
                p.lock().unwrap().copies += 1;
            }
            Some(if publish {
                Work::Quiescent(dispatch!(dev.backend, __vero_gpu_wait(raw)))
            } else {
                Work::Submitted(raw)
            })
        })
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_submit(
    dev: Id,
    gx: i64,
    gy: i64,
    rows: i64,
    cols: i64,
    args: *const Argument,
    count: usize,
    artifacts: *const Artifacts,
    predicate: *const u8,
    predicate_len: usize,
    partitioned: u64,
    required: u32,
    head: *mut Id,
    status: *mut i32,
) -> Id {
    unsafe {
        let dev = &*dev.cast::<Handle>();
        let artifacts = &*artifacts;
        let (source, source_len) = match dev.backend {
            #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
            Backend::Vulkan => (artifacts.spirv_bytes, artifacts.spirv_len),
            _ => (artifacts.cuda_src, artifacts.cuda_len),
        };
        // These are guarantees of the selected code generator + runtime,
        // not just the device's native float mode. New backends opt in.
        let mut available = match dev.backend {
            #[cfg(target_os = "linux")]
            Backend::Cuda => gpu_abi::STRICT_F32, // --fmad=false --ftz=false
            #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
            Backend::Metal => gpu_abi::STRICT_F32, // safe math + software underflow
            #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
            Backend::Vulkan => gpu_abi::STRICT_F32, // SPIR-V integer significands
            #[cfg(not(any(
                target_os = "linux",
                all(target_os = "macos", target_arch = "aarch64")
            )))]
            Backend::Unsupported => 0,
        };
        if let Some(lock) = probe() {
            let mut p = lock.lock().unwrap();
            p.attempts += 1;
            if p.attempts == 1 && p.fault == "strict:1" {
                available &= !gpu_abi::GRADUAL_F32;
                if required & !available != 0 {
                    let submitted = p.kernels;
                    p.hit(format!("strict:1 submissions={submitted}"));
                }
            }
        }
        if source_len == 0 || count > 30 || required & !available != 0 {
            *status = ADMISSION;
            return null_mut();
        }
        let mut raw_args = [Argument {
            buffer: null_mut(),
            scalar: null(),
            extent: 0,
        }; 30];
        for (raw, arg) in raw_args
            .iter_mut()
            .zip(std::slice::from_raw_parts(args, count))
        {
            *raw = *arg;
            if !arg.buffer.is_null() {
                let buffer = &*arg.buffer.cast::<Handle>();
                if dev.backend != buffer.backend {
                    *status = ADMISSION;
                    return null_mut();
                }
                raw.buffer = buffer.raw;
            }
        }
        register(head, dev.backend, 0, None, || {
            let raw = dispatch!(
                dev.backend,
                __vero_gpu_submit(
                    dev.raw,
                    gx,
                    gy,
                    rows,
                    cols,
                    raw_args.as_ptr(),
                    count,
                    source,
                    source_len,
                    predicate,
                    predicate_len,
                    partitioned,
                    status
                )
            );
            if raw.is_null() {
                return None;
            }
            if let Some(p) = probe() {
                p.lock().unwrap().kernels += 1;
            }
            Some(Work::Submitted(raw))
        })
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_wait(value: Id) -> i32 {
    unsafe {
        let node = Arc::from_raw(value.cast::<Registration>());
        retire(&node, "wait")
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_drop(value: Id, kind: i32) {
    // Tag 2 is only the observer; the registration outlives it.
    if !value.is_null() {
        unsafe {
            if kind == 2 {
                drop(Arc::from_raw(value.cast::<Registration>()));
            } else {
                drop(Arc::from_raw(value.cast::<Handle>()));
            }
        }
    }
}

struct Resource(Id, i32);
impl Drop for Resource {
    fn drop(&mut self) {
        unsafe { __vero_gpu_drop(self.0, self.1) }
    }
}

fn status(code: i32) -> Result<(), i32> {
    if code == OK { Ok(()) } else { Err(code) }
}

#[unsafe(no_mangle)]
extern "C" fn __vero_gpu_discover() -> u64 {
    let mut code = UNAVAILABLE;
    let handle = open_selected(&mut code);
    if handle.is_null() {
        return 0;
    }
    let resource = Resource(handle, 0);
    unsafe { (*resource.0.cast::<Handle>()).backend as u64 }
}

#[derive(Clone, Copy)]
#[repr(i32)]
enum ComputeStatus {
    Ok = -1,
    Allocation = 0,
    Unavailable = 1,
    Execution = 2,
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __vero_gpu_compute(
    selector: u64,
    kind: u32, // 0: map, 1: reduce, 2: histogram
    input: *const u8,
    len: i64,
    input_stride: usize,
    output: *mut u8,
    output_stride: usize,
    seed: *const u8,
    captures: *const Argument,
    capture_count: usize,
    artifacts: *const Artifacts,
    required: u32,
) -> i32 {
    let backend = match selector {
        #[cfg(target_os = "linux")]
        1 => Backend::Cuda,
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        2 => Backend::Metal,
        #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
        3 => Backend::Vulkan,
        #[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
        4 => Backend::Unsupported,
        _ => return ComputeStatus::Unavailable as i32,
    };
    let run = || -> Result<(), i32> {
        let mut code = UNAVAILABLE;
        let handle = open_backend(backend, &mut code);
        status(code)?;
        let dev = Resource(handle, 0);
        if kind == 1 && len == 0 {
            unsafe {
                std::ptr::copy_nonoverlapping(seed, output, output_stride);
            }
            return Ok(());
        }
        if kind == 0 && len == 0 {
            return Ok(());
        }
        if kind == 2 && len == 0 {
            unsafe {
                output.write_bytes(0, 256 * output_stride);
            }
            return Ok(());
        }
        let max_captures = if kind == 1 { 24 } else { 28 };
        if capture_count > max_captures {
            return Err(ADMISSION);
        }
        let captures = unsafe { std::slice::from_raw_parts(captures, capture_count) };
        let make = |n, stride, data, mode| -> Result<Resource, i32> {
            let mut code = ADMISSION;
            let buf = unsafe { __vero_gpu_buffer(dev.0, n, stride, data, mode, &mut code) };
            status(code)?;
            Ok(Resource(buf, 1))
        };
        let uploaded = make(len, input_stride, input, 1)?;
        let out_len = match kind {
            0 => len,
            1 => 1,
            2 => 256,
            _ => return Err(ADMISSION),
        };
        let result = make(out_len, output_stride, null(), 0)?;
        // Lengths are nonnegative; round in unsigned arithmetic without overflow.
        let ceil = |n: i64, d: i64| (n as u64).div_ceil(d as u64) as i64;
        let width = match backend {
            #[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
            Backend::Vulkan => i64::from(gpu_abi::VULKAN_COMPUTE_WIDTH),
            _ => 256,
        };
        let submit = |jobs: i64, chunk: i64, args: &[Argument]| {
            const ALWAYS: [u8; 9] = [0, 1, 0, 0, 0, 0, 0, 0, 0];
            let gx = ceil(jobs, chunk).min(65535);
            let mut code = ADMISSION;
            let ticket = unsafe {
                __vero_gpu_submit(
                    dev.0,
                    gx,
                    1,
                    1,
                    width,
                    args.as_ptr(),
                    args.len(),
                    artifacts,
                    ALWAYS.as_ptr(),
                    ALWAYS.len(),
                    0,
                    required,
                    null_mut(),
                    &mut code,
                )
            };
            status(code)?;
            status(unsafe { __vero_gpu_wait(ticket) })
        };
        let buffer = |buf: &Resource, extent| Argument {
            buffer: buf.0,
            scalar: null(),
            extent,
        };
        let scalar = |ptr, extent| Argument {
            buffer: null_mut(),
            scalar: ptr,
            extent,
        };
        if kind == 1 {
            let capacity = ceil(len, 2);
            // Two disjoint scratch buffers, no read/write alias between
            // threads in a pass. The first pass maps only to partials.
            let a = (capacity > 1)
                .then(|| make(capacity, output_stride, null(), 0))
                .transpose()?;
            let b_capacity = ceil(capacity, 2);
            let b = (b_capacity > 1)
                .then(|| make(b_capacity, output_stride, null(), 0))
                .transpose()?;
            let mut previous = buffer(&result, 1); // not read by the first pass
            let mut count = len;
            let mut first = true;
            let mut even = true;
            loop {
                let pairs = ceil(count, 2);
                let last = pairs == 1;
                let dst = if last {
                    buffer(&result, 1)
                } else if even {
                    buffer(a.as_ref().unwrap(), capacity)
                } else {
                    buffer(b.as_ref().unwrap(), b_capacity)
                };
                let stage = u32::from(first) | (u32::from(last) << 1);
                let mut args = [scalar(null(), 0); 30];
                args[..6].copy_from_slice(&[
                    buffer(&uploaded, len),
                    dst,
                    previous,
                    scalar((&raw const count).cast(), 8),
                    scalar((&raw const stage).cast(), 4),
                    scalar(seed, output_stride as i64),
                ]);
                args[6..6 + captures.len()].copy_from_slice(captures);
                submit(pairs, width, &args[..6 + captures.len()])?;
                if last {
                    break;
                }
                previous = dst;
                first = false;
                even = !even;
                count = pairs;
            }
        } else {
            let mut args = [scalar(null(), 0); 30];
            args[0] = buffer(&uploaded, len);
            args[1] = buffer(&result, out_len);
            args[2..2 + captures.len()].copy_from_slice(captures);
            submit(
                len,
                if kind == 2 { 2048 } else { width },
                &args[..2 + captures.len()],
            )?;
        }
        let mut code = ADMISSION;
        let ticket = unsafe {
            __vero_gpu_download(
                dev.0,
                result.0,
                out_len,
                output,
                out_len,
                null_mut(),
                &mut code,
            )
        };
        status(code)?;
        status(unsafe { __vero_gpu_wait(ticket) })
    };
    (match run() {
        Ok(()) => ComputeStatus::Ok,
        Err(ALLOCATION) => ComputeStatus::Allocation,
        Err(UNAVAILABLE) => ComputeStatus::Unavailable,
        Err(_) => ComputeStatus::Execution,
    }) as i32
}

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod metal {
    use super::{ADMISSION, ALLOCATION, Argument, EXECUTION, Id, OK, ShaderCache, evaluate};
    use std::ffi::{CStr, c_char};
    use std::ptr::{null, null_mut};

    #[cfg_attr(test, link(name = "objc"))]
    unsafe extern "C" {
        fn objc_msgSend();
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Id;
        fn objc_retain(obj: Id) -> Id;
        fn objc_release(obj: Id);
        fn objc_autoreleasePoolPush() -> Id;
        fn objc_autoreleasePoolPop(pool: Id);
        fn MTLCreateSystemDefaultDevice() -> Id;
    }

    // Each invocation supplies the SDK's exact return and argument ABI. In
    // particular MTLSize is a three-NSUInteger struct, not three arguments.
    macro_rules! send {
        ($obj:expr, $sel:literal, $ret:ty $(, $arg:expr => $typ:ty)*) => {{
            let f: unsafe extern "C" fn(Id, Id $(, $typ)*) -> $ret =
                std::mem::transmute(objc_msgSend as *const ());
            f($obj, sel_registerName($sel.as_ptr()) $(, $arg)*)
        }};
    }

    struct Object(Id);
    impl Object {
        fn new(id: Id) -> Option<Self> {
            (!id.is_null()).then_some(Self(id))
        }
        fn get(&self) -> Id {
            self.0
        }
    }
    impl Clone for Object {
        fn clone(&self) -> Self {
            Self(unsafe { objc_retain(self.0) })
        }
    }
    impl Drop for Object {
        fn drop(&mut self) {
            unsafe { objc_release(self.0) }
        }
    }
    struct Pool(Id);
    impl Pool {
        fn enter() -> Self {
            Self(unsafe { objc_autoreleasePoolPush() })
        }
    }
    impl Drop for Pool {
        fn drop(&mut self) {
            unsafe { objc_autoreleasePoolPop(self.0) }
        }
    }

    struct Device {
        metal: Object,
        queue: Object,
        shaders: ShaderCache<Object>,
    }
    struct Buffer {
        metal: Object,
        queue: Object,
        elements: i64,
        stride: usize,
    }
    struct Readback {
        staging: Object,
        dst: *mut u8,
        bytes: usize,
    }
    struct Completion {
        command: Option<Object>,
        readback: Option<Readback>,
        _pipeline: Option<Object>,
    }

    impl Completion {
        fn wait(&mut self) -> i32 {
            if let Some(command) = self.command.take() {
                let _pool = Pool::enter();
                unsafe {
                    send!(command.get(), c"waitUntilCompleted", ());
                    // MTLCommandBufferStatusCompleted. Error is also terminal,
                    // but cannot publish bytes from an unsuccessful readback.
                    if send!(command.get(), c"status", usize) != 4 {
                        return EXECUTION;
                    }
                    if let Some(readback) = self.readback.take() {
                        let data = send!(readback.staging.get(), c"contents", *const u8);
                        std::ptr::copy_nonoverlapping(data, readback.dst, readback.bytes);
                    }
                }
            }
            OK
        }
    }
    impl Drop for Completion {
        fn drop(&mut self) {
            self.wait();
        }
    }

    fn result<T>(result: Result<T, i32>, status: *mut i32) -> Id {
        match result {
            Ok(value) => {
                unsafe { *status = OK };
                Box::into_raw(Box::new(value)).cast()
            }
            Err(error) => {
                unsafe { *status = error };
                null_mut()
            }
        }
    }

    pub(super) unsafe fn __vero_gpu_open(status: *mut i32) -> Id {
        let _pool = Pool::enter();
        result(
            (|| unsafe {
                let metal =
                    Object::new(MTLCreateSystemDefaultDevice()).ok_or(super::UNAVAILABLE)?;
                let queue = Object::new(send!(metal.get(), c"newCommandQueue", Id))
                    .ok_or(super::UNAVAILABLE)?;
                if let Some(probe) = super::probe() {
                    let name = send!(metal.get(), c"name", Id);
                    let name =
                        CStr::from_ptr(send!(name, c"UTF8String", *const c_char)).to_string_lossy();
                    let unified = send!(metal.get(), c"hasUnifiedMemory", bool);
                    let kind = if unified { "integrated" } else { "discrete" };
                    probe.lock().unwrap().device(format!("metal {kind} {name}"));
                }
                Ok(Device {
                    metal,
                    queue,
                    shaders: ShaderCache::new(),
                })
            })(),
            status,
        )
    }

    fn bytes(elements: i64, stride: usize) -> Option<usize> {
        usize::try_from(elements)
            .ok()?
            .checked_mul(stride)
            .filter(|n| *n <= isize::MAX as usize)
    }

    fn copy_capacity(bytes: usize) -> Option<usize> {
        // Use aligned offsets and extents for Metal blits, even for u8 or
        // odd-length u16 buffers. Padding never reaches a typed host value.
        Some(bytes.checked_add(3)? & !3)
    }

    unsafe fn buffer(dev: &Device, count: usize) -> Result<Object, i32> {
        let count = copy_capacity(count).ok_or(ALLOCATION)?;
        unsafe {
            if count > send!(dev.metal.get(), c"maxBufferLength", usize) {
                return Err(ALLOCATION);
            }
            // Shared storage on Apple Silicon. Metal rejects zero-byte buffers;
            // the descriptor still describes precisely zero logical elements.
            Object::new(send!(dev.metal.get(), c"newBufferWithLength:options:", Id,
                count.max(1) => usize, 0 => usize))
            .ok_or(ALLOCATION)
        }
    }

    pub(super) unsafe fn __vero_gpu_buffer(
        dev: Id,
        elements: i64,
        stride: usize,
        initial: *const u8,
        mode: i32,
        status: *mut i32,
    ) -> Id {
        let _pool = Pool::enter();
        result(
            (|| unsafe {
                let dev = &*dev.cast::<Device>();
                let size = bytes(elements, stride).ok_or(ADMISSION)?;
                let metal = buffer(dev, size)?;
                let data = send!(metal.get(), c"contents", *mut u8);
                if size != 0 {
                    match mode {
                        0 => data.write_bytes(0, size),
                        1 => std::ptr::copy_nonoverlapping(initial, data, size),
                        2 => {
                            for i in 0..elements as usize {
                                std::ptr::copy_nonoverlapping(
                                    initial,
                                    data.add(i * stride),
                                    stride,
                                );
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                let queue = Object(objc_retain(dev.queue.get()));
                Ok(Buffer {
                    metal,
                    queue,
                    elements,
                    stride,
                })
            })(),
            status,
        )
    }

    fn conforms(dev: &Device, buffer: &Buffer, extent: i64) -> bool {
        dev.queue.get() == buffer.queue.get() && extent == buffer.elements
    }

    pub(super) unsafe fn __vero_gpu_download(
        dev: Id,
        src: Id,
        count: i64,
        dst: *mut u8,
        dst_len: i64,
        status: *mut i32,
    ) -> Id {
        let _pool = Pool::enter();
        result(
            (|| unsafe {
                let dev = &*dev.cast::<Device>();
                let src = &*src.cast::<Buffer>();
                if count != dst_len || !conforms(dev, src, count) {
                    return Err(ADMISSION);
                }
                let size = bytes(count, src.stride).ok_or(ADMISSION)?;
                if size == 0 {
                    return Ok(Completion {
                        command: None,
                        readback: None,
                        _pipeline: None,
                    });
                }
                let staging = buffer(dev, size)?;
                let capacity = copy_capacity(size).ok_or(ADMISSION)?;
                let cmd = send!(dev.queue.get(), c"commandBuffer", Id);
                if cmd.is_null() {
                    return Err(ADMISSION);
                }
                let enc = send!(cmd, c"blitCommandEncoder", Id);
                if enc.is_null() {
                    return Err(ADMISSION);
                }
                send!(enc, c"copyFromBuffer:sourceOffset:toBuffer:destinationOffset:size:", (),
                src.metal.get() => Id, 0 => usize, staging.get() => Id, 0 => usize, capacity => usize);
                send!(enc, c"endEncoding", ());
                let command = Object(objc_retain(cmd));
                send!(cmd, c"commit", ());
                Ok(Completion {
                    command: Some(command),
                    readback: Some(Readback {
                        staging,
                        dst,
                        bytes: size,
                    }),
                    _pipeline: None,
                })
            })(),
            status,
        )
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Size {
        width: usize,
        height: usize,
        depth: usize,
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
        let _pool = Pool::enter();
        result(
            (|| unsafe {
                let dev = &*dev.cast::<Device>();
                let args = std::slice::from_raw_parts(raw_args, count);
                let group = Size {
                    width: usize::try_from(gx).map_err(|_| ADMISSION)?,
                    height: usize::try_from(gy).map_err(|_| ADMISSION)?,
                    depth: 1,
                };
                let block = Size {
                    width: usize::try_from(cols).map_err(|_| ADMISSION)?,
                    height: usize::try_from(rows).map_err(|_| ADMISSION)?,
                    depth: 1,
                };
                let threads = block
                    .height
                    .checked_mul(block.width)
                    .filter(|n| *n > 0)
                    .ok_or(ADMISSION)?;
                let limit = send!(dev.metal.get(), c"maxThreadsPerThreadgroup", Size);
                if group.width > u32::MAX as usize
                    || group.height > u32::MAX as usize
                    || block.width > limit.width
                    || block.height > limit.height
                    || count > 30
                {
                    return Err(ADMISSION);
                }
                let lanes = group
                    .width
                    .checked_mul(group.height)
                    .and_then(|n| n.checked_mul(threads))
                    .filter(|n| *n <= i64::MAX as usize)
                    .ok_or(ADMISSION)?;
                let mut lengths = [0_i64; 31];
                for (i, a) in args.iter().enumerate() {
                    if !a.buffer.is_null() {
                        if !conforms(dev, &*a.buffer.cast::<Buffer>(), a.extent) {
                            return Err(ADMISSION);
                        }
                        if lanes == 0 && a.extent != 0 && (partitioned & (1 << i)) != 0 {
                            return Err(ADMISSION);
                        }
                        lengths[i] = a.extent;
                    } else if !(1..=4096).contains(&a.extent) {
                        return Err(ADMISSION);
                    }
                }
                let mut predicate = std::slice::from_raw_parts(predicate, predicate_len);
                if evaluate(&mut predicate, [gx, gy], &lengths, true, 0) != Some(1)
                    || !predicate.is_empty()
                {
                    return Err(ADMISSION);
                }
                // Empty (but admitted) work executes no threads.
                if lanes == 0 {
                    return Ok(Completion {
                        command: None,
                        readback: None,
                        _pipeline: None,
                    });
                }

                let source = std::slice::from_raw_parts(source, source_len);
                let pipe = dev
                    .shaders
                    .pipeline(source, || compile(&dev.metal, source))?;
                if threads > send!(pipe.get(), c"maxTotalThreadsPerThreadgroup", usize) {
                    return Err(ADMISSION);
                }
                let cmd = send!(dev.queue.get(), c"commandBuffer", Id);
                if cmd.is_null() {
                    return Err(ADMISSION);
                }
                let enc = send!(cmd, c"computeCommandEncoder", Id);
                if enc.is_null() {
                    return Err(ADMISSION);
                }
                send!(enc, c"setComputePipelineState:", (), pipe.get() => Id);
                send!(enc, c"setBytes:length:atIndex:", (), lengths.as_ptr().cast() => *const u8, count.max(1)*8 => usize, 0 => usize);
                for (i, a) in args.iter().enumerate() {
                    if a.buffer.is_null() {
                        send!(enc, c"setBytes:length:atIndex:", (), a.scalar => *const u8, a.extent as usize => usize, i + 1 => usize);
                    } else {
                        let buf = &*a.buffer.cast::<Buffer>();
                        send!(enc, c"setBuffer:offset:atIndex:", (), buf.metal.get() => Id, 0 => usize, i + 1 => usize);
                    }
                }
                send!(enc, c"dispatchThreadgroups:threadsPerThreadgroup:", (), group => Size, block => Size);
                send!(enc, c"endEncoding", ());
                let command = Object(objc_retain(cmd));
                send!(cmd, c"commit", ());
                Ok(Completion {
                    command: Some(command),
                    readback: None,
                    _pipeline: Some(pipe),
                })
            })(),
            status,
        )
    }

    fn compile(device: &Object, source: &[u8]) -> Result<Object, i32> {
        unsafe {
            let string = objc_getClass(c"NSString".as_ptr());
            let src = send!(string, c"alloc", Id);
            let src = Object::new(send!(src, c"initWithBytes:length:encoding:", Id,
                source.as_ptr() => *const u8, source.len() => usize, 4 => usize))
            .ok_or(ADMISSION)?;
            let opts = Object::new(send!(
                objc_getClass(c"MTLCompileOptions".as_ptr()),
                c"new",
                Id
            ))
            .ok_or(ADMISSION)?;
            send!(opts.get(), c"setFastMathEnabled:", (), false => bool);
            if send!(opts.get(), c"respondsToSelector:", bool, sel_registerName(c"setMathMode:".as_ptr()) => Id)
            {
                send!(opts.get(), c"setMathMode:", (), 0 => isize); // MTLMathModeSafe
                send!(opts.get(), c"setMathFloatingPointFunctions:", (), 1 => isize); // Precise
            }
            let mut error = null_mut();
            let lib = Object::new(
                send!(device.get(), c"newLibraryWithSource:options:error:", Id,
                src.get() => Id, opts.get() => Id, &mut error => *mut Id),
            )
            .ok_or_else(|| metal_error(error))?;
            let name = send!(string, c"stringWithUTF8String:", Id, c"vero_kernel".as_ptr() => *const c_char);
            let fun = Object::new(send!(lib.get(), c"newFunctionWithName:", Id, name => Id))
                .ok_or(ADMISSION)?;
            Object::new(
                send!(device.get(), c"newComputePipelineStateWithFunction:error:", Id,
                fun.get() => Id, &mut error => *mut Id),
            )
            .ok_or_else(|| metal_error(error))
        }
    }

    unsafe fn metal_error(error: Id) -> i32 {
        if !error.is_null() && std::env::var_os("VERO_METAL_DIAGNOSTICS").is_some() {
            unsafe {
                let desc = send!(error, c"localizedDescription", Id);
                let utf = send!(desc, c"UTF8String", *const c_char);
                if utf != null() {
                    eprintln!("Metal: {}", CStr::from_ptr(utf).to_string_lossy());
                }
            }
        }
        ADMISSION
    }

    pub(super) unsafe fn __vero_gpu_wait(value: Id) -> i32 {
        let mut ticket = unsafe { Box::from_raw(value.cast::<Completion>()) };
        ticket.wait()
    }

    pub(super) unsafe fn __vero_gpu_drop(value: Id, kind: i32) {
        if value.is_null() {
            return;
        }
        unsafe {
            match kind {
                0 => drop(Box::from_raw(value.cast::<Device>())),
                1 => drop(Box::from_raw(value.cast::<Buffer>())),
                2 => drop(Box::from_raw(value.cast::<Completion>())),
                _ => unreachable!(),
            }
        }
    }
}

// Prefix encoding of the checked admission tree. Inactive operands are
// traversed without doing checked arithmetic, preserving short circuit.
#[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
fn evaluate(
    code: &mut &[u8],
    groups: [i64; 2],
    lengths: &[i64],
    active: bool,
    depth: usize,
) -> Option<i64> {
    if depth > 128 {
        return None;
    }
    let (&op, rest) = code.split_first()?;
    *code = rest;
    let child = |code: &mut &[u8], active| evaluate(code, groups, lengths, active, depth + 1);
    match op {
        0 => {
            let (bytes, rest) = code.split_first_chunk::<8>()?;
            *code = rest;
            Some(i64::from_le_bytes(*bytes))
        }
        1 | 2 => Some(groups[(op - 1) as usize]),
        3 => {
            let (&i, rest) = code.split_first()?;
            *code = rest;
            lengths.get(i as usize).copied()
        }
        4 => Some((child(code, active)? == 0).into()),
        5..=17 => {
            let a = child(code, active)?;
            let b = child(
                code,
                active && !((op == 16 && a == 0) || (op == 17 && a != 0)),
            )?;
            if !active {
                return Some(0);
            }
            match op {
                5 => a.checked_add(b),
                6 => a.checked_sub(b),
                7 => a.checked_mul(b),
                8 => a.checked_div(b),
                9 => a.checked_rem(b),
                10 => Some((a == b).into()),
                11 => Some((a != b).into()),
                12 => Some((a < b).into()),
                13 => Some((a <= b).into()),
                14 => Some((a > b).into()),
                15 => Some((a >= b).into()),
                16 => Some((a != 0 && b != 0).into()),
                17 => Some((a != 0 || b != 0).into()),
                _ => unreachable!(),
            }
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
#[path = "runtime_cuda.rs"]
mod cuda;

#[cfg(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64")))]
#[path = "runtime_vulkan.rs"]
mod vulkan;

#[cfg(not(any(target_os = "linux", all(target_os = "macos", target_arch = "aarch64"))))]
mod platform {
    use super::Argument;
    use std::ffi::c_void;
    type Id = *mut c_void;

    unsafe fn unavailable(status: *mut i32) -> Id {
        unsafe { *status = super::UNAVAILABLE };
        std::ptr::null_mut()
    }
    pub(super) unsafe fn __vero_gpu_open(status: *mut i32) -> Id {
        unsafe { unavailable(status) }
    }
    pub(super) unsafe fn __vero_gpu_buffer(
        _: Id,
        _: i64,
        _: usize,
        _: *const u8,
        _: i32,
        status: *mut i32,
    ) -> Id {
        unsafe { unavailable(status) }
    }
    pub(super) unsafe fn __vero_gpu_download(
        _: Id,
        _: Id,
        _: i64,
        _: *mut u8,
        _: i64,
        status: *mut i32,
    ) -> Id {
        unsafe { unavailable(status) }
    }
    pub(super) unsafe fn __vero_gpu_submit(
        _: Id,
        _: i64,
        _: i64,
        _: i64,
        _: i64,
        _: *const Argument,
        _: usize,
        _: *const u8,
        _: usize,
        _: *const u8,
        _: usize,
        _: u64,
        status: *mut i32,
    ) -> Id {
        unsafe { unavailable(status) }
    }
    pub(super) unsafe fn __vero_gpu_wait(_: Id) -> i32 {
        super::UNAVAILABLE
    }
    pub(super) unsafe fn __vero_gpu_drop(_: Id, _: i32) {}
}
