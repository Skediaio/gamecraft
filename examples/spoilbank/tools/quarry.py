"""The world of Spoilbank as commands: the ground of a small quarry and a building site, its
plant, its machines, its markers and the data of its rules. tools/generate.py writes them to
build.json; the other tools build the same world to look at it and to play it.

Everything here is fixed: the same code gives the same world, so the committed world is what
the generator builds (AGENTS.md rule 2).

The site, in world metres (x east, z south, the origin at the middle of a 400 by 400 m
square of level ground; every height is an edit of that level, so the rules know them):

- **The pit** west-north-west of the middle: a bowl 7 m deep and 120 m across (a quarry
  floor in gravel), with the **gravel stockpile** on it: a mound of loose gravel that cuts
  easily. A pond lies in the pit's north-west. The excavator digs the mound (`Stockpile`)
  from the loading place beside it.
- **The haul road** climbs from the stockpile out of the pit east-north-east to the
  **crusher pad**, a level pad round the crusher plant east of the pit. Loads are dumped in
  front of the hopper (`Crusher`), and a road goes on from the pad to the yard.
- **The yard** south of the pad: the machines stand there in a row, the site office, the
  dealer's plate where the better dumper waits to be bought.
- **The building site** east of the yard: a pad made rough on purpose (`Pad`), ringed by nine
  stakes the levelling is judged at, and south of it **the hollow** to fill (`Hollow`).
- Woods on the far sides, rocks scattered, hills on the horizon.
"""

import math

import machines

SEED = 21
SIZE_M = 400
CELL_M = 2.0            # the spacing of the ground's samples (and of the soil layer's), metres
NAME = "Spoilbank"

# ---------------------------------------------------------------- the ground
PIT = (-60.0, -40.0)          # the middle of the pit
PIT_DEPTH_M = 7.0
PIT_RADIUS_M = 50.0           # the floor is flat for FLOOR_RADIUS_M round the middle, the wall rises over the rest
PIT_FALLOFF = 0.4
FLOOR_RADIUS_M = PIT_RADIUS_M * (1.0 - PIT_FALLOFF)
DIG_STAND_M = 10.0            # the excavator's ring stands this far from the stockpile's middle
LOAD_REACH_M = 5.5            # ... and the dumper's body this far from the ring, to its left
LOAD_IN_M = 9.0               # the dumper is loaded this far in from the descent's foot
DESCENT_DEG = (75.0, 195.0)    # the way down: anti-clockwise round the pit's south and west ...
CLIMB_DEG = (225.0, 360.0)     # ... the way up: round its north-west, north and north-east; a ring
ROAD_STEPS = 5                 # in this many straight pieces, each a fifth of the depth
ROAD_TOP_M = 50.0              # where both meet the level ground: the top of the wall
ROAD_FOOT_M = 30.0             # ... and where they reach the floor (FLOOR_RADIUS_M)
STOCKPILE_M3 = 90.0           # the gravel of the stockpile, loose ...
STOCKPILE_SPREAD_M = 7.5      # ... in a heap this far out from its middle, easing down over ...
STOCKPILE_FALLOFF = 0.8       # ... this much of it: its foot short of the parked bucket's teeth
GRAVEL_CUT_MPA = 0.8          # the pit's gravel, as a bucket meets it (the engine's 5 is rock)
STOCKPILE_SOIL = "stockpile"  # the gravel of the stockpile: loose, heaped, easy to dig ...
STOCKPILE_CUT_MPA = 0.12      # ... a bucket a foot into it meets 70 kN, what its arm pushes
                              # with at its reach (at the floor's 0.8 a full bucket a metre
                              # under the heap's face was held there for good, 2026-12-21)
SPOIL = "spoil"               # the soil of the heaps on the building pad (`soil_commands`)
SPOIL_CUT_MPA = 0.12          # the spoil, loose and heaped, cuts as the stockpile does: at 0.3
                              # its heap's face held the dozer's blade, 318 kN against the 300
                              # its drive pushes with (2026-12-22)
