#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <unistd.h>
#include <stdlib.h>

static kk_std_core_types__result comparison_failure(const char* message, kk_context_t* ctx) {
  return kk_std_core_types__new_Error(kk_string_box(kk_string_alloc_from_utf8(message, ctx)), ctx);
}

static kk_std_core_types__result comparison_read(kk_string_t path, bool from_stdin, kk_context_t* ctx) {
  const size_t bound = 1048576;
  int fd = from_stdin ? STDIN_FILENO : open(kk_string_cbuf_borrow(path, NULL, ctx), O_RDONLY);
  kk_string_drop(path, ctx);
  if (fd < 0) return comparison_failure("io error", ctx);
  const char* failure = NULL;
  uint8_t* data;
  kk_bytes_t result = kk_bytes_alloc_buf((kk_ssize_t)(bound + 1), &data, ctx);
  size_t used = 0;
  while (used < bound + 1) {
    ssize_t n = read(fd, data + used, bound + 1 - used);
    if (n < 0) { if (errno == EINTR) continue; failure = "io error"; break; }
    if (n == 0) break;
    used += (size_t)n;
  }
  if (!from_stdin && close(fd) != 0) failure = "io error";
  if (used > bound) failure = "too large";
  if (failure != NULL) {
    kk_bytes_drop(result, ctx);
    return comparison_failure(failure, ctx);
  }
  result = kk_bytes_adjust_length(result, (kk_ssize_t)used, ctx);
  return kk_std_core_types__new_Ok(kk_bytes_box(result), ctx);
}

static bool comparison_output(kk_string_t text, bool to_stderr, kk_context_t* ctx) {
  kk_ssize_t length;
  const uint8_t* data = kk_string_buf_borrow(text, &length, ctx);
  kk_ssize_t used = 0;
  bool ok = true;
  while (used < length) {
    ssize_t n = write(to_stderr ? STDERR_FILENO : STDOUT_FILENO,
                      data + used, (size_t)(length - used));
    if (n < 0 && errno == EINTR) continue;
    if (n <= 0) { ok = false; break; }
    used += n;
  }
  kk_string_drop(text, ctx);
  return ok;
}

static kk_unit_t comparison_setup(kk_context_t* ctx) {
  (void)ctx;
  signal(SIGPIPE, SIG_IGN);
  return kk_Unit;
}

static kk_unit_t comparison_exit(kk_integer_t code, kk_context_t* ctx) {
  int status = kk_integer_clamp32(code, ctx);
  exit(status);
  return kk_Unit;
}
