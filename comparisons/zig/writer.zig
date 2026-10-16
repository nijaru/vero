const std = @import("std");

pub const WriteKind = enum { Refused, NoSpace, NoProgress };
pub const WriteError = struct { accepted: usize, kind: WriteKind };
pub const Progress = union(enum) { ok: usize, err: WriteError };
pub const FlushError = union(enum) { drain: WriteError, downstream };

pub fn writeAll(writer: anytype, input: []const u8) ?WriteError {
    var done: usize = 0;
    while (done < input.len) {
        switch (writer.write(input[done..])) {
            .ok => |count| {
                std.debug.assert(count <= input.len - done);
                if (count == 0) return .{ .accepted = done, .kind = .NoProgress };
                done += count;
            },
            .err => |failure| {
                std.debug.assert(failure.accepted <= input.len - done);
                return .{ .accepted = done + failure.accepted, .kind = failure.kind };
            },
        }
    }
    return null;
}

pub const Capture = struct {
    bytes: []u8,
    written: usize = 0,
    flushes: usize = 0,
};

pub const Memory = struct {
    capture: *Capture,
    allowance: ?usize = null,
    flush_failures: usize = 0,

    pub fn write(self: *Memory, input: []const u8) Progress {
        if (input.len == 0) return .{ .ok = 0 };
        var count = input.len;
        if (self.allowance) |remaining| {
            if (remaining == 0) {
                self.allowance = null;
                return .{ .err = .{ .accepted = 0, .kind = .Refused } };
            }
            count = @min(count, remaining);
        }
        count = @min(count, self.capture.bytes.len - self.capture.written);
        if (count == 0) return .{ .err = .{ .accepted = 0, .kind = .NoSpace } };
        @memcpy(self.capture.bytes[self.capture.written..][0..count], input[0..count]);
        self.capture.written += count;
        if (self.allowance) |remaining| self.allowance = remaining - count;
        return .{ .ok = count };
    }

    pub fn flush(self: *Memory) ?FlushError {
        self.capture.flushes += 1;
        if (self.flush_failures == 0) return null;
        self.flush_failures -= 1;
        return .downstream;
    }

    pub fn deinit(self: *Memory) void {
        self.* = undefined;
    }
};

pub fn PrefixError(comptime W: type) type {
    return struct {
        sink: W,
        armed: bool = true,

        pub fn write(self: *@This(), input: []const u8) Progress {
            if (self.armed and input.len != 0) {
                self.armed = false;
                return switch (self.sink.write(input[0..1])) {
                    .ok => |count| .{ .err = .{ .accepted = count, .kind = .Refused } },
                    .err => |failure| .{ .err = failure },
                };
            }
            return self.sink.write(input);
        }

        pub fn flush(self: *@This()) ?FlushError {
            return self.sink.flush();
        }

        pub fn deinit(self: *@This()) void {
            self.sink.deinit();
            self.* = undefined;
        }
    };
}

// W supplies write, flush, and deinit. Completion transfers W; discard destroys
// it without flushing. As elsewhere in Zig, owner transfers are by convention.
pub fn Buffered(comptime W: type) type {
    return struct {
        const Self = @This();
        pub const FinishFailure = struct { output: Self, cause: FlushError };
        pub const Finish = union(enum) { ok: W, failed: FinishFailure };
        sink: W,
        bytes: [2]u8 = .{ 0, 0 },
        pending: usize = 0,
        active: bool = true,

        fn retainSuffix(self: *Self, sent: usize) void {
            std.debug.assert(sent <= self.pending);
            std.mem.copyForwards(u8, self.bytes[0 .. self.pending - sent], self.bytes[sent..self.pending]);
            self.pending -= sent;
        }

        pub fn drain(self: *Self) ?WriteError {
            std.debug.assert(self.active);
            var sent: usize = 0;
            while (sent < self.pending) {
                switch (self.sink.write(self.bytes[sent..self.pending])) {
                    .ok => |count| {
                        std.debug.assert(count <= self.pending - sent);
                        if (count == 0) {
                            self.retainSuffix(sent);
                            return .{ .accepted = sent, .kind = .NoProgress };
                        }
                        sent += count;
                    },
                    .err => |failure| {
                        std.debug.assert(failure.accepted <= self.pending - sent);
                        const accepted = sent + failure.accepted;
                        self.retainSuffix(accepted);
                        return .{ .accepted = accepted, .kind = failure.kind };
                    },
                }
            }
            self.pending = 0;
            return null;
        }

        pub fn write(self: *Self, input: []const u8) Progress {
            std.debug.assert(self.active);
            if (input.len == 0) return .{ .ok = 0 };
            if (self.pending == 2) {
                if (self.drain()) |failure| return .{ .err = .{ .accepted = 0, .kind = failure.kind } };
            }
            const count = @min(input.len, 2 - self.pending);
            @memcpy(self.bytes[self.pending..][0..count], input[0..count]);
            self.pending += count;
            return .{ .ok = count };
        }

        pub fn flush(self: *Self) ?FlushError {
            if (self.drain()) |failure| return .{ .drain = failure };
            // Even pending==0 must retry downstream completion.
            return self.sink.flush();
        }

        pub fn intoFlushed(self: *Self) Finish {
            std.debug.assert(self.active);
            const failure = self.flush();
            const owned = self.*;
            self.active = false;
            if (failure) |cause| return .{ .failed = .{ .output = owned, .cause = cause } };
            return .{ .ok = owned.sink };
        }

        pub fn discard(self: *Self) void {
            std.debug.assert(self.active);
            self.sink.deinit();
            self.active = false;
            self.pending = 0;
        }
    };
}

pub fn BodyResult(comptime U: type, comptime E: type) type {
    return union(enum) { ok: U, failed: E };
}

pub fn OutputResult(comptime U: type, comptime W: type, comptime E: type) type {
    return union(enum) {
        ok: struct { value: U, sink: W },
        body: E,
        completion: Buffered(W).FinishFailure,
    };
}

// The body specifies destruction for its held success. Discard is not flush.
pub fn withBuffer(comptime U: type, comptime E: type, sink: anytype, body: anytype) OutputResult(U, @TypeOf(sink), E) {
    var output: Buffered(@TypeOf(sink)) = .{ .sink = sink };
    switch (body.call(&output)) {
        .failed => |failure| {
            output.discard();
            return .{ .body = failure };
        },
        .ok => |value| {
            var held = value;
            switch (output.intoFlushed()) {
                .ok => |completed| return .{ .ok = .{ .value = held, .sink = completed } },
                .failed => |failure| {
                    body.destroy(&held);
                    return .{ .completion = failure };
                },
            }
        },
    }
}