PAD_HEAP_M3 = 8.0             # a heap of spoil at the three stakes of the pad's north-south line ...
PAD_HEAP_BOX_M = 4.0          # ... 0.22 m over its nine samples, over LEVEL_TOL_M
PAD_HEAPED = (7, 0, 3)        # which stakes (`stake_points`) carry one: south, middle, north
LOOP_RADIUS_M = 10.0           # unused by the ring (kept for the README's first layout)
LOOP_STEP_DEG = 90.0
POND = (-50.0, -62.0)          # water in the pit's north-east
PAD_LEVEL = 0.2               # the crusher pad's height
CRUSHER_PAD = (0.0, -10.0)
CRUSHER_PAD_RADIUS_M = 24.0
CRUSHER = (-2.0, -12.0)       # where loads are dumped, before the hopper
HOPPER_AT = (8.0, -14.0)
AGGREGATE = (30.0, -20.0)     # the pile the conveyor makes of crushed stone
YARD_ROAD = [(20.0, 42.0), (4.0, 14.0), (-22.0, 2.0), (-2.0, -12.0)]
YARD = (22.0, 50.0)           # the yard: the site office, the dealer's plate
BUILD_PAD = (80.0, 20.0)
BUILD_PAD_RADIUS_M = 18.0
PAD_H = 0.0                   # the level the building pad is brought to
STAKE_RADIUS_M = 8.0          # the nine stakes stand this far from the pad's middle
HOLLOW = (80.0, 55.0)
HOLLOW_M = 1.0
HOLLOW_RADIUS_M = 8.0
HILLS = [((-150.0, -150.0), 10.0), ((160.0, -170.0), 12.0), ((150.0, 170.0), 9.0),
         ((-170.0, 150.0), 11.0)]
MATERIALS = ["grass", "gravel", "dirt"]
GROUND_RESISTANCE_MPA = 100.0
TREES = [("quercus-robur", 220), ("fagus-sylvatica", 200), ("betula-pendula", 140)]
# How many different trees a species has: each is generated once at the first open.
VARIANTS = 16
WOODS = [((-120.0, 110.0), 70.0), ((120.0, -120.0), 60.0), ((150.0, 120.0), 60.0),
         ((-140.0, -110.0), 50.0)]

# ---------------------------------------------------------------- the rules
JOBS = [
    {"id": "haul", "n": 1, "pay": 1200, "need": 6.0},
    {"id": "level", "n": 2, "pay": 900, "need": 9},
    {"id": "fill", "n": 3, "pay": 1800, "need": 20.0},
]
HAUL_M3 = 6.0                 # job 1: cubic metres dumped at the crusher
FILL_M3 = 20.0                # job 3: cubic metres dumped in the hollow
LEVEL_TOL_M = 0.12            # job 2: every stake's ground within this of the pad level
CRUSHER_REACH_M = 12.0        # loose gravel this near the marker is at the crusher
HOLLOW_REACH_M = 12.0         # ... and loose soil this near the hollow's marker in it

# The crane that sets a machine up again that lies over.
OVER_DEG = 30.0               # a machine that leans this far lies over: no ground here is so steep
CRANE_REACH_M = 12.0          # the player calls it for a machine this near
CRANE_S = 6.0                 # how long it takes to come
CRANE_PRICE = 150             # what it asks

# The excavator travels with its arm along its line: the HUD warns while it rolls otherwise.
ARM_OUT_DEG = 30.0            # the house this far off the machine's line, before or behind
ARM_OUT_MPS = (0.4, 0.2)      # the warning comes over the first speed and goes under the second

# What the scripts' sources are written with.
def rule_constants():
    return {
        "@CRUSHER_X@": f"{CRUSHER[0]:.1f}", "@CRUSHER_Z@": f"{CRUSHER[1]:.1f}",
        "@CRUSHER_R@": f"{CRUSHER_REACH_M:.1f}",
        "@HOLLOW_X@": f"{HOLLOW[0]:.1f}", "@HOLLOW_Z@": f"{HOLLOW[1]:.1f}",
        "@HOLLOW_R@": f"{HOLLOW_REACH_M:.1f}",
        "@PAD_H@": f"{PAD_H:.1f}",
        "@HAUL_M3@": f"{HAUL_M3:.1f}", "@FILL_M3@": f"{FILL_M3:.1f}",
        "@LEVEL_TOL@": f"{LEVEL_TOL_M:.2f}",
        "@CAP_EXCAVATOR@": f"{machines.EXCAVATOR_CAPACITY_M3:.1f}",
        "@PAY_HAUL@": str(JOBS[0]["pay"]), "@PAY_LEVEL@": str(JOBS[1]["pay"]),
        "@PAY_FILL@": str(JOBS[2]["pay"]),
        "@HD_PRICE@": str(machines.DUMPER_HD_PRICE),
        "@OVER_DEG@": f"{OVER_DEG:.1f}", "@CRANE_REACH@": f"{CRANE_REACH_M:.1f}",
        "@CRANE_PRICE@": str(CRANE_PRICE),
        "@ARM_OUT_DEG@": f"{ARM_OUT_DEG:.0f}",
        "@ARM_OUT_COS@": f"{math.cos(math.radians(ARM_OUT_DEG)):.3f}",
        "@ARM_OUT_STARTS@": f"{ARM_OUT_MPS[0]:.1f}", "@ARM_OUT_ENDS@": f"{ARM_OUT_MPS[1]:.1f}",
    }


