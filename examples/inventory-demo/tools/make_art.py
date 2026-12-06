#!/usr/bin/env python3
"""Draws the art of the inventory-demo pack: a plain standing silhouette for the inventory
screen's panes and 64x64 item icons, RGBA PNGs, standard library only.

    python3 examples/inventory-demo/tools/make_art.py

Writes assets/ui/inventory/*.png (and their licence records, CC0) next to this script's pack.
The same bytes come out every time.
"""
import json
import os
import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "assets", "ui", "inventory")
INK = (226, 222, 204, 255)
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/examples/inventory-demo/tools/"
          "make_art.py")


class Canvas:
    def __init__(self, w, h):
        self.w, self.h = w, h
        self.px = [[(0, 0, 0, 0)] * w for _ in range(h)]

    def rect(self, x0, y0, x1, y1, color=INK):
        for y in range(max(0, int(y0)), min(self.h, int(y1))):
            row = self.px[y]
            for x in range(max(0, int(x0)), min(self.w, int(x1))):
                row[x] = color

    def disc(self, cx, cy, r, color=INK):
        for y in range(max(0, int(cy - r)), min(self.h, int(cy + r) + 1)):
            for x in range(max(0, int(cx - r)), min(self.w, int(cx + r) + 1)):
                if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
                    self.px[y][x] = color

    def ellipse(self, cx, cy, rx, ry, color=INK):
        for y in range(max(0, int(cy - ry)), min(self.h, int(cy + ry) + 1)):
            for x in range(max(0, int(cx - rx)), min(self.w, int(cx + rx) + 1)):
                if ((x - cx) / rx) ** 2 + ((y - cy) / ry) ** 2 <= 1.0:
                    self.px[y][x] = color

    def line(self, x0, y0, x1, y1, w, color=INK):
        steps = int(max(abs(x1 - x0), abs(y1 - y0), 1) * 2)
        for i in range(steps + 1):
            x = x0 + (x1 - x0) * i / steps
            y = y0 + (y1 - y0) * i / steps
            self.disc(x, y, w / 2, color)

    def png(self):
        raw = b"".join(b"\x00" + bytes(c for p in row for c in p) for row in self.px)

        def chunk(kind, data):
            body = kind + data
            return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

        head = struct.pack(">IIBBBBB", self.w, self.h, 8, 6, 0, 0, 0)
        return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head)
                + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))


def figure():
    """A plain standing figure, front view, grey on transparent, in the left part of a
    590 x 500 picture (about the shape of a pane of the screen on a 16:9 frame, which the
    background fills): the slot boxes of `ui/inventory.json` sit on it."""
    small = standing()
    c = Canvas(590, 500)
    scale = 480 / 640
    for y in range(c.h):
        for x in range(c.w):
            sx, sy = int((x - 40) / scale), int((y - 10) / scale)
            if 0 <= sx < small.w and 0 <= sy < small.h:
                c.px[y][x] = small.px[sy][sx]
    return c


def standing():
    """The figure itself: 320 x 640."""
    c = Canvas(320, 640)
    body = (92, 98, 100, 255)
    c.disc(160, 70, 42, body)                    # head
    c.rect(146, 108, 174, 130, body)             # neck
    c.ellipse(160, 200, 78, 84, body)            # chest
    c.rect(98, 200, 222, 330, body)              # torso
    c.line(92, 150, 58, 300, 34, body)           # arms
    c.line(228, 150, 262, 300, 34, body)
    c.line(58, 300, 50, 390, 28, body)
    c.line(262, 300, 270, 390, 28, body)
    c.rect(104, 320, 216, 370, body)             # hips
    c.line(132, 360, 126, 610, 44, body)         # legs
    c.line(188, 360, 194, 610, 44, body)
    return c


def icon():
    return Canvas(64, 64)


def magazine(color=INK):
    c = icon()
    for i in range(36):
        c.rect(24 + i * 0.35, 10 + i, 40 + i * 0.35, 11 + i, color)
    c.rect(22, 6, 38, 12, color)
    return c


def magazine_b():
    c = icon()
    for i in range(44):
        bend = (i / 44) ** 2 * 16
        c.rect(22 + bend, 8 + i, 36 + bend, 9 + i, INK)
    return c


