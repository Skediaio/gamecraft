#!/usr/bin/env python3
"""Makes the pictures of the Lamplighter Drift pack: PNG sheets, standard library only.

    python3 examples/lamplighter-drift/tools/make_sheets.py

Writes assets/sprites/*.png (and their licence records, CC0) under the pack's project, with
Pillow nowhere: a PNG is a header, IHDR, IEND and one IDAT of filter-0 scanlines over zlib.
Every picture is drawn here, pixel by pixel at 16 pixels to a metre, from fixed tables, so
the same bytes come out every time. The sheets:

    town.png     16 tiles of 16 x 16: three bricks, their windows dark and lit, a door, a
                 cornice, roof tiles and their slopes, a parapet
    street.png    4 tiles of 16 x 16: cobbles and pavement
    far.png       9 tiles of 16 x 16: the houses of the town behind, as silhouettes
    hills.png     4 tiles of 16 x 16: the hills behind those
    glider.png    4 frames of 64 x 32: the lamplighter's hang glider, its wings flexing
    lamp.png      1 frame of 16 x 32: a rooftop lamp, dark
    lamp-lit.png  1 frame of 48 x 48: the lamp lit, in a soft halo of its own light
    chimney.png   1 frame of 16 x 24: a chimney pot
    cloud.png     2 frames of 96 x 32: an evening cloud
    arrow_east.png, arrow_west.png, arrow_calm.png   16 x 16: the wind on the HUD
"""

import json
import math
import os
import struct
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "project", "assets", "sprites")
SOURCE = ("https://github.com/Skediaio/gamecraft/tree/main/"
          "examples/lamplighter-drift/tools/make_sheets.py")
TITLES = {
    "town.png": "Town tiles", "street.png": "Street tiles", "far.png": "Far houses",
    "hills.png": "Hills", "glider.png": "The glider", "lamp.png": "Rooftop lamp",
    "lamp-lit.png": "Rooftop lamp, lit",
    "chimney.png": "Chimney pot", "cloud.png": "Cloud", "arrow_east.png": "Wind: east",
    "arrow_west.png": "Wind: west", "arrow_calm.png": "Wind: calm",
}

# The evening's palette: (red, green, blue, alpha), 0 to 255.
CLEAR = (0, 0, 0, 0)
BRICK = {"a": (138, 75, 58, 255), "b": (176, 122, 74, 255), "c": (92, 107, 122, 255)}
BRICK_DARK = {"a": (110, 58, 46, 255), "b": (146, 98, 58, 255), "c": (72, 85, 98, 255)}
BRICK_LIGHT = {"a": (158, 92, 70, 255), "b": (196, 140, 88, 255), "c": (110, 126, 142, 255)}
GLASS = (29, 39, 51, 255)
GLASS_LIGHT = (58, 74, 92, 255)
LIT = (255, 210, 122, 255)
LIT_CORE = (255, 236, 180, 255)
FRAME = (58, 42, 34, 255)
STONE = (106, 100, 112, 255)
STONE_DARK = (84, 79, 90, 255)
STONE_LIGHT = (128, 122, 132, 255)
ROOF = (59, 47, 58, 255)
ROOF_DARK = (46, 37, 46, 255)
ROOF_LIGHT = (90, 74, 92, 255)
COBBLE = (46, 42, 51, 255)
COBBLE_B = (58, 53, 64, 255)
PAVE = (90, 85, 96, 255)
PAVE_DARK = (72, 68, 78, 255)
POST = (43, 43, 51, 255)
FAR_WALL = (74, 79, 106, 255)
FAR_ROOF = (58, 62, 86, 255)
FAR_LIT = (232, 194, 122, 255)
FAR_TREE = (52, 62, 78, 255)
HILL = (58, 64, 89, 255)
HILL_TOP = (76, 82, 110, 255)
CANVAS = (232, 220, 192, 255)
CANVAS_DARK = (204, 188, 156, 255)
RUST = (192, 86, 59, 255)
CLOUD = (242, 230, 220, 190)
CLOUD_DARK = (214, 196, 190, 170)


# ---------------------------------------------------------------------------------------------
# A PNG writer


def png(path, width, height, rgba):
    """Writes `rgba` (a flat list of rows of (r, g, b, a) tuples) to `path` as a PNG."""
    raw = bytearray()
    for row in rgba:
        raw.append(0)  # the filter of the scanline: none
        for (r, g, b, a) in row:
            raw += bytes((r, g, b, a))

    def chunk(kind, body):
        return (struct.pack(">I", len(body)) + kind + body
                + struct.pack(">I", zlib.crc32(kind + body) & 0xFFFFFFFF))

    with open(path, "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n")
        out.write(chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)))
        out.write(chunk(b"IDAT", zlib.compress(bytes(raw), 9)))
        out.write(chunk(b"IEND", b""))


