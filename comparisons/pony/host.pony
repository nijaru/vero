use @open[I32](path: Pointer[U8] tag, flags: I32, ...)
use @close[I32](fd: I32)
use @read[ISize](fd: I32, buf: Pointer[U8] tag, len: USize)
use @write[ISize](fd: I32, buf: Pointer[U8] tag, len: USize)
use @signal[USize](sig: I32, handler: USize)
use @pony_os_errno[I32]()
use @usleep[I32](micros: U32)

primitive Host
  fun setup() => @signal(13, 1) // POSIX SIGPIPE, SIG_IGN (Darwin/Linux).

  fun read_file(path: String): (Array[U8] ref | String) =>
    let fd = @open(path.cpointer(), 0)
    if fd < 0 then return "io error" end
    let result = read_bytes(fd)
    if @close(fd) != 0 then "io error" else result end

  fun read_bytes(fd: I32): (Array[U8] ref | String) =>
    // One owner and at most one sentinel, never an unbounded read-then-check.
    let limit: USize = 1048576
    let bytes = Array[U8].init(0, limit + 1)
    var used: USize = 0
    while used < (limit + 1) do
      let n = @read(fd, bytes.cpointer(used), (limit + 1) - used)
      if n < 0 then
        let e = @pony_os_errno()
        if e == 4 then continue end
        // Pony's stdin setup can mark the pipe nonblocking.
        if (e == 35) or (e == 11) then @usleep(1000); continue end
        return "io error"
      end
      if n == 0 then break end
      used = used + n.usize()
    end
    if used > limit then return "too large" end
    bytes.truncate(used)
    bytes

  fun output(fd: I32, text: String box): Bool =>
    var used: USize = 0
    while used < text.size() do
      let n = @write(fd, text.cpointer(used), text.size() - used)
      if n < 0 then
        if @pony_os_errno() == 4 then continue end
        return false
      end
      if n == 0 then return false end
      used = used + n.usize()
    end
    true
