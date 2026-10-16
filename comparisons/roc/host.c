/* Trusted scalar host boundary: argv, POSIX I/O, runtime allocation only.
 * No records parsing, selection, buffering, accounting or JSON lives here. */
#include <stdint.h>
#include <stddef.h>
#include <stdlib.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <fcntl.h>
#include <signal.h>
#include <errno.h>
static int count;
static char **arguments;
extern int32_t comparison_main(void);
uint64_t comparison_arg_len(uint64_t n) { return n < (uint64_t)count ? strlen(arguments[n]) : 0; }
uint8_t comparison_arg_byte(uint64_t n, uint64_t i) { return (uint8_t)arguments[n][i]; }
int32_t comparison_open(uint64_t n) { return n < (uint64_t)count ? open(arguments[n], O_RDONLY) : -1; }
int32_t comparison_read(int32_t fd) {
    unsigned char b;
    ssize_t n;
    do { n = read(fd, &b, 1); } while (n < 0 && errno == EINTR);
    return n == 1 ? b : n == 0 ? -1 : -2;
}
int32_t comparison_close(int32_t fd) { return close(fd); }
int32_t comparison_duplicate(int32_t fd) { return dup(fd); }
uint8_t comparison_write(int32_t fd, uint8_t b) {
    ssize_t n;
    do { n = write(fd, &b, 1); } while (n < 0 && errno == EINTR);
    return n == 1;
}
void *roc_alloc(size_t n, size_t alignment) {
    void *p = NULL;
    if (alignment <= _Alignof(max_align_t)) p = malloc(n ? n : 1);
    else if (posix_memalign(&p, alignment, n ? n : 1)) p = NULL;
    if (!p) abort();
    return p;
}
void roc_dealloc(void *p, size_t alignment) { (void)alignment; free(p); }
void *roc_realloc(void *p, size_t n, size_t alignment) {
    /* This application's Roc values require no over-aligned storage. */
    if (alignment > _Alignof(max_align_t)) abort();
    void *q = realloc(p, n ? n : 1);
    if (!q) abort();
    return q;
}
void roc_dbg(const unsigned char *s, size_t n) { fwrite(s, 1, n, stderr); }
void roc_expect_failed(const unsigned char *s, size_t n) { fwrite(s, 1, n, stderr); abort(); }
void roc_crashed(const unsigned char *s, size_t n) { fwrite(s, 1, n, stderr); abort(); }
int main(int argc, char **argv) {
    count = argc; arguments = argv;
    signal(SIGPIPE, SIG_IGN);
    return comparison_main();
}
