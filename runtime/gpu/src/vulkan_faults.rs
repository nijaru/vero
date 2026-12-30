//! Drive the real owners and ticket ABI without a Vulkan installation. Each
//! dispatch uses one of each handle kind; failed calls poison the output slot.
use super::*;
use std::cell::{RefCell, UnsafeCell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Buffer = 1,
    Memory,
    Bind,
    Map,
    Shader,
    Set,
    Layout,
    Pipeline,
    Descriptors,
    DescriptorSet,
    Commands,
    Command,
    Begin,
    End,
    Fence,
    Submit,
}
use Step::*;

#[derive(Default)]
struct Driver {
    fault: Option<Step>,
    acquired: Vec<Step>,
    released: Vec<(Step, usize)>,
    in_flight: bool,
    early_release: bool,
    submit: i32,
    waits: &'static [i32],
    idle: &'static [i32],
}

thread_local! {
    static DRIVER: RefCell<Driver> = RefCell::default();
    static MAPPING: UnsafeCell<u32> = const { UnsafeCell::new(0) };
}

fn create(step: Step, out: *mut Id) -> i32 {
    DRIVER.with_borrow_mut(|d| {
        if d.fault == Some(step) {
            if !out.is_null() {
                unsafe { out.write(std::ptr::without_provenance_mut(999)) };
            }
            return -3;
        }
        if !out.is_null() {
            // Descriptor sets and command buffers are freed with their pools.
            if !matches!(step, DescriptorSet | Command) {
                d.acquired.push(step);
            }
            let handle = if step == Map {
                MAPPING.with(|p| p.get().cast())
            } else {
                std::ptr::without_provenance_mut(step as usize)
            };
            unsafe { out.write(handle) };
        }
        0
    })
}

fn release(step: Step, handle: Id) {
    DRIVER.with_borrow_mut(|d| {
        d.early_release |= d.in_flight;
        d.released.push((step, handle.addr()));
    });
}

macro_rules! resources {
    ($api:ident; $($kind:ident: $new:ident($($arg:ty),+) => $drop:ident;)*) => {$({
        unsafe extern "system" fn new($(_: $arg,)+ out: *mut Id) -> i32 { create($kind, out) }
        unsafe extern "system" fn drop(_: Id, handle: Id, _: Id) { release($kind, handle) }
        $api.$new = new;
        $api.$drop = drop;
    })*};
}

