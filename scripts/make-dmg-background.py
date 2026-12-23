"""Draws the background of the disk image (an arrow from Fluxio to Applications) as a PNG, standard library only."""
import struct
import sys
import zlib

WIDTH, HEIGHT = 660, 400
# A middle grey: the Finder writes the names in black or in white, after the theme.
BACKGROUND = (128, 129, 136)
ARROW = (228, 228, 232)
SHAFT = (285, 375, 190)
HEAD = 13
THICKNESS = 2.5


def on_arrow(x, y):
    start, end, middle = SHAFT
    away = abs(y - middle)
    shaft = start <= x <= end and away <= THICKNESS
    head = away <= HEAD and abs(end - away - x) <= THICKNESS * 1.4
    return shaft or head


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def png(path, scale):
    rows = b"".join(
        b"\x00" + bytes(
            v for x in range(WIDTH * scale)
            for v in (ARROW if on_arrow(x / scale, y / scale) else BACKGROUND)
        )
        for y in range(HEIGHT * scale)
    )
    header = struct.pack(">IIBBBBB", WIDTH * scale, HEIGHT * scale, 8, 2, 0, 0, 0)
    with open(path, "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n")
        out.write(chunk(b"IHDR", header))
        out.write(chunk(b"IDAT", zlib.compress(rows, 9)))
        out.write(chunk(b"IEND", b""))


if __name__ == "__main__":
    png(sys.argv[1], int(sys.argv[2]))
