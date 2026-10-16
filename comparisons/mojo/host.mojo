# Unix boundary only. All application parsing and resource logic is native Mojo.
from std.ffi import external_call
from std.io.file import open


comptime INPUT_LIMIT = 1 << 20


def ignore_sigpipe():
    # Darwin SIGPIPE=13, SIG_IGN=(handler)1. Only macOS is qualified.
    _ = external_call["signal", UInt](Int32(13), UInt(1))


def read_fd(fd: Int) raises -> List[UInt8]:
    # The signature matches Mojo 1.1's own std.io file_descriptor ABI lowering.
    var bytes = List[UInt8](length=INPUT_LIMIT + 1, fill=0)
    var used = 0
    while used < len(bytes):
        var count = external_call["read", Int](
            fd,
            bytes.unsafe_ptr().unsafe_offset(used).unsafe_bitcast[NoneType](),
            UInt(len(bytes) - used),
        )
        if count < 0:
            raise Error("io error")
        if count == 0:
            break
        used += count
    if used > INPUT_LIMIT:
        raise Error("too large")
    bytes.resize(used, fill=0)
    return bytes^


def read_file(path: String) raises -> List[UInt8]:
    var file = open(path, "r")
    var bytes = read_fd(file.handle)
    file.close()
    return bytes^


def write_fd(fd: Int, bytes: Span[UInt8, _]) raises:
    var done = 0
    while done < len(bytes):
        var count = external_call["write", Int](
            fd,
            bytes.unsafe_ptr().unsafe_offset(done).unsafe_bitcast[NoneType](),
            UInt(len(bytes) - done),
        )
        if count <= 0:
            raise Error("io error")
        done += count


def emit(text: String) raises:
    # Unbuffered writes: success means every byte reached the host descriptor.
    write_fd(1, text.as_bytes())


def diagnostic(text: String):
    try:
        write_fd(2, text.as_bytes())
    except:
        pass


def exit_status(status: Int):
    external_call["_exit", NoneType](Int32(status))