class Sheet:
    """A sheet of `columns` x `rows` frames of `fw` x `fh` pixels, with a brush API."""

    def __init__(self, fw, fh, columns, rows):
        self.fw, self.fh, self.columns, self.rows = fw, fh, columns, rows
        self.width, self.height = fw * columns, fh * rows
        self.px = [[CLEAR for _ in range(self.width)] for _ in range(self.height)]

    def set(self, x, y, colour):
        if 0 <= x < self.width and 0 <= y < self.height:
            self.px[y][x] = colour

    def get(self, x, y):
        if 0 <= x < self.width and 0 <= y < self.height:
            return self.px[y][x]
        return CLEAR

    def rect(self, x, y, w, h, colour):
        for yy in range(y, y + h):
            for xx in range(x, x + w):
                self.set(xx, yy, colour)

    def frame_rect(self, frame, x, y, w, h, colour):
        """A rectangle inside frame `frame` (frames in a row), in the frame's own pixels."""
        self.rect(frame * self.fw + x, y, w, h, colour)

    def frame_set(self, frame, x, y, colour):
        self.set(frame * self.fw + x, y, colour)

    def save(self, name):
        os.makedirs(OUT, exist_ok=True)
        png(os.path.join(OUT, name), self.width, self.height, self.px)
        record = {"license": "CC0-1.0", "author": "The GameCraft project",
                  "source_url": SOURCE, "title": TITLES[name]}
        with open(os.path.join(OUT, name + ".license.json"), "w", encoding="utf-8") as out:
            json.dump(record, out, indent=2)
            out.write("\n")


# ---------------------------------------------------------------------------------------------
# Tiles of 16 x 16: a metre of the town


