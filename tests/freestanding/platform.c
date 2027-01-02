#include <stdint.h>

extern uint64_t telemetry(uint32_t state, uint32_t sample);
extern uint32_t increment(uint32_t value);

// The runner supplies w0-w2 at reset and reads x0 (reply) and w1 (fault) at halt.
__asm__(".bss\n"
        ".balign 16\n"
        ".skip 16384\n"
        "stack_top:\n"
        ".text\n"
        ".global _start\n"
        "_start:\n"
        "ldr x9, =stack_top\n"
        "mov sp, x9\n"
        "bl dispatch\n"
        "mov w1, #0\n"
        "halt: b halt\n");

uint64_t dispatch(uint32_t state, uint32_t sample, uint32_t probe) {
    return probe ? increment(state) : telemetry(state, sample);
}

_Noreturn void __vero_fault(void) {
    __asm__ volatile("mov w1, #1\nb halt");
    __builtin_unreachable();
}

#ifdef EXTRA_STARTUP
__attribute__((constructor)) static void initialize(void) {
    __asm__ volatile("nop");
}
#endif
