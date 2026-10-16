const std = @import("std");
const Allocator = std.mem.Allocator;
const c = std.c;

pub const limit = 1024 * 1024;

pub const Input = struct {
    allocator: Allocator,
    allocation: []u8,
    length: usize,

    pub fn bytes(self: Input) []u8 {
        return self.allocation[0..self.length];
    }

    pub fn deinit(self: *Input) void {
        self.allocator.free(self.allocation);
        self.* = undefined;
    }
};

pub fn readFile(allocator: Allocator, path: [:0]const u8) !Input {
    const fd = while (true) {
        const fd = c.open(path, .{ .ACCMODE = .RDONLY });
        if (fd >= 0) break fd;
        if (c.errno(fd) != .INTR) return error.Io;
    };
    defer _ = c.close(fd);
    return read(allocator, fd);
}

// One allocation, at most limit+1 bytes read, including the oversized sentinel.
// Descriptor I/O avoids even an stdio read-ahead buffer beyond that bound.
pub fn read(allocator: Allocator, fd: c.fd_t) !Input {
    const allocation = try allocator.alloc(u8, limit + 1);
    errdefer allocator.free(allocation);
    var length: usize = 0;
    while (length < allocation.len) {
        const count = c.read(fd, allocation[length..].ptr, allocation.len - length);
        if (count < 0) {
            if (c.errno(count) == .INTR) continue;
            return error.Io;
        }
        if (count == 0) break;
        length += @intCast(count);
    }
    if (length > limit) return error.TooLarge;
    return .{ .allocator = allocator, .allocation = allocation, .length = length };
}

// Direct hosted descriptor writes have no userspace output buffer left to flush.
pub fn write(fd: c_int, bytes: []const u8) !void {
    var done: usize = 0;
    while (done < bytes.len) {
        const count = c.write(fd, bytes[done..].ptr, bytes.len - done);
        if (count < 0 and c.errno(count) == .INTR) continue;
        if (count <= 0) return error.Io;
        done += @intCast(count);
    }
}

pub fn print(fd: c_int, comptime fmt: []const u8, args: anytype) !void {
    var buffer: [128]u8 = undefined;
    try write(fd, try std.fmt.bufPrint(&buffer, fmt, args));
}

pub fn json(allocator: Allocator, value: anytype) !void {
    const bytes = try std.json.Stringify.valueAlloc(allocator, value, .{ .emit_strings_as_arrays = true });
    defer allocator.free(bytes);
    try write(1, bytes);
    try write(1, "\n");
}
