#!/usr/bin/env python3
"""Generates the town of Courier from a seed, as engine commands only.

Writes `build.json` (the `gamecraft-cli run` script that builds the world from nothing),
`playthrough.json` (the `gamecraft-cli play` script of a courier who delivers every parcel and
wins) and `lose.json` (a courier who walks into the watch three times and loses) next to this
tool's parent directory. Standard library only.

    python3 tools/generate.py [--seed 5]

The town: a walled square of 80 m by 60 m with three streets (the main street east to west
through the middle, a north-south street on each side) and four blocks of houses around a
courtyard. The depot in the north-west courtyard is where the courier starts and is brought back
when caught; a market and a well in two other courtyards are the other pick-up points; six
doors on the streets are where the parcels go. Five patrols of the watch walk the streets and
come for what they see, or hear running. The seed moves the colours of the houses and the
heights of the roofs; the streets, the pick-up points, the doors and the patrols' routes are
fixed, so the playthrough can walk every leg in a straight line.

Coordinates: x east, z south (north is -z), y up, metres. A yaw turns counter-clockwise from
north. A box shape stands on its entity's position (its `size` is its extent, its bottom at the
position).
"""

import argparse
import json
import math
import random
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXAMPLE = HERE.parent

# ---------------------------------------------------------------------------------------------
# The town

HALF_X = 40.0          # the walls stand at x = -40 and x = 40 ...
HALF_Z = 30.0          # ... and at z = -30 and z = 30
WALL_T = 0.6
WALL_H = 4.0
STREET_W = 5.0
STREET_X = 14.0        # the two north-south streets at x = -14 and x = 14
MAIN_Z = 0.0           # the main street at z = 0
HOUSE_W = 6.0          # a house's width along the street
HOUSE_D = 5.0          # its depth
ALLEY = 2.5            # the gap between two houses that leads into a courtyard
INNER_X = STREET_X + STREET_W / 2      # 16.5: where the side blocks begin
CORE_X = STREET_X - STREET_W / 2        # 11.5: where the centre blocks end
INNER_Z = MAIN_Z + STREET_W / 2        # 2.5: where the main street's blocks begin

RUN_S = 180.0          # the shift lasts three minutes
PARCEL_S = 45.0        # a parcel must be at its door within this many seconds of its pick-up
LIVES = 3
PARCEL_COUNT = 6

# Colours.
STONE = [0.52, 0.49, 0.44]
COBBLE = [0.46, 0.43, 0.39]
STREET = [0.28, 0.27, 0.25]
ROOF = [0.32, 0.22, 0.18]
DOOR = [0.14, 0.09, 0.05]
STEP = [0.62, 0.58, 0.5]
PARCEL_COLOR = [0.78, 0.52, 0.2]
MARKER_COLOR = [1.0, 0.85, 0.1]
WATCH_DISC = [0.85, 0.08, 0.08]
COURIER_DISC = [0.1, 0.75, 0.2]
HOUSE_COLORS = [
    [0.80, 0.66, 0.45], [0.70, 0.40, 0.30], [0.85, 0.82, 0.74], [0.45, 0.52, 0.60],
    [0.76, 0.60, 0.50], [0.60, 0.64, 0.50], [0.86, 0.70, 0.60], [0.55, 0.42, 0.36],
]

WALK = 3.2             # the courier's walking speed
CROUCH_SHARE = 0.6     # a crouched character walks at this share of its walking speed
RUN = 5.2              # its running speed
TICK_HZ = 60

# The pick-up points: a courtyard each. (x, z)
DEPOT = (-27.0, -16.0)
MARKET = (27.0, 16.0)
WELL = (-27.0, 16.0)
PICKUPS = {"depot": DEPOT, "market": MARKET, "well": WELL}

# The patrols: a name and a route of ground points.
PATROLS = [
    # The watch: five patrols, each on its own beat. Where each one is when the shift starts
    # (the first point of its route) leaves the depot's neighbourhood quiet for the first
    # parcel: the west patrol starts at the south end of its street, the mill and inn patrols
    # at the main street's corners, walking away from them.
    ("Patrol West", [(-STREET_X, 26.0), (-STREET_X, -26.0)]),
    ("Patrol East", [(STREET_X, 26.0), (STREET_X, -26.0)]),
    ("Patrol Main", [(36.0, MAIN_Z), (-36.0, MAIN_Z)]),
    # The last two go out along a street and back, and their way back to the first point is
    # the same street, so a patrol never leaves the streets.
    ("Patrol Mill", [(-STREET_X, MAIN_Z), (-STREET_X, 26.0), (-STREET_X, MAIN_Z), (-36.0, MAIN_Z)]),
    ("Patrol Inn", [(STREET_X, MAIN_Z), (STREET_X, -26.0), (STREET_X, MAIN_Z), (36.0, MAIN_Z)]),
]


def cmd(command, params):
    return [command, params]


