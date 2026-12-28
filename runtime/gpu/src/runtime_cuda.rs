//! Linux implementation of the native GPU ABI. The only linked API is dlopen;
//! both the driver and runtime compiler are optional, process-local libraries.
use super::{
    ADMISSION, ALLOCATION, Argument, EXECUTION, Id, OK, ShaderCache, UNAVAILABLE, evaluate,
};
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::{null, null_mut};
use std::sync::{Arc, OnceLock};

type DevicePtr = u64;
type Code = c_int;

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> Id;
    fn dlsym(handle: Id, name: *const c_char) -> Id;
    fn dlclose(handle: Id) -> c_int;
}

struct Library(Id);
// dlopen handles can be resolved and used from any Linux thread.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}
impl Library {
    fn open(names: &[&CStr]) -> Option<Self> {
        names.iter().find_map(|name| {
            let handle = unsafe { dlopen(name.as_ptr(), 2) }; // RTLD_NOW | RTLD_LOCAL
            (!handle.is_null()).then(|| Self(handle))
        })
    }
    fn symbol(&self, name: &CStr) -> Option<Id> {
        let symbol = unsafe { dlsym(self.0, name.as_ptr()) };
        (!symbol.is_null()).then_some(symbol)
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            dlclose(self.0);
        }
    }
}

macro_rules! api {
    ($name:ident, $paths:expr, { $($field:ident: $symbol:literal ($($arg:ty),*) -> $ret:ty;)* }) => {
        struct $name {
            $($field: unsafe extern "C" fn($($arg),*) -> $ret,)*
            _lib: Library,
        }
        impl $name {
            fn load() -> Option<Self> {
                let lib = Library::open($paths)?;
                Some(Self {
                    // POSIX dlsym returns the address of the named C function.
                    $($field: unsafe { std::mem::transmute::<Id, unsafe extern "C" fn($($arg),*) -> $ret>(lib.symbol($symbol)?) },)*
                    _lib: lib,
                })
            }
        }
    };
}

api!(Driver, &[c"libcuda.so.1"], {
    init: c"cuInit"(c_uint) -> Code;
    device_count: c"cuDeviceGetCount"(*mut c_int) -> Code;
    device: c"cuDeviceGet"(*mut c_int, c_int) -> Code;
    name: c"cuDeviceGetName"(*mut c_char, c_int, c_int) -> Code;
    capability: c"cuDeviceComputeCapability"(*mut c_int, *mut c_int, c_int) -> Code;
    attribute: c"cuDeviceGetAttribute"(*mut c_int, c_int, c_int) -> Code;
    retain: c"cuDevicePrimaryCtxRetain"(*mut Id, c_int) -> Code;
    release: c"cuDevicePrimaryCtxRelease_v2"(c_int) -> Code;
    get_current: c"cuCtxGetCurrent"(*mut Id) -> Code;
    set_current: c"cuCtxSetCurrent"(Id) -> Code;
    alloc: c"cuMemAlloc_v2"(*mut DevicePtr, usize) -> Code;
    free: c"cuMemFree_v2"(DevicePtr) -> Code;
    alloc_host: c"cuMemAllocHost_v2"(*mut Id, usize) -> Code;
    free_host: c"cuMemFreeHost"(Id) -> Code;
    upload: c"cuMemcpyHtoD_v2"(DevicePtr, *const c_void, usize) -> Code;
    zero: c"cuMemsetD8_v2"(DevicePtr, u8, usize) -> Code;
    create_stream: c"cuStreamCreate"(*mut Id, c_uint) -> Code;
    download: c"cuMemcpyDtoHAsync_v2"(Id, DevicePtr, usize, Id) -> Code;
    sync: c"cuStreamSynchronize"(Id) -> Code;
    destroy_stream: c"cuStreamDestroy_v2"(Id) -> Code;
    load_module: c"cuModuleLoadData"(*mut Id, *const c_void) -> Code;
    unload_module: c"cuModuleUnload"(Id) -> Code;
    function: c"cuModuleGetFunction"(*mut Id, Id, *const c_char) -> Code;
    launch: c"cuLaunchKernel"(Id, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint, c_uint, Id, *mut Id, *mut Id) -> Code;
});