fn queue() -> Arc<Queue> {
    unsafe extern "system" fn destroy(_: Id, _: Id) {}
    unsafe extern "system" fn requirements(_: Id, _: Id, req: *mut MemoryRequirements) {
        unsafe {
            req.write(MemoryRequirements {
                size: 4,
                align: 4,
                types: 1,
            })
        };
    }
    unsafe extern "system" fn bind(_: Id, _: Id, _: Id, _: u64) -> i32 {
        create(Bind, null_mut())
    }
    unsafe extern "system" fn map(_: Id, _: Id, _: u64, _: u64, _: u32, out: *mut Id) -> i32 {
        create(Map, out)
    }
    unsafe extern "system" fn unmap(_: Id, memory: Id) {
        release(Map, memory)
    }
    unsafe extern "system" fn descriptor_set(
        _: Id,
        _: *const DescriptorSetInfo,
        out: *mut Id,
    ) -> i32 {
        create(DescriptorSet, out)
    }
    unsafe extern "system" fn command(_: Id, _: *const CommandInfo, out: *mut Id) -> i32 {
        create(Command, out)
    }
    unsafe extern "system" fn begin(_: Id, _: *const BeginInfo) -> i32 {
        create(Begin, null_mut())
    }
    unsafe extern "system" fn end(_: Id) -> i32 {
        create(End, null_mut())
    }
    unsafe extern "system" fn update(_: Id, _: u32, _: *const DescriptorWrite, _: u32, _: Id) {}
    unsafe extern "system" fn barrier(
        _: Id,
        _: u32,
        _: u32,
        _: u32,
        _: u32,
        _: *const MemoryBarrier,
        _: u32,
        _: Id,
        _: u32,
        _: Id,
    ) {
    }
    unsafe extern "system" fn bind_pipeline(_: Id, _: u32, _: Id) {}
    unsafe extern "system" fn bind_sets(
        _: Id,
        _: u32,
        _: Id,
        _: u32,
        _: u32,
        _: *const Id,
        _: u32,
        _: *const u32,
    ) {
    }
    unsafe extern "system" fn dispatch(_: Id, _: u32, _: u32, _: u32) {}
    unsafe extern "system" fn submit(_: Id, _: u32, _: *const SubmitInfo, _: Id) -> i32 {
        let r = create(Submit, null_mut());
        if r != 0 {
            return r;
        }
        DRIVER.with_borrow_mut(|d| {
            d.in_flight = matches!(d.submit, 0 | -4);
            d.submit
        })
    }
    unsafe extern "system" fn wait(_: Id, _: u32, _: *const Id, _: u32, _: u64) -> i32 {
        DRIVER.with_borrow_mut(|d| {
            let (&r, rest) = d.waits.split_first().expect("unexpected fence wait");
            d.waits = rest;
            d.in_flight = !matches!(r, 0 | -4);
            r
        })
    }
    unsafe extern "system" fn idle(_: Id) -> i32 {
        DRIVER.with_borrow_mut(|d| {
            let (&r, rest) = d.idle.split_first().expect("unexpected queue wait");
            d.idle = rest;
            d.in_flight = !matches!(r, 0 | -4);
            r
        })
    }
    let mut api = DeviceApi {
        destroy,
        requirements,
        bind,
        map,
        unmap,
        descriptor_set,
        command,
        begin,
        end,
        update,
        barrier,
        bind_pipeline,
        bind_sets,
        dispatch,
        submit,
        wait,
        idle,
        ..DeviceApi::stubs()
    };
    resources!(api;
        Buffer: buffer(Id, *const BufferInfo, Id) => destroy_buffer;
        Memory: allocate(Id, *const MemoryInfo, Id) => free;
        Shader: shader(Id, *const ShaderInfo, Id) => destroy_shader;
        Set: set_layout(Id, *const SetLayoutInfo, Id) => destroy_set_layout;
        Layout: pipeline_layout(Id, *const PipelineLayoutInfo, Id) => destroy_pipeline_layout;
        Pipeline: pipeline(Id, Id, u32, *const PipelineInfo, Id) => destroy_pipeline;
        Descriptors: descriptors(Id, *const DescriptorPoolInfo, Id) => destroy_descriptors;
        Commands: command_pool(Id, *const CommandPoolInfo, Id) => destroy_command_pool;
        Fence: fence(Id, *const FenceInfo, Id) => destroy_fence;
    );
    // Give Library a genuine dlclose-able handle without loading a GPU driver.
    let lib = unsafe { dlopen(null(), 2) };
    assert!(!lib.is_null());
    let instance = Instance {
        raw: null_mut(),
        api: InstanceApi {
            destroy,
            ..InstanceApi::stubs()
        },
        _lib: Library(lib),
    };
    let mut mem: MemoryProperties = unsafe { std::mem::zeroed() };
    mem.count = 1;
    mem.types[0].flags = 6;
    Arc::new(Queue {
        _instance: Arc::new(instance),
        raw: null_mut(),
        api,
        queue: null_mut(),
        lock: Mutex::new(()),
        family: 0,
        mem,
        storage_range: 4,
        descriptors: 1,
        groups: [1; 3],
        group_size: [1; 3],
        invocations: 1,
        features: [0; 55],
    })
}

fn check_releases() {
    DRIVER.with_borrow(|d| {
        assert!(!d.in_flight && !d.early_release);
        assert!(d.idle.is_empty() && d.waits.is_empty());
        let mut expected: Vec<_> = d
            .acquired
            .iter()
            .map(|&k| (k, if k == Map { Memory } else { k } as usize))
            .collect();
        let mut actual = d.released.clone();
        expected.sort_by_key(|(k, _)| *k as usize);
        actual.sort_by_key(|(k, _)| *k as usize);
        assert_eq!(actual, expected, "fault: {:?}", d.fault);
    });
}

