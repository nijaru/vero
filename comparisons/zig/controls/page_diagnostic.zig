const std = @import("std");

test "hex padding does not truncate" {
    var buf: [64]u8 = undefined;
    const line = try std.fmt.bufPrint(&buf, "invalid page at byte {d}: expected 0x{x:0>2}, found 0x{x:0>2}\n", .{ @as(usize, 12), @as(u8, 'P'), @as(u8, 0xa) });
    try std.testing.expectEqualStrings("invalid page at byte 12: expected 0x50, found 0x0a\n", line);
    const more = try std.fmt.bufPrint(&buf, "{x:0>2}", .{@as(u16, 0x100)});
    try std.testing.expectEqualStrings("100", more);
}
