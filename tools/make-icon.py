#!/usr/bin/env python3
"""Generate the placeholder app icon.

A placeholder, not a brand: a dark rounded square with a "G" cut from a blue ring.
Kept in the repository so the icon is reproducible rather than a mystery binary.
Replace with real artwork before 1.0, then delete this file.

    python tools/make-icon.py            # writes tools/icon-source.png
    cd apps/desktop && npx tauri icon ../../tools/icon-source.png
"""

import math
import struct
import zlib
from pathlib import Path

SIZE = 1024
BG = (0x1B, 0x1D, 0x23)
FG = (0x4C, 0x8D, 0xFF)


def rounded_square(x: float, y: float, size: int, radius: float) -> bool:
    cx = min(max(x, radius), size - radius)
    cy = min(max(y, radius), size - radius)
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius ** 2


def glyph(x: float, y: float, size: int) -> bool:
    """A ring open on the right, with a bar into the opening: a G."""
    c = size / 2
    dx, dy = x - c, y - c
    r = math.hypot(dx, dy)
    outer, inner = size * 0.29, size * 0.20
    in_ring = inner <= r <= outer
    angle = math.degrees(math.atan2(dy, dx))
    in_gap = -28 <= angle <= 28
    bar = c <= x <= c + outer * 1.02 and abs(dy) <= (outer - inner) / 2
    if bar:
        return True
    return in_ring and not (in_gap and r > inner)


def render() -> bytes:
    rows = []
    for y in range(SIZE):
        row = bytearray()
        for x in range(SIZE):
            inside = rounded_square(x + 0.5, y + 0.5, SIZE, SIZE * 0.22)
            if not inside:
                row += bytes((0, 0, 0, 0))
            elif glyph(x + 0.5, y + 0.5, SIZE):
                row += bytes((FG[2], FG[1], FG[0], 255))
            else:
                row += bytes((BG[2], BG[1], BG[0], 255))
        rows.append(bytes(row))
    return b"".join(rows)


def chunk(tag: bytes, data: bytes) -> bytes:
    return (
        struct.pack(">I", len(data))
        + tag
        + data
        + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
    )


def write_png(path: Path, raw: bytes) -> None:
    stride = SIZE * 4
    scanlines = b"".join(b"\x00" + raw[i * stride : (i + 1) * stride] for i in range(SIZE))
    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(scanlines, 9))
    png += chunk(b"IEND", b"")
    path.write_bytes(png)


if __name__ == "__main__":
    out = Path(__file__).with_name("icon-source.png")
    write_png(out, render())
    print(f"wrote {out} ({out.stat().st_size} bytes)")