def box(position, size, color, rotation=0.0, solid=True, name=None, extra=None, layer=None):
    shape = {"type": "shape", "kind": "box", "size": size, "color": color}
    if not solid:
        shape["solid"] = False
    components = [shape]
    if extra:
        components.extend(extra)
    params = {"position": [round(position[0], 3), round(position[1], 3), round(position[2], 3)],
              "rotation_y_deg": round(rotation, 3), "components": components}
    if name:
        params["name"] = name
    if layer:
        params["layer"] = layer
    return cmd("entity.add", params)


def disc(position, diameter, color, height=0.06, name=None, extra=None, layer=None):
    components = [{"type": "shape", "kind": "cylinder", "size": [diameter, height, diameter],
                   "color": color, "solid": False}]
    if extra:
        components.extend(extra)
    params = {"position": [round(position[0], 3), 0.0, round(position[2], 3)],
              "components": components}
    if name:
        params["name"] = name
    if layer:
        params["layer"] = layer
    return cmd("entity.add", params)


def tags(*names):
    return {"type": "tags", "tags": list(names)}


# ---------------------------------------------------------------------------------------------
# Blocks and houses

class Block:
    """A block of houses between the streets. `u` runs along x from the town wall towards the
    block's north-south street, `v` along z from the main street towards the far wall.

    Houses (6 m by 5 m, 4 to 5 m tall) stand in four bands around a courtyard:
    - the main-street row R: three houses at v 0..5, the last two with a door on the main street;
    - the outer row O: three houses at v 22.5..27.5 (their backs to the town wall);
    - the street column C: two houses at u 18.5..23.5, the first with a door on the side street,
      with passages between and beyond them from the street into the courtyard;
    - the wall column W: two houses at u 0..5, with a yard behind them.
    The courtyard is u 5..18.5, v 5..22.5; R's alleys (2.5 m) join it to the main street."""

    def __init__(self, key, x0, x1, z0, z1, main_at_z0, street_at_x1):
        self.key = key
        self.x0, self.x1, self.z0, self.z1 = x0, x1, z0, z1
        # The main street is the block's z0 edge (the south blocks) or its z1 edge; the
        # north-south street the block's x1 edge or its x0 edge.
        self.main_at_z0 = main_at_z0
        self.street_at_x1 = street_at_x1

    def u(self, u):
        return self.x0 + u if self.street_at_x1 else self.x1 - u

    def v(self, v):
        return self.z0 + v if self.main_at_z0 else self.z1 - v

    def at(self, u, v):
        """The corner (x, z) of a house whose near corner in local terms is (u, v), and the
        signs of its extent along x and z."""
        sx = 1.0 if self.street_at_x1 else -1.0
        sz = 1.0 if self.main_at_z0 else -1.0
        return (self.u(u), self.v(v)), (sx, sz)

    def point(self, u, v):
        """A point in the block by its local coordinates."""
        return (self.u(u), self.v(v))

    def main_side(self):
        return "north" if self.main_at_z0 else "south"

    def street_side(self):
        return "east" if self.street_at_x1 else "west"

    def houses(self):
        """(x0, z0, w, d, door_side, tag): `x0, z0` the corner with the smallest x and z."""
        out = []
        u0 = (self.x1 - self.x0 - 23.0) / 2.0
        for i, u in enumerate([u0, u0 + 8.5, u0 + 17.0]):
            (x, z), (sx, sz) = self.at(u, 0.0)
            door = self.main_side() if i >= 1 else None
            out.append((min(x, x + sx * HOUSE_W), min(z, z + sz * HOUSE_D), HOUSE_W, HOUSE_D,
                        door, f"r{i + 1}"))
        for i, u in enumerate([u0, u0 + 8.5, u0 + 17.0]):
            (x, z), (sx, sz) = self.at(u, 22.5)
            out.append((min(x, x + sx * HOUSE_W), min(z, z + sz * HOUSE_D), HOUSE_W, HOUSE_D,
                        None, f"o{i + 1}"))
        for i, v in enumerate([5.0, 13.0]):
            (x, z), (sx, sz) = self.at(18.5, v)
            door = self.street_side() if i == 0 else None
            out.append((min(x, x + sx * HOUSE_D), min(z, z + sz * HOUSE_W), HOUSE_D, HOUSE_W,
                        door, f"c{i + 1}"))
        for i, v in enumerate([5.0, 11.0]):
            (x, z), (sx, sz) = self.at(0.0, v)
            out.append((min(x, x + sx * HOUSE_D), min(z, z + sz * HOUSE_W), HOUSE_D, HOUSE_W,
                        None, f"w{i + 1}"))
        return out

    def door_face(self, door_side):
        """Which of a house's door-facing sides is towards the street, as the offset from the
        house's centre to the middle of that face."""
        if door_side == "south":
            return (0.0, HOUSE_D / 2)
        if door_side == "north":
            return (0.0, -HOUSE_D / 2)
        if door_side == "east":
            return (HOUSE_W / 2 if door_side == self.street_side() else HOUSE_D / 2, 0.0)
        return (-HOUSE_D / 2, 0.0)

    def alleys(self):
        """The centres of R's alleys at the main street's edge and at the courtyard's edge, and
        of C's passages at the side street's edge and the courtyard's edge, as (x, z) points:
        (street_point, courtyard_point)."""
        out = []
        u0 = (self.x1 - self.x0 - 23.0) / 2.0
        for u in (u0 + 7.25, u0 + 15.75):
            out.append((self.point(u, -0.3), self.point(u, 5.5)))
        for v in (12.0, 20.75):
            out.append((self.point(23.8, v), self.point(18.0, v)))
        return out