# ---------------------------------------------------------------- the ground


def environment():
    """A working morning at the end of summer: a clear sky with a few clouds, a breeze from
    the south-west that moves the dust, enough light to see the ruts."""
    return {"date": "2026-09-17", "time_of_day_h": 9.6, "latitude_deg": 50.85,
            "longitude_deg": 4.35, "utc_offset_h": 2.0, "time_scale": 1.0,
            "wind_direction_deg": 240.0, "wind_speed_mps": 4.5, "cloud_cover": 0.4,
            "turbidity": 3.0, "exposure": 0.3, "rain": 0.0}


def terrain_command():
    """Level ground the edits shape: every height of the site is a number of this file."""
    return ("terrain.set", {"kind": "flat", "height_m": 0.0, "size_m": SIZE_M, "cell_m": CELL_M,
                           "material": "gravel"})


def ground_commands():
    """The pit, the stockpile, the pond, the pads, the hollow, the hills: edits of the level
    ground, then what it is made of."""
    out = [terrain_command()]
    out.append(("terrain.sculpt", {"op": "lower", "center": list(PIT), "radius_m": PIT_RADIUS_M,
                                   "strength_m": PIT_DEPTH_M, "falloff": PIT_FALLOFF}))
    out.append(("terrain.sculpt", {"op": "lower", "center": list(POND), "radius_m": 9.0,
                                   "strength_m": 1.2, "falloff": 0.5}))
    out.append(("terrain.sculpt", {"op": "flatten", "center": list(CRUSHER_PAD),
                                   "radius_m": CRUSHER_PAD_RADIUS_M, "height_m": PAD_LEVEL,
                                   "strength": 1.0, "falloff": 0.5}))
    out.append(("terrain.sculpt", {"op": "flatten", "center": list(BUILD_PAD),
                                   "radius_m": BUILD_PAD_RADIUS_M, "height_m": PAD_H,
                                   "strength": 1.0, "falloff": 0.5}))
    out.append(("terrain.sculpt", {"op": "lower", "center": list(HOLLOW),
                                   "radius_m": HOLLOW_RADIUS_M, "strength_m": HOLLOW_M,
                                   "falloff": 0.5}))
    out.append(("terrain.sculpt", {"op": "raise", "center": list(AGGREGATE), "radius_m": 8.0,
                                   "strength_m": 2.5, "falloff": 0.5}))
    for (cx, cz), height in HILLS:
        out.append(("terrain.sculpt", {"op": "raise", "center": [cx, cz], "radius_m": 90.0,
                                       "strength_m": height, "falloff": 1.0}))
    # The layers: grass everywhere, gravel on the pit floor, the pads and the yards, dirt on
    # the building site.
    out.append(("terrain.layers", {"layers": [
        {"name": "grass", "color": [0.36, 0.52, 0.24], "made_of": "grass"},
        {"name": "gravel", "color": [0.52, 0.49, 0.44], "made_of": "gravel"},
        {"name": "dirt", "color": [0.48, 0.37, 0.25], "made_of": "dirt"}]}))
    out += paint_commands()
    return out


def unit(x, z):
    """A direction of two parts, made one long."""
    length = math.hypot(x, z)
    return (x / length, z / length)


def wall_height(radius_m):
    """The pit's ground at a distance of its middle: the floor, the wall (a smooth step), the
    level ground."""
    if radius_m >= PIT_RADIUS_M:
        return 0.0
    if radius_m <= FLOOR_RADIUS_M:
        return -PIT_DEPTH_M
    t = (radius_m - FLOOR_RADIUS_M) / (PIT_RADIUS_M - FLOOR_RADIUS_M)
    return -PIT_DEPTH_M * (1.0 - t * t * (3.0 - 2.0 * t))


def wall_radius(height_m):
    """The distance from the middle where the wall is at `height_m` ([`wall_height`]'s
    other way round, by halving)."""
    low, high = FLOOR_RADIUS_M, PIT_RADIUS_M
    for _ in range(60):
        mid = 0.5 * (low + high)
        if wall_height(mid) < height_m:
            low = mid
        else:
            high = mid
    return 0.5 * (low + high)