api!(Compiler, &[c"libnvrtc.so.13", c"libnvrtc.so.12", c"libnvrtc.so"], {
    create: c"nvrtcCreateProgram"(*mut Id, *const c_char, *const c_char, c_int, *const *const c_char, *const *const c_char) -> Code;
    compile: c"nvrtcCompileProgram"(Id, c_int, *const *const c_char) -> Code;
    log_size: c"nvrtcGetProgramLogSize"(Id, *mut usize) -> Code;
    log: c"nvrtcGetProgramLog"(Id, *mut c_char) -> Code;
    ptx_size: c"nvrtcGetPTXSize"(Id, *mut usize) -> Code;
    ptx: c"nvrtcGetPTX"(Id, *mut c_char) -> Code;
    destroy: c"nvrtcDestroyProgram"(*mut Id) -> Code;
});

fn check(code: Code, error: i32) -> Result<(), i32> {
    if code == 0 {
        Ok(())
    } else {
        if std::env::var_os("VERO_CUDA_DIAGNOSTICS").is_some() {
            eprintln!("CUDA/NVRTC status {code}");
        }
        Err(error)
    }
}

struct Api {
    driver: Driver,
    compiler: Compiler,
}
fn api() -> Result<&'static Api, i32> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        Some(Api {
            driver: Driver::load()?,
            compiler: Compiler::load()?,
        })
    })
    .as_ref()
    .ok_or(UNAVAILABLE)
}

struct Current {
    driver: &'static Driver,
    previous: Id,
}
impl Current {
    fn enter(driver: &'static Driver, context: Id) -> Result<Self, i32> {
        let mut previous = null_mut();
        unsafe {
            check((driver.get_current)(&mut previous), EXECUTION)?;
            check((driver.set_current)(context), EXECUTION)?;
        }
        Ok(Self { driver, previous })
    }
}
impl Drop for Current {
    fn drop(&mut self) {
        unsafe {
            (self.driver.set_current)(self.previous);
        }
    }
}

struct Device {
    queue: Arc<Queue>,
    shaders: ShaderCache<Arc<Pipeline>>,
}

struct Queue {
    api: &'static Api,
    device: c_int,
    context: Id,
    stream: Id,
    capability: (c_int, c_int),
    limits: [u32; 5], // total block threads, block x/y, grid x/y
}
// Driver contexts and streams support concurrent use; Current installs this
// context on the calling OS thread only for the duration of each ABI call.
unsafe impl Send for Queue {}
unsafe impl Sync for Queue {}
impl Queue {
    fn open() -> Result<Arc<Self>, i32> {
        let api = api()?;
        let mut count = 0;
        unsafe {
            check((api.driver.init)(0), UNAVAILABLE)?;
            check((api.driver.device_count)(&mut count), UNAVAILABLE)?;
        }
        for ordinal in 0..count {
            if let Ok(queue) = Self::create(api, ordinal)
                && queue.can_allocate()
            {
                if let Some(probe) = super::probe() {
                    let mut name = [0; 256];
                    let mut integrated = 0;
                    unsafe {
                        check(
                            (api.driver.name)(name.as_mut_ptr(), 256, queue.device),
                            UNAVAILABLE,
                        )?;
                        check(
                            (api.driver.attribute)(&mut integrated, 18, queue.device),
                            UNAVAILABLE,
                        )?;
                        let kind = if integrated == 0 {
                            "discrete"
                        } else {
                            "integrated"
                        };
                        let name = CStr::from_ptr(name.as_ptr()).to_string_lossy();
                        probe.lock().unwrap().device(format!("cuda {kind} {name}"));
                    }
                }
                return Ok(queue);
            }
        }
        Err(UNAVAILABLE)
    }
    fn can_allocate(self: &Arc<Self>) -> bool {
        // A context can open even when it cannot back a single allocation.
        // Probe before choosing this backend; never switch a live device.
        let Ok(_current) = self.current() else {
            return false;
        };
        Memory::allocate(self, 1).is_ok()
    }
    fn create(api: &'static Api, ordinal: c_int) -> Result<Arc<Self>, i32> {
        let d = &api.driver;
        let mut device = 0;
        let mut capability = (0, 0);
        let mut context = null_mut();
        let mut limits = [0; 5];
        unsafe {
            check((d.device)(&mut device, ordinal), UNAVAILABLE)?;
            check(
                (d.capability)(&mut capability.0, &mut capability.1, device),
                UNAVAILABLE,
            )?;
            for (limit, attribute) in limits.iter_mut().zip([1, 2, 3, 5, 6]) {
                let mut value = 0;
                check((d.attribute)(&mut value, attribute, device), UNAVAILABLE)?;
                *limit = u32::try_from(value).map_err(|_| UNAVAILABLE)?;
            }
            check((d.retain)(&mut context, device), UNAVAILABLE)?;
            let mut stream = null_mut();
            let created = Current::enter(d, context)
                .and_then(|_current| check((d.create_stream)(&mut stream, 0), UNAVAILABLE));
            if created.is_err() {
                (d.release)(device);
                return Err(UNAVAILABLE);
            }
            Ok(Arc::new(Self {
                api,
                device,
                context,
                stream,
                capability,
                limits,
            }))
        }
    }
    fn current(&self) -> Result<Current, i32> {
        Current::enter(&self.api.driver, self.context)
    }
}
impl Drop for Queue {
    fn drop(&mut self) {
        let d = &self.api.driver;
        unsafe {
            if let Ok(_current) = self.current() {
                (d.destroy_stream)(self.stream);
            }
            (d.release)(self.device);
        }
    }
}