BLOCKS = {
    "wn": Block("wn", -HALF_X, -INNER_X, -HALF_Z, -INNER_Z, main_at_z0=False, street_at_x1=True),
    "cn": Block("cn", -CORE_X, CORE_X, -HALF_Z, -INNER_Z, main_at_z0=False, street_at_x1=False),
    "en": Block("en", INNER_X, HALF_X, -HALF_Z, -INNER_Z, main_at_z0=False, street_at_x1=False),
    "ws": Block("ws", -HALF_X, -INNER_X, INNER_Z, HALF_Z, main_at_z0=True, street_at_x1=True),
    "cs": Block("cs", -CORE_X, CORE_X, INNER_Z, HALF_Z, main_at_z0=True, street_at_x1=True),
    "es": Block("es", INNER_X, HALF_X, INNER_Z, HALF_Z, main_at_z0=True, street_at_x1=False),
}

# The six delivery doors: the business and the house (block, band tag) whose door it is.
BUSINESSES = {
    "Bakery": ("cn", "r3"), "Forge": ("cs", "r2"), "Chandlery": ("en", "c1"),
    "Mill": ("ws", "r2"), "School": ("es", "c1"), "Inn": ("wn", "c1"),
}


# ---------------------------------------------------------------------------------------------
# The build script

def parcel_components():
    return [
        {"type": "shape", "kind": "box", "size": [0.6, 0.5, 0.6], "color": PARCEL_COLOR,
         "solid": False},
        {"type": "interactable", "reach_m": 2.0, "prompt": "Pick up the parcel"},
    ]


