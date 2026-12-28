// Linux driver double for one-byte readbacks. The staging allocation is
// still in use until a successful wait, even if a driver call reports error.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static unsigned char device, staging;
static int pending, downloads;
static const char *fault;
static void *current;

int cuInit(unsigned flags) { return 0; }
int cuDeviceGetName(char *name, int len, int d) { if (len) name[0] = 0; return 0; }
int cuDeviceGetCount(int *n) { *n = 1; return 0; }
int cuDeviceGet(int *d, int ordinal) { *d = 0; return 0; }
int cuDeviceComputeCapability(int *a, int *b, int d) { *a = 8; *b = 0; return 0; }
int cuDeviceGetAttribute(int *n, int attr, int d) { *n = 1; return 0; }
int cuDevicePrimaryCtxRetain(void **ctx, int d) { *ctx = &device; return 0; }
int cuDevicePrimaryCtxRelease_v2(int d) { return 0; }
int cuCtxGetCurrent(void **ctx) {
    if (pending && fault && !strcmp(fault, "enter")) {
        fault = NULL;
        return 999;
    }
    *ctx = current;
    return 0;
}
int cuCtxSetCurrent(void *ctx) { current = ctx; return 0; }
int cuStreamCreate(void **stream, unsigned flags) { *stream = &pending; return 0; }
int cuStreamDestroy_v2(void *stream) { return 0; }
int cuMemAlloc_v2(uint64_t *ptr, size_t n) { *ptr = (uintptr_t)&device; return 0; }
int cuMemFree_v2(uint64_t ptr) { if (pending) _Exit(91); return 0; }
int cuMemsetD8_v2(uint64_t ptr, unsigned char value, size_t n) { return 0; }
int cuMemAllocHost_v2(void **addr, size_t n) { *addr = &staging; return 0; }
int cuMemFreeHost(void *addr) {
    if (pending) _Exit(92);
    puts("retired");
    return 0;
}
int cuMemcpyDtoHAsync_v2(void *dst, uint64_t src, size_t n, void *stream) {
    if (pending || dst != &staging || n != 1) _Exit(93);
    pending = 1;
    fault = ++downloads <= 2 ? getenv("VERO_TEST_CUDA_FAULT") : NULL;
    return 0;
}
int cuStreamSynchronize(void *stream) {
    if (!stream) return 0; // buffer initialization
    if (current != &device || stream != &pending || !pending) _Exit(94);
    if (fault && !strcmp(fault, "always")) return 999;
    if (fault && !strcmp(fault, "sync")) {
        fault = NULL;
        return 999;
    }
    staging = 42;
    pending = 0;
    return 0;
}

// Resolved at open but never called on the readback path.
#define UNUSED(name) void name(void) { _Exit(95); }
UNUSED(cuMemcpyHtoD_v2)
UNUSED(cuModuleLoadData)
UNUSED(cuModuleUnload)
UNUSED(cuModuleGetFunction)
UNUSED(cuLaunchKernel)
UNUSED(nvrtcCreateProgram)
UNUSED(nvrtcCompileProgram)
UNUSED(nvrtcGetProgramLogSize)
UNUSED(nvrtcGetProgramLog)
UNUSED(nvrtcGetPTXSize)
UNUSED(nvrtcGetPTX)
UNUSED(nvrtcDestroyProgram)
