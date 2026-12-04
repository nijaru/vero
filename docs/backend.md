# Native backend

> **V1 prototype status.** Compiler implementation is paused while the
> [V2 design](spec/README.md) finalizes.

This describes the current native implementation, internal ABI and target limits,
not additional source-language restrictions. [The V2 specification](spec/README.md) owns
intended meaning, [language](language.md) current support, and
[conformance](conformance.md) source-specific qualification. Use the
[implementation route](README.md#implement-or-qualify-an-accepted-contract) when
changing this machinery.

## One checked input

`src/backend/mlir.rs` lowers the opaque `CheckedProgram` to MLIR's LLVM,
arithmetic, and control-flow dialects. Function, field, and variant IDs, types,
owned parameter types, lexical blocks, and checked Copy/Move acquisitions come from the
checker. Lowering neither reparses source nor supplies missing semantics. The
compilation's source table maps checked spans to static trap-location labels;
source text is not used to recover operations or ownership facts.

Native function instances come from checked templates in `src/ir/instances.rs`.
Their machine identity uses the declaration and concrete physical type arguments;
origins erase only after checking. Calls, function addresses, entry, and Drop hooks use remapped
instance IDs, while source identities and proof ownership stay with declarations.
Native discovery starts at the checked hosted entry, then follows checked calls,
address-taken functions, cleanup hooks, and the shared field/payload/pointee type closure. Uncalled functions,
unused nominal declarations, and phantom call arguments are not independent roots.
All source bodies are still checked. Hook type arguments follow the checked
implementation-binder mapping rather than nominal argument order.

Instance generation does not rerun type/access checking or rederive acquisition,
receiver adjustment, pattern acquisition, or source reachability. A sufficient
constructor-growth proof diagnoses unbounded selected call/cleanup expansion;
separate instance, type-term, and cumulative-work budgets diagnose implementation
limits when no such proof applies. Nominal substitution is preflighted before
allocating expanded terms. These budgets are compiler limits, not source-language
finiteness or termination rules. The supported generic contracts and remaining
restrictions are in the [language reference](language.md#generic-functions).

`src/backend.rs` owns tool invocation. It compiles the standalone Rust runtime
in `src/runtime.rs`, links its LLVM IR with the program, optimizes the combined
module, and links a native executable.

A failed tool stops the build. Diagnostics include its exit status or terminating
signal, even if it emits no output.

## Building and installing

Native builds require the latest stable Rust and the LLVM 23 tools `mlir-opt`,
`mlir-translate`, `llvm-link`, `opt`, and `clang`. Set `LLVM_BIN_DIR` to their
common directory, or place that directory on `PATH`. `RUSTC` selects the runtime
compiler executable.

`build SOURCE [-o PATH]` checks the source graph before invoking tools. It uses
an exclusive private staging directory in the output parent. The pipeline is:

1. Compile the embedded runtime to LLVM IR and a static archive, using one
   code-generation unit, optimization level 2, and panic abort. Check the LLVM
   tool versions while the runtime compiler runs. Collect the runtime compiler's
   result even if the version check fails; runtime preparation errors take precedence.
2. Take the target triple and data layout from that runtime IR, instantiate
   checked function templates with concrete types, then emit MLIR.
3. Verify and lower MLIR, then translate it to LLVM IR.
4. Link program and runtime IR and optimize with `opt -O2`. Runtime helper
   bodies remain available for optimization, rather than opaque external calls.
5. Generate optimized machine code with `clang -O2`, the same explicit target,
   the runtime archive's standard library objects, and Rust's reported native
   library requirements.
6. Atomically rename the successful staged executable to the requested path.

Checking, tool invocation, compilation, and installation failures do not replace
an existing artifact. Outputs cannot overwrite loaded sources or a manifest used
by the build, including a loaded dependency's manifest. Scratch removal
is best-effort. There is no persistent cache or public artifact wire format.

`run SOURCE -- ARGUMENTS` uses that same route with a temporary executable,
forwards OS-string arguments, and propagates its exit status. Signal termination
maps to CLI status 1. `test --project PATH` lazily prepares one runtime and
validates the native toolchain once per invocation. Each checked target gets its
own lowering, optimization, link, and executable stage. The private runtime
stage is removed when the invocation ends, including on a target failure.
Source checking invokes no backend tools or build scripts.

## Internal runtime boundary

The hosted layout is currently 64-bit. Native int/uint are distinct source and
instance types, each lowered to i64 on this target; fixed i64/u64 remain separate
types even though they have the same physical width. No native32 target is supported.
void is zero-sized, bool occupies one
byte in memory, integers occupy their declared 1/2/4/8 bytes, and opaque owner
handles occupy eight bytes. f32/f64 occupy four/eight bytes.
Ordinary references contain an eight-byte storage pointer. References to Slice[T]
contain an inline data pointer and int length (16 bytes); Slice[T] itself has no
value layout. A reference to ByteView/TextView still points to its descriptor and
is thin. ByteView/TextView values contain their own data pointer and length.
Function pointers contain an LLVM code pointer, without an environment or stored
argument/result values. Invocation binders, domains and proof-local regions have
no runtime fields; those checking-only terms erase before native instance/layout
identity is selected, while parameter/result shapes remain in specialization keys.

`src/backend/mlir/pointers.rs` owns the indirect-entry ABI. Formation addresses a
private bridge for the selected source instance. Every bridge has the same result
convention: `{ i64, f64 }(context, output_pointer, arguments...)`. Primitive scalar
and pointer-valued results use the appropriate register lane; other results use
caller-owned output storage. f32 bits occupy one vector lane of the floating
carrier without numeric widening, preserving their bits and register class. The output argument is always present and is an ordinary pointer, never
`sret`; it is null when unused. This prevents a wide aggregate destination from
shifting arguments when the actual target's public result is uninhabited. The
current hosted64 targets have integral 64-bit pointers; this register carrier is not a
portable public ABI or a change to opaque runtime-object layouts.

The bridge calls the actual source instance with its unchanged direct-call ABI.
It forwards raw arguments/results without introducing another owner or cleanup
frame. A nonreturning target writes no output and reaches `unreachable`. The caller
marks aggregate result storage initialized only after normal return. Scalars use
register lanes rather than an output-memory round trip or crossing register classes. Nested callback adaptations
therefore preserve one environment-free code pointer, including inside tuples;
no captured adapter state, allocation or result-type-dependent hidden argument
is introduced. Direct calls, hosted entry and runtime destructor callbacks retain
their existing ABIs. [Conformance](conformance.md#indirect-call-result-abi-cost)
records the bounded cost comparison, not a universal zero-overhead claim.

An applied unary variant constructor has an indirect entry of its own. The
checked tag and physical pointer type select the entry; it writes the tag and
transferred payload into the caller's aggregate result slot. It needs no
environment, source-function bridge, or intermediate owned payload.

Checked origins erase from native layouts and signatures, not from source
checks. Records and structural tuples use naturally aligned fields in declaration/
position order; enums and results use an integer tag and aligned payload storage sized for their
largest variant. This is an internal target representation, not a portable
language layout or a public interoperability ABI. Product packing consumes component
sizes/alignments independently of target selection. Its unit model checks 32-bit and
64-bit word layouts, including thin/fat reference components, padding and coincident
zero-sized fields; this does not provide a native32 checker, ABI or runtime.

Layout interning traverses inline owners iteratively in child-first order before
following deferred List and reference pointees. Deep nominal chains do not consume
one host-stack frame per declaration. Shared graphs and recursive owned trees retain
shared layouts and destructor callbacks, including tuple-valued List elements;
no incomplete layout or per-element boxing
is introduced. Unsized slice places retain type identity without acquiring a value
layout; slice references qualify their Sized element instead of an unsized pointee.

List views obtain data through `k_rt_list_data(handle, alignment)` and length through
`k_rt_list_len(handle)`, not by interpreting a runtime object in generated code.
The data API lends the stable allocation under the checked owner loan. Empty owners
use an aligned, non-null sentinel without allocating an owner or payload; zero-sized
elements retain their logical count. These addresses grant no permission beyond
the initialized elements. View descriptors neither own nor destroy those elements.

Runtime calls use scalar integers and opaque pointers, with pointer outputs
for owned results. Signless LLVM i64 carries collection lengths, offsets,
argument indexes, and file limits as Rust i64, implementing source int on the
hosted64 target. `k_rt_argument(ctx, index: i64, out)` and
`k_rt_read_file(data, len: i64, limit: i64, out)` return signed i64 statuses.
`k_rt_stdin_read_into(data, len: i64, out)` borrows initialized mutable byte
storage and writes a successful count into a separate i64 slot. Lowering reads
that slot only on success. The runtime temporarily duplicates process stdin
to avoid buffered read-ahead or masking descriptor errors.
`k_rt_print_i64(value: i64)` and `k_rt_print_u64(value: u64)` likewise return
i64 statuses; both print exact decimal plus LF and flush on success. A Write
failure can follow partial output or a failed flush; statuses do not report
progress and do not make resubmission safe. Byte writes pass LLVM
i8 values to Rust u8 parameters; byte reads retain that width until an explicit
numeric conversion. Status codes, layout parameters, and the context's native
argc retain signed contracts.
Object byte extents and every logical list count are bounded by int.MAX;
zero-sized lists obey the same count limit without allocating payload storage.
Status zero means success; statuses 1–6 map to `IoError` variants Argument,
Open, Read, TooLarge, Write, and InvalidPath. The latter rejects an embedded NUL
before attempting to open a file; limit validation takes precedence. A stack context carries borrowed native argument pointers
through source calls; there is no mutable
global argument store. Only requested arguments are copied.

ByteView and TextView share the internal pointer/int-length descriptor layout,
but remain distinct checked types. Text literals are UTF-8-checked during lexing;
byte literals admit arbitrary hexadecimal byte escapes. Both lower to static
global data without allocation. `.as_bytes()` constructs a borrowed descriptor;
`.count_scalars()` scans a valid TextView through the scalar runtime ABI without
revalidating it. `TextView.validate` scans a ByteView through
`k_rt_text_validate(data, len) -> i64`: the runtime returns len for valid input,
or the first invalid sequence's start offset (strictly below len). Native
lowering constructs a same-storage TextView only on success; failure constructs
`Utf8Error.InvalidSequence(offset)`. Utf8Error uses a tag and int payload;
payload-free I/O and numeric error enums retain their scalar-tag layouts.
The checker retains the source loan through the successful Result component.
No allocation, byte copying, or redundant success-path validation is introduced.

Slice lowering uses scalar status functions before computing a subview pointer.
`k_rt_slice_status(len, start, end)` returns 0 for success or 1 for bounds failure.
`k_rt_text_slice_status(data, len, start, end)` first checks bounds, then reads at
most one byte at each nonterminal endpoint of valid text. Its status is 0 for
success, 1 for bounds, 2 for a start-boundary failure, or 3 for an end-boundary
failure. Negative endpoints are bounds failures. `.try_slice` maps failures to
SliceError, carrying the offending int endpoint for Boundary. `.slice` traps
instead. SliceError has a tag and space for the Boundary payload even when Bounds
is active. No subview pointer or TextView is constructed on a failure edge.

Slice `split_at_mut` lowers in `src/backend/mlir/views.rs`. It loads the captured
fat descriptor and rejects mid with an unsigned comparison against its nonnegative
int length, covering negative and too-large inputs before offset arithmetic or
child address formation. On success it scales mid by the checked element allocation
size, computes the tail with an unflagged byte GEP, and stores two true fat references
in the ordinary tuple layout. It reads, relocates and destroys no T and calls no
allocator or element callback. Empty sentinels, one-past endpoints and coincident
zero-sized positions need no runtime borrow certificate. LLVM's
[23.1 GEP contract](https://releases.llvm.org/23.1.0/docs/LangRef.html#getelementptr-instruction)
defines this address-only, unflagged arithmetic; source bounds and logical permission
remain checker/lowering obligations.

TextBuilder and Text are checked records from `std/text.vro`. The builder
validates and holds the existing Bytes handle. Append uses
`Bytes.extend_from_slice` without revalidating either side. Both within-buffer
append forms validate offsets with the matching `TextView.slice` or `try_slice`
and end the borrow before calling the same private runtime primitive with the
exclusive owner slot and the two offsets. The runtime reserves space before copying; after
possible relocation it derives both addresses from the resulting backing,
without holding a source pointer across growth. Allocation status travels back
as `AppendWithinError.Allocation` in `try_append_within`; invalid ranges return
earlier as `.Range`. Hosted allocation failures use trusted `never` operations
with distinct OOM and capacity-overflow diagnostics and no unwinding.

Text stores a private tagged payload in checked source. The static case
stores the selected `TextView[origin static]` directly; share and range need
neither a managed handle nor a count, and cleanup does not free literal data.
The managed case stores an opaque handle and a byte start and length. A
nonnull handle points to a backing with an execution-confined strong count
that owns the original Bytes handle. Range selection validates the requested
offsets against the current span using ordinary slice operations. The managed
view primitive forms the byte address from the backing and stored offset
using an unflagged GEP. It uses the stored length without revalidating it.
Both cases lend through the current Text owner. Compaction feeds that view into
the appropriate copy constructor and retains neither the original handle nor
its loan.

Freeze allocates only backing metadata. Recovering Bytes first rejects static
backing and partial managed spans. The last owner of the full managed span can
then release the metadata and transfer the original Bytes without allocating.
Both runtime primitives take an owned input and an output slot. Status zero transfers the runtime
owner to that slot; refusal leaves the input untouched. Lowering chooses the
Result tag and initializes only the selected payload. The library then builds
the public typed error, without allocating diagnostic state. Null denotes
empty unallocated text and needs neither metadata nor counting. Sharing a
nonnull backing increments its count; generated field cleanup releases it.
Only the last release destroys the buffer.

`Bytes.reserve` is checked source from `std.alloc`. Its private primitive
lowers to `k_rt_bytes_try_reserve(owner_slot, additional: i64, site, site_len) -> i64`:
negative additional counts trap at the embedded source site; 0 is success, 1 is
allocator refusal, and 2 is positive count/layout overflow. The library
constructs `Result[void, alloc.AllocationError]`; generated code does not inspect
Rust allocator objects. Reservation covers both payload and owner metadata,
publishes only after both succeed, and preserves the prior owner/capacity/contents
on failure. Zero reservation allocates nothing.

`Bytes.extend_from_slice` checks the same exclusive destination and a disjoint,
live `ByteView` source. It lowers through `std.alloc` to one
`k_rt_bytes_try_extend(owner_slot, data, len) -> i64` call. The runtime uses the
same reservation as `Bytes.reserve` and copies bytes only on success, without
further allocation. An empty source does not allocate or publish an owner.
`Bytes.push` likewise lowers through `std.alloc` to one
`k_rt_bytes_try_push(owner_slot, value: i8) -> i64` call that reserves one byte
through the same path before appending and leaves the owner, data pointer,
capacity, and contents unchanged on refusal. The
[language reference](language.md#bytes-and-builtins) owns the public insertion
promise and remaining fatal-allocation APIs.

Unallocated empty Bytes/List owners use null handles: construction allocates neither
payload nor owner metadata. Length, empty views, and destruction accept this sentinel;
indexing checks bounds before dereferencing it. Initialization flags, not handle bits,
distinguish initialized ownership and typed-error results. Copying empty bytes and
appending empty text also need no owner allocation.

First insertion receives the writable handle slot, initializes opaque owner metadata,
and updates that actual caller slot. List insertion supplies its checked element
layout, destructor callback, and entry context; generated code never inspects a Rust
object. Bytes own an opaque buffer. Lists own contiguous aligned element storage and,
for elements requiring cleanup, a generated C-ABI destructor callback. Callbacks
receive the hosted entry context and element address; opaque lists retain that
context until destruction, allowing destructor code to access arguments without
a global store. Empty lists have no elements or callback obligation; the first
insertion registers that metadata. The entry context outlives all generated owners.
Both push forms transfer an initialized value without cloning. Both growth forms
use the same runtime reserve/push entry points and scalar status. Lowering builds
the checked Result only for `try_reserve` and `try_push`, using the original owned
input in a refused push. Hosted lowering traps on a nonzero status without
materializing a Result or cleaning up the refused owner. Checked List indexing uses
`k_rt_list_at` only after index effects finish; the handle is loaded from the captured
owner slot at that point. Slice places carry fat-descriptor storage, not an element
pointer. Checked Index evaluates that recipe before the index, then extracts its
current data/length, checks bounds and forms the element address. A nonplace base
already contains frozen owned bits. Indexed Copy reads load the resulting place;
affine elements remain borrowed and cannot be extracted. Indexed assignment follows
ordinary RHS-first replacement and destroys the old initialized element at its actual
runtime address. Neither Slice storage-shape traversal nor indexed borrowing creates
an owned Slice layout or per-element boxing. Byte indexing lowers
into an unsigned bounds check and native byte load. Since every valid length fits
int.MAX, that comparison rejects negative int indexes as well as high positive ones
before computing an element address. Immutable byte parameters
retain a descriptor snapshot while available; mutable storage is read afresh.

Lowering explicitly tracks initialized owner slots and temporary ownership.
Each checked call/prefix operand pairs its expression with owned storage or a delayed
exclusive-reference recipe. Ordinary reference arguments own descriptors; there is
no borrowed-place call operand. Copy/Move acquisition is explicit in the checked
expression, not selected by native argument preparation. Moves disarm the previous
owner or selected owned field; completed calls and constructors transfer prepared values.
Hook-free inline records and tuples carry field-indexed cleanup flag trees.
Intact custom-Drop, variant and indirect owners keep whole-value flags. Field selection preserves the
corresponding owned flag subtree; selection through borrowed storage does not acquire
ownership. Each cleanup-bearing leaf has a distinct flag even when zero-sized fields
share a byte address. Flags are allocated and initialized in the function entry so
they dominate branches and loop backedges. Cleanup-free subtrees use a constant
owned-storage marker: lowering neither allocates flags nor recursively expands their
inline products. Selecting a field from that marker still yields owned storage, not
a borrowed address. Their source initialization and logical zero-sized field identity
were already checked.

Whole/subtree transfer disarms all source flags beneath that node and arms the new
owner. Repair conditionally destroys remaining old fields in declaration order and
then arms every installed field. Partial root replacement and lexical/expression
cleanup use the same flag tree, never a whole-record destructor on missing fields.
Generic instance layout may determine physical flag storage, but it does not select
new acquisitions or recheck source readiness. Structural tuples use the ordinary
source aggregate call ABI, including indirect calls; their components cross no Rust-object layout boundary. The scalar/opaque
runtime ABI is unchanged.
Abandoned prefixes
retain their acquired owners for ordered cleanup; they do not transfer them to an
uninvoked callee. Indirect invocation evaluates and loads its checked callee before
preparing any arguments, preserving that selection through later source-slot changes
and interrupted preparation.
A recipe captures only its inner address during left-to-right preparation. After
all operands complete, invocation materializes owned reference descriptors without
reevaluating addresses. An interrupted prefix discards its captured addresses
without activation. Intrinsic collection/byte implementations project the owned
reference descriptor to its declared referent; they never treat its descriptor
slot as the owner handle slot. Pointer capture emits no reference-derived alias assumptions. Interleaved expression and lexical cleanup regions preserve
temporary lifetimes and scope-exit order, including returns and `?`. Locals and
parameters drop in reverse declaration order; record/tuple fields in declaration/
position order. Wildcards and remainder leaves are not lexical owners: after all pattern
leaves relocate and aggregate ownership is disabled, discarded leaves are destroyed
in declaration-path order before the body. Plain `let _` owns only its full-expression
region. Borrowed wildcard descriptors never destroy the original referent.
Exclusive descriptors are affine but require no cleanup; destroying a
descriptor never destroys its referent. Borrow last use is not a destruction
point. Checked nominal Drop hooks run through ordinary source-function calls
before automatic fields or the selected payload. Drop functions and nested list
callbacks carry the same context. A trap in a hook terminates without unwinding
remaining owners; hooks cannot return typed errors. Finite borrowed hook
dependencies use ordinary checked DATA and entitlement, including referenced
payloads; exclusive Element dependencies and recursive borrowed schemas remain
unsupported.

The allocator and opaque-handle boundary uses unsafe Rust and generated native
memory operations. Their validity depends on the checked program, lowering,
and runtime contracts.

## Runtime behavior and targets

Ordinary integer arithmetic and shift counts remain checked under optimization.
Operations use the checked width and signedness. Wrapping methods use unflagged
fixed-width operations; saturating methods select the appropriate signed or
unsigned bound on overflow. Division guards zero and normalizes signed MIN / -1
before emitting operations that would otherwise produce LLVM poison. Integer
operations lower in `src/backend/mlir/numerics.rs` from checked identities.

`src/backend/mlir/conversions.rs` lowers explicit conversions from their frozen
destination and policy. Internal i128 comparisons preserve mathematical signed
values and the u64 high bit. Checked conversions guard range before truncation;
fallible conversions publish OutOfRange rather than an invalid payload.
Wrapping conversions extend or truncate bit patterns; saturation clamps first.
No public i128 type or runtime-object representation is introduced.

f32/f64 literals arrive as selected-format bit patterns. Arithmetic uses typed
floating operations without fast-math flags; ordinary multiply/add are separate,
while resolved `mul_add` emits LLVM fma. Equality/order use ordered comparisons;
inequality also succeeds for unordered NaN operands. Signed zero and gradual
underflow remain part of the scalar contract. Numeric conversion destinations
and policies arrive resolved; integer-to-float and format conversions use typed
rounding operations. Exactness checks preserve signed zero/infinity and reject
NaN. Float-to-integer and integer-to-float round-trip casts validate their operand
ranges and select a safe zero before LLVM fptosi/fptoui. No invalid cast executes
behind a later Result/error selection; finite narrowing overflow and precision
loss produce distinct typed errors.

Fallible methods construct ordinary typed Results with the receiver's scalar
payload. Division/remainder and shifts normalize invalid inputs before LLVM
operations; numeric failure produces the appropriate NumericError variant.
Bitwise operations retain the selected width; right shift sign-extends signed
values and zero-fills unsigned values. Counts keep their own integer type until
validated or reduced modulo the left width, then convert safely to LLVM's
required operand width. Rotations use funnel-shift intrinsics with identical
value inputs, avoiding a width-sized shift at zero. Invalid arithmetic,
conversion ranges, shift counts, indices, slice bounds, and entry statuses
trap with status 70. Trap calls lend a static `path:line:column` byte label through
the scalar runtime ABI. Runtime bounds/growth helpers receive that label explicitly;
there is no ambient last-operation location or runtime source-file lookup. Nested
operands and callees use their own spans, and the enclosing operation resumes its
span afterward. Hosted exit-status checks identify the main body. Internal ABI
violations may lack a source site; allocator abort remains a separate termination
policy. u8 byte arguments cannot carry an out-of-range value;
there is no separate runtime byte-range check.
Operands evaluate left-to-right, Boolean operators short-circuit, and record
initializers evaluate in written order. Normal and typed-error exits clean up
initialized owners; traps, allocator abort, and process termination have no
cleanup guarantee. `List.try_reserve` and `List.try_push` report typed refusal;
`try_push` transfers the acquired item to the list on success or to the error
on refusal. Hosted `List.reserve` and `List.push` terminate on allocator refusal
and count/layout overflow. Bytes growth and recoverable Text copy and append
report typed allocation errors.

File reads reject negative limits and check `limit + 1` against int.MAX and
addressable storage before opening, returning TooLarge on failure. They detect a
byte beyond the cap, which bounds accepted bytes rather than peak allocation.
Argument access rejects negative or at-least-argc indexes with Argument before
computing an argv address; native argc is validated separately.
Arguments and paths preserve Unix bytes. Output uses a temporary owned duplicate
of stdout, preserving typed write and flush failures even when stdout is invalid.
Flushing is not disk
synchronization, and destruction is not successful finalization. Hosted entry
accepts void/i64 success and closed application errors. The checked entry policy
selects status; reporting lends a static qualified type/outer-variant byte label
to the runtime rather than passing an IoError ordinal. It allocates no message
and ignores reporting failures. After reporting, generated code destroys the
returned error using the live entry context and returns 1. A destructor trap
still terminates with 70; void success returns zero.

[Verification](conformance.md#platform-evidence) owns source checkpoints,
tool versions, qualified routes, and runner failures. Native macOS and Linux
routes are qualified only at those recorded checkpoints; container evidence is
not a claim about other distributions, libcs, or bare-metal environments.

Windows and 32-bit runtimes are unsupported. The native runtime compiler must
emit the same OS and architecture as the Vero binary. A `RUSTC` override cannot
change that target after checking has selected the project's source files. The
CLI exposes no cross-target flag, source FFI, freestanding route, or device runtime.