def build(seed):
    rng = random.Random(seed)
    script = []
    add = script.append

    add(cmd("terrain.set", {"kind": "flat", "size_m": 120, "cell_m": 2}))
    add(cmd("terrain.layers", {"layers": [{"name": "cobble", "color": COBBLE, "roughness": 0.95}]}))
    add(cmd("environment.set", {"time_of_day_h": 10.5, "day_of_year": 140, "wind_speed_mps": 1.5,
                                "cloud_cover": 0.3, "mist": 0.0}))
    add(cmd("sound.set", {}))
    add(cmd("view.set", {"start": "third_person", "third_person": True, "crosshair": False,
                         "game_master": False}))

    # The walls.
    hx, hz, t = HALF_X, HALF_Z, WALL_T
    add(box([0, 0, -hz - t / 2], [2 * hx + 2 * t, WALL_H, t], STONE, name="North wall", layer="walls"))
    add(box([0, 0, hz + t / 2], [2 * hx + 2 * t, WALL_H, t], STONE, name="South wall", layer="walls"))
    add(box([-hx - t / 2, 0, 0], [t, WALL_H, 2 * hz], STONE, name="West wall", layer="walls"))
    add(box([hx + t / 2, 0, 0], [t, WALL_H, 2 * hz], STONE, name="East wall", layer="walls"))

    # The streets.
    add(cmd("road.add", {"name": "Main street", "points": [[-hx, MAIN_Z], [hx, MAIN_Z]],
                         "width_m": STREET_W, "color": STREET, "ends": "flat", "layer": "streets"}))
    for side, x in (("West", -STREET_X), ("East", STREET_X)):
        add(cmd("road.add", {"name": f"{side} street", "points": [[x, -hz], [x, hz]],
                             "width_m": STREET_W, "color": STREET, "ends": "flat",
                             "layer": "streets"}))

    # The houses, their doors and doorsteps.
    colors = list(HOUSE_COLORS)
    rng.shuffle(colors)
    businesses = list(BUSINESSES)
    doors = {}    # business -> (x, z) of the doorstep's centre
    k = 0
    for key, b in BLOCKS.items():
        for (x0, z0, w, d, door_side, tag) in b.houses():
            color = colors[k % len(colors)]
            k += 1
            height = round(HOUSE_W * 0.7 + rng.choice([0.0, 0.5, 1.0]), 1)
            name = f"House {key} {tag}"
            cx, cz = x0 + w / 2, z0 + d / 2
            add(box([cx, 0, cz], [w, height, d], color, name=name, layer=f"block-{key}"))
            if door_side is None:
                continue
            # The door's leaf in the middle of the street face, and its doorstep beyond it.
            if door_side == "south":
                leaf = (cx - 0.7, cz + d / 2 - 0.03, 0.0)
                leaf_size, step_at, step_size = [1.4, 2.3, 0.12], (cx, cz + d / 2 + 0.8), [2.2, 1.4]
            elif door_side == "north":
                leaf = (cx - 0.7, cz - d / 2 - 0.09, 0.0)
                leaf_size, step_at, step_size = [1.4, 2.3, 0.12], (cx, cz - d / 2 - 0.8), [2.2, 1.4]
            elif door_side == "east":
                leaf = (cx + w / 2 - 0.03, z0 + (d - 2.3) / 2, 0.0)
                leaf_size, step_at, step_size = [0.12, 2.3, 1.4], (cx + w / 2 + 0.8, cz), [1.4, 2.2]
            else:
                leaf = (cx - w / 2 - 0.09, z0 + (d - 2.3) / 2, 0.0)
                leaf_size, step_at, step_size = [0.12, 2.3, 1.4], (cx - w / 2 - 0.8, cz), [1.4, 2.2]
            if door_side == "east" or door_side == "west":
                # The house is 6 m along z: the leaf's centre is at cz.
                leaf = (leaf[0], cz - 0.7, 0.0)
            business = next((b for b, (bk, bt) in BUSINESSES.items() if bk == key and bt == tag), None)
            add(box(leaf, leaf_size, DOOR, solid=False,
                    name=f"Door {business}" if business else f"Door {key} {tag}", layer="doors"))
            if business is None:
                continue
            add(cmd("entity.add", {"name": f"Doorstep {business}", "position": [step_at[0], 0.0, step_at[1]],
                                   "components": [
                                       {"type": "zone", "shape": "box", "size": step_size, "height_m": 2.5},
                                       {"type": "shape", "kind": "box", "size": [step_size[0], 0.04, step_size[1]],
                                        "color": STEP, "solid": False},
                                       tags("doorstep")], "layer": "doors"}))
            doors[business] = (round(step_at[0], 2), round(step_at[1], 2))

    # The pick-up points: a coloured pad and a counter.
    for key, (px, pz) in PICKUPS.items():
        color = [0.2, 0.5, 0.9] if key == "depot" else [0.9, 0.5, 0.1] if key == "market" else [0.3, 0.7, 0.9]
        add(disc([px, 0, pz], 2.4, color, name=f"{key.capitalize()} pad", extra=[tags("pickup")],
                 layer="depots"))
        add(box([px - 0.9, 0, pz - 2.2], [1.8, 1.1, 0.7], [0.5, 0.35, 0.2],
                name=f"{key.capitalize()} counter", layer="depots"))
    # The depot's shelter: a roof on four posts over the pad.
    px, pz = DEPOT
    for (ox, oz) in ((-2.2, -2.2), (2.2, -2.2), (-2.2, 2.2), (2.2, 2.2)):
        add(box([px + ox - 0.15, 0, pz + oz - 0.15], [0.3, 3.2, 0.3], [0.35, 0.25, 0.15],
                name="Depot post", layer="depots"))
    add(box([px, 3.2, pz], [5.2, 0.2, 5.2], ROOF, name="Depot roof", layer="depots"))

    # The courier and the watch.
    add(cmd("entity.add", {"name": "Player", "position": [DEPOT[0], 0.0, DEPOT[1] + 1.4],
                           "components": [
                               {"type": "character", "walk_speed_mps": WALK, "run_speed_mps": RUN},
                               {"type": "shape", "kind": "cylinder", "size": [1.2, 0.06, 1.2],
                                "color": COURIER_DISC, "solid": False},
                               tags("player", "team:couriers")]}))
    # The top-down camera follows the courier (it needs the entity).
    add(cmd("camera.set", {"mode": "top_down", "target": "Player", "projection": "orthographic",
                           "height_m": 26.0}))
    for name, route in PATROLS:
        add(cmd("entity.add", {"name": name, "position": [route[0][0], 0.0, route[0][1]],
                               "components": [
                                   {"type": "character", "walk_speed_mps": 1.7, "run_speed_mps": 4.6},
                                   {"type": "shape", "kind": "cylinder", "size": [1.4, 0.06, 1.4],
                                    "color": WATCH_DISC, "solid": False},
                                   {"type": "behaviour", "mode": "patrol", "route": route,
                                    "team": "watch", "path": "nav", "view_range_m": 10.0,
                                    "fov_deg": 100.0, "engage_range_m": 1.0, "reaction_s": 0.5,
                                    "search_s": 5.0, "spot_time_s": 0.4, "calm_s": 3.0},
                                   {"type": "zone", "shape": "circle", "radius_m": 1.3, "height_m": 2.0},
                                   tags("patrol", "team:watch")], "layer": "watch"}))

    # The first parcel, waiting at the depot, and the marker that shows where to go.
    add(cmd("entity.add", {"name": "Parcel", "position": [DEPOT[0], 0.0, DEPOT[1]],
                           "components": parcel_components(), "layer": "game"}))
    add(cmd("entity.add", {"name": "Marker", "position": [DEPOT[0], 0.0, DEPOT[1]],
                           "components": [
                               {"type": "shape", "kind": "cylinder", "size": [2.8, 0.04, 2.8],
                                "color": MARKER_COLOR, "solid": False},
                               {"type": "light", "color": [1.0, 0.85, 0.1], "intensity_cd": 300.0,
                                "range_m": 6.0}], "layer": "game"}))

    # The scenario: variables, objectives, the triggers that detect, the scripts that rule.
    for name, value in {
        "stage": 1, "parcel": 1, "parcel_left_s": PARCEL_S, "run_left_s": RUN_S, "lives": LIVES,
        "score": 0, "delivered": 0, "lost": 0, "result": 0, "caught_flash": 0.0, "target_m": 0,
        "target_bearing": 0,
    }.items():
        add(cmd("var.set", {"name": name, "value": value}))
    add(cmd("objective.add", {"id": "shift",
                              "title": "Deliver the six parcels before the watch catches you three times"}))
    add(cmd("objective.add", {"id": "parcels", "title": "Carry every parcel to its door in time"}))
    add(cmd("trigger.add", {"id": "start", "when": {"event": "start"}, "do": [
        {"command": "message.show", "params": {
            "text": "Courier: fetch the parcel at the yellow marker and carry it to its door before its timer runs out. The red watch comes for what it sees, and for what it hears running.",
            "seconds": 10}}]}))
    add(cmd("trigger.add", {"id": "fetch", "once": False,
                            "when": {"event": "interact", "target": "Parcel", "who": "tag:player"},
                            "if": {"var": "stage", "op": "==", "value": 1}, "do": [
                                {"command": "var.set", "params": {"name": "fetch_go", "value": 1}}]}))
    for i, business in enumerate(businesses):
        add(cmd("trigger.add", {"id": f"deliver-{business.lower()}", "once": False,
                                "when": {"event": "enter", "zone": f"Doorstep {business}",
                                         "who": "tag:player"},
                                "if": {"all": [{"var": "stage", "op": "==", "value": 2},
                                               {"var": "parcel", "op": "==", "value": i + 1}]},
                                "do": [{"command": "var.set", "params": {"name": "deliver_go", "value": 1}}]}))
    for name, route in PATROLS:
        add(cmd("trigger.add", {"id": f"catch-{name.lower().replace(' ', '-')}", "once": False,
                                "when": {"event": "enter", "zone": name, "who": "tag:player"},
                                "if": {"var": "result", "op": "==", "value": 0}, "do": [
                                    {"command": "var.set", "params": {"name": "caught_go", "value": 1}}]}))
    for sid, when, source in scripts(order(), doors):
        add(cmd("script.add", {"id": sid, "when": when, "source": source}))
    return script, doors


