const std = @import("std");
const t = std.testing;
const host = @import("host.zig");
const records = @import("records.zig");
const source = @import("source.zig");
const store = @import("store.zig");
const processing = @import("processing.zig");
const io = @import("writer.zig");

fn input(allocator: std.mem.Allocator, bytes: []const u8) !host.Input {
    return .{ .allocator = allocator, .allocation = try allocator.dupe(u8, bytes), .length = bytes.len };
}

fn recordLifecycle(allocator: std.mem.Allocator) !void {
    const owned = try input(allocator, "a=old\na=second\n");
    const identity = owned.allocation.ptr;
    var index = (try records.parse(owned)).ok;
    var live = true;
    defer if (live) index.deinit();
    {
        // The returned entry does not depend on the temporary search key.
        const entry = blk: {
            var key = [_]u8{'a'};
            break :blk index.find(&key).?;
        };
        try t.expectEqualStrings("old", entry.value);
        try t.expect(entry.key.ptr == identity);
    }
    var recovered = index.intoBytes();
    live = false;
    try t.expect(recovered.allocation.ptr == identity);
    recovered.bytes()[2] = 'n';
    var again = (try records.parse(recovered)).ok;
    defer again.deinit();
    try t.expectEqualStrings("nld", again.find("a").?.value);
    const malformed = try records.parse(try input(allocator, "ok=1\nbad-\n"));
    try t.expectEqual(records.Reason.invalid_byte, malformed.invalid.reason);
    try t.expectEqual(@as(usize, 8), malformed.invalid.offset);
}

test "retained input recovery and malformed cleanup at every allocation failure" {
    try t.checkAllAllocationFailures(t.allocator, recordLifecycle, .{});
}

fn pipelineLifecycle(allocator: std.mem.Allocator, limit: usize) !void {
    var scratch: [4]u8 = @splat(0);
    var pool = source.Pool.init(&scratch);
    defer pool.deinit();
    var rows: store.Bounded(store.Row) = .{ .allocator = allocator, .limit = limit };
    defer rows.deinit();
    var bytes: [8]u8 = @splat(0);
    var capture: io.Capture = .{ .bytes = &bytes };
    var processor: processing.Processor(source.Framed) = .{
        .source = .{ .input = &.{ 2, 1, 10, 2, 1, 20, 2, 1, 30, 2, 1, 40 }, .pool = &pool },
    };
    var result = processor.run(allocator, &rows, io.Memory{ .capture = &capture });
    try t.expect(!pool.busy);
    try t.expectEqual(pool.checkouts, pool.returns);
    switch (result) {
        .body => |*failure| {
            defer failure.deinit();
            switch (failure.*) {
                .own => return error.OutOfMemory,
                .refused => |refused| {
                    if (refused.cause == .Allocation) return error.OutOfMemory;
                    try t.expectEqual(@as(u8, 40), refused.item.value);
                    try t.expectEqualSlices(u8, &.{ 1, 40 }, refused.item.payload);
                    try t.expectEqual(@as(usize, 3), rows.items.items.len);
                    try t.expectEqual(@as(usize, 3), processor.stats.accepted);
                    // Frame 3 drained the first two bytes. Frame 4 refusal
                    // discards pending 30, but cannot roll back emitted 10,20.
                    try t.expectEqualSlices(u8, &.{ 10, 20 }, bytes[0..capture.written]);
                    try t.expectEqual(@as(usize, 0), capture.flushes);
                },
                else => return error.UnexpectedFailure,
            }
        },
        .ok => |completed| {
            var sink = completed.sink;
            defer sink.deinit();
            try t.expectEqual(@as(u64, 104), completed.value.checksum);
            try t.expectEqualSlices(u8, &.{ 10, 20, 30, 40 }, bytes[0..capture.written]);
            try t.expectEqual(@as(usize, 1), capture.flushes);
        },
        .completion => |*failed| {
            failed.output.discard();
            return error.UnexpectedFailure;
        },
    }
}

