#!/usr/bin/env python3
"""Draws the HUD icons of the hud-demo pack: 64x64 RGBA PNGs, standard library only.

    python3 examples/hud-demo/tools/make_icons.py

Writes assets/ui/hud/*.png (and their licence records) next to this script's pack. The same
bytes come out every time.
"""
import json
import os
import struct
import zlib

SIZE = 64
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "assets", "ui", "hud")
INK = (236, 232, 214, 255)


def canvas():
    return [[(0, 0, 0, 0)] * SIZE for _ in range(SIZE)]


def rect(c, x0, y0, x1, y1, color=INK):
    for y in range(max(0, y0), min(SIZE, y1)):
        for x in range(max(0, x0), min(SIZE, x1)):
            c[y][x] = color


def disc(c, cx, cy, r, color=INK):
    for y in range(SIZE):
        for x in range(SIZE):
            if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
                c[y][x] = color


def ring(c, cx, cy, r, w, color=INK):
    for y in range(SIZE):
        for x in range(SIZE):
            d = (x - cx) ** 2 + (y - cy) ** 2
            if (r - w) ** 2 <= d <= r * r:
                c[y][x] = color


def line(c, x0, y0, x1, y1, w, color=INK):
    steps = max(abs(x1 - x0), abs(y1 - y0), 1) * 2
    for i in range(steps + 1):
        x = x0 + (x1 - x0) * i / steps
        y = y0 + (y1 - y0) * i / steps
        rect(c, int(x - w / 2), int(y - w / 2), int(x + w / 2) + 1, int(y + w / 2) + 1, color)


def stand():
    c = canvas()
    disc(c, 32, 10, 6)
    rect(c, 26, 18, 38, 42)
    rect(c, 26, 42, 31, 60)
    rect(c, 33, 42, 38, 60)
    line(c, 26, 20, 18, 38, 5)
    line(c, 38, 20, 46, 38, 5)
    return c


def crouch():
    c = canvas()
    disc(c, 30, 20, 6)
    rect(c, 24, 28, 36, 44)
    line(c, 24, 44, 22, 58, 6)
    line(c, 36, 44, 46, 50, 6)
    line(c, 46, 50, 44, 60, 6)
    line(c, 26, 30, 18, 44, 5)
    return c


def prone():
    c = canvas()
    disc(c, 12, 40, 6)
    rect(c, 20, 36, 50, 46)
    line(c, 50, 42, 60, 46, 6)
    line(c, 22, 38, 34, 28, 5)
    return c


def bars(n):
    c = canvas()
    # n upright bars, each 8 wide, 14 apart, centred.
    left = 32 - (n - 1) * 7 - 4
    for i in range(n):
        x = left + i * 14
        rect(c, x, 12, x + 8, 52)
    return c


def safe():
    c = canvas()
    ring(c, 32, 32, 20, 5)
    line(c, 18, 46, 46, 18, 5)
    return c


def key():
    c = canvas()
    fill = (14, 14, 12, 190)
    rect(c, 4, 4, 60, 60, fill)
    rect(c, 4, 4, 60, 7)
    rect(c, 4, 57, 60, 60)
    rect(c, 4, 4, 7, 60)
    rect(c, 57, 4, 60, 60)
    return c


def hit():
    c = canvas()
    for sx, sy in ((1, 1), (-1, 1), (-1, -1), (1, -1)):
        line(c, 32 + sx * 8, 32 + sy * 8, 32 + sx * 24, 32 + sy * 24, 5)
    return c


def png(c):
    raw = b"".join(b"\x00" + b"".join(bytes(p) for p in row) for row in c)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


ICONS = {
    "stand": ("Standing figure", stand),
    "crouch": ("Crouching figure", crouch),
    "prone": ("Prone figure", prone),
    "safe": ("Safe selector", safe),
    "semi": ("Semi selector", lambda: bars(1)),
    "burst": ("Burst selector", lambda: bars(3)),
    "auto": ("Automatic selector", lambda: bars(5)),
    "key": ("Key frame", key),
    "hit_marker": ("Hit marker", hit),
}

os.makedirs(OUT, exist_ok=True)
for name, (title, draw) in ICONS.items():
    path = os.path.join(OUT, name + ".png")
    with open(path, "wb") as f:
        f.write(png(draw()))
    with open(path + ".license.json", "w") as f:
        json.dump(
            {
                "license": "CC0-1.0",
                "author": "The GameCraft project",
                "source_url": "https://github.com/Skediaio/gamecraft/tree/main/examples/hud-demo/tools/make_icons.py",
                "title": title,
            },
            f,
            indent=2,
        )
        f.write("\n")