def order():
    """The six parcels in order: (pick-up key, door)."""
    return [("depot", "Bakery"), ("depot", "Forge"), ("market", "Chandlery"),
            ("well", "Mill"), ("market", "School"), ("depot", "Inn")]


# ---------------------------------------------------------------------------------------------
# The scripts (Rhai behind the facade): the rules of the game.

def ladder(name, values):
    """Rhai that binds `name` to the value for the current parcel: an `if` per parcel (array
    indices are whole numbers, and a variable is read as a real)."""
    lines = [f"let {name} = {values[0]};"]
    for i, value in enumerate(values[1:], start=2):
        lines.append(f"if variable(\"parcel\") == {i}.0 {{ {name} = {value}; }}")
    return "\n".join(lines)


def scripts(parcels, doors):
    pickups = [PICKUPS[key] for key, _ in parcels]
    targets = [doors[door] for _, door in parcels]
    px = ", ".join(f"{p[0]}" for p in pickups)
    pz = ", ".join(f"{p[1]}" for p in pickups)
    tx = ", ".join(f"{t[0]}" for t in targets)
    tz = ", ".join(f"{t[1]}" for t in targets)
    door = ", ".join(f'"{d}"' for _, d in parcels)
    parcel_add = ("emit(\"entity.add\", #{name: \"Parcel\", position: [nx, 0.0, nz], components: [\n"
                  "    #{type: \"shape\", kind: \"box\", size: [0.6, 0.5, 0.6], color: [0.78, 0.52, 0.2], solid: false},\n"
                  "    #{type: \"interactable\", reach_m: 2.0, prompt: \"Pick up the parcel\"}]});")
    parcel_drop = ("emit(\"entity.add\", #{name: \"Parcel\", position: p, components: [\n"
                   "    #{type: \"shape\", kind: \"box\", size: [0.6, 0.5, 0.6], color: [0.78, 0.52, 0.2], solid: false},\n"
                   "    #{type: \"interactable\", reach_m: 2.0, prompt: \"Pick up the parcel\"}]});")
    clock = f"""
if variable("result") == 0 {{
    let run = variable("run_left_s") - 0.1;
    emit("var.set", #{{name: "run_left_s", value: max(run, 0.0)}});
    if run <= 0.0 {{ emit("var.set", #{{name: "time_up_go", value: 1}}); }}
}}
if variable("stage") == 2 {{
    let left = variable("parcel_left_s") - 0.1;
    emit("var.set", #{{name: "parcel_left_s", value: max(left, 0.0)}});
    if left <= 0.0 {{ emit("var.set", #{{name: "lost_go", value: 1}}); }}
}}
if variable("caught_flash") > 0.0 {{
    let flash = variable("caught_flash") - 0.1;
    emit("var.set", #{{name: "caught_flash", value: max(flash, 0.0)}});
}}
"""
    compass = """
if variable("result") == 0 {
    let p = position("Player");
    let m = position("Marker");
    let dx = m[0] - p[0];
    let dz = m[2] - p[2];
    let far = round(hypot(dx, dz));
    if far != variable("target_m") { emit("var.set", #{name: "target_m", value: far}); }
    let bearing = to_degrees(atan2(dx, 0.0 - dz));
    if bearing < 0.0 { bearing += 360.0; }
    let sector = floor((bearing + 22.5) / 45.0) % 8;
    if sector != variable("target_bearing") { emit("var.set", #{name: "target_bearing", value: sector}); }
}
"""
    on_fetch = f"""
if variable("stage") != 1 {{ return; }}
{ladder("tx", [str(t[0]) for t in targets])}
{ladder("tz", [str(t[1]) for t in targets])}
{ladder("door", [json.dumps(d) for _, d in parcels])}
emit("entity.remove", #{{id: "Parcel"}});
emit("entity.set", #{{id: "Marker", position: [tx, 0.0, tz]}});
emit("var.set", #{{name: "stage", value: 2}});
emit("sound.emit", #{{entity: "Player", height_m: 1.2, level_db: 70, event: "parcel.pick"}});
emit("message.show", #{{text: "Picked up. Take it to the " + door + " before its timer runs out.", seconds: 5}});
"""
    on_deliver = f"""
if variable("stage") != 2 {{ return; }}
{ladder("nx", [str(p[0]) for p in pickups[1:] + [DEPOT]])}
{ladder("nz", [str(p[1]) for p in pickups[1:] + [DEPOT]])}
let bonus = round(variable("parcel_left_s")) * 2.0;
emit("var.set", #{{name: "score", add: 100.0 + bonus}});
emit("var.set", #{{name: "delivered", add: 1}});
emit("sound.emit", #{{entity: "Player", height_m: 1.2, level_db: 80, event: "parcel.drop"}});
let n = variable("delivered") + 1.0;
if n >= 6.0 {{
    emit("var.set", #{{name: "score", add: round(variable("run_left_s"))}});
    emit("var.set", #{{name: "result", value: 1}});
    emit("var.set", #{{name: "stage", value: 0}});
    emit("objective.set", #{{id: "shift", status: "done"}});
    emit("objective.set", #{{id: "parcels", status: "done"}});
    emit("entity.remove", #{{id: "Marker"}});
    emit("message.show", #{{text: "Every parcel delivered. You win. Press F5 to run again.", seconds: 60}});
    return;
}}
emit("var.set", #{{name: "parcel", value: n}});
emit("var.set", #{{name: "parcel_left_s", value: {PARCEL_S}}});
emit("var.set", #{{name: "stage", value: 1}});
{parcel_add}
emit("entity.set", #{{id: "Marker", position: [nx, 0.0, nz]}});
emit("message.show", #{{text: "Delivered. The next parcel waits at the marker.", seconds: 6}});
"""
    on_lost = f"""
if variable("stage") != 2 {{ return; }}
{ladder("nx", [str(p[0]) for p in pickups[1:] + [DEPOT]])}
{ladder("nz", [str(p[1]) for p in pickups[1:] + [DEPOT]])}
emit("var.set", #{{name: "lost", add: 1}});
emit("sound.emit", #{{entity: "Player", height_m: 1.2, level_db: 70, event: "parcel.lost"}});
let n = variable("delivered") + variable("lost");
if n >= 6.0 {{
    emit("var.set", #{{name: "result", value: 3}});
    emit("var.set", #{{name: "stage", value: 0}});
    emit("objective.set", #{{id: "shift", status: "failed"}});
    emit("objective.set", #{{id: "parcels", status: "failed"}});
    emit("entity.remove", #{{id: "Marker"}});
    emit("message.show", #{{text: "The last parcel is lost: the shift is over. Press F5 to run again.", seconds: 60}});
    return;
}}
emit("var.set", #{{name: "parcel", value: n}});
emit("var.set", #{{name: "parcel_left_s", value: {PARCEL_S}}});
emit("var.set", #{{name: "stage", value: 1}});
{parcel_add}
emit("entity.set", #{{id: "Marker", position: [nx, 0.0, nz]}});
emit("message.show", #{{text: "Too late: the parcel is lost. The next one waits at the marker.", seconds: 6}});
"""
    on_caught = f"""
if variable("result") != 0 {{ return; }}
let lives = variable("lives") - 1.0;
emit("var.set", #{{name: "lives", value: lives}});
emit("var.set", #{{name: "caught_flash", value: 2.5}});
emit("sound.emit", #{{entity: "Player", height_m: 1.2, level_db: 90, event: "caught"}});
if variable("stage") == 2 {{
    let p = position("Player");
    {parcel_drop}
    emit("entity.set", #{{id: "Marker", position: p}});
    emit("var.set", #{{name: "stage", value: 1}});
}}
emit("entity.set", #{{id: "Player", position: [{DEPOT[0]}, 0.0, {DEPOT[1] + 1.4}]}});
if lives <= 0.0 {{
    emit("var.set", #{{name: "result", value: 2}});
    emit("var.set", #{{name: "stage", value: 0}});
    emit("objective.set", #{{id: "shift", status: "failed"}});
    emit("objective.set", #{{id: "parcels", status: "failed"}});
    emit("entity.remove", #{{id: "Marker"}});
    emit("message.show", #{{text: "Caught three times: the shift is over. Press F5 to run again.", seconds: 60}});
    return;
}}
emit("message.show", #{{text: "Caught! The watch brings you back to the depot.", seconds: 6}});
"""
    on_time_up = """
if variable("result") != 0 { return; }
emit("var.set", #{name: "result", value: 3});
emit("var.set", #{name: "stage", value: 0});
emit("objective.set", #{id: "shift", status: "failed"});
emit("objective.set", #{id: "parcels", status: "failed"});
emit("entity.remove", #{id: "Marker"});
emit("message.show", #{text: "The shift is over. Press F5 to run again.", seconds: 60});
"""
    return [
        ("clock", {"event": "tick", "period_ticks": 6}, dedent(clock)),
        ("compass", {"event": "tick", "period_ticks": 6}, dedent(compass)),
        ("on-fetch", {"event": "var", "name": "fetch_go"}, dedent(on_fetch)),
        ("on-deliver", {"event": "var", "name": "deliver_go"}, dedent(on_deliver)),
        ("on-lost", {"event": "var", "name": "lost_go"}, dedent(on_lost)),
        ("on-caught", {"event": "var", "name": "caught_go"}, dedent(on_caught)),
        ("on-time-up", {"event": "var", "name": "time_up_go"}, dedent(on_time_up)),
    ]