test "owned rows, allocation refusal, and body failure after emitted prefix" {
    try t.checkAllAllocationFailures(t.allocator, pipelineLifecycle, .{8});
    try t.checkAllAllocationFailures(t.allocator, pipelineLifecycle, .{3});
    var failing = t.FailingAllocator.init(t.allocator, .{ .fail_index = 0 });
    var rows: store.Bounded(store.Row) = .{ .allocator = failing.allocator(), .limit = 1 };
    defer rows.deinit();
    const row = try store.Row.own(t.allocator, try source.decode(&.{ 1, 7 }));
    const identity = row.payload.ptr;
    var refusal = rows.insert(row).refused;
    defer refusal.item.deinit();
    try t.expectEqual(store.Cause.Allocation, refusal.cause);
    try t.expect(refusal.item.payload.ptr == identity);
}

test "generic selected-item escape with a second source and named callback" {
    const Messages = struct {
        pub const Item = struct {
            payload: []const u8,
            destroyed: *usize,
            pub fn decode(self: *const @This()) source.ParseError!source.Record {
                return source.decode(self.payload);
            }
            pub fn deinit(self: *@This()) void {
                self.destroyed.* += 1;
            }
        };
        payloads: []const [2]u8,
        destroyed: *usize,
        cursor: usize = 0,
        pub fn next(self: *@This()) source.ReadError!?Item {
            if (self.cursor == self.payloads.len) return null;
            const bytes = &self.payloads[self.cursor];
            self.cursor += 1;
            return .{ .payload = bytes, .destroyed = self.destroyed };
        }
    };
    const backing = [_][2]u8{ .{ 0, 99 }, .{ 1, 19 }, .{ 1, 20 } };
    var destroyed: usize = 0;
    var messages: Messages = .{ .payloads = &backing, .destroyed = &destroyed };
    var selected = (try source.nextSelected(&messages, processing.AtLeast{ .minimum = 20 })).?;
    try t.expectEqual(@as(usize, 2), destroyed);
    const decoded = try selected.decode();
    try t.expect(decoded.payload.ptr == &backing[2]);
    try t.expectEqual(@as(u64, 21), processing.checksum(decoded.payload));
    selected.deinit();
    try t.expectEqual(@as(usize, 3), destroyed);
    try t.expectEqual(@as(?Messages.Item, null), try source.nextSelected(&messages, processing.AtLeast{ .minimum = 20 }));
}

test "live alias sees reuse; borrowed store owns leases; detach keeps backing alive" {
    var scratch: [4]u8 = @splat(0);
    var pool = source.Pool.init(&scratch);
    var lease = pool.checkout().?;
    lease.get()[0] = 7;
    const stale = lease.get()[0..2];
    try t.expect(pool.checkout() == null);
    lease.deinit();
    var again = pool.checkout().?;
    again.get()[0] = 9;
    // Deliberately stale protocol view, but the array remains physically alive.
    // Zig accepts this: no dangling pointer or freed allocation is involved.
    try t.expectEqual(@as(u8, 9), stale[0]);
    var leases: store.Bounded(source.Lease) = .{ .allocator = t.allocator, .limit = 1 };
    try t.expectEqual(store.Bounded(source.Lease).Insert.ok, leases.insert(again));
    try t.expect(pool.checkout() == null);
    leases.deinit();
    try t.expectEqual(pool.checkouts, pool.returns);
    var last = pool.checkout().?;
    const detached = last.detach();
    try t.expect(pool.checkout() == null);
    pool.deinit();
    detached[3] = 99;
    try t.expectEqual(@as(u8, 99), scratch[3]);
}