def ring_points(turns, radius_from, radius_to):
    """One side of the ring road in straight pieces: every piece turns the same and drops
    the same, so its grade is the same (under a twelfth): its ends are where the wall is at
    that height."""
    out = []
    first, last = turns
    for k in range(ROAD_STEPS + 1):
        share = k / ROAD_STEPS
        angle = math.radians(first + (last - first) * share)
        radius = radius_from + (radius_to - radius_from) * share
        if 0 < k < ROAD_STEPS and min(radius_from, radius_to) <= FLOOR_RADIUS_M <= max(radius_from, radius_to):
            height = -PIT_DEPTH_M * (share if radius_from > radius_to else 1.0 - share)
            radius = wall_radius(height)
        out.append((round(PIT[0] + radius * math.cos(angle), 1),
                    round(PIT[1] + radius * math.sin(angle), 1)))
    return out


def unit(x, z):
    """A direction of two parts, made one long."""
    length = math.hypot(x, z)
    return (x / length, z / length)


def layout():
    """The ring road and the loading place on the pit's flat floor: the descent from the top
    of the wall to the floor, the climb back, and between them one leg over the floor (the
    climb's foot is `scoop`). A dumper comes down the descent and drives on into the floor
    to `load`, facing the way it came (`heading`), so it leaves forwards for the climb: a
    machine that cannot reverse needs no turn round. The excavator stands to the dumper's
    right facing the same way, its body `LOAD_REACH_M` to its left, and the stockpile
    `DIG_STAND_M` ahead of it: it digs ahead and swings a quarter turn left to load."""
    descent = ring_points(DESCENT_DEG, ROAD_TOP_M, ROAD_FOOT_M)
    climb = ring_points(CLIMB_DEG, ROAD_FOOT_M, ROAD_TOP_M)
    foot, scoop = descent[-1], climb[0]
    heading = unit(PIT[0] - foot[0], PIT[1] - foot[1])
    right = (-heading[1], heading[0])
    load = (foot[0] + LOAD_IN_M * heading[0], foot[1] + LOAD_IN_M * heading[1])
    body = (load[0] - machines.DUMPER_BODY_Z * heading[0],
            load[1] - machines.DUMPER_BODY_Z * heading[1])
    excavator = (body[0] + LOAD_REACH_M * right[0], body[1] + LOAD_REACH_M * right[1])
    stockpile = (round(excavator[0] + DIG_STAND_M * heading[0], 1),
                 round(excavator[1] + DIG_STAND_M * heading[1], 1))
    return {"descent": descent, "climb": climb, "scoop": scoop, "stockpile": stockpile,
            "load": (round(load[0], 2), round(load[1], 2)), "heading": heading,
            "excavator": (round(excavator[0], 2), round(excavator[1], 2))}


LAYOUT = layout()
STOCKPILE = LAYOUT["stockpile"]
SCOOP_AT = LAYOUT["scoop"]
LOAD_AT = LAYOUT["load"]
# The dumper's way out of the pit from where it is loaded (a bend clear of the stockpile,
# then the climb) and back in (the yard road, the descent, on to where it is loaded).
OUT_OF_PIT = [(-70.0, -56.0)]
INTO_PIT = [(4.0, 14.0), (-22.0, 2.0)]
PIT_LOOP = []
HAUL_ROAD = LAYOUT["descent"] + [SCOOP_AT]
CLIMB_ROAD = LAYOUT["climb"] + [(-2.0, -12.0)]


def circle(center, radius, count=16):
    return [[round(center[0] + radius * math.cos(2 * math.pi * k / count), 1),
             round(center[1] + radius * math.sin(2 * math.pi * k / count), 1)]
            for k in range(count)]


def paint_commands():
    """Gravel on the pit floor (round the stockpile and the scoop), the crusher pad, the
    yard and along the two roads; dirt on the building site."""
    out = []
    for center, radius in ((PIT, FLOOR_RADIUS_M - 3.0), (CRUSHER_PAD, 20.0), (YARD, 24.0)):
        out.append(("terrain.paint", {"layer": "gravel", "center": [round(center[0], 1),
                                                                    round(center[1], 1)],
                                      "radius_m": radius, "strength": 1.0, "falloff": 0.5}))
    for points, radius in ((HAUL_ROAD, 5.5), (CLIMB_ROAD, 5.5), (YARD_ROAD, 5.0)):
        for a, b in zip(points, points[1:]):
            length = math.dist(a, b)
            count = max(1, int(math.ceil(length / 3.0)))
            for k in range(count + 1):
                f = k / count
                out.append(("terrain.paint", {
                    "layer": "gravel",
                    "center": [round(a[0] + f * (b[0] - a[0]), 1), round(a[1] + f * (b[1] - a[1]), 1)],
                    "radius_m": radius, "strength": 1.0, "falloff": 0.25}))
    out.append(("terrain.paint", {"layer": "dirt", "center": [round(BUILD_PAD[0], 1),
                                                              round(BUILD_PAD[1], 1)],
                                  "radius_m": 17.0, "strength": 1.0, "falloff": 0.5}))
    out.append(("terrain.paint", {"layer": "dirt", "center": [round(HOLLOW[0], 1),
                                                              round(HOLLOW[1], 1)],
                                  "radius_m": 10.0, "strength": 1.0, "falloff": 0.5}))
    return out