def dedent(text):
    lines = [line for line in text.strip("\n").split("\n")]
    while lines and not lines[0].strip():
        lines.pop(0)
    while lines and not lines[-1].strip():
        lines.pop()
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------------------------------------
# The playthroughs

def ticks(distance, speed):
    return int(round(distance / speed * TICK_HZ))


# Where the courier walks, by name: the three pick-ups and their pads, the six doorsteps, and
# the mouths of the alleys and passages the legs go through (each alley is 2.5 m wide, each
# passage 2 m; a leg walks its middle line, so every leg is a straight line).
POINTS = {
    "depot": (-27.0, -16.0), "well": (-27.0, 16.0), "market": (27.0, 16.0),
    "Inn": (-15.7, -10.5), "Bakery": (-8.5, -1.7), "Mill": (-28.25, 1.7), "Forge": (0.0, 1.7),
    "Chandlery": (15.7, -10.5), "School": (15.7, 10.5),
    # The main street's north side (z -1.8) and south side (z 1.8), by the alley mouths.
    "north_wn": (-24.0, -1.8), "north_w": (-14.0, -1.8), "north_cn_w": (-4.25, -1.8),
    "north_c": (0.0, -1.8), "north_cn_e": (4.25, -1.8), "north_e": (14.0, -1.8),
    "north_en_w": (24.0, -1.8), "north_ee": (24.0, -1.8),
    "south_w": (-14.0, 1.8), "south_ws": (-24.0, 1.8), "south_cs_w": (-4.25, 1.8),
    "south_c": (0.0, 1.8), "south_e": (14.0, 1.8), "south_es": (24.0, 1.8),
    # Alley ends in the courtyards and passages to the side streets.
    "alley_wn": (-24.0, -9.0), "alley_ws": (-24.0, 8.0), "alley_es": (24.0, 8.0),
    "pass_wn": (-16.2, -16.0), "pass_ws": (-16.2, 14.5), "pass_es": (16.2, 14.5),
    "pass_en": (16.2, -14.5),
    "west_s": (-14.0, -16.0), "west_n": (-14.0, 14.5), "east_s": (14.0, 14.5), "east_n": (14.0, -14.5),
    "cross_w": (-14.0, 1.8), "cross_e": (14.0, 1.8),
    # Hiding places, out of the streets: the far end of an alley or a passage, a courtyard.
    "hide_wn": (-24.0, -9.0), "hide_cn_e": (4.25, -9.0), "hide_cs_w": (-4.25, 9.0),
    "hide_cn_w": (-4.25, -9.0), "hide_ws": (-24.0, 9.0),
    "es_court": (24.0, 14.5), "hide_es_pass": (19.0, 14.5), "hide_en_pass": (19.0, -14.5),
}


