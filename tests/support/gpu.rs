use std::process::Command;

// A required run must not silently select a different device through auto.
fn required_backend() -> Option<&'static str> {
    let cuda = std::env::var_os("VERO_TEST_CUDA").is_some();
    let vulkan = std::env::var_os("VERO_TEST_VULKAN").is_some();
    match (cuda, vulkan) {
        (true, true) => panic!("run VERO_TEST_CUDA and VERO_TEST_VULKAN separately"),
        (true, false) => Some("cuda"),
        (false, true) => Some("vulkan"),
        (false, false) if cfg!(all(target_os = "macos", target_arch = "aarch64")) => Some("metal"),
        _ => None,
    }
}

pub fn gpu_required() -> bool {
    required_backend().is_some()
}

pub fn gpu_command(path: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(path);
    if let Some(backend) = required_backend() {
        command.env("VERO_GPU_BACKEND", backend);
    }
    command
        .env("VERO_METAL_DIAGNOSTICS", "1")
        .env("VERO_CUDA_DIAGNOSTICS", "1")
        .env("VERO_VULKAN_DIAGNOSTICS", "1");
    command
}