def road_commands():
    """The haul road out of the pit (cut and fill into the slope, with ruts) and the yard's
    road from the crusher pad to the yard."""
    return [
        ("road.add", {"name": "Haul road down", "points": [[round(x, 1), round(z, 1)] for x, z in HAUL_ROAD],
                      "width_m": 8.0, "color": [0.50, 0.44, 0.36], "lift_m": 0.06,
                      "flatten": {"shoulder_m": 4.0},
                      "ruts": {"depth_m": 0.05, "width_m": 0.7}}),
        ("road.add", {"name": "Haul road up", "points": [[round(x, 1), round(z, 1)] for x, z in CLIMB_ROAD],
                      "width_m": 8.0, "color": [0.50, 0.44, 0.36], "lift_m": 0.06,
                      "flatten": {"shoulder_m": 4.0},
                      "ruts": {"depth_m": 0.05, "width_m": 0.7}}),
        ("road.add", {"name": "Yard road", "points": [[round(x, 1), round(z, 1)] for x, z in YARD_ROAD],
                      "width_m": 7.0, "color": [0.50, 0.44, 0.36], "lift_m": 0.06,
                      "ruts": {"depth_m": 0.04, "width_m": 0.6}}),
        ("water.add", {"name": "Pond", "level_m": -PIT_DEPTH_M - 0.6, "outline": circle(POND, 8.0)}),
    ]


def stake_points():
    """The middle of the building pad and eight points round it: where the nine stakes
    stand and the levelling is judged."""
    points = [list(BUILD_PAD)]
    for k in range(8):
        angle = k * math.pi / 4.0
        points.append([round(BUILD_PAD[0] + STAKE_RADIUS_M * math.cos(angle), 2),
                       round(BUILD_PAD[1] + STAKE_RADIUS_M * math.sin(angle), 2)])
    return points


def plant_commands():
    """The crusher plant (a hopper, a house and a conveyor up to the pile of aggregate),
    the site office, the fuel tank, cones and the dealer's plate: boxes and cylinders that
    stand on the ground and collide."""
    hx, hz = HOPPER_AT
    out = []
    out.append(("entity.add", {"name": "Hopper", "at": [hx, hz], "components": [
        {"type": "shape", "kind": "box", "size": [7.0, 4.5, 6.0], "color": [0.42, 0.43, 0.45]}]}))
    out.append(("entity.add", {"name": "Crusher house", "at": [hx + 9.0, hz - 2.0], "components": [
        {"type": "shape", "kind": "box", "size": [6.0, 7.0, 6.0], "color": [0.60, 0.58, 0.54]}]}))
    # The conveyor: a long box rising from the house towards the pile of aggregate.
    dx, dz = AGGREGATE[0] - (hx + 9.0), AGGREGATE[1] - (hz - 2.0)
    length = math.hypot(dx, dz)
    yaw = math.degrees(math.atan2(dx, -dz))
    out.append(("entity.add", {"name": "Conveyor", "at": [hx + 9.0, hz - 2.0], "offset_m": 6.0,
                               "rotation_y_deg": round(yaw, 2), "pitch_deg": -18.0, "components": [
        {"type": "shape", "kind": "box", "size": [1.4, 0.8, round(length, 2)],
         "color": [0.30, 0.30, 0.32]}]}))
    # The yard: the site office, a fuel tank, a row of cones and the dealer's plate.
    out.append(("entity.add", {"name": "Site office", "at": [12.0, 62.0], "components": [
        {"type": "shape", "kind": "box", "size": [6.0, 3.0, 3.0], "color": [0.86, 0.84, 0.78]}]}))
    out.append(("entity.add", {"name": "Fuel tank", "at": [6.0, 56.0], "components": [
        {"type": "shape", "kind": "cylinder", "size": [2.4, 3.0, 2.4], "color": [0.20, 0.22, 0.26]}]}))
    for k in range(6):
        out.append(("entity.add", {"name": f"Cone {k + 1}", "at": [8.0, 44.0 + 3.0 * k],
                                   "components": [{"type": "shape", "kind": "cylinder",
                                                   "size": [0.5, 0.9, 0.5],
                                                   "color": [0.95, 0.45, 0.08]}]}))
    out.append(("entity.add", {"name": "Dealer plate", "at": [31.0, 67.0], "components": [
        {"type": "shape", "kind": "box", "size": [4.0, 1.6, 0.2], "color": [0.95, 0.80, 0.20]}]}))
    out.append(("entity.add", {"name": "Dealer post left", "at": [29.4, 67.1], "components": [
        {"type": "shape", "kind": "cylinder", "size": [0.14, 2.2, 0.14], "color": [0.4, 0.4, 0.4]}]}))
    out.append(("entity.add", {"name": "Dealer post right", "at": [32.6, 67.1], "components": [
        {"type": "shape", "kind": "cylinder", "size": [0.14, 2.2, 0.14], "color": [0.4, 0.4, 0.4]}]}))
    # The nine stakes of the building pad: a metre and a half of a pale post each.
    for k, (x, z) in enumerate(stake_points()):
        out.append(("entity.add", {"name": f"Stake {k + 1}", "at": [x, z], "components": [
            {"type": "shape", "kind": "cylinder", "size": [0.12, 1.5, 0.12], "solid": False,
             "color": [0.96, 0.92, 0.30]},
            {"type": "tags", "tags": ["stake"]}]}))
    return out