class Route:
    """A `play` script being written: legs between ground points at a speed, waits, an
    interaction. `ops` keeps the same as data (for tools/plan_check.py)."""

    def __init__(self):
        self.ops = []
        self.steps = []
        self.at = (-27.0, -14.6)

    def go(self, b, pace=1.0, run=False, crouch=False, name=None):
        """Walk to `b` at `pace` (a share of the walking speed; a slower step is quieter),
        crouched or not: a crouched step is 50 dB against 60, so the watch hears it at 3 m
        instead of 10, and it is seen a little nearer too (design/sound.md, ballistics.md)."""
        a = self.at
        speed = RUN if run else WALK * (CROUCH_SHARE if crouch else 1.0) * pace
        d = math.hypot(b[0] - a[0], b[1] - a[1])
        self.ops.append(("go", b[0], b[1], speed, name, crouch))
        self.steps.append(["sim.input", {"entity": "Player", "face": [round(b[0], 2), round(b[1], 2)],
                                         "forward": 1, "run": run, "pace": pace,
                                         "stance": "crouch" if crouch else "stand", "interact": False}])
        if d > 0.05:
            self.steps.append(["sim.step", {"ticks": ticks(d, speed)}])
        self.at = b
        return b

    def to(self, *names, pace=1.0, crouch=False):
        for name in names:
            self.go(POINTS[name], pace, crouch=crouch, name=name)

    def wait(self, seconds):
        """Stands still for `seconds` (tools/plan_check.py finds how long)."""
        self.ops.append(("wait", seconds))
        self.steps.append(["sim.input", {"entity": "Player", "forward": 0, "right": 0}])
        self.steps.append(["sim.step", {"ticks": int(round(seconds * TICK_HZ))}])

    def interact(self):
        self.ops.append(("interact",))
        self.steps.append(["sim.input", {"entity": "Player", "forward": 0, "right": 0, "interact": True}])
        self.steps.append(["sim.step", {"ticks": 1}])
        self.steps.append(["sim.input", {"entity": "Player", "interact": False}])
        self.steps.append(["sim.step", {"ticks": 1}])


