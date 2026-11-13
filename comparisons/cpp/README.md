# C++23 records and streaming controls

This native program implements `records FILE`, `query FILE KEY`, `recover FILE`,
and `pipeline CASE`. It has no third-party dependencies. Separate translation
units handle records, framing, output, host I/O, and observation drivers; the
processing/refusal/completion templates live in headers.

```sh
comparisons/cpp/build.sh /tmp/vero-cpp
python3 comparisons/run.py --binary /tmp/vero-cpp --generated
comparisons/cpp/test.sh
printf 'a=old\n' >/tmp/vero-records
/tmp/vero-cpp recover /tmp/vero-records
```

`build.sh` uses `/usr/bin/clang++` by default (`CXX` may name another compiler),
C++23, `-O2`, and `-Wall -Wextra -Wpedantic -Werror`. It requires an absolute output
path outside this project, resolves directory symlinks, and rejects output
symlinks. Missing tools/build errors fail; there is no interpreter fallback.
Products from `test.sh` live in a temporary directory and are removed on exit.

Verified 2026-10-16 UTC on macOS 26.6.2 arm64, Apple clang 21.0.0
(`clang-2100.3.34.2`), libc++, Python 3.15.0, via `/usr/bin/clang++`:

- `comparisons/cpp/test.sh`: focused controls pass with `-O0 -g` and `-O2 -g`;
  the debug and optimized CLIs each pass all 45 shared cases.
- The same script builds focused controls and CLI with
  `-O1 -g -fsanitize=address,undefined -fno-omit-frame-pointer`. Controls and 45/45
  shared cases pass with no sanitizer diagnostics, including closed stdout.
- Sources formatted using the Xcode toolchain's `clang-format` (LLVM style,
  four-space indent, 100-column limit).

Other compilers, platforms, LeakSanitizer, native OOM, and performance are untested.
Policy refusal is not native allocation qualification. A top-level allocation
exception is a failing CLI run, not a recoverable typed insertion refusal.

## Ownership and representation

`Records` is move-only and retains a byte vector plus offsets. Entries retain
immutable shared ownership, so they cannot dangle when an index is destroyed.
Recovery checks exclusive ownership at runtime before transferring the original
vector; a live entry causes an error, not a hidden copy. Once entries end, recovery
mutates and reparses that same allocation. This single-threaded sharing protocol
is not C++ borrow checking. Output serialization copies bytes into its output
vector, separately from retained input storage.

The framed source owns its input and shares ownership of its pool handle.
`Processor` owns the source. `Lease` and `Frame` are move-only; lease destruction
returns the actual scratch resource. The lease retains pool state, so even a frame
outliving its source/pool handles has safe backing storage. A `ByteView` shares the
scratch allocation and validates the checkout generation on every byte access.
Expired views throw while backing storage remains alive. This avoids dangling
spans, at the cost of reference counting and dynamic checks; it does not reject
conflicting uses at compile time. It is a single-threaded protocol, not synchronized
shared access.

`next_selected` is a source-constrained returning filter: it decodes for selection,
destroys rejected items before retry, and moves the actual selected item to its
caller. The generic processing loop calls an extracted `const Item&` helper and
uses `std::bind_front` on the named accounting method. `Row` explicitly copies
selected payload bytes from the view and is then move-only. `Bounded<T>` uses the
same `std::expected<void, Refused<T>>` insertion API for rows and move-only leases;
refusal returns the actual `T`, not an identity-shaped replacement. Vector growth
can throw `std::bad_alloc` and is not modeled as policy refusal.

Writers are noncopyable polymorphic resources, owned through `std::unique_ptr`.
The buffered writer owns its sink, and successful completion transfers it. A
completion error owns the actual live buffered writer, allowing a retry of its
exact retained suffix. `with_buffer` keeps a body success only until completion:
completion failure invokes that value's RAII destructor; body failure discards
pending bytes without a flush. Destructors release resources and never perform
fallible completion. Memory observations share a separate state object; they do
not substitute for ownership of the writer.

The four-byte scratch buffer, two-byte pending limit, and bounded row count are
logical limits. Shared control blocks, vectors, row payloads, and JSON observation
storage allocate; total native memory is not exactly bounded like a fixed native
arena. There are no hidden payload clones to make frame borrowing appear possible.

## Focused checks and language observations

`tests.cpp` supplements final shared JSON observations with actual refused lease
identity/reuse, stale-view rejection with storage alive, a frame outliving its
source handles, cumulative short-success plus error-prefix progress, zero-progress
termination, and a failed drain accepting zero new input. Completion controls
check the same live buffer identity, exact retry suffix, success destruction,
owned sink lifetime, and no flush on body failure. A records control rejects
recovery with a live entry, then verifies original allocation identity after the
entry ends. Compile-time assertions protect the move-only resource types.

Moves and RAII compose refusal, helper extraction, and failed completion without
copying resource-bearing values or introducing a split processor record. The
price here is dynamic view validation and retained shared storage. C++ concepts
constrain the source's operation shapes; templates are instantiated for callers,
not Vero-style check-once generic proofs or lifetime relationships. The progress
API also shows why failure propagation must preserve accumulated earlier success
plus the error's own prefix, while keeping old drain progress distinct from new
input acceptance. These are concrete interface obligations for Vero, not evidence
of Vero execution, soundness, or performance superiority.

## Result-projection control

[controls/result_projection.cpp](controls/result_projection.cpp) names an applied
anonymous callback type with `std::invoke_result_t` and stores it in `Saved<C,T>`.
Scalar captures permit a downstream copy-construction bound; the Entry capture
owns a noncopyable unique_ptr payload. The actual payload survives helper return
and storage, then releases once. Compile-time checks distinguish two lambda
identities and reject copying that resource-bearing callback. Naming/instantiating
the result types makes no runtime producer call.

From the repository root:

```sh
(
set -eu
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
for level in 0 2; do
    "${CXX:-/usr/bin/clang++}" -std=c++23 -Wall -Wextra -Wpedantic -Werror \
        -O"$level" comparisons/cpp/controls/result_projection.cpp -o "$out/result"
    "$out/result"
done
"${CXX:-/usr/bin/clang++}" -std=c++23 -Wall -Wextra -Wpedantic -Werror \
    -O1 -g -fsanitize=address,undefined -fno-omit-frame-pointer \
    comparisons/cpp/controls/result_projection.cpp -o "$out/sanitized"
"$out/sanitized"
clang-format --dry-run --Werror \
    -style='{BasedOnStyle: LLVM, IndentWidth: 4, ColumnLimit: 100}' \
    comparisons/cpp/controls/result_projection.cpp
)
```

Verified **2026-11-13**, macOS arm64, Apple clang 21.0.0
(`clang-2100.4.1.1`), libc++, C++23: -O0, -O2 and ASan/UBSan runs exit zero;
clang-format 23.1.5 passes the shown style check. This is separate from the older
full-CLI checkpoint above. Other compilers/platforms and LeakSanitizer are unrun.

The control has **no value defaults**, static origin checking or Vero-style public
opacity. C++ auto-return deduction can instantiate a template body to obtain the
type; it is not Vero's checked-once public result scheme. unique_ptr/string payload
storage allocates. No allocation, normalization-cost, editing-speed, lifetime
uniformity or Vero frontend/native qualification follows from this control.
