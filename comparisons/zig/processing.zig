const std = @import("std");
const stream = @import("source.zig");
const store = @import("store.zig");
const io = @import("writer.zig");

pub const Config = struct { minimum: u8 = 10, enabled: bool = true };
pub const Stats = struct { accepted: usize = 0, sum: u64 = 0 };
pub const Report = struct { accepted: usize, sum: u64, checksum: u64 };
pub const Phase = enum { before, accepted };
pub const Failure = union(enum) {
    read: stream.ReadError,
    parse: stream.ParseError,
    own: std.mem.Allocator.Error,
    refused: store.Bounded(store.Row).Refused,
    write: io.WriteError,

    pub fn deinit(self: *Failure) void {
        switch (self.*) {
            .refused => |*refused| refused.item.deinit(),
            else => {},
        }
        self.* = undefined;
    }
};

pub const AtLeast = struct {
    minimum: u8,
    pub fn call(self: AtLeast, record: stream.Record) bool {
        return record.kind == 1 and record.value >= self.minimum;
    }
};

// Nominal mutable callback; its pointer context is borrowed by convention.
pub const Account = struct {
    calls: *usize,
    pub fn call(self: Account, stats: *Stats, config: *const Config, phase: Phase, value: u8) void {
        self.calls.* += 1;
        if (phase == .accepted and config.enabled) {
            stats.accepted += 1;
            stats.sum += value;
        }
    }
};

pub fn checksum(payload: []const u8) u64 {
    var sum: u64 = 0;
    for (payload) |byte| sum += byte;
    return sum;
}

pub fn process(
    allocator: std.mem.Allocator,
    source: anytype,
    stats: *Stats,
    config: *const Config,
    account: anytype,
    select: anytype,
    target: anytype,
    output: anytype,
) io.BodyResult(Report, Failure) {
    var sum: u64 = 0;
    while (true) {
        const next = stream.nextSelected(source, select) catch |err| return .{ .failed = switch (err) {
            error.WrongLength => .{ .parse = error.WrongLength },
            else => .{ .read = @errorCast(err) },
        } };
        var item = next orelse return .{ .ok = .{ .accepted = stats.accepted, .sum = stats.sum, .checksum = sum } };
        defer item.deinit();
        const record = item.decode() catch |err| return .{ .failed = .{ .parse = err } };
        account.call(stats, config, .before, record.value);

        const row = store.Row.own(allocator, record) catch |err| return .{ .failed = .{ .own = err } };
        switch (target.insert(row)) {
            .ok => {},
            .refused => |refused| return .{ .failed = .{ .refused = refused } },
        }

        if (io.writeAll(output, &.{record.value})) |failure| return .{ .failed = .{ .write = failure } };
        account.call(stats, config, .accepted, record.value);

        // Still reads the borrowed scratch after both unknown callback calls.
        sum += checksum(record.payload);
    }
}

// A named generic forwarding boundary preserves the same item-returning filter.
pub fn forward(
    allocator: std.mem.Allocator,
    source: anytype,
    stats: *Stats,
    config: *const Config,
    account: anytype,
    select: anytype,
    target: anytype,
    output: anytype,
) io.BodyResult(Report, Failure) {
    return process(allocator, source, stats, config, account, select, target, output);
}

pub fn Processor(comptime S: type) type {
    return struct {
        const Self = @This();
        source: S,
        stats: Stats = .{},
        audit_calls: usize = 0,
        config: Config = .{},

        const Work = struct { source: *S, stats: *Stats, calls: *usize, config: *const Config };

        fn parts(self: *Self) Work {
            return .{ .source = &self.source, .stats = &self.stats, .calls = &self.audit_calls, .config = &self.config };
        }

        pub fn run(self: *Self, allocator: std.mem.Allocator, target: anytype, sink: anytype) io.OutputResult(Report, @TypeOf(sink), Failure) {
            const Body = struct {
                allocator: std.mem.Allocator,
                work: Work,
                target: @TypeOf(target),
                pub fn call(body: @This(), output: *io.Buffered(@TypeOf(sink))) io.BodyResult(Report, Failure) {
                    const w = body.work;
                    return forward(body.allocator, w.source, w.stats, w.config, Account{ .calls = w.calls }, AtLeast{ .minimum = w.config.minimum }, body.target, output);
                }
                pub fn destroy(_: @This(), _: *Report) void {}
            };
            return io.withBuffer(Report, Failure, sink, Body{ .allocator = allocator, .work = self.parts(), .target = target });
        }
    };
}