def playthrough(doors):
    """A courier who wins: every leg along streets and through alleys in straight lines,
    walking (running is loud), stepping into alleys and courtyards when the watch comes.
    The waits are `tools/plan_check.py --auto`'s, against the idle timetable of the patrols."""
    r = Route()
    r.interact()                                   # the first parcel lies at the depot
    r.to("pass_wn"); r.to("Inn", crouch=True)      # 1. depot -> Inn
    r.to("pass_wn", crouch=True); r.to("depot"); r.interact()   # 2. back for the second parcel
    r.to("alley_wn", "hide_wn")                    # into the alley until the main street is clear
    r.to("north_wn", "north_w", "Bakery", "north_cn_e", crouch=True)   #    -> Bakery
    r.to("hide_cn_e")
    r.to("north_cn_e", "south_c", "Forge", "south_cs_w", crouch=True)   # 3. -> Forge
    r.to("hide_cs_w")
    r.to("south_cs_w", "south_c", "south_e", "south_es", crouch=True)
    r.to("alley_es", "es_court", crouch=True)
    r.to("pass_es", "market"); r.interact()        # 4. -> the market
    r.to("es_court", "pass_es"); r.to("east_s", "School", crouch=True)   # -> School
    r.to("east_s", crouch=True); r.to("hide_es_pass")
    r.to("east_s", crouch=True); r.to("pass_es", "market"); r.interact()   # 5. -> the market again
    r.to("es_court", "pass_es"); r.to("east_s", "cross_e", "east_n", crouch=True)
    r.to("hide_en_pass")
    r.to("east_n", "Chandlery", crouch=True)       # 6. -> Chandlery
    r.to("east_n", crouch=True); r.to("hide_en_pass")
    r.to("east_n", "cross_e", "north_e", "north_c", "north_cn_w", crouch=True)   # 7. west
    r.to("hide_cn_w")
    r.to("north_w", "north_wn", "south_ws", crouch=True)
    r.to("alley_ws", "hide_ws")
    r.to("alley_ws", "well"); r.interact()
    r.to("alley_ws"); r.to("south_ws", "Mill", crouch=True)   #    -> Mill
    return r


def lose(doors):
    """A courier who loses: picks up the first parcel, walks into the west street and stands
    there until the watch has caught them three times."""
    r = Route()
    r.interact()
    r.to("pass_wn")
    r.wait(170.0)
    return r


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--seed", type=int, default=5)
    args = parser.parse_args()
    script, doors = build(args.seed)
    (EXAMPLE / "build.json").write_text(json.dumps(script, indent=1, ensure_ascii=False) + "\n",
                                        encoding="utf-8")
    for name, route in (("playthrough", playthrough(doors)), ("lose", lose(doors))):
        (EXAMPLE / f"{name}.json").write_text(json.dumps(route.steps, indent=1) + "\n",
                                              encoding="utf-8")
    for business, at in doors.items():
        print(f"{business}: {at}")
    for key, b in BLOCKS.items():
        print(key, "alleys:", b.alleys())


if __name__ == "__main__":
    main()