def yaw_of(dx, dz):
    """The yaw, degrees, whose forward points along `(dx, dz)` (`gamecraft_math::yaw_of`)."""
    return math.degrees(math.atan2(-dx, -dz))


def turned(yaw_deg, x, z):
    """A point of a machine's own frame turned by its yaw (forward -Z, `entity.add`'s
    `rotation_y_deg`), in the world's axes."""
    t = math.radians(yaw_deg)
    return (x * math.cos(t) + z * math.sin(t), -x * math.sin(t) + z * math.cos(t))


def placements():
    """Where each machine stands and which way it faces, `{name: (x, z, yaw_deg)}`: the
    excavator and the dumper at the loading place (`layout`), the dozer west of the
    building pad facing it, the better dumper on the dealer's plate in the yard."""
    hx, hz = LAYOUT["heading"]
    yaw = round(yaw_of(hx, hz), 2)
    ex, ez = LAYOUT["excavator"]
    lx, lz = LOAD_AT
    return {"Excavator": (ex, ez, yaw), "Dumper": (lx, lz, yaw),
            "Dozer": (BUILD_PAD[0] - 20.0, BUILD_PAD[1], round(yaw_of(1.0, 0.0), 2)),
            "Dumper HD": (31.0, 61.0, 0.0)}


def machine_commands():
    """The machines where they work (`placements`), each a vehicle with the parts its
    joints hang on it and the seat that drives them; the player beside the excavator's cab (the
    engine's mannequin, the pack's model)."""
    out = []
    where = placements()
    for make in machines.MACHINES.values():
        entity, children = make()
        name = entity["name"]
        x, z, yaw = where[name]
        out.append(("entity.add", {"name": name, "at": [x, z], "offset_m": entity["base_m"],
                                   "rotation_y_deg": yaw, "components": entity["components"]}))
        for child in children:
            # A child without a name (the look) is added nameless.
            params = {k: v for k, v in child.items() if v != ""}
            out.append(("entity.add", params))
        for piece in entity.get("parts", []):
            lx, ly, lz = piece["local"]
            dx, dz = turned(yaw, lx, lz)
            out.append(("entity.add", {"name": piece["name"], "at": [round(x + dx, 3), round(z + dz, 3)],
                                       "offset_m": round(entity["base_m"] + ly, 3),
                                       "rotation_y_deg": yaw, "components": piece["components"]}))
            for child in piece["children"]:
                params = {k: v for k, v in child.items() if v != ""}
                params["parent"] = piece["name"]
                out.append(("entity.add", params))
            out.append(("joint.add", dict(piece["joint"], entity=piece["name"])))
            if piece["tool"]:
                out.append(("tool.add", dict(piece["tool"], entity=piece["name"])))
        if entity.get("controls"):
            seats = [dict(seat_of, controls=[{"actuator": a, "axis": axis}
                                              for a, axis in entity["controls"]])
                     for seat_of in entity_seats(entity)]
            out.append(("vehicle.set", {"entity": name, "seats": seats}))
    ex, ez, e_yaw = where["Excavator"]
    px, pz = turned(e_yaw, -1.9, -1.0)   # beside the cab, between the machine and the dumper
    out.append(("entity.add", {"name": "Player", "at": [round(ex + px, 2), round(ez + pz, 2)],
                               "offset_m": 0.02, "rotation_y_deg": e_yaw, "components": [
        {"type": "character", "height_m": 1.8, "radius_m": 0.3, "eye_height_m": 1.65},
        {"type": "model", "asset": "characters/mannequin.glb", "collider": "none"},
        {"type": "tags", "tags": ["player"]}]}))
    return out


