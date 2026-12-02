#include <assert.h>
#include <stdio.h>
#include <string.h>

#define WUFFS_IMPLEMENTATION
#define WUFFS_CONFIG__MODULES
#define WUFFS_CONFIG__MODULE__BASE
#define WUFFS_CONFIG__MODULE__NETPBM
#include "wuffs.c"

static const uint8_t input[] = "P5\n# Six pixels\n03 2\n255\n \n#yAB!";
static const uint8_t expected[] = " \n#yAB";
static const size_t boundary = sizeof(input) - 2;

struct scan {
    wuffs_netpbm__decoder decode;
    wuffs_base__image_config info;
    wuffs_base__pixel_buffer buffer;
    uint8_t pixels[sizeof(expected) - 1];
    bool have_header;
};

static wuffs_base__status step(struct scan *s, wuffs_base__io_buffer *src) {
    if (!s->have_header) {
        wuffs_base__status header = wuffs_netpbm__decoder__decode_image_config(&s->decode, &s->info, src);
        if (header.repr) return header;
        assert(wuffs_base__pixel_config__width(&s->info.pixcfg) == 3);
        assert(wuffs_base__pixel_config__height(&s->info.pixcfg) == 2);
        wuffs_base__slice_u8 storage = wuffs_base__make_slice_u8(s->pixels, sizeof(s->pixels));
        wuffs_base__status setup = wuffs_base__pixel_buffer__set_from_slice(&s->buffer, &s->info.pixcfg, storage);
        assert(!setup.repr);
        s->have_header = true;
    }
    return wuffs_netpbm__decoder__decode_frame(&s->decode, &s->buffer, src, WUFFS_BASE__PIXEL_BLEND__SRC,
                                               wuffs_base__empty_slice_u8(), NULL);
}

static void init(struct scan *s) {
    memset(s, 0, sizeof(*s));
    wuffs_base__status r = wuffs_netpbm__decoder__initialize(&s->decode, sizeof(s->decode), WUFFS_VERSION, 0);
    assert(!r.repr);
}

int main(void) {
    // First call gets one physical buffer; second gets another. Copy only unread
    // bytes forward. The final byte '!' follows the first image, outside its raster.
    for (size_t cut = 0; cut <= boundary; ++cut) {
        struct scan s;
        init(&s);
        uint8_t first[sizeof(input)], next[sizeof(input)];
        memcpy(first, input, cut);
        wuffs_base__io_buffer src = wuffs_base__make_io_buffer(wuffs_base__make_slice_u8(first, sizeof(first)),
                                                 (wuffs_base__io_buffer_meta){.wi = cut});
        wuffs_base__status r = step(&s, &src);
        if (cut == boundary) {
            assert(!r.repr && src.meta.ri == cut);
        } else {
            assert(r.repr == wuffs_base__suspension__short_read);
            size_t consumed = src.meta.ri;
            assert(step(&s, &src).repr == wuffs_base__suspension__short_read);
            assert(src.meta.ri == consumed);
            memcpy(next, first + consumed, cut - consumed);
            memcpy(next + cut - consumed, input + cut, boundary + 1 - cut);
            memset(first, 0xCC, cut);
            src = wuffs_base__make_io_buffer(wuffs_base__make_slice_u8(next, sizeof(next)),
                    (wuffs_base__io_buffer_meta){.wi = boundary + 1 - consumed, .pos = consumed, .closed = true});
            assert(!step(&s, &src).repr);
            assert(src.meta.pos + src.meta.ri == boundary);
            assert(src.data.ptr[src.meta.ri] == '!');
        }
        assert(!memcmp(s.pixels, expected, sizeof(s.pixels)));
    }
    for (size_t cut = 0; cut < boundary; ++cut) {
        struct scan s;
        init(&s);
        uint8_t bytes[sizeof(input)];
        memcpy(bytes, input, cut);
        wuffs_base__io_buffer src = wuffs_base__make_io_buffer(wuffs_base__make_slice_u8(bytes, sizeof(bytes)),
                    (wuffs_base__io_buffer_meta){.wi = cut});
        assert(step(&s, &src).repr == wuffs_base__suspension__short_read);
        src.meta.closed = true;
        wuffs_base__status r = step(&s, &src);
        assert(wuffs_base__status__is_error(&r));
        assert(r.repr && strstr(r.repr, "truncated input"));
        assert(step(&s, &src).repr == wuffs_base__error__disabled_by_previous_error);
    }
    printf("Wuffs: %zu cut/resume cases, %zu closed truncated prefixes, first-image boundary %zu\n",
           boundary + 1, boundary, boundary);
    return 0;
}