def grenade():
    c = icon()
    c.ellipse(32, 38, 15, 18)
    c.rect(27, 14, 37, 22)
    c.line(37, 16, 46, 30, 3)
    c.disc(22, 14, 4)
    return c


def rifle():
    c = icon()
    c.rect(4, 26, 52, 32)          # receiver and barrel
    c.rect(52, 28, 62, 30)
    c.rect(4, 30, 14, 40)          # stock
    c.rect(26, 32, 32, 46)         # magazine
    c.rect(18, 32, 22, 40)         # grip
    c.rect(30, 22, 40, 26)         # sight
    return c


def vest():
    c = icon()
    c.rect(14, 12, 50, 56)
    c.rect(26, 6, 38, 14, (0, 0, 0, 0))
    c.rect(28, 12, 36, 24, (0, 0, 0, 0))
    for x in (16, 28, 40):
        c.rect(x, 34, x + 9, 50, (160, 156, 140, 255))
    return c


def rig():
    c = icon()
    c.rect(10, 26, 54, 48)
    c.line(16, 26, 26, 6, 5)
    c.line(48, 26, 38, 6, 5)
    for x in (14, 28, 42):
        c.rect(x, 30, x + 9, 46, (160, 156, 140, 255))
    return c


def backpack():
    c = icon()
    c.rect(16, 10, 48, 58)
    c.ellipse(32, 12, 16, 6)
    c.rect(20, 36, 44, 52, (160, 156, 140, 255))
    return c


def radio():
    c = icon()
    c.rect(20, 18, 44, 58)
    c.rect(36, 4, 40, 18)
    c.rect(24, 24, 40, 34, (60, 60, 60, 255))
    for y in (40, 46, 52):
        c.rect(24, y, 40, y + 2, (60, 60, 60, 255))
    return c


def canteen():
    c = icon()
    c.ellipse(32, 38, 18, 20)
    c.rect(27, 8, 37, 20)
    return c


def shirt():
    c = icon()
    c.rect(18, 14, 46, 56)
    c.line(18, 16, 6, 30, 8)
    c.line(46, 16, 58, 30, 8)
    c.rect(28, 12, 36, 20, (0, 0, 0, 0))
    return c


def kit():
    """A box with a handle and a buckle: something that holds smaller things."""
    c = icon()
    c.rect(8, 22, 56, 56)
    c.rect(24, 12, 40, 22, (0, 0, 0, 0))
    c.rect(26, 14, 38, 20, (0, 0, 0, 0))
    c.rect(28, 16, 36, 20)
    c.rect(8, 34, 56, 38, (160, 156, 140, 255))
    c.rect(28, 30, 36, 42, (160, 156, 140, 255))
    return c


def bandage():
    """A rolled bandage seen from the side."""
    c = icon()
    c.ellipse(32, 32, 20, 20)
    c.ellipse(32, 32, 8, 8, (0, 0, 0, 0))
    c.rect(50, 26, 62, 38)
    return c


ART = {
    "figure": ("Standing figure", figure),
    "magazine_a": ("Magazine, straight", magazine),
    "magazine_b": ("Magazine, curved", magazine_b),
    "grenade": ("Grenade", grenade),
    "rifle": ("Rifle", rifle),
    "vest": ("Vest", vest),
    "rig": ("Chest rig", rig),
    "pack": ("Backpack", backpack),
    "radio": ("Radio", radio),
    "canteen": ("Canteen", canteen),
    "shirt": ("Shirt", shirt),
    "kit": ("Kit", kit),
    "bandage": ("Bandage", bandage),
}


def main():
    os.makedirs(OUT, exist_ok=True)
    for name, (title, draw) in ART.items():
        path = os.path.join(OUT, name + ".png")
        with open(path, "wb") as f:
            f.write(draw().png())
        record = {"license": "CC0-1.0", "author": "The GameCraft project",
                  "source_url": SOURCE, "title": title}
        with open(path + ".license.json", "w") as f:
            f.write(json.dumps(record, indent=2) + "\n")


if __name__ == "__main__":
    main()
