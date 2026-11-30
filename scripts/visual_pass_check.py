"""Tells whether a screenshot of the visual pass is a real picture or a black frame.

    python3 -I scripts/visual_pass_check.py <png>   # exit 0 drawn, 1 black, 2 unreadable

lavapipe starts by presenting black frames, and a capture taken then is a
valid PNG that shows nothing: only reading the pixels tells.
"""

import struct
import sys
import zlib

# A drawn app is far more than this share of non-black pixels; an empty frame is 0.
MIN_LIT = 0.01
# Per-channel level under which a pixel counts as black.
BLACK = 8


def paeth(a, b, c):
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    return a if pa <= pb and pa <= pc else b if pb <= pc else c


def read_pixels(data):
    """Rows of (r, g, b) bytes of an 8-bit RGB or RGBA, non-interlaced PNG."""
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        raise ValueError("not a PNG")
    at, header, idat = 8, None, b""
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at : at + 8])
        body = data[at + 8 : at + 8 + size]
        if kind == b"IHDR":
            header = struct.unpack(">IIBBBBB", body)
        elif kind == b"IDAT":
            idat += body
        at += 12 + size
    if header is None:
        raise ValueError("no IHDR")
    width, height, depth, color, _, _, interlace = header
    if depth != 8 or color not in (2, 6) or interlace:
        raise ValueError(f"unsupported PNG (depth {depth}, color {color}, interlace {interlace})")
    step = 3 if color == 2 else 4
    stride = width * step
    raw = zlib.decompress(idat)
    rows, prev = [], bytearray(stride)
    for y in range(height):
        base = y * (stride + 1)
        mode, line = raw[base], bytearray(raw[base + 1 : base + 1 + stride])
        for x in range(stride):
            left = line[x - step] if x >= step else 0
            up = prev[x]
            corner = prev[x - step] if x >= step else 0
            add = (0, left, up, (left + up) // 2, paeth(left, up, corner))[mode]
            line[x] = (line[x] + add) & 255
        rows.append(line)
        prev = line
    return rows, step


def lit_share(data):
    rows, step = read_pixels(data)
    lit = total = 0
    for line in rows:
        for x in range(0, len(line), step):
            total += 1
            if max(line[x], line[x + 1], line[x + 2]) > BLACK:
                lit += 1
    return lit / total if total else 0.0


def distinct(paths):
    """Paths whose bytes equal an earlier one's: two screens that look the same."""
    seen, twins = {}, []
    for path in paths:
        with open(path, "rb") as handle:
            body = handle.read()
        if body in seen:
            twins.append((seen[body], path))
        seen.setdefault(body, path)
    return twins


def main(argv):
    if len(argv) > 2 and argv[1] == "--distinct":
        try:
            twins = distinct(argv[2:])
        except OSError as error:
            print(f"visual-pass: cannot read: {error}", file=sys.stderr)
            return 2
        for first, second in twins:
            print(f"visual-pass: {first} and {second} are the same picture: one of them did not open", file=sys.stderr)
        return 1 if twins else 0
    if len(argv) != 2:
        print("usage: visual_pass_check.py <png>", file=sys.stderr)
        return 2
    try:
        with open(argv[1], "rb") as handle:
            share = lit_share(handle.read())
    except (OSError, ValueError, zlib.error) as error:
        print(f"visual-pass: cannot read {argv[1]}: {error}", file=sys.stderr)
        return 2
    if share < MIN_LIT:
        print(f"visual-pass: {argv[1]} is black ({share:.4%} of its pixels are lit)", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
