#!/usr/bin/env python3
"""Writes everything of the Lamplighter Drift example except its pictures and its world.

    python3 examples/lamplighter-drift/tools/generate.py

Writes, under examples/lamplighter-drift:

    build.json                       the commands that build the world (world.gamecraft is
                                     what `run --new --script build.json` makes of it)
    project/pack.json, controls.json, hud/, menus/, lang/

The world itself is made by tools/make_project.sh from build.json, and the pictures by
tools/make_sheets.py. Every number of the town is fixed here: the same script writes the same
town every time, so the committed world is what the script builds.
"""

import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
PROJECT = os.path.join(GAME, "project")

# ---------------------------------------------------------------------------------------------
# The town

X0 = -16            # the west end of the street, in metres
TOP = 13            # the top of the town's tile map: cell row 0 is y in [12, 13]
ROWS = 14           # down to y = -1
Z_TOWN = -1.0       # the plane of the facades
Z_FORE = -0.5       # the street, the lamps and the chimneys
Z_PLAY = 0.0        # the glider

KINDS = "abcabcabccababcabccababcabcabcabcabccabab"   # the brick of each house, by its number
# The frames of town.png: three bricks, their windows dark (3 to 5) and lit (6 to 8), a door,
# a cornice, roof tiles, a ridge, the two slope edges and a parapet.
BRICK, WINDOW, LIT_WINDOW, DOOR, CORNICE = 0, 3, 6, 9, 10
ROOF, RIDGE, SLOPE_L, SLOPE_R, PARAPET = 11, 12, 13, 14, 15
KERB, PAVERS = 2, 3
FAR_EMPTY, FAR_WALL, FAR_WINDOW, FAR_CAP, FAR_SLOPE_L, FAR_SLOPE_R, FAR_TREE, FAR_TRUNK, FAR_ROOF_TILE = range(9)  # noqa: E501
HILL_EMPTY, HILL_FULL, HILL_TOP, HILL_RIDGE = range(4)

TOWER_WIDTH = (5, 6)        # a tower: tall, a flat roof with a parapet
TOWER_HEIGHT = (10, 11)     # the lamp on the east corner of it, every other tower a chimney
PLAIN_WIDTH, PLAIN_HEIGHT = 8, 4     # a plain house: wide and low, the way down from a tower
RIDGE_WIDTH, RIDGE_HEIGHT = 5, 4     # a ridge house: narrow and low, a lamp on its ridge
SLOPE_WIDTH = (6, 7, 8)     # a slope house: low and wide, a chimney on its ridge


def houses():
    """The houses of the street, west to east, four in a row. A plain house (wide, low); a
    ridge house with a lamp on its ridge (a low lamp); a slope house with a chimney on its
    ridge (its smoke lifts a glider that must climb from the low lamp); and a tower (tall, a
    flat roof, a lamp on the east corner of it: a high lamp, and every other tower a chimney).
    A high lamp is always followed by a low one and the other way round, so that no straight
    flight lights two in a row: the glider dives from a tower's lamp to a ridge's, and climbs
    from a ridge's over the smoke to the next tower's. The last houses have no lamp: the east
    end of the town is the way out."""
    out = []
    x = X0
    for i in range(39):
        row = i // 4
        if i % 4 == 0:
            w, h, flat, lamp, chimney = PLAIN_WIDTH, PLAIN_HEIGHT, False, False, False
        elif i % 4 == 1:
            w, h, flat, lamp, chimney = RIDGE_WIDTH, RIDGE_HEIGHT, False, i < 37, False
        elif i % 4 == 2:
            w, h, flat, lamp, chimney = SLOPE_WIDTH[row % 3], PLAIN_HEIGHT, False, False, True
        else:
            w, h, flat = TOWER_WIDTH[row % 2], TOWER_HEIGHT[row % 2], True
            lamp, chimney = i <= 35, row % 2 == 1
        out.append({"i": i, "x": x, "w": w, "h": h, "kind": KINDS[i % len(KINDS)], "flat": flat,
                    "lamp": lamp, "chimney": chimney, "row": row})
        x += w
    return out, x


def town():
    """The town as the scripts and the planner read it: the lamps, the chimneys and the houses."""
    hs, end = houses()
    _, floors, lamps, chimneys = town_tiles(hs, end)
    return {"lamps": lamps, "chimneys": chimneys, "houses": hs, "end": end, "floors": floors}