struct Memory {
    queue: Arc<Queue>,
    addr: DevicePtr,
}
impl Memory {
    // Caller already established the queue's context.
    fn allocate(queue: &Arc<Queue>, size: usize) -> Result<Self, i32> {
        let mut addr = 0;
        unsafe {
            check((queue.api.driver.alloc)(&mut addr, size.max(1)), ALLOCATION)?;
        }
        Ok(Self {
            queue: queue.clone(),
            addr,
        })
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        if let Ok(_current) = self.queue.current() {
            unsafe {
                (self.queue.api.driver.free)(self.addr);
            }
        }
    }
}
struct Buffer {
    data: Memory,
    elements: i64,
    stride: usize,
}

struct Module {
    queue: Arc<Queue>,
    handle: Id,
}
impl Drop for Module {
    fn drop(&mut self) {
        if let Ok(_current) = self.queue.current() {
            unsafe {
                (self.queue.api.driver.unload_module)(self.handle);
            }
        }
    }
}
struct Pipeline {
    function: Id,
    _module: Module,
}
// A pipeline is immutable; CUDA owns the loaded code until the last
// reference (cache or completion) drops it in the owning context.
unsafe impl Send for Pipeline {}
unsafe impl Sync for Pipeline {}

struct Program<'a>(&'a Compiler, Id);
impl Drop for Program<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.0.destroy)(&mut self.1);
        }
    }
}

fn zeros(size: usize) -> Result<Vec<u8>, i32> {
    let mut value = Vec::new();
    value.try_reserve_exact(size).map_err(|_| ALLOCATION)?;
    value.resize(size, 0);
    Ok(value)
}

fn compile(queue: &Arc<Queue>, source: &[u8]) -> Result<Arc<Pipeline>, i32> {
    let src = CString::new(source).map_err(|_| ADMISSION)?;
    let compiler = &queue.api.compiler;
    let (major, minor) = queue.capability;
    let arch = CString::new(format!("--gpu-architecture=compute_{major}{minor}")).unwrap();
    let opts = [
        arch.as_ptr(),
        c"--std=c++17".as_ptr(),
        c"--fmad=false".as_ptr(),
        c"--ftz=false".as_ptr(),
        c"--prec-div=true".as_ptr(),
        c"--prec-sqrt=true".as_ptr(),
    ];
    unsafe {
        let mut raw = null_mut();
        check(
            (compiler.create)(
                &mut raw,
                src.as_ptr(),
                c"vero_kernel.cu".as_ptr(),
                0,
                null(),
                null(),
            ),
            ADMISSION,
        )?;
        let program = Program(compiler, raw);
        let code = (compiler.compile)(program.1, opts.len() as c_int, opts.as_ptr());
        if code != 0 && std::env::var_os("VERO_CUDA_DIAGNOSTICS").is_some() {
            let mut size = 0;
            if (compiler.log_size)(program.1, &mut size) == 0 {
                let mut log = zeros(size)?;
                if (compiler.log)(program.1, log.as_mut_ptr().cast()) == 0 {
                    eprintln!("NVRTC: {}", String::from_utf8_lossy(&log));
                }
            }
        }
        check(code, ADMISSION)?;
        let mut size = 0;
        check((compiler.ptx_size)(program.1, &mut size), ADMISSION)?;
        let mut ptx = zeros(size)?;
        check(
            (compiler.ptx)(program.1, ptx.as_mut_ptr().cast()),
            ADMISSION,
        )?;
        let mut handle = null_mut();
        check(
            (queue.api.driver.load_module)(&mut handle, ptx.as_ptr().cast()),
            ADMISSION,
        )?;
        let module = Module {
            queue: queue.clone(),
            handle,
        };
        let mut function = null_mut();
        check(
            (queue.api.driver.function)(&mut function, module.handle, c"vero_kernel".as_ptr()),
            ADMISSION,
        )?;
        Ok(Arc::new(Pipeline {
            function,
            _module: module,
        }))
    }
}

