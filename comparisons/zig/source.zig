const std = @import("std");

pub const Pool = struct {
    backing: ?*[4]u8,
    busy: bool = false,
    checkouts: usize = 0,
    returns: usize = 0,

    pub fn init(backing: *[4]u8) Pool {
        return .{ .backing = backing };
    }

    pub fn checkout(self: *Pool) ?Lease {
        const resource = self.backing orelse return null;
        if (self.busy) return null;
        self.busy = true;
        self.checkouts += 1;
        return .{ .pool = self, .resource = resource, .ticket = self.checkouts };
    }

    pub fn deinit(self: *Pool) void {
        std.debug.assert(!self.busy);
        self.backing = null;
    }
};

// Affine by convention, not by Zig's type system. Ticket checks catch stale
// lease operations; raw slices derived from get() still require discipline.
pub const Lease = struct {
    pool: ?*Pool,
    resource: *[4]u8,
    ticket: usize,

    pub fn get(self: *const Lease) *[4]u8 {
        const pool = self.pool orelse @panic("released lease");
        std.debug.assert(pool.busy and pool.checkouts == self.ticket);
        return self.resource;
    }

    pub fn deinit(self: *Lease) void {
        _ = self.get();
        const pool = self.pool.?;
        pool.busy = false;
        pool.returns += 1;
        self.pool = null;
    }

    pub fn detach(self: *Lease) *[4]u8 {
        const resource = self.get();
        const pool = self.pool.?;
        pool.backing = null;
        pool.busy = false;
        self.pool = null;
        return resource;
    }
};

pub const Record = struct { kind: u8, value: u8, payload: []const u8 };
pub const ParseError = error{WrongLength};
pub const ReadError = error{ NoBuffer, TooLong, Truncated };

// Extracted helper: the returned payload is the original slice, not a copy.
pub fn decode(bytes: []const u8) ParseError!Record {
    if (bytes.len != 2) return error.WrongLength;
    return .{ .kind = bytes[0], .value = bytes[1], .payload = bytes };
}

pub const Frame = struct {
    lease: Lease,
    length: usize,

    pub fn decode(self: *const Frame) ParseError!Record {
        return @import("source.zig").decode(self.lease.get()[0..self.length]);
    }

    pub fn deinit(self: *Frame) void {
        self.lease.deinit();
    }
};

pub const Framed = struct {
    pub const Item = Frame;
    input: []const u8,
    pool: *Pool,
    cursor: usize = 0,
    frames: usize = 0,

    pub fn next(self: *Framed) ReadError!?Frame {
        if (self.cursor == self.input.len) return null;
        const length: usize = self.input[self.cursor];
        self.cursor += 1;
        var lease = self.pool.checkout() orelse return error.NoBuffer;
        errdefer lease.deinit();
        const target = lease.get();
        if (length > target.len) return error.TooLong;
        if (length > self.input.len - self.cursor) return error.Truncated;
        @memcpy(target[0..length], self.input[self.cursor..][0..length]);
        self.cursor += length;
        self.frames += 1;
        return .{ .lease = lease, .length = length };
    }
};

// Generic selected-item escape, not a scoped consumer. The caller must release
// the returned item before advancing source. An unknown selector sees real data.
pub fn nextSelected(source: anytype, selector: anytype) (ReadError || ParseError)!?@typeInfo(@TypeOf(source)).pointer.child.Item {
    while (try source.next()) |value| {
        var item = value;
        errdefer item.deinit();
        const record = try item.decode();
        if (selector.call(record)) return item;
        item.deinit();
    }
    return null;
}