test "drain combines prior success and Err.accepted; zero progress terminates" {
    const Combined = struct {
        capture: *io.Capture,
        calls: usize = 0,
        pub fn write(self: *@This(), bytes: []const u8) io.Progress {
            self.calls += 1;
            var memory: io.Memory = .{ .capture = self.capture };
            defer memory.deinit();
            const progress = memory.write(bytes[0..1]);
            if (self.calls == 2) return .{ .err = .{ .accepted = progress.ok, .kind = .Refused } };
            return progress;
        }
        pub fn flush(self: *@This()) ?io.FlushError {
            self.capture.flushes += 1;
            return null;
        }
        pub fn deinit(self: *@This()) void {
            self.* = undefined;
        }
    };
    var bytes: [8]u8 = @splat(0);
    var capture: io.Capture = .{ .bytes = &bytes };
    var buffered: io.Buffered(Combined) = .{ .sink = .{ .capture = &capture } };
    try t.expect(io.writeAll(&buffered, &.{ 10, 20 }) == null);
    const failed = buffered.intoFlushed().failed;
    try t.expectEqual(@as(usize, 2), failed.cause.drain.accepted);
    var retained = failed.output;
    try t.expectEqual(@as(usize, 0), retained.pending);
    var sink = retained.intoFlushed().ok;
    defer sink.deinit();
    try t.expectEqualSlices(u8, &.{ 10, 20 }, bytes[0..capture.written]);
    try t.expectEqual(@as(usize, 1), capture.flushes);

    const Zero = struct {
        pub fn write(_: *@This(), _: []const u8) io.Progress {
            return .{ .ok = 0 };
        }
        pub fn flush(_: *@This()) ?io.FlushError {
            return null;
        }
        pub fn deinit(self: *@This()) void {
            self.* = undefined;
        }
    };
    var zero: io.Buffered(Zero) = .{ .sink = .{} };
    defer zero.discard();
    try t.expect(io.writeAll(&zero, &.{ 10, 20 }) == null);
    // A failed old-buffer drain accepts zero of the *new* input.
    const failure = io.writeAll(&zero, &.{30}).?;
    try t.expectEqual(io.WriteKind.NoProgress, failure.kind);
    try t.expectEqual(@as(usize, 0), failure.accepted);
    try t.expectEqualSlices(u8, &.{ 10, 20 }, zero.bytes[0..zero.pending]);
}

test "body failure destroys an allocating sink without flushing" {
    const OwnedMemory = struct {
        memory: io.Memory,
        allocator: std.mem.Allocator,
        destroyed: *usize,
        pub fn write(self: *@This(), bytes: []const u8) io.Progress {
            return self.memory.write(bytes);
        }
        pub fn flush(self: *@This()) ?io.FlushError {
            return self.memory.flush();
        }
        pub fn deinit(self: *@This()) void {
            self.allocator.free(self.memory.capture.bytes);
            self.memory.deinit();
            self.destroyed.* += 1;
            self.* = undefined;
        }
    };
    const Stop = enum { stopped };
    const Body = struct {
        pub fn call(_: @This(), output: *io.Buffered(OwnedMemory)) io.BodyResult(void, Stop) {
            std.debug.assert(io.writeAll(output, &.{9}) == null);
            return .{ .failed = .stopped };
        }
        pub fn destroy(_: @This(), _: *void) void {}
    };
    var destroyed: usize = 0;
    var capture: io.Capture = .{ .bytes = try t.allocator.alloc(u8, 8) };
    const result = io.withBuffer(void, Stop, OwnedMemory{
        .memory = .{ .capture = &capture },
        .allocator = t.allocator,
        .destroyed = &destroyed,
    }, Body{});
    try t.expectEqual(Stop.stopped, result.body);
    try t.expectEqual(@as(usize, 1), destroyed);
    try t.expectEqual(@as(usize, 0), capture.written);
    try t.expectEqual(@as(usize, 0), capture.flushes);
}

test "successful completion retains guard until explicit destruction" {
    const Guard = struct {
        count: *usize,
        fn deinit(self: *@This()) void {
            self.count.* += 1;
        }
    };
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
    var destroyed: usize = 0;
    var bytes: [8]u8 = @splat(0);
    var capture: io.Capture = .{ .bytes = &bytes };
    var completed = io.withBuffer(Guard, io.WriteError, io.Memory{ .capture = &capture }, Body{ .count = &destroyed }).ok;
    defer completed.sink.deinit();
    try t.expectEqual(@as(usize, 0), destroyed);
    try t.expectEqual(@as(usize, 1), capture.flushes);
    try t.expectEqualSlices(u8, &.{9}, bytes[0..capture.written]);
    completed.value.deinit();
    try t.expectEqual(@as(usize, 1), destroyed);
}