struct Pinned {
    driver: &'static Driver,
    addr: Id,
}
impl Drop for Pinned {
    fn drop(&mut self) {
        unsafe {
            (self.driver.free_host)(self.addr);
        }
    }
}
struct Readback {
    staging: Pinned,
    dst: *mut u8,
    bytes: usize,
}
struct Pending {
    queue: Arc<Queue>,
    _launch: Option<(Arc<Pipeline>, Memory)>,
    readback: Option<Readback>,
}
#[derive(Default)]
struct Completion(Option<Pending>);
impl Completion {
    fn wait(&mut self) -> Result<(), i32> {
        let Some(pending) = &self.0 else {
            return Ok(());
        };
        let queue = &pending.queue;
        let drain = || {
            let _current = queue.current()?;
            unsafe { check((queue.api.driver.sync)(queue.stream), EXECUTION) }
        };
        let result = drain();
        // Either call can report an earlier asynchronous error. Retry only
        // the wait, never the work. Without a successful drain we cannot
        // return the caller's buffers, even if we leak the ticket itself.
        if result.is_err() && drain().is_err() {
            std::process::abort();
        }
        if result.is_ok()
            && let Some(readback) = &pending.readback
        {
            // The stream has finished writing staging and the ticket still
            // holds the exclusive host loan. Never publish a failed readback.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    readback.staging.addr.cast(),
                    readback.dst,
                    readback.bytes,
                );
            }
        }
        self.0 = None;
        result
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        let _ = self.wait();
    }
}

