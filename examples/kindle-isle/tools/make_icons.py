#!/usr/bin/env python3
"""Makes the brazier icons of the Kindle Isle pack: PNG pictures, standard library only.

    python3 examples/kindle-isle/tools/make_icons.py

Writes assets/icons/brazier-dark.png and assets/icons/brazier-lit.png (64 x 64, RGBA, and their
licence records, CC0). A brazier is drawn as the ones on the island are: a bowl on a post with
a foot under it. The dark one is drawn in pale lines and a dark bronze, so it reads over the
dusk sky behind the HUD and over the dark panel of a menu; the lit one has a flame over the
bowl, yellow in orange, in a soft halo of its own light. Every picture is drawn here, pixel by
pixel with four samples a way, so the same bytes come out every time (Lamplighter Drift's
`tools/make_sheets.py` writes its PNGs the same way). The HUD shows three a player, one a
brazier of their side, lit when it is (`hud/kindle-isle.json`); the result screen shows the
score with them (`menus/result.json`).
"""

import json
import os
import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "assets", "icons")
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/"
          "examples/kindle-isle/tools/make_icons.py")
SIZE = 64
SAMPLES = 4  # a way: 16 samples a pixel
LINE = 2.0  # the pale outline's width, pixels

PALE = (236, 229, 214)
BRONZE = (104, 84, 62)
DARK = (44, 38, 33)
ORANGE = (255, 128, 28)
YELLOW = (255, 224, 120)
HALO = (255, 150, 50)

# The brazier, in pixels of the 64 by 64 picture (y down): the foot, the post, the bowl's
# outside and the dark of its opening; the flame over it, outside and inside.
FOOT = [(20, 59), (44, 59), (41, 54), (23, 54)]
POST = [(30, 34), (34, 34), (34, 56), (30, 56)]
BOWL = [(8, 25), (56, 25), (51, 32), (43, 37), (21, 37), (13, 32)]
OPENING = [(12, 25), (52, 25), (49, 29), (15, 29)]
FLAME = [(32, 2), (40, 13), (42, 21), (37, 27), (27, 27), (22, 21), (24, 13)]
CORE = [(32, 12), (36, 19), (36, 24), (28, 24), (28, 19)]


def inside(x, y, polygon):
    """Whether a point is in a polygon (a ray cast to the right)."""
    out = False
    n = len(polygon)
    for i, (x0, y0) in enumerate(polygon):
        x1, y1 = polygon[(i + 1) % n]
        if (y0 > y) != (y1 > y) and x < (x1 - x0) * (y - y0) / (y1 - y0) + x0:
            out = not out
    return out


def cover(polygon, px, py):
    """How much of a pixel the polygon covers, 0 to 1."""
    n = 0
    for sy in range(SAMPLES):
        for sx in range(SAMPLES):
            if inside(px + (sx + 0.5) / SAMPLES, py + (sy + 0.5) / SAMPLES, polygon):
                n += 1
    return n / (SAMPLES * SAMPLES)


def over(pixel, color, alpha):
    """A colour over a pixel, source over."""
    a = alpha
    if a <= 0.0:
        return pixel
    (r, g, b, pa) = pixel
    return (
        round(color[0] * a + r * (1.0 - a)),
        round(color[1] * a + g * (1.0 - a)),
        round(color[2] * a + b * (1.0 - a)),
        round(255.0 * (a + (pa / 255.0) * (1.0 - a))),
    )


def inset(polygon, by):
    """The polygon with every vertex moved `by` pixels towards its centre (a line's width in)."""
    cx = sum(x for x, _ in polygon) / len(polygon)
    cy = sum(y for _, y in polygon) / len(polygon)
    out = []
    for x, y in polygon:
        d = ((x - cx) ** 2 + (y - cy) ** 2) ** 0.5
        share = max(0.0, 1.0 - by / d) if d > 0.0 else 0.0
        out.append((cx + (x - cx) * share, cy + (y - cy) * share))
    return out


def picture(lit):
    """The brazier: a bronze bowl in a pale outline on a pale post and foot; with the flame
    over it and its halo when it is lit."""
    bowl = inset(BOWL, LINE)
    opening = inset(OPENING, LINE * 0.5)
    rows = []
    for y in range(SIZE):
        row = []
        for x in range(SIZE):
            pixel = (0, 0, 0, 0)
            if lit:
                # The halo of the flame: a soft disc of warm light, drawn first.
                d = ((x + 0.5 - 32.0) ** 2 + (y + 0.5 - 18.0) ** 2) ** 0.5
                if d < 30.0:
                    pixel = over(pixel, HALO, 0.62 * (1.0 - d / 30.0) ** 2)
            pixel = over(pixel, PALE, cover(FOOT, x, y))
            pixel = over(pixel, PALE, cover(POST, x, y))
            pixel = over(pixel, PALE, cover(BOWL, x, y))
            pixel = over(pixel, BRONZE, cover(bowl, x, y))
            pixel = over(pixel, DARK, cover(opening, x, y))
            if lit:
                pixel = over(pixel, ORANGE, cover(FLAME, x, y))
                pixel = over(pixel, YELLOW, cover(CORE, x, y))
            row.append(pixel)
        rows.append(row)
    return rows


def png(path, rows):
    raw = bytearray()
    for row in rows:
        raw.append(0)
        for (r, g, b, a) in row:
            raw += bytes((r, g, b, a))

    def chunk(kind, body):
        return (struct.pack(">I", len(body)) + kind + body
                + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF))

    out = bytearray(b"\x89PNG\r\n\x1a\n")
    out += chunk(b"IHDR", struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0))
    out += chunk(b"IDAT", zlib.compress(bytes(raw), 9))
    out += chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(out)


def main():
    os.makedirs(OUT, exist_ok=True)
    for file, lit, title in (("brazier-dark", False, "A dark brazier"),
                             ("brazier-lit", True, "A lit brazier")):
        path = os.path.join(OUT, file + ".png")
        png(path, picture(lit))
        with open(path + ".license.json", "w", encoding="utf-8") as f:
            json.dump({"license": "CC0-1.0", "author": "The GameCraft project",
                       "source_url": SOURCE, "title": title}, f, indent=2)
            f.write("\n")
        print("wrote", os.path.normpath(path), os.path.getsize(path), "bytes")


if __name__ == "__main__":
    main()
