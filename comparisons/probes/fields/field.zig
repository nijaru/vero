const std = @import("std");
const Writer = std.Io.Writer;

const Tag = struct {
    value: u8,
    detail: []const u8,

    pub fn format(self: Tag, writer: *Writer) Writer.Error!void {
        try writer.print("0x{x:0>2}{s}", .{ self.value, self.detail });
    }
};

fn rightAligned(tag: Tag) error{ TooLong, NonPrintable }![12]u8 {
    var scratch: [12]u8 = undefined;
    var field = Writer.fixed(&scratch);
    field.print("{f}", .{tag}) catch return error.TooLong;
    for (field.buffered()) |byte| {
        if (!std.ascii.isPrint(byte)) return error.NonPrintable;
    }
    var aligned: [12]u8 = undefined;
    var output = Writer.fixed(&aligned);
    output.alignBuffer(field.buffered(), aligned.len, .right, ' ') catch unreachable;
    return aligned;
}

test "pad the complete tag, not its hex digits" {
    var page = [_]u8{ 0x0a, 0, 0 };
    const found = page[0];
    try std.testing.expect(found != 'P');
    page[0] = 'P';
    try std.testing.expectEqual(@as(u8, 'P'), page[0]);
    var tag = Tag{ .value = found, .detail = "" };
    var direct: [12]u8 = undefined;
    const actual = try std.fmt.bufPrint(&direct, "{f: >12}", .{tag});
    try std.testing.expectEqualStrings("0x0a", actual);
    try std.testing.expectEqualStrings("        0x0a", &(try rightAligned(tag)));
    tag.detail = " (fixed!)";
    try std.testing.expectError(error.TooLong, rightAligned(tag));
    tag.detail = "é1234567";
    try std.testing.expectError(error.TooLong, rightAligned(tag));
    tag.detail = " é";
    try std.testing.expectError(error.NonPrintable, rightAligned(tag));
    tag.detail = " (fixed)";
    try std.testing.expectEqualStrings("0x0a (fixed)", &(try rightAligned(tag)));
}