def town_tiles(hs, end):
    """The tiles of the town's tile map, the height of the ground under every metre of it, and
    where the lamps and the chimneys stand: (x, y of the base)."""
    columns = end - X0
    tiles = [[-1] * columns for _ in range(ROWS)]
    floors = [0.0] * columns

    def put(x, y, tile):
        tiles[TOP - 1 - y][x - X0] = tile

    lamps, chimneys = [], []
    for h in hs:
        xa, w, hgt, kind = h["x"], h["w"], h["h"], "abc".index(h["kind"])
        xb = xa + w
        door = xa + w // 2
        for x in range(xa, xb):
            for y in range(0, hgt):
                tile = kind
                if x == door and y == 0:
                    tile = DOOR
                elif (x - xa) % 2 == 1 and 1 <= y <= hgt - 2 and (hgt - 1 - y) % 2 == 0 and not (
                        x == door and y < 3):
                    # A window, lit on the upper floors of some houses.
                    tile = kind + (6 if (h["i"] + y) % 4 == 0 else 3)
                put(x, y, tile)
            put(x, hgt, PARAPET if h["flat"] else CORNICE)
            if h["flat"]:
                floors[x - X0] = hgt + 1.0
            else:
                rise = w // 2
                for k in range(1, rise + 1):
                    lo, hi = xa + k - 1, xb - k
                    if lo > hi:
                        break
                    for xx in range(lo, hi + 1):
                        tile = RIDGE if k == rise else ROOF
                        if xx == lo and k < rise:
                            tile = SLOPE_L
                        elif xx == hi and k < rise:
                            tile = SLOPE_R
                        put(xx, hgt + k, tile)
                # The roof's height at every metre: the slope, the ridge, the slope.
                for x in range(xa, xb):
                    d = min(x - xa + 1, xb - x)
                    floors[x - X0] = hgt + 1.0 + min(d, rise)
        if h["flat"]:
            if h["lamp"]:
                # On the east corner of the parapet: the way down to the next low lamp.
                lamps.append((xb - 0.5, hgt + 1.0))
            if h["chimney"]:
                chimneys.append((xa + 1.5, hgt + 1.0))
        else:
            # The middle of the ridge: where a lamp or a chimney stands on a pointed roof.
            rise = w // 2
            lo = xa + rise - 1
            ridge_x = lo + (xb - rise - lo + 1) / 2.0
            top = hgt + 1 + rise
            if h["lamp"]:
                lamps.append((ridge_x, top))
            if h["chimney"]:
                chimneys.append((ridge_x, top))
    return tiles, floors, lamps, chimneys


def far_pattern():
    """One period of the town behind: 60 m of silhouettes, (x, width, height, pointed)."""
    return [(0, 5, 9, False), (6, 7, 12, True), (14, 4, 7, False), (19, 6, 10, True),
            (26, 8, 13, False), (35, 5, 8, True), (41, 6, 11, False), (48, 9, 10, True),
            (58, 2, 6, False)]


FAR_TOP, FAR_ROWS = 16, 30    # y from 15 down to -14


def far_tiles(periods):
    tiles = [[FAR_EMPTY] * (60 * periods) for _ in range(FAR_ROWS)]
    for row in tiles:
        for x in range(60 * periods):
            # The ground the town behind stands on, as far down as a low dive can look.
            row[x] = FAR_WALL if tiles.index(row) > FAR_TOP else FAR_EMPTY
    for p in range(periods):
        # A tree in every gap between the houses.
        for x in range(60):
            if all(not (x0 <= x < x0 + w) for (x0, w, _, _) in far_pattern()):
                for y in range(0, 3):
                    tiles[FAR_TOP - 1 - y][p * 60 + x] = FAR_TRUNK
                for y in range(3, 5):
                    tiles[FAR_TOP - 1 - y][p * 60 + x] = FAR_TREE
        for (x0, w, h, pointed) in far_pattern():
            for x in range(x0, x0 + w):
                for y in range(-14, h):
                    tile = FAR_WALL
                    if (x * 7 + y * 3) % 5 == 0 and y > 0:
                        tile = FAR_WINDOW
                    tiles[FAR_TOP - 1 - y][p * 60 + x] = tile
                tiles[FAR_TOP - 1 - h][p * 60 + x] = FAR_ROOF_TILE
                if pointed:
                    rise = w // 2
                    for k in range(1, rise + 1):
                        lo, hi = x0 + k - 1, x0 + w - k
                        for xx in range(lo, hi + 1):
                            tile = FAR_ROOF_TILE
                            if xx == lo and k < rise:
                                tile = FAR_SLOPE_L
                            elif xx == hi and k < rise:
                                tile = FAR_SLOPE_R
                            tiles[FAR_TOP - 1 - h - k][p * 60 + xx] = tile
    return tiles


