// Trusted host primitives only. Parsing, selection, stores and writer policy are ATS.
#include <stdio.h>
#include <stdlib.h>
#include <signal.h>
#include <assert.h>
struct bytes { int length; unsigned char *data; };
static int output_failed;
void host_init(void) { signal(SIGPIPE, SIG_IGN); }
static void io_fail(void) { fputs("io error\n", stderr); exit(1); }
void *host_read(const char *path, int bounded) {
  FILE *f = path[0] ? fopen(path, "rb") : stdin;
  if (!f) io_fail();
  size_t cap = 1048577, n = 0;
  struct bytes *b = malloc(sizeof *b);
  if (!b) io_fail();
  b->data = malloc(cap);
  if (!b->data) { free(b); if(f != stdin) fclose(f); io_fail(); }
  while (n < cap) {
    size_t got = fread(b->data + n, 1, cap - n, f);
    n += got;
    if (ferror(f)) { free(b->data); free(b); if(f != stdin) fclose(f); io_fail(); }
    if (feof(f)) break;
    if (!bounded && n == cap) {
      size_t next = cap * 2;
      if (next > 0x7fffffff) io_fail();
      void *p = realloc(b->data, next);
      if (!p) io_fail();
      b->data = p; cap = next;
    }
  }
  if (f != stdin && fclose(f)) { free(b->data); free(b); io_fail(); }
  if (bounded && n > 1048576) {
    free(b->data); free(b); fputs("too large\n", stderr); exit(1);
  }
  b->length = (int)n;
  return b;
}
int host_len(struct bytes *b) { return b->length; }
int host_get(struct bytes *b, int i) { assert(i >= 0 && i < b->length); return b->data[i]; }
void host_set(struct bytes *b, int i, int v) { assert(i >= 0 && i < b->length); b->data[i] = (unsigned char)v; }
void host_free(struct bytes *b) { free(b->data); free(b); }
void host_out(const char *s) { if (fputs(s, stdout) == EOF) output_failed = 1; }
void host_num(int n) { if (fprintf(stdout, "%d", n) < 0) output_failed = 1; }
void host_byte(int c) { if (fputc(c, stdout) == EOF) output_failed = 1; }
void host_error(const char *reason, int offset) { fprintf(stderr, "%s at %d\n", reason, offset); }
void host_done(int status) { if (fflush(stdout) || output_failed) io_fail(); exit(status); }
