const std = @import("std");
const source = @import("source.zig");
const Allocator = std.mem.Allocator;

pub const Cause = enum { Policy, Allocation };

pub fn Bounded(comptime T: type) type {
    return struct {
        const Self = @This();
        pub const Refused = struct { item: T, cause: Cause };
        pub const Insert = union(enum) { ok, refused: Refused };
        allocator: Allocator,
        limit: usize,
        items: std.ArrayList(T) = .empty,

        // Ownership of item transfers to either the store or the refusal payload.
        pub fn insert(self: *Self, item: T) Insert {
            if (self.items.items.len == self.limit) return .{ .refused = .{ .item = item, .cause = .Policy } };
            self.items.append(self.allocator, item) catch {
                return .{ .refused = .{ .item = item, .cause = .Allocation } };
            };
            return .ok;
        }

        pub fn deinit(self: *Self) void {
            for (self.items.items) |*item| item.deinit();
            self.items.deinit(self.allocator);
            self.* = undefined;
        }
    };
}

pub const Row = struct {
    allocator: Allocator,
    value: u8,
    payload: []u8,

    // The sole application-level payload copy is explicit and independently owned.
    pub fn own(allocator: Allocator, record: source.Record) !Row {
        return .{ .allocator = allocator, .value = record.value, .payload = try allocator.dupe(u8, record.payload) };
    }

    pub fn deinit(self: *Row) void {
        self.allocator.free(self.payload);
        self.* = undefined;
    }

    pub fn jsonStringify(self: Row, writer: anytype) !void {
        try writer.write(.{ .value = self.value, .payload = self.payload });
    }
};
