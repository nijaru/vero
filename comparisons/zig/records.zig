const std = @import("std");
const host = @import("host.zig");

pub const Entry = struct { key: []const u8, value: []const u8 };
const Offsets = struct { start: usize, equals: usize, end: usize };
pub const Reason = enum { invalid_byte, missing_equals, missing_newline };
pub const Invalid = struct {
    reason: Reason,
    offset: usize,

    pub fn message(self: Invalid) []const u8 {
        return switch (self.reason) {
            .invalid_byte => "invalid byte",
            .missing_equals => "missing equals",
            .missing_newline => "missing newline",
        };
    }
};
pub const ParseResult = union(enum) { ok: Index, invalid: Invalid };

pub const Index = struct {
    input: host.Input,
    rows: std.ArrayList(Offsets),

    pub fn entry(self: *const Index, n: usize) Entry {
        const row = self.rows.items[n];
        const bytes = self.input.bytes();
        return .{ .key = bytes[row.start..row.equals], .value = bytes[row.equals + 1 .. row.end] };
    }

    pub fn find(self: *const Index, key: []const u8) ?Entry {
        for (0..self.rows.items.len) |n| {
            const item = self.entry(n);
            if (std.mem.eql(u8, item.key, key)) return item;
        }
        return null;
    }

    pub fn intoBytes(self: *Index) host.Input {
        self.rows.deinit(self.input.allocator);
        const input = self.input;
        self.* = undefined;
        return input;
    }

    pub fn deinit(self: *Index) void {
        self.rows.deinit(self.input.allocator);
        self.input.deinit();
        self.* = undefined;
    }
};

// Consumes input on every path, including malformed data and allocator failure.
pub fn parse(input: host.Input) !ParseResult {
    var index: Index = .{ .input = input, .rows = .empty };
    var transferred = false;
    defer if (!transferred) index.deinit();
    const bytes = input.bytes();
    var start: usize = 0;
    var equals: ?usize = null;
    for (bytes, 0..) |byte, at| {
        if (byte == '\n') {
            const eq = equals orelse return .{ .invalid = .{ .reason = .missing_equals, .offset = start } };
            try index.rows.append(input.allocator, .{ .start = start, .equals = eq, .end = at });
            start = at + 1;
            equals = null;
        } else if (equals == null) {
            if (byte == '=') {
                if (at == start) return .{ .invalid = .{ .reason = .invalid_byte, .offset = at } };
                equals = at;
            } else if (!(std.ascii.isAlphanumeric(byte) or byte == '_')) {
                return .{ .invalid = .{ .reason = .invalid_byte, .offset = at } };
            }
        } else if (byte < 0x20 or byte > 0x7e) {
            return .{ .invalid = .{ .reason = .invalid_byte, .offset = at } };
        }
    }
    if (start != bytes.len) return .{ .invalid = .{ .reason = .missing_newline, .offset = bytes.len } };
    transferred = true;
    return .{ .ok = index };
}
