const std = @import("std");
const host = @import("host.zig");
const source = @import("source.zig");
const store = @import("store.zig");
const processing = @import("processing.zig");
const io = @import("writer.zig");
const Allocator = std.mem.Allocator;

pub const Case = enum {
    success,
    threshold,
    refused_item,
    borrowed_refusal,
    parse_error_returns_buffer,
    too_long_returns_buffer,
    truncated_returns_buffer,
    partial_write_retry,
    error_with_prefix_retry,
    empty_buffer_retries_flush,
    completion_failure_destroys_success,
};

pub fn run(allocator: Allocator, name: []const u8, input: []const u8) !void {
    const case = std.meta.stringToEnum(Case, name) orelse return error.UnknownCase;
    switch (case) {
        .borrowed_refusal => try borrowedRefusal(allocator),
        .partial_write_retry => try retry(allocator, false, 1, 0),
        .error_with_prefix_retry => try retry(allocator, true, null, 0),
        .empty_buffer_retries_flush => try retry(allocator, false, null, 1),
        .completion_failure_destroys_success => try completion(allocator),
        else => try framed(allocator, case, input),
    }
}

fn reusable(pool: *source.Pool) bool {
    var lease = pool.checkout() orelse return false;
    lease.deinit();
    return true;
}

fn framed(allocator: Allocator, case: Case, input: []const u8) !void {
    var scratch: [4]u8 = @splat(0);
    var pool = source.Pool.init(&scratch);
    defer if (pool.backing != null) pool.deinit();
    var rows: store.Bounded(store.Row) = .{ .allocator = allocator, .limit = if (case == .refused_item) 1 else 8 };
    defer rows.deinit();
    var bytes: [8]u8 = @splat(0);
    var capture: io.Capture = .{ .bytes = &bytes };
    var result: io.OutputResult(processing.Report, io.Memory, processing.Failure) = undefined;
    var stats: processing.Stats = undefined;
    var calls: usize = undefined;
    var frames: usize = undefined;
    var cursor: usize = undefined;
    {
        var processor: processing.Processor(source.Framed) = .{
            .source = .{ .input = input, .pool = &pool },
            .config = .{ .minimum = if (case == .threshold) 20 else 10 },
        };
        result = processor.run(allocator, &rows, io.Memory{ .capture = &capture });
        stats = processor.stats;
        calls = processor.audit_calls;
        frames = processor.source.frames;
        cursor = processor.source.cursor;
    }
    switch (result) {
        .ok => |completed| {
            var sink = completed.sink;
            defer sink.deinit();
            var first = pool.checkout() orelse return error.ExpectedBuffer;
            const identity = first.resource;
            first.get()[3] = 99;
            first.deinit();
            var second = pool.checkout() orelse return error.ExpectedBuffer;
            const reused = identity == second.resource and second.get()[3] == 99;
            second.deinit();
            pool.deinit();
            // The backing observation is deliberately after explicit pool release.
            try host.json(allocator, .{
                .accepted = completed.value.accepted,
                .sum = completed.value.sum,
                .checksum = completed.value.checksum,
                .audit_calls = calls,
                .frames = frames,
                .rows = rows.items.items,
                .output = bytes[0..capture.written],
                .flushes = capture.flushes,
                .reused = reused,
                .backing = scratch[3],
                .checkouts = pool.checkouts,
                .returns = pool.returns,
            });
        },
        .body => |failure| {
            var owned = failure;
            defer owned.deinit();
            switch (owned) {
                .refused => |refused| try host.json(allocator, .{
                    .@"error" = refused.cause,
                    .refused = refused.item,
                    .rows = rows.items.items,
                    .accepted = stats.accepted,
                    .sum = stats.sum,
                    .audit_calls = calls,
                    // Body failure discarded pending bytes; emitted prefixes remain.
                    .output = bytes[0..capture.written],
                    .pool_reusable = reusable(&pool),
                }),
                .parse => |err| try host.json(allocator, .{
                    .@"error" = err,
                    .cursor = cursor,
                    .rows = rows.items.items,
                    .output = bytes[0..capture.written],
                    .pool_reusable = reusable(&pool),
                }),
                .read => |err| try host.json(allocator, .{
                    .@"error" = err,
                    .cursor = cursor,
                    .rows = rows.items.items,
                    .output = bytes[0..capture.written],
                    .pool_reusable = reusable(&pool),
                }),
                else => return error.UnexpectedBodyFailure,
            }
        },
        .completion => |failure| {
            var output = failure.output;
            output.discard();
            return error.UnexpectedCompletionFailure;
        },
    }
}