def hill_tiles(periods):
    """Hills: a height for every metre of an 80 m period, with a lighter band on top."""
    heights = []
    for x in range(80):
        # Two rounded tops: 4 + 5 sin, 9 + 4 cos, as whole metres of a pixel-art hill.
        t = x / 80.0 * 6.283185307179586
        v = round(8 + 4 * _sin(t) + 2 * _sin(2 * t + 1.0))
        heights.append(max(3, min(14, v)))
    tiles = [[HILL_EMPTY] * (80 * periods) for _ in range(FAR_ROWS)]
    for p in range(periods):
        for x in range(80):
            top = heights[x]
            for y in range(-14, top + 1):
                tiles[FAR_TOP - 1 - y][p * 80 + x] = HILL_TOP if y >= top - 2 else HILL_FULL
    return tiles


def _sin(v):
    """A sine without a maths library: three terms of the series are plenty for hills."""
    v = (v + 3.141592653589793) % 6.283185307179586 - 3.141592653589793
    return v - v ** 3 / 6 + v ** 5 / 120


# ---------------------------------------------------------------------------------------------
# The flight, as the script reads it

THETA0 = 0.0        # the glide's own slope: an arcade glider holds its height at the cruise
THETA_R = 0.55       # what full pitch adds or takes, radians
G = 4.0              # what a slope costs or gains, m/s^2 (an arcade glider's, not the air's)
K = 0.5              # how fast drag settles the speed at the cruise
S_CRUISE, S_MIN, S_MAX, S_STALL = 8.0, 3.5, 18.0, 4.5
LIFT = 6.0           # m/s an updraft adds
Y_CEIL = 34.0
NIGHT_S = 150
WIND_MAX = 3.5
ROLL_SIGN = 1        # set to -1 if a picture shows the nose the wrong way
START_Y = 13.0       # where the glider begins, a little under the first lamp


def num(v):
    """A number as JSON writes it shortly: whole numbers without a tail."""
    out = json.dumps(float(v))
    return out


def arr(values):
    return "[" + ", ".join(num(v) for v in values) + "]"


def compact(source):
    """A script as the world holds it: the same statements without their comment lines and
    indentation (a script holds at most 2000 characters)."""
    lines = [line.strip() for line in source.splitlines()]
    return "\n".join(line for line in lines if line and not line.startswith("//"))


def drift_source(chimneys):
    """The flight: the chimney columns it rises over are its data."""
    s = open(os.path.join(HERE, "drift.rhai"), encoding="utf-8").read()
    for key, value in {
        "@THETA0@": num(THETA0), "@THETA_R@": num(THETA_R), "@G@": num(G), "@K@": num(K),
        "@S_CRUISE@": num(S_CRUISE), "@S_MIN@": num(S_MIN), "@S_MAX@": num(S_MAX),
        "@S_STALL@": num(S_STALL), "@LIFT@": num(LIFT), "@Y_CEIL@": num(Y_CEIL),
        "@X_LO@": num(X0 + 2), "@X_HI@": num(X0 + len(TOWN_FLOORS) - 2),
        "@CHIMNEY_X@": arr([c[0] for c in chimneys]),
        "@CHIMNEY_Y@": arr([c[1] + 0.5 for c in chimneys]),
        "@NCHIM@": str(len(chimneys)), "@ROLL_SIGN@": str(ROLL_SIGN),
    }.items():
        s = s.replace(key, value)
    return compact(s)


def lamps_source(lamps):
    """The lamps: where each stands."""
    s = open(os.path.join(HERE, "lamps.rhai"), encoding="utf-8").read()
    for key, value in {
        "@LAMP_X@": arr([p[0] for p in lamps]),
        "@LAMP_Y@": arr([p[1] for p in lamps]), "@LAMPS@": str(len(lamps)),
    }.items():
        s = s.replace(key, value)
    return compact(s)


def ground_source(hs):
    """The ground: the houses as the script reads them, whole metres."""
    s = open(os.path.join(HERE, "ground.rhai"), encoding="utf-8").read()
    for key, value in {
        "@HOUSE_X@": arr([h["x"] for h in hs]), "@HOUSE_W@": arr([h["w"] for h in hs]),
        "@HOUSE_H@": arr([h["h"] for h in hs]),
        "@HOUSE_FLAT@": arr([1 if h["flat"] else 0 for h in hs]), "@HOUSES@": str(len(hs)),
    }.items():
        s = s.replace(key, value)
    return compact(s.replace("@S_CRUISE@", num(S_CRUISE)))


