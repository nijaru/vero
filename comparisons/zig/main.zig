const std = @import("std");
const host = @import("host.zig");
const records = @import("records.zig");
const drivers = @import("drivers.zig");

pub fn main(init: std.process.Init) u8 {
    return entry(init) catch |err| {
        host.write(2, if (err == error.TooLarge) "too large\n" else "io error\n") catch {};
        return 1;
    };
}

fn entry(init: std.process.Init) !u8 {
    const allocator = init.gpa;
    const args = try init.minimal.args.toSlice(allocator);
    defer allocator.free(args);
    if (args.len < 3) return error.Arguments;
    const mode = args[1];
    if (std.mem.eql(u8, mode, "pipeline")) {
        if (args.len != 3) return error.Arguments;
        var input = try host.read(allocator, 0);
        defer input.deinit();
        try drivers.run(allocator, args[2], input.bytes());
        return 0;
    }
    const query = std.mem.eql(u8, mode, "query");
    const recover = std.mem.eql(u8, mode, "recover");
    if (!query and !recover and !std.mem.eql(u8, mode, "records")) return error.Arguments;
    if (args.len != (if (query) @as(usize, 4) else 3)) return error.Arguments;
    var index = switch (try records.parse(try host.readFile(allocator, args[2]))) {
        .ok => |value| value,
        .invalid => |invalid| {
            try host.print(2, "{s} at {d}\n", .{ invalid.message(), invalid.offset });
            return 2;
        },
    };
    var owns_index = true;
    defer if (owns_index) index.deinit();
    if (recover) {
        // End the entry view before transferring the same original allocation.
        {
            const item = index.find("a") orelse return 3;
            try host.write(1, item.value);
            try host.write(1, "\n");
        }
        var input = index.intoBytes();
        owns_index = false;
        if (input.length <= 2) {
            input.deinit();
            return error.InvalidRecovery;
        }
        input.bytes()[2] = 'n';
        index = switch (try records.parse(input)) {
            .ok => |value| value,
            .invalid => |invalid| {
                try host.print(2, "{s} at {d}\n", .{ invalid.message(), invalid.offset });
                return 2;
            },
        };
        owns_index = true;
    }
    if (query or recover) {
        const item = index.find(if (recover) "a" else args[3]) orelse return 3;
        try host.write(1, item.value);
        try host.write(1, "\n");
    } else {
        try host.print(1, "{d}\n", .{index.rows.items.len});
        for (0..index.rows.items.len) |n| {
            try host.write(1, index.entry(n).key);
            try host.write(1, "\n");
        }
    }
    return 0;
}
