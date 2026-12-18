#!/usr/bin/env python3
"""Generate the built-in full-canvas frames.

Stdlib-only on purpose: the sticker generator needs Pillow, but frames are
simple geometric borders and a hand-rolled RGBA PNG writer keeps a fresh
checkout buildable with no Python packages installed.

Every PNG is exactly an output aspect ratio (9:16, 16:9, 1:1) with a fully
transparent centre. They are embedded through crates/core/src/frames.rs,
the same way stickers are embedded, so there is no download step.

Run from the repo root:
    python crates/app/assets/gen_frames.py
"""

import os
import struct
import zlib

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), 'frames')

# (id, display name, width, height)
SPECS = [
    ('frame-story-neon', 'Neon Story', 270, 480),
    ('frame-story-film', 'Film Story', 270, 480),
    ('frame-wide-neon', 'Neon Wide', 480, 270),
    ('frame-wide-film', 'Film Wide', 480, 270),
    ('frame-square-neon', 'Neon Square', 320, 320),
    ('frame-square-film', 'Film Square', 320, 320),
]


def blank(w, h):
    return bytearray(w * h * 4)


def blend(buf, w, h, x, y, rgba):
    if x < 0 or y < 0 or x >= w or y >= h:
        return
    i = (y * w + x) * 4
    sr, sg, sb, sa = rgba
    if sa >= 255:
        buf[i:i + 4] = bytes((sr, sg, sb, sa))
        return
    da = buf[i + 3]
    if da == 0:
        buf[i:i + 4] = bytes((sr, sg, sb, sa))
        return
    na = sa + da * (255 - sa) // 255
    if na == 0:
        return
    buf[i] = (sr * sa + buf[i] * da * (255 - sa) // 255) // na
    buf[i + 1] = (sg * sa + buf[i + 1] * da * (255 - sa) // 255) // na
    buf[i + 2] = (sb * sa + buf[i + 2] * da * (255 - sa) // 255) // na
    buf[i + 3] = na


def rect(buf, w, h, x0, y0, x1, y1, rgba):
    for y in range(max(0, y0), min(h, y1)):
        for x in range(max(0, x0), min(w, x1)):
            blend(buf, w, h, x, y, rgba)


def frame_rect(buf, w, h, inset, rgba, thick):
    rect(buf, w, h, inset, inset, w - inset, inset + thick, rgba)
    rect(buf, w, h, inset, h - inset - thick, w - inset, h - inset, rgba)
    rect(buf, w, h, inset, inset, inset + thick, h - inset, rgba)
    rect(buf, w, h, w - inset - thick, inset, w - inset, h - inset, rgba)


def corner(buf, w, h, x, y, dx, dy, rgba, thick, length):
    rect(buf, w, h, x, y, x + dx * length, y + dy * thick, rgba)
    rect(buf, w, h, x, y, x + dx * thick, y + dy * length, rgba)


def neon(w, h):
    buf = blank(w, h)
    b = max(8, min(w, h) * 5 // 100)
    # Outer glow: two offset strokes, the inner one brighter.
    frame_rect(buf, w, h, 0, (0, 229, 255, 120), b)
    frame_rect(buf, w, h, b // 3, (255, 74, 205, 235), max(2, b // 3))
    frame_rect(buf, w, h, b, (255, 255, 255, 210), 2)
    c = b + 3
    corner(buf, w, h, c, c, 1, 1, (255, 255, 255, 255), 2, min(w, h) // 7)
    corner(buf, w, h, w - c - 1, c, -1, 1, (255, 255, 255, 255), 2, min(w, h) // 7)
    corner(buf, w, h, c, h - c - 1, 1, -1, (255, 255, 255, 255), 2, min(w, h) // 7)
    corner(buf, w, h, w - c - 1, h - c - 1, -1, -1, (255, 255, 255, 255), 2, min(w, h) // 7)
    return buf


def film(w, h):
    buf = blank(w, h)
    b = max(10, min(w, h) * 7 // 100)
    frame_rect(buf, w, h, 0, (18, 16, 14, 255), b)
    frame_rect(buf, w, h, b - 3, (214, 174, 96, 230), 2)
    # Sprocket holes along the long edges.
    step = max(18, w // 12)
    pw, ph = max(4, w // 38), max(4, b // 2)
    for x in range(b + step // 2, w - b, step):
        rect(buf, w, h, x - pw // 2, b // 3, x + pw // 2, b // 3 + ph, (238, 226, 200, 230))
        rect(buf, w, h, x - pw // 2, h - b // 3 - ph, x + pw // 2, h - b // 3, (238, 226, 200, 230))
    return buf


def chunk(tag, data):
    return (struct.pack('>I', len(data)) + tag + data
            + struct.pack('>I', zlib.crc32(tag + data) & 0xffffffff))


def write_png(path, w, h, buf):
    raw = bytearray()
    for y in range(h):
        raw.append(0)
        raw.extend(buf[y * w * 4:(y + 1) * w * 4])
    png = (b'\x89PNG\r\n\x1a\n'
           + chunk(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0))
           + chunk(b'IDAT', zlib.compress(bytes(raw), 9))
           + chunk(b'IEND', b''))
    with open(path, 'wb') as fh:
        fh.write(png)


def main():
    os.makedirs(OUT, exist_ok=True)
    total = 0
    for sid, name, w, h in SPECS:
        buf = film(w, h) if sid.endswith('-film') else neon(w, h)
        path = os.path.join(OUT, sid + '.png')
        write_png(path, w, h, buf)
        total += os.path.getsize(path)
        print('%s  %dx%d  %d bytes' % (sid, w, h, os.path.getsize(path)))
    print('%d frames -> %s (%.0f KB total)' % (len(SPECS), OUT, total / 1024))


if __name__ == '__main__':
    main()