def layers_source(clouds):
    s = open(os.path.join(HERE, "layers.rhai"), encoding="utf-8").read()
    for key, value in {
        "@FAR0@": num(20), "@HILL0@": num(0), "@Z_FAR@": num(-40), "@Z_HILL@": num(-80),
        "@Z_CLOUD@": num(-60), "@CLOUD_X@": arr([c[0] for c in clouds]),
        "@CLOUD_Y@": arr([c[1] for c in clouds]),
        "@NCLOUDS@": str(len(clouds)),
    }.items():
        s = s.replace(key, value)
    return compact(s)


def wind_source():
    s = open(os.path.join(HERE, "wind.rhai"), encoding="utf-8").read()
    return compact(s.replace("@WIND_MAX@", num(WIND_MAX)))


def clock_source():
    s = open(os.path.join(HERE, "clock.rhai"), encoding="utf-8").read()
    return compact(s.replace("@NIGHT_TICKS@", str(NIGHT_S * 60)))


def phases_source():
    s = open(os.path.join(HERE, "phases.rhai"), encoding="utf-8").read()
    return compact(s.replace("@NIGHT_TICKS@", str(NIGHT_S * 60))
                   .replace("@LAMPS@", str(len(LAMPS))).replace("@LAMP_POINTS@", "100"))


def cmd(command, params):
    return [command, params]


def sprite(sheet, size, frame=0, **more):
    out = {"type": "sprite", "sheet": sheet, "size_m": size, "frame": frame,
           "pivot": [0.5, 1.0], "filter": "nearest"}
    out.update(more)
    return out


# ---------------------------------------------------------------------------------------------
# build.json