fn result<T>(value: Result<T, i32>, status: *mut i32) -> Id {
    match value {
        Ok(value) => {
            unsafe {
                *status = OK;
            }
            Box::into_raw(Box::new(value)).cast()
        }
        Err(error) => {
            unsafe {
                *status = error;
            }
            null_mut()
        }
    }
}
fn bytes(elements: i64, stride: usize) -> Result<usize, i32> {
    usize::try_from(elements)
        .ok()
        .and_then(|n| n.checked_mul(stride))
        .filter(|n| *n <= isize::MAX as usize)
        .ok_or(ADMISSION)
}
fn conforms(queue: &Arc<Queue>, buffer: &Buffer, extent: i64) -> bool {
    Arc::ptr_eq(queue, &buffer.data.queue) && extent == buffer.elements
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
    elements: i64,
    stride: usize,
    input: *const u8,
    mode: i32,
    status: *mut i32,
) -> Id {
    result(
        (|| unsafe {
            let queue = &(*dev.cast::<Device>()).queue;
            let _current = queue.current()?;
            let d = &queue.api.driver;
            let size = bytes(elements, stride)?;
            let data = Memory::allocate(queue, size)?;
            if size != 0 {
                match mode {
                    0 => check((d.zero)(data.addr, 0, size), ALLOCATION)?,
                    1 => check((d.upload)(data.addr, input.cast(), size), EXECUTION)?,
                    2 => {
                        // Repeat one initialized scalar in bounded staging chunks.
                        let cells = (65536 / stride).max(1).min(elements as usize);
                        let mut staging = zeros(cells * stride)?;
                        for cell in staging.chunks_exact_mut(stride) {
                            std::ptr::copy_nonoverlapping(input, cell.as_mut_ptr(), stride);
                        }
                        for offset in (0..size).step_by(staging.len()) {
                            check(
                                (d.upload)(
                                    data.addr + offset as u64,
                                    staging.as_ptr().cast(),
                                    (size - offset).min(staging.len()),
                                ),
                                EXECUTION,
                            )?;
                        }
                    }
                    _ => return Err(ADMISSION),
                }
                // Synchronous HtoD may have staged pageable host bytes; ensure
                // device visibility before lending the initialized buffer.
                check((d.sync)(null_mut()), EXECUTION)?;
            }
            Ok(Buffer {
                data,
                elements,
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
            let queue = &(*dev.cast::<Device>()).queue;
            let src = &*src.cast::<Buffer>();
            if count != dst_len || !conforms(queue, src, count) {
                return Err(ADMISSION);
            }
            let bytes = bytes(count, src.stride)?;
            if bytes == 0 {
                return Ok(Completion::default());
            }
            let _current = queue.current()?;
            let d = &queue.api.driver;
            let mut addr = null_mut();
            check((d.alloc_host)(&mut addr, bytes), ALLOCATION)?;
            let staging = Pinned { driver: d, addr };
            check(
                (d.download)(addr, src.data.addr, bytes, queue.stream),
                EXECUTION,
            )?;
            Ok(Completion(Some(Pending {
                queue: queue.clone(),
                _launch: None,
                readback: Some(Readback {
                    staging,
                    dst,
                    bytes,
                }),
            })))
        })(),
        status,
    )
}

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
            let queue = &dev.queue;
            let [gx32, gy32, cols, rows] = [gx, gy, cols, rows].map(u32::try_from);
            let (Ok(gx32), Ok(gy32), Ok(cols), Ok(rows)) = (gx32, gy32, cols, rows) else {
                return Err(ADMISSION);
            };
            let [max_threads, bx, by, nx, ny] = queue.limits;
            let threads = cols
                .checked_mul(rows)
                .filter(|t| (1..=max_threads).contains(t))
                .ok_or(ADMISSION)?;
            if gx32 > nx || gy32 > ny || cols > bx || rows > by || count > 30 {
                return Err(ADMISSION);
            }
            let lanes = gx
                .checked_mul(gy)
                .and_then(|n| n.checked_mul(threads.into()))
                .ok_or(ADMISSION)?;
            let args = std::slice::from_raw_parts(raw_args, count);
            let mut lengths = [0_i64; 30];
            let mut buffers = [0; 30];
            for (i, arg) in args.iter().enumerate() {
                if arg.buffer.is_null() {
                    if !(1..=4096).contains(&arg.extent) {
                        return Err(ADMISSION);
                    }
                } else {
                    let buf = &*arg.buffer.cast::<Buffer>();
                    if !conforms(queue, buf, arg.extent)
                        || (lanes == 0 && arg.extent != 0 && partitioned & (1 << i) != 0)
                    {
                        return Err(ADMISSION);
                    }
                    lengths[i] = arg.extent;
                    buffers[i] = buf.data.addr;
                }
            }
            let mut predicate = std::slice::from_raw_parts(predicate, predicate_len);
            if evaluate(&mut predicate, [gx, gy], &lengths, true, 0) != Some(1)
                || !predicate.is_empty()
            {
                return Err(ADMISSION);
            }
            if lanes == 0 {
                return Ok(Completion::default());
            }
            let _current = queue.current()?;
            let d = &queue.api.driver;
            let source = std::slice::from_raw_parts(source, source_len);
            let pipeline = dev.shaders.pipeline(source, || compile(queue, source))?;
            // The Driver copies the by-value kernel parameters at launch. Only
            // the lengths array itself is a device allocation and stays live.
            let size = count.max(1) * 8;
            let sizes = Memory::allocate(queue, size)?;
            check(
                (d.upload)(sizes.addr, lengths.as_ptr().cast(), size),
                ADMISSION,
            )?;
            let mut params = [null_mut(); 31];
            params[0] = (&raw const sizes.addr).cast_mut().cast();
            for (i, arg) in args.iter().enumerate() {
                params[i + 1] = if arg.buffer.is_null() {
                    arg.scalar.cast_mut().cast()
                } else {
                    (&raw const buffers[i]).cast_mut().cast()
                };
            }
            check(
                (d.launch)(
                    pipeline.function,
                    gx32,
                    gy32,
                    1,
                    cols,
                    rows,
                    1,
                    0,
                    queue.stream,
                    params.as_mut_ptr(),
                    null_mut(),
                ),
                ADMISSION,
            )?;
            Ok(Completion(Some(Pending {
                queue: queue.clone(),
                _launch: Some((pipeline, sizes)),
                readback: None,
            })))
        })(),
        status,
    )
}

pub(super) unsafe fn __vero_gpu_wait(ticket: Id) -> i32 {
    let mut ticket = unsafe { Box::from_raw(ticket.cast::<Completion>()) };
    ticket.wait().map_or_else(|error| error, |()| OK)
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