#[test]
fn partial_dispatch_releases_only_acquired_resources() {
    // Minimal reflection input: LocalSize(1,1,1) and metadata at binding 0.
    let words: [u32; 15] = [
        0x07230203,
        0x10300,
        0,
        3,
        0,
        6 << 16 | 16,
        1,
        17,
        1,
        1,
        1,
        4 << 16 | 71,
        2,
        33,
        0,
    ];
    let source = words.map(u32::to_le_bytes);
    let q = queue();
    for step in [
        Shader,
        Set,
        Layout,
        Pipeline,
        Buffer,
        Memory,
        Bind,
        Map,
        Descriptors,
        DescriptorSet,
        Commands,
        Command,
        Begin,
        End,
        Fence,
        Submit,
    ] {
        DRIVER.set(Driver {
            fault: Some(step),
            ..Driver::default()
        });
        let result = super::Pipeline::compile(&q, source.as_flattened(), [1; 3])
            .and_then(|pipe| Pending::new(&q).dispatch(pipe, &[], &[], 1, 1));
        let expected = match step {
            Shader | Set | Layout | Pipeline => ADMISSION,
            Begin | End | Submit => EXECUTION,
            _ => ALLOCATION,
        };
        assert_eq!(result, Err(expected), "{step:?}");
        check_releases();
    }

    // A submitted dispatch retains all the above objects through retirement.
    DRIVER.set(Driver {
        waits: &[-1],
        idle: &[-2, 0],
        ..Driver::default()
    });
    let pipe = super::Pipeline::compile(&q, source.as_flattened(), [1; 3]).unwrap();
    let mut pending = Pending::new(&q);
    pending.dispatch(pipe, &[], &[], 1, 1).unwrap();
    DRIVER.with_borrow(|d| assert!(d.released.is_empty()));
    assert_eq!(pending.wait(), Err(ALLOCATION));
    drop(pending);
    check_releases();
}

#[test]
fn failed_readbacks_retire_without_publishing_bytes() {
    use crate::{
        __vero_gpu_buffer, __vero_gpu_download, __vero_gpu_drain, __vero_gpu_drop, __vero_gpu_wait,
    };
    enum Exit {
        Wait,
        Discard,
        DrainThenWait,
    }
    for exit in [Exit::Wait, Exit::Discard, Exit::DrainThenWait] {
        for (submit, waits, idle, expected) in [
            (-2, &[][..], &[][..], ALLOCATION),
            (-4, &[], &[-1, -2, -4], EXECUTION),
            (0, &[2, -4], &[], EXECUTION),
            (0, &[-1], &[-2, 0], ALLOCATION),
            (0, &[-3], &[-4], EXECUTION),
            (0, &[2, 0], &[], OK),
        ] {
            DRIVER.set(Driver {
                submit,
                waits,
                idle,
                ..Driver::default()
            });
            let dev = Device {
                queue: queue(),
                shaders: ShaderCache::new(),
            };
            let device = crate::wrap(
                crate::Backend::Vulkan,
                Box::into_raw(Box::new(dev)).cast(),
                None,
            );
            let mut head = null_mut();
            let slot = &raw mut head;
            let mut status = OK;
            let src = [42u8; 4];
            let mut host = [7u8; 4];
            // SAFETY: all ABI inputs live until retirement. Release the source
            // handle first so only the pending readback can keep it mapped.
            unsafe {
                let buf = __vero_gpu_buffer(device, 4, 1, src.as_ptr(), 1, &mut status);
                assert_eq!(status, OK);
                let ticket =
                    __vero_gpu_download(device, buf, 4, host.as_mut_ptr(), 4, slot, &mut status);
                __vero_gpu_drop(buf, 1);
                assert_eq!(host, [7; 4]);
                if submit != 0 {
                    assert!(ticket.is_null());
                    assert_eq!(status, expected);
                } else {
                    assert_eq!(status, OK);
                    assert!(!ticket.is_null());
                    assert_eq!(head, ticket);
                    match exit {
                        Exit::Wait => assert_eq!(__vero_gpu_wait(ticket), expected),
                        Exit::Discard => {
                            __vero_gpu_drop(ticket, 2);
                            assert_eq!(head, ticket);
                            DRIVER.with_borrow(|d| assert!(d.in_flight));
                            __vero_gpu_drain(slot, 0);
                        }
                        Exit::DrainThenWait => {
                            __vero_gpu_drain(slot, 2);
                            assert_eq!(__vero_gpu_wait(ticket), expected);
                        }
                    }
                }
                assert!(head.is_null());
                __vero_gpu_drop(device, 0);
            }
            assert_eq!(host, if expected == OK { src } else { [7; 4] });
            check_releases();
        }
    }
}