def build():
    hs, end = houses()
    tiles, floors, lamp_at, chimney_at = town_tiles(hs, end)
    globals()["LAMPS"] = lamp_at
    globals()["HOUSES"] = hs
    out = []
    add = lambda c, p: out.append(cmd(c, p))  # noqa: E731

    add("terrain.set", {"kind": "flat", "size_m": 400, "height_m": -3.5})
    # A late afternoon in December: the sun goes down while the lamps are lit.
    add("environment.set", {"date": "2026-12-21", "time_of_day_h": 16.55, "latitude_deg": 51.0,
                            "longitude_deg": 4.4, "utc_offset_h": 1.0, "time_scale": 36.0,
                            "wind_direction_deg": 270.0, "wind_speed_mps": WIND_MAX,
                            "cloud_cover": 0.35, "turbidity": 3.5, "exposure": 0.3})
    for name, image, grid in (("town", "sprites/town.png", [16, 1]),
                              ("street", "sprites/street.png", [4, 1]),
                              ("far", "sprites/far.png", [9, 1]),
                              ("hills", "sprites/hills.png", [4, 1]),
                              ("glider", "sprites/glider.png", [4, 1]),
                              ("lamp", "sprites/lamp.png", [1, 1]),
                              ("lamp-lit", "sprites/lamp-lit.png", [1, 1]),
                              ("chimney", "sprites/chimney.png", [1, 1]),
                              ("cloud", "sprites/cloud.png", [2, 1])):
        add("sheet.add", {"name": name, "image": image, "grid": grid})
    add("tilemap.add", {"name": "Town", "position": [X0, TOP, Z_TOWN], "sheet": "town",
                        "plane": "wall", "cells": [end - X0, ROWS], "cell_m": [1.0, 1.0],
                        "tiles": [t for row in tiles for t in row], "filter": "nearest"})
    # The street: a kerb under the houses' doors, cobbles below, deep enough for a low dive.
    street = []
    for r in range(12):
        for x in range(X0 - 6, end + 6):
            street.append(KERB if r == 0 else (((x // 2) + (r // 2)) % 2))
    add("tilemap.add", {"name": "Street", "position": [X0 - 6, 0.0, Z_FORE], "sheet": "street",
                        "plane": "wall", "cells": [end - X0 + 12, 12], "cell_m": [1.0, 1.0],
                        "tiles": street, "filter": "nearest"})
    # The town behind, and the hills behind those: a script slides them slower than the camera.
    add("tilemap.add", {"name": "Far town", "position": [20.0 + 0.5 * (X0 + 2.5), FAR_TOP, -40.0],
                        "sheet": "far", "plane": "wall", "cells": [180, FAR_ROWS],
                        "cell_m": [1.0, 1.0], "tiles": [t for row in far_tiles(3) for t in row],
                        "filter": "nearest", "tint": [0.92, 0.92, 1.0]})
    add("tilemap.add", {"name": "Hills", "position": [0.25 * (X0 + 2.5), FAR_TOP, -80.0],
                        "sheet": "hills", "plane": "wall", "cells": [240, FAR_ROWS],
                        "cell_m": [1.0, 1.0], "tiles": [t for row in hill_tiles(3) for t in row],
                        "filter": "nearest"})
    clouds = [(-40.0, 22.0), (60.0, 26.0), (170.0, 20.0)]
    for i, (cx, cy) in enumerate(clouds):
        add("entity.add", {"name": f"Cloud {i + 1}", "position": [cx + 0.35 * (X0 + 2.5) - 50.0, cy, -60.0],
                           "components": [sprite("cloud", [6.0, 2.0], frame=i % 2, pivot=[0.5, 0.5])]})
    # Lamps and chimneys.
    for i, (lx, ly) in enumerate(lamp_at):
        add("entity.add", {"name": f"Lamp {i + 1}", "position": [lx, ly, Z_FORE],
                           "components": [sprite("lamp", [1.0, 2.0], frame=0, alpha="cutout")]})
        # The lit lamp is a picture of its own, 3 x 3 m, the lamp at the pivot over a soft halo
        # of warm light (blended, so the halo fades out over the roof).
        add("entity.add", {"name": f"Lamp {i + 1} lit", "position": [lx, ly, Z_FORE], "components": [
            sprite("lamp-lit", [3.0, 3.0], frame=0)]})
        add("entity.set", {"id": f"Lamp {i + 1} lit", "visible": False})
    for i, (cx, cy) in enumerate(chimney_at):
        add("entity.add", {"name": f"Chimney {i + 1}", "position": [cx, cy, Z_FORE], "components": [
            sprite("chimney", [1.0, 1.5], alpha="cutout"),
            {"type": "effect", "preset": "smoke", "per_s": 3.0, "offset_m": [0.0, 1.5, 0.0],
             "direction": [0.0, 1.0, 0.0], "speed_mps": [1.4, 2.2], "lifetime_s": [3.5, 5.5],
             "size_m": [0.35, 1.5], "wind": 1.0, "gravity": -0.05, "drag": 0.8,
             "color": [[0.62, 0.6, 0.64, 0.4], [0.7, 0.7, 0.72, 0.0]], "spread_deg": 8.0,
             "shape": "point", "seed": 11 + i}]})
    # The glider, the camera's focus and the pilot whose hands are on the bars: a character far
    # west, out of the picture and never moving (the glider flies by the script, not by the
    # character's physics), the one whose `pitch` action the script reads.
    add("entity.add", {"name": "Glider", "position": [X0 + 2.5, START_Y, Z_PLAY], "components": [
        sprite("glider", [4.0, 2.0], fps=5.0, pivot=[0.5, 0.45], alpha="cutout")]})
    add("entity.add", {"name": "Focus", "position": [X0 + 2.5, START_Y + 2.0, 0.0],
                       "components": [{"type": "tags", "tags": ["focus"]}]})
    add("entity.add", {"name": "Pilot", "position": [X0 - 60.0, -3.5, 0.0], "components": [
        {"type": "character", "height_m": 1.8, "radius_m": 0.3, "eye_height_m": 1.6,
         "walk_speed_mps": 0.1, "run_speed_mps": 0.1}, {"type": "tags", "tags": ["player"]}]})
    add("camera.set", {"mode": "follow", "projection": "orthographic", "height_m": 20.0,
                       "target": "Focus", "offset": [0.0, 0.0, 60.0], "follow_height_m": 0.001,
                       "near_m": 0.1, "far_m": 500.0})
    # The state.
    for name, value in (("phase", 0), ("lives", 3), ("lit", 0), ("t0", -1), ("score", 0),
                        ("over_reason", 0), ("wind_speed", WIND_MAX)):
        add("var.set", {"name": name, "value": value})
    add("var.set", {"name": "x", "value": float(X0 + 2.5)})
    add("var.set", {"name": "y", "value": START_Y})
    add("var.set", {"name": "fy", "value": START_Y})
    add("var.set", {"name": "s", "value": S_CRUISE})
    add("var.set", {"name": "wind", "value": "east"})
    add("var.set", {"name": "clock_text", "value": "2:30"})
    add("var.set", {"name": "night_share", "value": 1.0})
    for i in range(len(lamp_at)):
        add("var.set", {"name": f"l{i}", "value": 0})
    add("timer.add", {"id": "night", "duration_s": float(NIGHT_S)})
    add("objective.add", {"id": "light", "title": f"Light the {len(lamp_at)} rooftop lamps before night falls"})
    # The sound of it (README.md, *Sound*): a world with sound settings, the evening air as a
    # track of the world; the scripts start the sounds at the glider.
    add("sound.set", {"enabled": True})
    add("music.add", {"id": "air", "files": ["assets/audio/music-air.wav"], "loop": True,
                      "volume_db": -10.0, "bus": "music"})
    add("trigger.add", {"id": "night-fell", "when": {"event": "timer", "timer": "night"},
                        "if": {"var": "phase", "op": "==", "value": 1},
                        "do": [cmd("objective.set", {"id": "light", "status": "failed"}),
                               cmd("var.set", {"name": "over_reason", "value": 2}),
                               cmd("var.set", {"name": "phase", "value": 2})], "once": True})
    globals()["TOWN_FLOORS"] = floors
    for sid, period, source in (("drift", 1, drift_source(chimney_at)),
                                ("ground", 1, ground_source(HOUSES)),
                                ("lamps", 1, lamps_source(lamp_at)),
                                ("layers", 2, layers_source(clouds)),
                                ("wind", 30, wind_source()),
                                ("clock", 6, clock_source()),
                                ("phases", None, phases_source())):
        when = {"event": "tick", "period_ticks": period} if period else {"event": "var", "name": "phase"}
        add("script.add", {"id": sid, "when": when, "source": source})
    return out


# ---------------------------------------------------------------------------------------------
# The pack's files


def controls():
    return {
        "gamecraft_controls": 1,
        "actions": [
            {"name": "pitch", "kind": "axis", "label": "Pitch the glider", "group": "movement",
             "bindings": [{"input": "ArrowUp", "scale": 1}, {"input": "KeyW", "scale": 1},
                          {"input": "ArrowDown", "scale": -1}, {"input": "KeyS", "scale": -1},
                          {"input": "PadLeftStickY", "scale": 1}]},
        ],
        "bindings": {
            "aim": [], "fire": [], "flashlight": [], "focus": [], "interact": [], "jump": [],
            "map": [], "map_erase": [], "map_tool": [], "move_forward": [], "move_right": [],
            "pace_adjust": [], "raise_held": [], "toggle_view": [], "vault": [],
            "weapon_slot_1": [], "weapon_slot_2": [], "weapon_slot_3": [], "weapon_slot_4": [],
            "weapon_slot_5": [], "weapon_slot_6": [], "weapon_slot_7": [], "weapon_slot_8": [],
            "weapon_switch": [],
        },
    }


def hud():
    white = [1, 1, 1, 1]
    lamps = len(LAMPS)
    soft = [0.93, 0.95, 0.98, 0.85]
    warm = [1.0, 0.84, 0.55, 1]
    playing = {"bind": "var.phase", "op": "==", "value": 1}

    def widget(kind, anchor, offset, size, bind=None, **more):
        w = {"kind": kind, "anchor": anchor, "offset": offset, "size": size}
        if bind:
            w["bind"] = bind
        w.update(more)
        return w

    return {
        "gamecraft_hud": 1, "id": "lamplighter", "name": "Lamplighter Drift",
        "inventory_rounds": False,
        "widgets": [
            widget("text", "top_left", [0.03, 0.05], 0.05, "var.lit", when=playing, color=warm,
                   format={"key": "ld.hud_lamps", "args": {"lamps": lamps}}),
            widget("text", "top_left", [0.03, 0.115], 0.032, "var.lives", when=playing, color=soft,
                   format={"key": "ld.hud_oil"}),
            widget("text", "top", [0.0, 0.05], 0.055, "var.clock_text", when=playing, color=white,
                   format={"key": "ld.hud_night"}),
            widget("bar", "top", [0.0, 0.115], 0.012, "var.night_share", when=playing,
                   range=[0, 1], length=0.2, color=[0.55, 0.5, 0.75, 0.95],
                   back_color=[0.08, 0.09, 0.14, 0.6]),
            widget("icon", "top_right", [-0.03, 0.05], 0.05, "var.wind", when=playing,
                   images={"east": "sprites/arrow_east.png", "west": "sprites/arrow_west.png",
                           "calm": "sprites/arrow_calm.png"}),
            widget("bar", "top_right", [-0.03, 0.115], 0.012, "var.wind_speed", when=playing,
                   range=[0, WIND_MAX], length=0.1, color=[0.7, 0.8, 0.95, 0.95],
                   back_color=[0.08, 0.09, 0.14, 0.6]),
            widget("notices", "top", [0.0, 0.17], 0.03, lines=3, fade_s=0.5,
                   backing=[0.08, 0.1, 0.16, 0.55]),
        ],
    }


def menu(menu_id, title, items, opens=None, foot=None):
    out = {"gamecraft_menu": 1, "id": menu_id, "pause": True}
    if opens:
        out["opens"] = opens
    screen = {"id": menu_id, "title": {"key": title}, "columns": [{"items": items}]}
    if foot:
        screen["foot"] = {"refusal": True, "items": foot}
    out["screens"] = [screen]
    return out


def button(item_id, key, act, **more):
    out = {"kind": "button", "id": item_id, "text": {"key": key}, "act": act}
    out.update(more)
    return out


def text(item_id, key, args=None):
    """A text of a menu by its key, with the arguments its placeholders take (a number, or a
    binding's: `{"bind": "var.lit"}`)."""
    by_key = {"key": key}
    if args:
        by_key["args"] = args
    return {"kind": "text", "id": item_id, "text": by_key}


# Play again: the world from its file, straight into play (`phase` 1 is what Play sets).
PLAY_AGAIN = {"op": "restart", "then": [
    {"command": "var.set", "params": {"name": "phase", "value": 1}}]}


def menus():
    lamps = len(LAMPS)
    again = button("again", "ld.again", PLAY_AGAIN)
    quit_ = button("quit", "menu.quit", {"op": "quit"})
    start = menu("start", "ld.title", [
        text("rules1", "ld.rules1", args={"lamps": lamps}), text("rules2", "ld.rules2"), text("rules3", "ld.rules3"),
        text("rules4", "ld.rules4"), text("rules5", "ld.rules5"), text("keys", "ld.keys"),
        button("play", "menu.play", {"op": "command", "command": "var.set",
                                     "params": {"name": "phase", "value": 1}}, space=1),
        button("settings", "menu.settings", {"op": "open", "menu": "settings"}),
    ], opens={"var": "phase", "op": "==", "value": 0}, foot=[quit_])
    pause = {
        "gamecraft_menu": 1, "id": "pause", "pause": True,
        "screens": [{
            "id": "pause", "title": {"key": "menu.paused"},
            "columns": [
                {"width": 0.3, "items": [
                    button("resume", "menu.resume", {"op": "resume"}),
                    {"kind": "choice", "id": "language", "setting": "language",
                     "heading": {"key": "menu.language"}, "max_rows": 6, "min_rows": 2}]},
                {"width": 0.4, "items": [
                    {"kind": "choice", "id": "text_size", "setting": "text_size",
                     "heading": {"key": "menu.text_size"}},
                    {"kind": "choice", "id": "palette", "setting": "palette",
                     "heading": {"key": "menu.colours"}},
                    {"kind": "choice", "id": "reduce_motion", "setting": "reduce_motion",
                     "heading": {"key": "menu.reduce_motion"}},
                    {"kind": "slider", "id": "master", "bus": "master",
                     "heading": {"key": "menu.volume"}},
                    {"kind": "slider", "id": "music", "bus": "music"},
                    {"kind": "slider", "id": "effects", "bus": "effects"}]},
                {"width": 0.3, "items": [
                    {"kind": "bindings", "id": "controls", "heading": {"key": "menu.controls"},
                     "bound_only": True}]},
            ],
            "foot": {"refusal": True, "items": [dict(again, text={"key": "ld.again"}), quit_]},
        }],
    }
    won = menu("won", "ld.won", [
        text("score", "ld.won_score", args={"score": {"bind": "var.score"}}), again, quit_,
    ], opens={"var": "phase", "op": "==", "value": 3})
    # Two game-over screens, by the reason the game ended (`over_reason`: 1 the oil, 2 the
    # night): the first menu whose condition holds is opened.
    over = lambda reason: {"all": [{"var": "phase", "op": "==", "value": 2},
                                   {"var": "over_reason", "op": "==", "value": reason}]}
    lit = {"bind": "var.lit"}
    lost = menu("lost", "ld.lost", [
        text("why", "ld.lost_why"),
        text("score", "ld.lost_score", args={"lit": lit, "lamps": lamps}), again, quit_,
    ], opens=over(1))
    lost_night = menu("lost-night", "ld.lost_night", [
        text("why", "ld.lost_why_night", args={"lit": lit, "lamps": lamps}),
        text("score", "ld.lost_score", args={"lit": lit, "lamps": lamps}), again, quit_,
    ], opens=over(2))
    return {"start": start, "pause": pause, "won": won, "lost": lost, "lost-night": lost_night}


LANG = {
    "en": {
        "ld.again": "Drift again",
        "ld.hud_lamps": "Lamps {value} / {lamps}",
        "ld.hud_oil": "Oil for {value} more crashes",
        "ld.hud_night": "Night in {value}",
        "ld.keys": "Up / W and Down / S: pitch.  Esc: pause.",
        "ld.lost": "The lamp goes out",
        "ld.lost_night": "The night fell",
        "ld.lost_why": "Three crashes: the oil is gone.",
        "ld.lost_why_night": "The town went dark before every lamp was lit.",
        "ld.lost_score": "{lit} of {lamps} lamps lit",
        "ld.msg_crash": "A crash! Oil left for {value} more",
        "ld.msg_go": "Light them all before night falls",
        "ld.msg_lamp": "A lamp lit",
        "ld.rules1": "Drift over the town on the evening wind and light its {lamps} rooftop lamps: the high ones on the towers, the low ones on the ridges.",
        "ld.rules2": "Up: pull up (slower).  Down: dive (faster).",
        "ld.rules3": "Smoke marks an updraft: fly over a chimney to climb.",
        "ld.rules4": "The wind turns; the smoke shows which way it blows.",
        "ld.rules5": "A crash spills oil. Three crashes and the lamp goes out.",
        "ld.title": "Lamplighter Drift",
        "ld.won": "The town is lit",
        "ld.won_score": "Score {score}",
    },
    "nl-BE": {
        "ld.again": "Opnieuw zweven",
        "ld.hud_lamps": "Lampen {value} / {lamps}",
        "ld.hud_oil": "Olie voor nog {value} valpartijen",
        "ld.hud_night": "De nacht valt over {value}",
        "ld.keys": "Omhoog / W en omlaag / S: stampen.  Esc: pauze.",
        "ld.lost": "De lamp gaat uit",
        "ld.lost_night": "De nacht viel",
        "ld.lost_why": "Drie valpartijen: de olie is op.",
        "ld.lost_why_night": "Het stadje werd donker voor elke lamp brandde.",
        "ld.lost_score": "{lit} van de {lamps} lampen aan",
        "ld.msg_crash": "Een valpartij! Olie voor nog {value}",
        "ld.msg_go": "Steek ze allemaal aan voor de nacht valt",
        "ld.msg_lamp": "Een lamp brandt",
        "ld.rules1": "Zweef op de avondwind boven het stadje en steek zijn {lamps} daklampen aan: de hoge op de torens, de lage op de ruggen.",
        "ld.rules2": "Omhoog: trek op (trager).  Omlaag: duik (sneller).",
        "ld.rules3": "Rook markeert een thermiek: vlieg boven een schoorsteen om te stijgen.",
        "ld.rules4": "De wind draait; de rook toont waarheen hij waait.",
        "ld.rules5": "Een valpartij morst olie. Na drie valpartijen is je olie op.",
        "ld.title": "Lamplighter Drift",
        "ld.won": "Het stadje is verlicht",
        "ld.won_score": "Score {score}",
    },
}


def sound_event(name, file, loudness_db):
    """A sound event of the pack (`design/sound.md`): one layer, the sound itself."""
    return {"loudness_db": loudness_db,
            "layers": [{"name": name, "files": [f"assets/audio/{file}.wav"], "distance_m": [0, 0, 30, 40]}]}


SOUNDS = {
    "lamplighter.lamp": sound_event("chime", "lamp", 86.0),
    "lamplighter.crash": sound_event("thud", "crash", 96.0),
    "lamplighter.won": sound_event("jingle", "won", 92.0),
    "lamplighter.lost": sound_event("jingle", "lost", 92.0),
}


def pack():
    return {
        "gamecraft_pack": 1, "id": "lamplighter-drift", "name": "Lamplighter Drift",
        "version": "0.1.0", "worlds": ["drift"], "license": "MIT",
        "hud": {"profiles": ["hud/lamplighter.json"], "default": "lamplighter"},
        "sounds": {"events": SOUNDS},
    }


def write_json(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as out:
        json.dump(value, out, indent=2, ensure_ascii=False)
        out.write("\n")


def main():
    # One JSON array, a command on each line: it reads as a script of commands.
    with open(os.path.join(GAME, "build.json"), "w", encoding="utf-8") as out:
        out.write("[\n" + ",\n".join(" " + json.dumps(c) for c in build()) + "\n]\n")
    write_json(os.path.join(PROJECT, "pack.json"), pack())
    write_json(os.path.join(PROJECT, "controls.json"), controls())
    write_json(os.path.join(PROJECT, "hud", "lamplighter.json"), hud())
    for menu_id, value in menus().items():
        write_json(os.path.join(PROJECT, "menus", menu_id + ".json"), value)
    for lang, messages in LANG.items():
        write_json(os.path.join(PROJECT, "lang", lang + ".json"),
                   {"gamecraft_lang": 1, "lang": lang, "messages": messages})
    print("wrote build.json and the pack's files")


LAMPS = []
TOWN_FLOORS = []
HOUSES = []

if __name__ == "__main__":
    main()