fn borrowedRefusal(allocator: Allocator) !void {
    var scratch: [4]u8 = @splat(0);
    var pool = source.Pool.init(&scratch);
    defer pool.deinit();
    var target: store.Bounded(source.Lease) = .{ .allocator = allocator, .limit = 0 };
    defer target.deinit();
    const lease = pool.checkout() orelse return error.ExpectedBuffer;
    const identity = lease.resource;
    const ticket = lease.ticket;
    var refused = switch (target.insert(lease)) {
        .refused => |failure| failure,
        .ok => return error.ExpectedRefusal,
    };
    const refused_identity = refused.item.resource == identity and refused.item.pool == &pool and refused.item.ticket == ticket;
    refused.item.get()[0] = 7;
    refused.item.deinit();
    var again = pool.checkout() orelse return error.ExpectedBuffer;
    const value = again.get()[0];
    const reused = again.resource == identity and value == 7;
    again.deinit();
    try host.json(allocator, .{ .refused_identity = refused_identity, .reused = reused, .value = value });
}

fn retry(allocator: Allocator, comptime prefix_error: bool, allowance: ?usize, flush_failures: usize) !void {
    var bytes: [8]u8 = @splat(0);
    var capture: io.Capture = .{ .bytes = &bytes };
    const backing: io.Memory = .{ .capture = &capture, .allowance = allowance, .flush_failures = flush_failures };
    const W = if (prefix_error) io.PrefixError(io.Memory) else io.Memory;
    const sink: W = if (prefix_error) .{ .sink = backing } else backing;
    var output: io.Buffered(W) = .{ .sink = sink };
    if (io.writeAll(&output, &.{ 10, 20 }) != null) return error.UnexpectedWriteFailure;
    var failed = switch (output.intoFlushed()) {
        .failed => |failure| failure,
        .ok => return error.ExpectedFailure,
    };
    defer if (failed.output.active) failed.output.discard();
    const accepted = capture.written;
    const pending = failed.output.pending;
    // Observation-only snapshot; retry uses the actual retained buffer owner.
    const snapshot = failed.output.bytes;
    var completed = switch (failed.output.intoFlushed()) {
        .ok => |value| value,
        .failed => |failure| {
            var live = failure.output;
            live.discard();
            return error.UnexpectedRetryFailure;
        },
    };
    defer completed.deinit();
    try host.json(allocator, .{
        .accepted_before_retry = accepted,
        .pending_before_retry = snapshot[0..pending],
        .output = bytes[0..capture.written],
        .flushes = capture.flushes,
    });
}

const Guard = struct {
    count: *usize,
    active: bool = true,
    fn deinit(self: *Guard) void {
        std.debug.assert(self.active);
        self.count.* += 1;
        self.active = false;
    }
};

fn completion(allocator: Allocator) !void {
    var destroyed: usize = 0;
    var bytes: [8]u8 = @splat(0);
    var capture: io.Capture = .{ .bytes = &bytes };
    const Body = struct {
        count: *usize,
        pub fn call(self: @This(), output: *io.Buffered(io.Memory)) io.BodyResult(Guard, io.WriteError) {
            if (io.writeAll(output, &.{9})) |failure| return .{ .failed = failure };
            return .{ .ok = .{ .count = self.count } };
        }
        pub fn destroy(_: @This(), guard: *Guard) void {
            guard.deinit();
        }
    };
    var result = io.withBuffer(Guard, io.WriteError, io.Memory{ .capture = &capture, .flush_failures = 1 }, Body{ .count = &destroyed });
    switch (result) {
        .completion => |*failure| {
            defer failure.output.discard();
            try host.json(allocator, .{
                .output = bytes[0..capture.written],
                .destroyed = destroyed,
                .flushes = capture.flushes,
                .pending = failure.output.bytes[0..failure.output.pending],
            });
        },
        .ok => |*completed| {
            completed.sink.deinit();
            completed.value.deinit();
            return error.ExpectedFailure;
        },
        .body => return error.UnexpectedBodyFailure,
    }
}
