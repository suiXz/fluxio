"""Draws Fluxio's 1024 px icon (three graph lanes with nodes) as a PNG, standard library only."""
import struct
import sys
import zlib

SIZE = 1024
RADIUS = 220
BACKGROUND = (30, 31, 36)
LANES = [
    (380, (0x15, 0xA0, 0xBF), 280, 820),
    (520, (0x06, 0x69, 0xF7), 430, 820),
    (660, (0xC5, 0x17, 0xB6), 560, 820),
]
NODES = [(380, 280), (380, 640), (520, 430), (660, 560)]
LINE = 20
NODE = 58
HOLE = 30


def inside_rounded_square(x, y):
    cx = min(max(x, RADIUS), SIZE - RADIUS)
    cy = min(max(y, RADIUS), SIZE - RADIUS)
    return (x - cx) ** 2 + (y - cy) ** 2 <= RADIUS ** 2


def pixel(x, y):
    if not inside_rounded_square(x, y):
        return (0, 0, 0, 0)
    for nx, ny in NODES:
        color = next(c for lx, c, _, _ in LANES if lx == nx)
        d2 = (x - nx) ** 2 + (y - ny) ** 2
        if d2 <= HOLE ** 2:
            return BACKGROUND + (255,)
        if d2 <= NODE ** 2:
            return color + (255,)
    for lx, color, top, bottom in LANES:
        if abs(x - lx) <= LINE and top <= y <= bottom:
            return color + (255,)
    if 780 <= y <= 820 and 360 <= x <= 680:
        return LANES[0][1] + (255,)
    return BACKGROUND + (255,)


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(path):
    rows = b"".join(
        b"\x00" + bytes(v for x in range(SIZE) for v in pixel(x, y)) for y in range(SIZE)
    )
    header = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    with open(path, "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n")
        out.write(chunk(b"IHDR", header))
        out.write(chunk(b"IDAT", zlib.compress(rows, 9)))
        out.write(chunk(b"IEND", b""))


if __name__ == "__main__":
    png(sys.argv[1])
