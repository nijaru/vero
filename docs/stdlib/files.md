# Files and paths

[Standard library](README.md) · [`std.fs`](#stdfs) · [`std.path`](#stdpath)

## `std.fs`

### Files

```vero
pub enum SeekFrom { Start(int), Current(int), End(int) }
fn seek(mut self, pos: SeekFrom) -> int ! IoError
fn open(path: Str) -> File ! IoError
fn create_new(path: Str) -> File ! IoError
fn create(path: Str) -> File ! IoError
fn open_append(path: Str) -> File ! IoError
fn sync_all(mut self) -> void ! IoError
fn read(mut self, mut buf: [u8]) -> int ! IoError
fn lines(mut self, limit: uint? = None, crlf: bool = false) -> opaque Cursor[Result[Str, IoError]] from self
fn close(mut self) -> void ! IoError

impl Write for File {
    type Error = IoError
    fn write_all(mut self, input: [u8]) -> void ! IoError
}

impl TextSink for File {
    type Error = IoError
    fn write_str(mut self, text: Str) -> void ! IoError
}

impl Output for File {
    fn flush(mut self) -> void ! IoError
}
```

`File.open` opens a read-mode file. `read` initializes no new
slots. It fills a prefix of an initialized buffer and leaves the
remainder untouched. A zero count on a nonempty offer means EOF.
An empty offer performs no I/O.

`File.open` reports `NotFound` for a missing file and `PermissionDenied`
when the host denies access. `File.create_new` opens
for writing only if it can create the file exclusively. An existing path
returns `AlreadyExists` without truncation.

Import `SeekFrom` from `std.fs`. `seek` changes the byte
position relative to the beginning, current position or end and returns the
new absolute position. A negative `Start`, a negative resulting position or
a closed handle gives `InvalidInput`. Seeking past EOF does not extend a
file by itself. Seeking does not disable OS append mode.

`File.create` opens a write-mode file, creating it if absent and truncating
it if present. `File.open_append` also opens for writing and creates the
file if absent, but never truncates it. On a regular file it requests OS
append mode: each underlying write starts at the then-current end, not at
an offset saved when the handle opened. `write_all` can issue more than
one write. Other writers can interleave, and a failure can leave an accepted
prefix. This is not an atomic record or a crash-durability guarantee.
Use `File.open` separately to read back the file.

Empty paths and paths containing NUL return `IoError.InvalidPath`;
unclassified open failures return `IoError.Open`. Reads and writes that require
a different mode report `IoError.Read` and `IoError.Write`, respectively.
`File` has no Vero write buffer. Its `flush` on a writable file
reaches the same OS acceptance boundary as a successful `write_all`.
Neither `flush` nor `close` requests storage synchronization.

`file.sync_all()` on a live writable file makes a blocking POSIX `fsync`
request for that file's data and metadata. It returns when the host reports
completion or failure; it does not close the file. A closed or read-only
handle, or a host refusal, returns `IoError.Sync`. Failure does not roll
back accepted writes. Do not blindly repeat an append if sync fails.

Syncing a file does not sync its parent directory after creation or rename.
The filesystem and device determine what survives power loss. On macOS this
operation requests `fsync`, not `F_FULLFSYNC`.

`lines` lends a buffered line cursor with exclusive access to the file.
It may read ahead and validates UTF-8. Only LF ends a record and is
omitted. By default CR is data, even immediately before LF. Use
`file.lines(crlf: true)` or `stdin().lines(crlf: true)` to remove one CR
immediately before LF, as `Str.lines(crlf: true)` does. A bare CR at EOF remains data.
Both file and standard input cursors implement `Cursor[Result[Str, IoError]]`
with `next(mut self) -> Result[Str, IoError]? from self`. A successful read gives `Some(Ok(line))` (even
for an empty line) or `None` at EOF. Finish using a borrowed line before
advancing or dropping the cursor.

There is no preset line limit. For untrusted input, set a byte budget
such as `stdin().lines(limit: 65536)`. It counts bytes before LF or
through EOF for an unterminated record. The budget counts the CR even
when `crlf: true` removes it from the result. Exactly the limit is allowed;
`limit: 0` permits only empty lines. If a line exceeds the limit, the cursor
reads at most one byte beyond it and reports `IoError.TooLarge` without
scanning for the next line. Read failure or allocation refusal during refill
returns `IoError.Read`. The cursor reports either error once, then returns
`None` on every subsequent call to `next()`. An exhausted cursor stays
exhausted even in a cancelled scope. On a live cursor, `IoError.Cancelled`
leaves the next record available for a later step.

A malformed line within the byte limit returns `IoError.InvalidUtf8` and
consumes that line without visiting it. Effects from earlier visits remain.
A later traversal of the same cursor resumes with the next line, or reaches
EOF if there is none. An overlong line returns `IoError.TooLarge` even if it also
contains invalid UTF-8.

`for step in file.lines() { let line = step?; ... }` propagates read errors.
To recover, handle the `Result` inside `Some` instead.
Unread buffered bytes remain with
the live cursor between traversals. Dropping the cursor
discards unread buffered bytes and leaves the file at the position reached
by read-ahead. For exact byte resumption, keep the cursor for subsequent
traversals or use `File.read` directly.

`close` relinquishes the underlying handle and leaves the `File`
closed on either outcome. Closing an already closed file succeeds.
Read, write, and flush operations on a closed file report `IoError`.
Dropping a live file performs a best-effort close and ignores errors.
Both explicit and implicit close can suspend, even during cancellation.
Call `file.close()?` when the caller needs to observe
close errors, including any flush error the close operation reports.

```vero
fn read(path: Str, max_bytes: int = 67108864) -> Text ! IoError
fn read_bytes(path: Str, max_bytes: int = 67108864) -> Bytes ! IoError
```

Import `std.fs` and call `fs.read(path)` for text or `fs.read_bytes(path)`
for bytes. `read` is a reserved access keyword, so call it through the module
rather than importing it as a bare name.

Both read an entire file into owned storage with a default limit of 64 MiB.
Pass the limit positionally or as `max_bytes: limit`. Invalid paths and
negative limits are rejected before opening. Exactly the limit is allowed,
with at most one additional byte read to detect excess (`IoError.TooLarge`).
`read` validates the complete input as UTF-8 before returning `Text`,
without copying to another byte buffer. It preserves the input bytes,
including any BOM or line endings. Invalid UTF-8 returns
`IoError.InvalidUtf8`. `read_bytes` returns the raw bytes without validation.
Failure drops partial storage and releases the file.

See [blocking I/O](io.md#blocking-io) for when file and directory
operations can return `IoError.Cancelled` without starting.

### Filesystem operations

```vero
fn write(path: Str, text: Str, atomic: bool = false) -> void ! IoError
fn write_bytes(path: Str, data: [u8], atomic: bool = false) -> void ! IoError
fn exists(path: Str) -> bool
fn is_file(path: Str) -> bool
fn is_dir(path: Str) -> bool
fn create_dir(path: Str, parents: bool = false) -> void ! IoError
fn remove_file(path: Str) -> void ! IoError
fn remove_dir(path: Str) -> void ! IoError
fn rename(from: Str, to: Str) -> void ! IoError
fn entries(path: Str) -> DirEntries ! IoError
fn entries_bytes(path: Str) -> RawDirEntries ! IoError
pub enum EntryKind { Unknown, File, Directory, Symlink, Other }
fn DirEntries.next_with_kind(mut self) -> (Str, EntryKind)? ! IoError from self
fn RawDirEntries.next_with_kind(mut self) -> (view [u8], EntryKind)? ! IoError from self
fn read_dir(path: Str, max_entries: int = 65536) -> List[Text] ! IoError
fn sync_dir(path: Str) -> void ! IoError
pub struct Metadata { pub size: int, pub is_file: bool, pub is_dir: bool }
fn metadata(path: Str) -> Metadata ! IoError
fn file_size(path: Str) -> int ! IoError
```

`write` and `write_bytes` create or truncate a file. `write` writes the UTF-8
bytes of `text` unchanged; `write_bytes` writes the supplied bytes. By default
neither call is atomic or necessarily durable. An error after opening can leave
a truncated or partially written file.

Pass `atomic: true` to `write` or `write_bytes` to publish a complete replacement.
The operation opens the parent directory once, writes to a new file in that
directory, closes it, then publishes it with one same-directory rename. When
replacing an existing file on a filesystem that supports atomic rename, a
concurrent open sees either the old file or the complete new file, not an
intermediate version. Existing handles
and other hard links still refer to the old file. If the destination is a
symlink, replacement changes the link's directory entry, not its target.
Replacement requires write and search access to the parent directory, but not
permission to list it or write to the old file. It cannot replace a directory. The new file is created with mode
bits no broader than `0600`; it does not preserve destination permissions,
ownership, or other metadata.

Empty paths, embedded NUL, trailing slashes, and final `.` or `..` report
`IoError.InvalidPath`. Failure to open the parent or create the staging file
reports `IoError.Open`. Data writes and the rename report `IoError.Write`;
closing the staging file reports `IoError.Close`. A failed write or close
never attempts the rename. On failure the operation attempts to remove the
staging file without masking the original error. A crash or cleanup failure
can leave a `.vero-atomic-` staging file. The filesystem determines whether
a failed rename can have taken effect, for example on some network mounts.
This synchronous operation borrows the payload and does not buffer another
copy of it. It does not sync file data or directory metadata for crash
durability. Use a parent directory whose writers you trust; this is not a
sandbox or a way to coordinate concurrent writers.

`create_dir` creates one directory; with `parents: true` it creates missing
ancestors, succeeds for an existing directory, and may leave created
directories on failure. `remove_dir` removes only an empty directory. `rename`
uses the host filesystem's rename rules, including restrictions on replacement
or moves across filesystems.

`metadata` follows symlinks and returns the OS byte size and file-kind
flags from one query. It reports errors rather than treating a missing or
inaccessible file as a negative answer. The boolean probes `exists`,
`is_file` and `is_dir` follow symlinks and return `false` when metadata is
unavailable, including for invalid paths or dangling symlinks. `file_size`
returns the size of a regular file in bytes, follows symlinks, and reports
`IoError.TooLarge` if the size does not fit in `int`.

`entries`, `entries_bytes` and `read_dir` yield names, not paths, in OS
iteration order, without `.` or `..`. Use `std.path.join` to join a UTF-8
name to the query directory. `entries` and `entries_bytes` report
`IoError.Allocation` if cursor storage is refused and close the directory.

`entries` opens an affine `DirEntries` cursor implementing
`Cursor[Result[Str, IoError]]`. Traversal is synchronous and advances one
entry at a time without collecting the directory. Finish using a name
before advancing; use `text(name)?` to keep an owned copy.
The cursor keeps one name at a time; the host directory iterator can
buffer entries and allocate the current name.
When the body breaks, a borrowed cursor stays immediately
after that entry. Later traversals at EOF succeed without visits.
An invalid UTF-8 name returns `IoError.InvalidUtf8` and consumes that
entry, so a later traversal can try the remaining entries. An OS iteration
error returns `IoError.Read`; resumption after that error is not guaranteed.
Dropping the cursor closes the directory.

`entries_bytes` opens an affine cursor implementing `Cursor[Result[view [u8], IoError]]`.
The current compiler exports it as `RawDirEntries`, not `DirEntryBytes`.
Each step lends the name's raw OS bytes
without UTF-8 validation, even for names that `entries` rejects. Copy the
bytes with `List.from(name)?` to keep them. Stop, resume and drop behavior
otherwise match `entries`.

Use `for let Some((name, kind)) = cursor.next_with_kind()? { ... }`
to filter entries before building paths. This method advances the same cursor
as `next()`, with the same name loan, validation, errors and EOF. The
`EntryKind` is a copyable hint about the entry itself, not a symlink target:

- `File` means a regular file and `Directory` means a directory.
- `Symlink` includes dangling links.
- `Other` is a known different kind, such as a socket or FIFO.
- `Unknown` means the host could not determine the kind. The name is still
  returned. Do not treat it as a known non-file.

The host may need an extra no-follow metadata lookup for the hint. Plain
`next()` does not request it. To include links to regular files, call
`is_file` on the joined path for `Symlink` and `Unknown`. The directory can
change before the next operation: a hint does not guarantee what a later
open will access or prevent it from following a link.

`read_dir` collects owned UTF-8 names in a `List[Text]`. Only `read_dir`
takes `max_entries`, which counts names, not bytes. A negative limit
returns `IoError.Argument` before opening the directory. Exactly the
limit is allowed, so zero succeeds only for an empty directory. One more
entry returns `IoError.TooLarge`. A non-UTF-8 name within the limit returns
`IoError.InvalidUtf8`. On failure, the directory is closed and collected
names are discarded.

`sync_dir` opens the directory and makes a blocking POSIX `fsync` request
for the directory itself, asking the host to persist directory entries
created, renamed, or removed in it. Syncing a file with `File.sync_all`
does not do this step, and `sync_dir` does not sync file data. Empty paths
and paths containing NUL return `IoError.InvalidPath`; a missing directory
returns `IoError.NotFound`; a path that is not a
directory returns `IoError.Read`; a host refusal to sync returns
`IoError.Sync`. On macOS this requests `fsync`, not `F_FULLFSYNC`. The
filesystem and device determine what survives power loss; this is not a
crash-durability guarantee by itself.

Fallible operations reject empty paths and embedded NUL as
`IoError.InvalidPath`. Unless a [specific error](io.md#stdio) applies, filesystem
failures are categorized by operation:
opening as `Open`, metadata and directory iteration as `Read`, writing
and directory changes as `Write`, and an explicit close failure as `Close`.

## `std.path`

These functions are implemented in [Vero source](../../stdlib/path.vro),
bundled with the compiler and checked like other imported modules.

```vero
fn join(base: Str, part: Str) -> Text ! AllocationError
fn parent(p: Str) -> Option[Str] from p
fn file_name(p: Str) -> Option[Str] from p
fn extension(p: Str) -> Option[Str] from p
fn stem(p: Str) -> Option[Str] from p
fn is_absolute(p: Str) -> bool
fn clean(path: Str) -> Text ! AllocationError
fn with_extension(path: Str, ext: Str) -> Text ! AllocationError
```

These helpers treat only `/` as a separator. They do not consult the OS,
resolve symlinks or validate filesystem names. Only `clean` normalizes
`.` and `..`.
`is_absolute` tests for a leading `/`. `join` copies into owned text,
ignoring `base` when `part` is absolute. Otherwise it inserts `/` only
when both arguments are nonempty and `base` does not end in `/`. An
empty argument contributes no bytes. Other separators are left intact.
`join` does not guarantee that the result stays under `base`.

`clean` collapses repeated separators, drops `.` and cancels `..` against
preceding ordinary components. It keeps unmatched parents on relative paths
and never climbs above `/`. Empty relative results become `.`. For example,
`clean("a//b/../../..")?` returns `..`. It takes linear time, allocates an
owned result and uses a stack of component offsets proportional to the
maximum unresolved depth.

`with_extension` replaces the final extension, adding a dot before a
nonempty `ext`. Pass `""` to remove the extension. It preserves trailing
slashes and leaves paths without a name, or ending in `.` or `..` components,
unchanged. It returns owned text and copies the supplied extension literally.
`join`, `clean` and `with_extension` report allocation refusal without
consuming their inputs.

The four component functions scan the path and return zero-copy views.
They ignore trailing `/` characters. The empty path and an all-slash path
(such as `/`) have no components. `file_name` returns the final component;
`parent` returns the prefix before it, without trailing separators except
for root (so `parent("/a/")` is `Some("/")`). A single relative component
has no parent. `extension` returns the bytes after the last dot in the
name, if that dot is not its first byte and the name is not `..`. `stem`
returns the name without that dot and suffix, or the whole name when there
is no extension. Thus `.gitignore` has no extension, `a.tar.gz` has stem
`a.tar` and extension `gz`, and `a.` has an empty extension.