def brick(sheet, frame, kind, rows=16, y0=0):
    """A brick wall of `kind` (a, b or c): courses of 4 pixels, joints staggered, some bricks
    lighter, some darker; the pattern is the same for every tile, so the tiles line up."""
    for y in range(y0, y0 + rows):
        course = (y - y0) // 4
        joint = (y - y0) % 4 == 3
        for x in range(16):
            colour = BRICK[kind]
            if joint:
                colour = BRICK_DARK[kind]
            else:
                # A brick is 8 wide; every other course is shifted by 4.
                brick_at = (x + (4 if course % 2 else 0)) % 8
                if brick_at == 0:
                    colour = BRICK_DARK[kind]
                else:
                    # Bricks vary: a fixed table, so the wall is not flat.
                    table = ((course * 7 + (x + course * 4) // 8 * 13) % 11)
                    if table == 0:
                        colour = BRICK_LIGHT[kind]
                    elif table == 5:
                        colour = BRICK_DARK[kind]
            sheet.frame_set(frame, x, y, colour)


def window(sheet, frame, kind, lit):
    """A window on a brick wall: a frame, two panes, dark glass or a lit room, a sill."""
    brick(sheet, frame, kind)
    sheet.frame_rect(frame, 3, 3, 10, 10, FRAME)
    glass = LIT if lit else GLASS
    sheet.frame_rect(frame, 4, 4, 8, 8, glass)
    if lit:
        sheet.frame_rect(frame, 5, 5, 3, 3, LIT_CORE)
        sheet.frame_rect(frame, 9, 9, 3, 3, LIT_CORE)
    else:
        sheet.frame_rect(frame, 5, 5, 2, 2, GLASS_LIGHT)
    sheet.frame_rect(frame, 7, 4, 1, 8, FRAME)
    sheet.frame_rect(frame, 4, 7, 8, 1, FRAME)
    sheet.frame_rect(frame, 2, 13, 12, 1, STONE)


def town_tiles():
    s = Sheet(16, 16, 16, 1)
    for i, kind in enumerate("abc"):
        brick(s, i, kind)
    for i, kind in enumerate("abc"):
        window(s, 3 + i, kind, False)
    for i, kind in enumerate("abc"):
        window(s, 6 + i, kind, True)
    # 9: a door in a stone surround.
    brick(s, 9, "a")
    s.frame_rect(9, 2, 1, 1, 13, STONE)
    s.frame_rect(9, 13, 1, 1, 13, STONE)
    s.frame_rect(9, 2, 0, 12, 2, STONE)
    s.frame_rect(9, 3, 3, 10, 13, FRAME)
    s.frame_rect(9, 4, 4, 8, 11, (74, 47, 34, 255))
    s.frame_rect(9, 6, 5, 4, 3, GLASS_LIGHT)
    s.frame_rect(9, 10, 9, 1, 1, LIT)
    # 10: a cornice: a stone band with a shadow under it.
    for y in range(16):
        for x in range(16):
            if y < 3:
                colour = STONE_LIGHT if y == 0 else STONE
            elif y < 6:
                colour = STONE_DARK
            else:
                colour = BRICK["a"] if y % 4 != 3 else BRICK_DARK["a"]
                if (x + (4 if (y - 6) // 4 % 2 else 0)) % 8 == 0:
                    colour = BRICK_DARK["a"]
            s.frame_set(10, x, y, colour)
    # 11: roof tiles, 12: a ridge, 13: a left slope edge (roof on the right), 14: a right
    # slope edge (roof on the left), 15: a parapet (a stone cap on a wall).
    for y in range(16):
        for x in range(16):
            course = y // 4
            colour = ROOF_DARK if y % 4 == 3 else ROOF
            if y % 4 != 3 and (x + (3 if course % 2 else 0)) % 6 == 0:
                colour = ROOF_LIGHT
            s.frame_set(11, x, y, colour)
            s.frame_set(12, x, y, colour)
            if y < 3:
                s.frame_set(12, x, y, ROOF_LIGHT)
    for y in range(16):
        edge = 15 - y  # a 45-degree slope
        for x in range(16):
            if x >= edge:
                colour = ROOF_LIGHT if x == edge else (ROOF_DARK if y % 4 == 3 else ROOF)
                s.frame_set(13, x, y, colour)
            if x <= 15 - edge:
                colour = ROOF_LIGHT if x == 15 - edge else (ROOF_DARK if y % 4 == 3 else ROOF)
                s.frame_set(14, x, y, colour)
    brick(s, 15, "c")
    s.frame_rect(15, 0, 0, 16, 4, STONE)
    s.frame_rect(15, 0, 3, 16, 1, STONE_DARK)
    s.save("town.png")


def street_tiles():
    s = Sheet(16, 16, 4, 1)
    # Cobbles: rounded stones of 8 x 6 in two greys, staggered, joints darker.
    for frame, (a, b) in enumerate(((COBBLE, COBBLE_B), (COBBLE_B, COBBLE))):
        for y in range(16):
            for x in range(16):
                row = y // 6
                cx = (x + (4 if row % 2 else 0)) % 8
                cy = y % 6
                stone = ((row * 3 + ((x + (4 if row % 2 else 0)) // 8)) % 2)
                colour = (a if stone == 0 else b)
                if cy == 5 or cx == 7:
                    colour = STONE_DARK
                elif cy == 0 and cx != 7:
                    colour = PAVE_DARK
                s.frame_set(frame, x, y, colour)
    # 2: pavement: slabs of 8 x 8 with joints; 3: a kerb: a stone edge under slabs.
    for y in range(16):
        for x in range(16):
            slab = ((x // 8) + (y // 8)) % 2
            colour = PAVE if slab == 0 else STONE_LIGHT
            if x % 8 == 7 or y % 8 == 7:
                colour = PAVE_DARK
            s.frame_set(2, x, y, colour)
            if y < 5:
                s.frame_set(3, x, y, PAVE_DARK if y == 4 else (STONE if y else STONE_LIGHT))
            else:
                s.frame_set(3, x, y, PAVE if y % 8 != 7 and x % 8 != 7 else PAVE_DARK)
    s.save("street.png")


def far_tiles():
    """The houses of the town behind, as flat silhouettes with a few lit windows."""
    s = Sheet(16, 16, 9, 1)
    s.frame_rect(1, 0, 0, 16, 16, FAR_WALL)
    s.frame_rect(2, 0, 0, 16, 16, FAR_WALL)
    s.frame_rect(2, 3, 4, 3, 4, FAR_LIT)
    s.frame_rect(2, 10, 4, 3, 4, FAR_LIT)
    s.frame_rect(2, 3, 11, 3, 3, FAR_LIT)
    s.frame_rect(2, 10, 11, 3, 3, FAR_LIT)
    for y in range(16):
        edge = 15 - y
        for x in range(16):
            if x >= edge:
                s.frame_set(4, x, y, FAR_ROOF)
            if x <= 15 - edge:
                s.frame_set(5, x, y, FAR_ROOF)
    # 3: a ridge: a cap of roof over a wall.
    for y in range(16):
        for x in range(16):
            if y < 4:
                colour = FAR_ROOF
                if y == 0 and 4 <= x <= 11:
                    colour = CLEAR
                if y == 1 and (x < 6 or x > 9):
                    colour = CLEAR
                if y == 2 and (x < 4 or x > 11):
                    colour = CLEAR
                s.frame_set(3, x, y, colour)
            else:
                s.frame_set(3, x, y, FAR_WALL)
    # 6: a crown of a tree, 7: its trunk: silhouettes darker than the houses.
    for y in range(16):
        for x in range(16):
            dx, dy = x - 7.5, y - 7.5
            if dx * dx + dy * dy <= 56:
                s.frame_set(6, x, y, FAR_TREE)
            elif dx * dx + dy * dy <= 72 and (x + y) % 2 == 0:
                s.frame_set(6, x, y, FAR_TREE)
    s.frame_rect(7, 6, 0, 4, 16, FAR_TREE)
    # 8: a plain roof: the cap of a flat one, and the fill between the slopes of a pointed one.
    s.frame_rect(8, 0, 0, 16, 16, FAR_ROOF)
    s.save("far.png")


def hill_tiles():
    s = Sheet(16, 16, 4, 1)
    for y in range(16):
        for x in range(16):
            if y < 4:
                s.frame_set(1, x, y, HILL_TOP)
            else:
                s.frame_set(1, x, y, HILL)
            # 2: the top of a hill: a lighter band over the slope, see-through above.
            if y >= 4:
                s.frame_set(2, x, y, HILL_TOP if y < 7 else HILL)
            # 3: a ridge line falling to the right (45 degrees).
            if x >= 15 - y and y >= 2:
                s.frame_set(3, x, y, HILL_TOP if y < 5 else HILL)
    s.save("hills.png")


# ---------------------------------------------------------------------------------------------


# Props


def glider():
    """A hang glider of cream canvas with rust-red stripes, seen from the side: a sail over a
    frame, the lamplighter hanging under it with a lantern on a pole. Four frames: the wing
    tips flex, a row up at the ends, then level, then a row down."""
    s = Sheet(64, 32, 4, 1)
    for frame, flex in enumerate((1, 0, -1, 0)):
        # The sail: a wide triangle from the nose (right, x = 60) to the tail (left, x = 4).
        for x in range(4, 61):
            t = (x - 4) / 56.0
            top = 6 + int(round((1.0 - t) * 6))  # the sail's top edge rises to the nose
            if x < 12:
                top -= flex if flex > 0 else 0
                top += -flex if flex < 0 else 0
            if x > 52:
                top += flex if flex < 0 else 0
                top -= -flex if flex > 0 else 0
            depth = 3 + int(round(t * 3))
            for y in range(top, top + depth):
                colour = CANVAS
                if y == top:
                    colour = CANVAS_DARK
                if x % 12 in (5, 6, 7, 8) and y > top:
                    colour = RUST
                s.frame_set(frame, x, y, colour)
        # The frame: a spar along the sail's underside and a post down to the pilot.
        s.frame_rect(frame, 6, 15, 54, 1, FRAME)
        s.frame_rect(frame, 40, 16, 1, 6, FRAME)
        # The pilot: a dark coat, a hat, a scarf; hanging under the frame.
        s.frame_rect(frame, 36, 22, 9, 8, (52, 48, 62, 255))
        s.frame_rect(frame, 38, 18, 5, 5, (214, 170, 132, 255))
        s.frame_rect(frame, 37, 17, 7, 2, (43, 43, 51, 255))
        s.frame_rect(frame, 36, 22, 3, 2, RUST)
        # The lantern on a pole ahead of the pilot: brass and glass.
        s.frame_rect(frame, 48, 20, 12, 1, FRAME)
        s.frame_rect(frame, 57, 18, 1, 3, FRAME)
        s.frame_rect(frame, 55, 21, 5, 6, (150, 112, 58, 255))
        s.frame_rect(frame, 56, 22, 3, 4, LIT)
        s.frame_set(frame, 57, 23, LIT_CORE)
    s.save("glider.png")


def draw_lamp(s, ox, oy, lit):
    """A lamp on a short post, 16 x 32 pixels, its lower-left corner at (ox, oy) of `s`."""
    s.rect(ox + 7, oy + 12, 2, 20, POST)
    s.rect(ox + 4, oy + 30, 8, 2, POST)
    s.rect(ox + 3, oy + 4, 10, 9, FRAME)
    s.rect(ox + 5, oy + 2, 6, 2, FRAME)
    s.set(ox + 7, oy + 1, FRAME)
    s.set(ox + 8, oy + 1, FRAME)
    s.rect(ox + 4, oy + 5, 8, 7, LIT if lit else GLASS)
    if lit:
        s.rect(ox + 5, oy + 6, 3, 4, LIT_CORE)
    else:
        s.rect(ox + 5, oy + 6, 2, 3, GLASS_LIGHT)


def lamp():
    """A lamp on a short post, dark: 16 x 32."""
    s = Sheet(16, 32, 1, 1)
    draw_lamp(s, 0, 0, False)
    s.save("lamp.png")


def lamp_lit():
    """The lamp lit in a soft halo of its own light: one frame of 48 x 48 (3 x 3 m) with the
    lamp at the bottom centre, where the sprite's pivot is, and the halo round the lantern
    (the lamp's pixel (8, 8.5)): a warm light that fades out over 22 pixels (1.4 m)."""
    s = Sheet(48, 48, 1, 1)
    (cx, cy, reach) = (24.0, 24.5, 22.0)
    for y in range(48):
        for x in range(48):
            d = math.hypot(x + 0.5 - cx, y + 0.5 - cy) / reach
            if d < 1.0:
                alpha = round(175 * (1.0 - d) ** 1.7)
                s.set(x, y, (255, 214, 140, alpha))
    draw_lamp(s, 16, 16, True)
    s.save("lamp-lit.png")


def chimney():
    """A chimney pot: 16 x 24, brick with a stone cap and a dark mouth."""
    s = Sheet(16, 24, 1, 1)
    for y in range(24):
        for x in range(16):
            course = y // 4
            colour = (110, 58, 46, 255)
            if y % 4 == 3:
                colour = (86, 44, 36, 255)
            elif (x + (4 if course % 2 else 0)) % 8 == 0:
                colour = (86, 44, 36, 255)
            elif (course * 5 + x // 8) % 7 == 0:
                colour = (132, 72, 56, 255)
            s.set(x, y, colour)
    s.rect(0, 0, 16, 3, STONE)
    s.rect(1, 1, 14, 1, STONE_DARK)
    s.rect(5, 0, 6, 2, (20, 18, 24, 255))
    s.save("chimney.png")


def cloud():
    """An evening cloud: two soft heaps, 96 x 32, the second frame drifted and paler."""
    s = Sheet(96, 32, 2, 1)
    heaps = ((16, 20, 26, 9), (40, 16, 34, 11), (66, 21, 24, 8), (30, 22, 40, 7))
    for frame in range(2):
        main = CLOUD if frame == 0 else (CLOUD_DARK if frame == 1 else CLOUD)
        for (cx, cy, rx, ry) in heaps:
            cx2 = cx + (6 if frame else 0)
            for y in range(32):
                for x in range(96):
                    dx, dy = (x - cx2) / rx, (y - cy) / ry
                    d = dx * dx + dy * dy
                    if d <= 1.0:
                        shade = main if dy < 0.1 else CLOUD_DARK
                        if s.get(frame * 96 + x, y) == CLEAR:
                            s.frame_set(frame, x, y, shade)
    s.save("cloud.png")


def arrows():
    for name, dx in (("arrow_east.png", 1), ("arrow_west.png", -1), ("arrow_calm.png", 0)):
        s = Sheet(16, 16, 1, 1)
        if dx:
            # A pennant: a shaft of 10 and a head, with a feather at the back.
            for x in range(2, 12):
                s.set(x if dx > 0 else 15 - x, 7, CANVAS)
                s.set(x if dx > 0 else 15 - x, 8, CANVAS)
            for i in range(4):
                for yy in range(8 - (3 - i), 8 + (3 - i) + 1):
                    xx = 12 + i if dx > 0 else 3 - i
                    s.set(xx, yy, CANVAS)
            s.set(3 if dx > 0 else 12, 5, CANVAS)
            s.set(3 if dx > 0 else 12, 10, CANVAS)
        else:
            # Calm: three short waves.
            for row, y in enumerate((5, 8, 11)):
                for x in range(3, 13):
                    if (x // 2 + row) % 2 == 0:
                        s.set(x, y, CANVAS)
        s.save(name)


def main():
    town_tiles()
    street_tiles()
    far_tiles()
    hill_tiles()
    glider()
    lamp()
    lamp_lit()
    chimney()
    cloud()
    arrows()
    print("wrote", sorted(TITLES))


if __name__ == "__main__":
    main()