def entity_seats(entity):
    """The seats of a machine's vehicle component."""
    for component in entity["components"]:
        if component.get("type") == "vehicle":
            return component["seats"]
    return []


def marker_commands():
    """The markers the rules measure from: the stockpile's foot, the crusher's dump, the
    hollow and the building pad. Entities of no shape, found by name."""
    out = []
    for name, at in (("Stockpile", STOCKPILE), ("Crusher", CRUSHER), ("Hollow", HOLLOW),
                     ("Pad", BUILD_PAD)):
        out.append(("entity.add", {"name": name, "at": [round(at[0], 1), round(at[1], 1)],
                                   "components": [{"type": "tags", "tags": ["marker"]}]}))
    return out


def scatter_commands():
    """The woods on the far sides (the engine's plants, each on a solid trunk a machine
    cannot drive through) and rocks scattered over the site, clear of its working places."""
    exclude = [{"center": [round(x, 1), round(z, 1)], "radius_m": r} for (x, z), r in (
        (PIT, 78.0), (CRUSHER_PAD, 34.0), (YARD, 36.0), (BUILD_PAD, 32.0), (HOLLOW, 16.0),
        (AGGREGATE, 14.0))]
    commands = []
    for species, count in TREES:
        share = max(1, count // len(WOODS))
        for k, (center, radius) in enumerate(WOODS):
            template = [
                {"type": "plant", "species": species, "seed": 1, "growth": 0.85},
                {"type": "shape", "kind": "box", "size": [0.6, 3.0, 0.6], "solid": True,
                 "visible": False},
            ]
            commands.append(("entity.scatter", {
                "count": share, "components": template, "seed": 5 + len(commands),
                "name": "Tree", "center": [center[0], center[1]], "radius_m": radius,
                "exclude": exclude, "min_distance_m": 5.0, "max_slope_deg": 30.0,
                "scale_range": [0.8, 1.3], "variants": VARIANTS}))
    rock = [{"type": "shape", "kind": "box", "size": [1.1, 0.6, 0.9], "color": [0.47, 0.46, 0.44],
             "solid": False}]
    commands.append(("entity.scatter", {
        "count": 70, "components": rock, "seed": 31, "name": "Rock", "exclude": exclude,
        "min_distance_m": 8.0, "max_slope_deg": 25.0, "scale_range": [0.5, 1.5]}))
    return commands


def soil_commands():
    """The loose soil of the site (`docs/design/soil.md`): the stockpile, a heap of gravel on
    the pit's floor that the excavator digs, and the heaps of spoil at three stakes of the
    building pad that the dozer pushes off it. Spoil is this site's own soil, an earth that cuts easily: a dozer's
    blade pushes a ridge of it where the engine's earth (2 MPa) stops the machine. The pit's
    gravel, loose or in the floor, cuts as a broken gravel bank does (`GRAVEL_CUT_MPA`): the
    engine's gravel is crushed stone the bucket cannot break."""
    out = [("soil.define", {"name": SPOIL, "density_kg_m3": 1500.0, "repose_deg": 35.0,
                            "cut_resistance_mpa": SPOIL_CUT_MPA, "layer": "dirt"}),
           ("soil.define", {"name": "gravel", "cut_resistance_mpa": GRAVEL_CUT_MPA}),
           ("soil.define", {"name": STOCKPILE_SOIL, "density_kg_m3": 1700.0, "repose_deg": 38.0,
                            "cut_resistance_mpa": STOCKPILE_CUT_MPA, "layer": "gravel"}),
           ("soil.put", {"at": list(STOCKPILE), "volume_m3": STOCKPILE_M3, "soil": STOCKPILE_SOIL,
                         "spread_m": STOCKPILE_SPREAD_M, "falloff": STOCKPILE_FALLOFF})]
    stakes = stake_points()
    for k in PAD_HEAPED:
        x, z = stakes[k]
        out.append(("soil.put", {"at": [x, z], "volume_m3": PAD_HEAP_M3, "soil": SPOIL,
                                 "box_m": [PAD_HEAP_BOX_M, PAD_HEAP_BOX_M]}))
    return out


def world_commands():
    """The site, in the order the commands build it."""
    out = [("environment.set", environment()),
           ("physics.set", {"layers": [machines.MACHINE_LAYER]})]
    out += [("material.set", {"name": name, "resistance_mpa": GROUND_RESISTANCE_MPA})
            for name in MATERIALS]
    out += ground_commands()
    out += road_commands()
    out += plant_commands()
    out += scatter_commands()
    # The machines stand on the ground as it is before the soil is heaped on it: every part is
    # placed over the ground under its own middle, and the excavator's arm reaches out over the
    # stockpile, whose heap lifted it up to 0.7 m off its pins (2026-12-24).
    out += machine_commands()
    out += soil_commands()
    out += marker_commands()
    out.append(("camera.set", {"mode": "fixed", "position": [62.0, 40.0, 98.0],
                               "look_at": [2.0, 0.0, 12.0], "fov_deg": 60.0}))
    out.append(("view.set", {"start": "third_person", "third_person": True}))
    return out


# ---------------------------------------------------------------- the rules

def stake_vars():
    """The stakes' places as variables: the levelling reads them."""
    out = []
    for k, (x, z) in enumerate(stake_points()):
        out.append(("var.set", {"name": f"stake{k + 1}_x", "value": float(x)}))
        out.append(("var.set", {"name": f"stake{k + 1}_z", "value": float(z)}))
    return out


def rule_commands():
    """The state of the game, its objectives, the stakes' places and the scripts."""
    out = []
    for name, value in (("phase", 0), ("screen", 0), ("begun", 0), ("job", 0), ("pick", 0),
                        ("quit", 0), ("buy", 0), ("open_jobs", 0), ("open_shop", 0),
                        ("cash", 0), ("owned_hd", 0), ("hauled_m3", 0.0), ("filled_m3", 0.0),
                        ("level_ok", 0), ("job1_done", 0), ("job2_done", 0), ("job3_done", 0),
                        ("jobs_done", 0), ("kind", 0), ("load_m3", 0.0), ("fill_pct", 0),
                        ("tip_deg", 0), ("blade_cm", 0), ("hint", 0), ("last_pay", 0),
                        ("shop_refused", 0), ("crane", 0), ("arm_out", 0)):
        out.append(("var.set", {"name": name, "value": value}))
    # The job last paid, as its id: the paid and done cards take their colour from it (a
    # card's tint is named by a text variable: a number names no colour).
    out.append(("var.set", {"name": "machine", "value": ""}))
    out.append(("var.set", {"name": "over", "value": ""}))
    out.append(("var.set", {"name": "crane_for", "value": ""}))
    out.append(("var.set", {"name": "paid_job", "value": ""}))
    out += stake_vars()
    out.append(("sound.set", {}))
    for job in JOBS:
        out.append(("objective.add", {"id": job["id"], "title": objective_title(job["id"])}))
    out.append(("timer.add", {"id": "crane", "duration_s": CRANE_S}))
    for sid, when, name in (
            ("start", {"event": "var", "name": "phase"}, "start.rhai"),
            ("seated", {"event": "entered", "who": "tag:player"}, "seated.rhai"),
            ("left", {"event": "exited", "who": "tag:player"}, "left.rhai"),
            ("jobs-key", {"event": "action", "name": "jobs", "on": True}, "jobs_key.rhai"),
            ("shop-key", {"event": "action", "name": "shop", "on": True}, "shop_key.rhai"),
            ("crane-key", {"event": "action", "name": "crane", "on": True}, "crane_key.rhai"),
            ("crane", {"event": "timer", "timer": "crane"}, "crane.rhai"),
            ("crane-paid", {"event": "var", "name": "crane"}, "crane_paid.rhai"),
            ("pick", {"event": "var", "name": "pick"}, "pick.rhai"),
            ("quit-job", {"event": "var", "name": "quit"}, "quit.rhai"),
            ("buy", {"event": "var", "name": "buy"}, "buy.rhai"),
            ("open-jobs", {"event": "var", "name": "open_jobs"}, "open_jobs.rhai"),
            ("open-shop", {"event": "var", "name": "open_shop"}, "open_shop.rhai"),
            ("tick", {"event": "tick", "period_ticks": 6}, "tick.rhai"),
            ("judge", {"event": "tick", "period_ticks": 6}, "judge.rhai"),
            ("arm-out", {"event": "tick", "period_ticks": 6}, "arm_out.rhai")):
        out.append(("script.add", {"id": sid, "when": when, "source": script_source(name)}))
    return out


def objective_title(job_id):
    return {"haul": f"Haul {HAUL_M3:g} m3 of gravel to the crusher",
            "level": f"Level the building pad round the nine stakes (within {LEVEL_TOL_M:g} m)",
            "fill": f"Fill the hollow at the building site with {FILL_M3:g} m3"}[job_id]


def script_source(name):
    """A script's source with the constants of the site written into it."""
    import os
    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, "rules", name), encoding="utf-8") as source:
        text = source.read()
    for key, value in rule_constants().items():
        text = text.replace(key, value)
    return text


def all_commands():
    """Everything, as `[command, params]` pairs: the site and the rules."""
    return world_commands() + rule_commands()
