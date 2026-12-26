"""The world of the Ridgeback Run course, as commands: the ground, the track, the gates and
the car. tools/generate.py writes them to build.json; the other tools build the same world to
look at it and to drive it.

Everything here is fixed: the same code gives the same world, so the committed world is what
the generator builds (AGENTS.md rule 2).
"""

import json
import math
import os

import car
import terrain

# ---------------------------------------------------------------- the ground and the track
MATERIALS = ["grass", "gravel", "mud"]

TRACK_WIDTH = 7.0        # the road's width, metres
SHOULDER = 6.0          # how far the levelled ground blends back into the terrain
GATE_COUNT = 8           # checkpoints between the start and the finish
GATE_RADIUS = 9.0        # how near the car must pass a gate's centre to take it
SPAWN_CLEARANCE = 0.33  # the entity's origin over the ground: the wheels just touch

# The course, a loop: a flat meadow in the south-west, down into the basin at the centre of
# the world (the mud, the ford), up its north-east side to the broad ridge in the east, north
# over its top and the jump, back west through the wood, and south down the meadow's west side
# to the start. Waypoints in world metres `[x, z]` (x east, z south); the smooth track through
# them is sampled every few metres.
WAYPOINTS = [
    (-160.0, 80.0),     # 0 the start: the meadow, heading east
    (-120.0, 84.0),     # 1
    (-84.0, 72.0),      # 2 down towards the basin
    (-62.0, 52.0),      # 3
    (-52.0, 20.0),      # 4 the hollow
    (-36.0, -16.0),     # 5 the mud
    (-16.0, -50.0),     # 6
    (6.0, -86.0),       # 7 the ford: the bottom of the basin
    (36.0, -108.0),     # 8 out of the basin
    (70.0, -114.0),     # 9
    (100.0, -100.0),    # 10 the climb to the ridge
    (130.0, -76.0),     # 11
    (160.0, -62.0),     # 12
    (186.0, -64.0),     # 13 the top of the ridge
    (202.0, -90.0),     # 14 north along the ridge
    (204.0, -126.0),    # 15
    (202.0, -186.0),    # 16 the landing of the jump
    (176.0, -214.0),    # 17 the forest track
    (140.0, -210.0),    # 18
    (104.0, -194.0),    # 19
    (68.0, -178.0),     # 20
    (30.0, -182.0),     # 21
    (-8.0, -184.0),     # 22
    (-46.0, -170.0),    # 23
    (-82.0, -154.0),    # 24 out of the wood
    (-114.0, -138.0),   # 25
    (-140.0, -110.0),   # 26
    (-150.0, -74.0),    # 27
    (-166.0, -36.0),    # 28
    (-182.0, 6.0),      # 29
    (-184.0, 46.0),     # 30
    (-176.0, 74.0),     # 31
    (-166.0, 84.0),     # 32 the finish, beside the start
]
# Where the jump is: the road stops at the take-off and starts again at the landing; the
# ground in between is lowered into a bowl, so the road ends on a lip the car leaves at speed
# and lands on the bowl's far side, which climbs to the landing.
JUMP_TAKEOFF = (204.0, -112.0)
JUMP_LANDING = (202.0, -182.0)
JUMP_DIP = (204.0, -138.0)
JUMP_DIP_M = 4.0                # how deep
JUMP_DIP_RADIUS = 30.0
# The hollow, where the track is mud: from waypoint 5 to waypoint 8, so the mud begins where
# the ground is already steep and ends where the climb out of the basin begins.
MUD_WAYPOINTS = (5, 8)
# The ford: water stands in the bottom of the basin over the lowest stretch of the track
# (tools/drive.py --probe measured the track there at -11.9 m).
WATER_LEVEL = -11.4
FORD_CENTRE = (0.0, -74.0)
# The wood: trees scattered round the forest track (waypoints 17 to 24), clear of the road.
FOREST = {"center": [40.0, -200.0], "radius_m": 90.0}
# The species of the plant library and how many of each: a wood of oak and beech with birches
# along its edge.
TREES = [("quercus-robur", 260), ("fagus-sylvatica", 240), ("betula-pendula", 160)]
# How many different trees a species has: each is generated once at the first open.
VARIANTS = 16

SAMPLE_M = 3.0           # the track's points are this far apart


# What a round leaves behind per metre of its path through the course's ground materials: that
# of packed earth, so a name a pack gives its ground for the tyres' sake stops a round as the
# ground always did.
GROUND_RESISTANCE_MPA = 100.0


def material_commands():
    """The ground's materials, each with the engine's own surface (grip, rolling resistance
    and, for mud, soft ground): a new world has none."""
    return [("material.set", {"name": name, "resistance_mpa": GROUND_RESISTANCE_MPA})
            for name in MATERIALS]


def terrain_command():
    return ("terrain.set", terrain.terrain())


# ---------------------------------------------------------------- the track


def catmull_rom(points, step):
    """The curve through `points` (a smooth spline, each segment a cubic with its neighbours'
    tangents), sampled about every `step` metres: a list of `[x, z]`."""
    out = []

    def point(p0, p1, p2, p3, t):
        t2, t3 = t * t, t * t * t
        return [0.5 * ((2 * p1[k]) + (-p0[k] + p2[k]) * t + (2 * p0[k] - 5 * p1[k] + 4 * p2[k]
                                            - p3[k]) * t2 + (-p0[k] + 3 * p1[k] - 3 * p2[k]
                                                            + p3[k]) * t3) for k in range(2)]

    n = len(points)
    for i in range(n - 1):
        p0, p1, p2, p3 = (points[max(i - 1, 0)], points[i], points[i + 1], points[min(i + 2, n - 1)])
        length = math.dist(p1, p2)
        count = max(2, int(math.ceil(length / step)))
        for j in range(count):
            out.append(point(p0, p1, p2, p3, j / count))
    out.append(list(points[-1]))
    return out


class Track:
    """The sampled centre line, with the distance along it of every sample."""

    def __init__(self, waypoints=WAYPOINTS, step=SAMPLE_M):
        self.waypoints = [list(w) for w in waypoints]
        self.points = catmull_rom(waypoints, step)
        self.s = [0.0]
        for a, b in zip(self.points, self.points[1:]):
            self.s.append(self.s[-1] + math.dist(a, b))
        self.length = self.s[-1]

    def at(self, distance):
        """The point `distance` metres along the track, and the track's direction there (its
        heading in degrees: 0 north, towards -z; positive to the left, towards -x)."""
        distance = min(max(distance, 0.0), self.length)
        i = 0
        while i < len(self.s) - 2 and self.s[i + 1] < distance:
            i += 1
        a, b = self.points[i], self.points[i + 1]
        span = self.s[i + 1] - self.s[i]
        f = (distance - self.s[i]) / span if span > 0 else 0.0
        dx, dz = b[0] - a[0], b[1] - a[1]
        heading = math.degrees(math.atan2(-dx, -dz))
        return [a[0] + f * dx, a[1] + f * dz], heading

    def waypoint(self, index):
        """The sample of the track nearest waypoint `index`, and its distance along."""
        wx, wz = self.waypoints[index]
        i = min(range(len(self.points)),
                key=lambda k: (self.points[k][0] - wx) ** 2 + (self.points[k][1] - wz) ** 2)
        return self.points[i], self.s[i]

    def between_waypoints(self, points, first, last):
        """The points that lie between waypoint `first` and waypoint `last` (by their
        distance along the track)."""
        _, s0 = self.waypoint(first)
        _, s1 = self.waypoint(last)
        return [p for p, s in zip(self.points, self.s) if s0 <= s <= s1]

    def nearest(self, x, z, start=0):
        """The index of the sample nearest to (x, z), searching from `start` on."""
        best, best_d = start, float("inf")
        for i in range(start, len(self.points)):
            d = (self.points[i][0] - x) ** 2 + (self.points[i][1] - z) ** 2
            if d < best_d:
                best, best_d = i, d
        return best


def between(point, a, b):
    """How far `point` lies along the line from `a` to `b`: 0 at `a`, 1 at `b`; and how far
    it stands from that line, in metres."""
    vx, vz = b[0] - a[0], b[1] - a[1]
    along = ((point[0] - a[0]) * vx + (point[1] - a[1]) * vz) / (vx * vx + vz * vz)
    side = math.hypot(point[0] - a[0] - along * vx, point[1] - a[1] - along * vz)
    return along, side


def on_stretch(point, a, b, before=0.0, after=1.0, wide=25.0):
    """Whether `point` is on the way from waypoint `a` to waypoint `b` (by how far it lies
    along the line between them, with a little margin either way) and near that line."""
    along, side = between(point, a, b)
    return -before <= along <= 1.0 + after and side <= wide


def road_pieces(track):
    """The centre line in pieces the road is laid in: everything up to the take-off of the
    jump, and from the landing on. The piece is cut at the sample nearest the given point."""
    def index_near(target):
        return min(range(len(track.points)),
                   key=lambda i: (track.points[i][0] - target[0]) ** 2
                   + (track.points[i][1] - target[1]) ** 2)

    takeoff, landing = index_near(JUMP_TAKEOFF), index_near(JUMP_LANDING)
    return [track.points[:takeoff + 1], track.points[landing:]]


def track_commands(track, dip=None):
    """The levelled track, what it is made of, the hollow's mud, the ford's water and the
    dip of the jump (`dip`: centre, radius, depth and falloff of the lowering, the generator's
    by default; `False`: none, for tools/drive.py to try shapes of it)."""
    out = []
    for i, piece in enumerate(road_pieces(track)):
        out.append(("road.add", {
            "name": "Ridge course" if i == 0 else "Ridge course, after the jump",
            "points": [[round(p[0], 2), round(p[1], 2)] for p in piece],
            "width_m": TRACK_WIDTH, "color": [0.50, 0.39, 0.25], "lift_m": 0.08,
            "flatten": {"shoulder_m": SHOULDER},
            "ruts": {"depth_m": 0.06, "width_m": 0.6}}))
    # The ground's layers. The first covers whatever nothing else paints (the meadow: grass);
    # the track is dirt where the road lies (the paint is under the road's own surface) and
    # the hollow is mud, wider than the road so there is no way round it on firm ground.
    out.append(("terrain.layers", {"layers": [
        {"name": "grass", "color": [0.36, 0.52, 0.24], "made_of": "grass"},
        {"name": "track", "color": [0.52, 0.40, 0.26], "made_of": "gravel"},
        {"name": "mud", "color": [0.33, 0.25, 0.16], "made_of": "mud"}]}))
    # The whole line is dirt, the bowl of the jump included (there the road's own surface is
    # missing, so the paint is what the driver sees): painted every sample (3 m) with a short
    # falloff, a little wider than the road, so a wheel at the road's edge finds the same
    # ground as one on its centre (tools/drive.py --check measures it across the width).
    radius = TRACK_WIDTH / 2 + 1.25
    for p in track.points:
        out.append(("terrain.paint", {"layer": "track", "center": [round(p[0], 1), round(p[1], 1)],
                                      "radius_m": radius, "strength": 1.0, "falloff": 0.25}))
    # The mud of the hollow, wider than the road so there is no way round it on firm ground.
    for p in track.between_waypoints(track.points, *MUD_WAYPOINTS)[::3]:
        out.append(("terrain.paint", {"layer": "mud", "center": [round(p[0], 1), round(p[1], 1)],
                                      "radius_m": 16.0, "strength": 1.0}))
    dip = (JUMP_DIP, JUMP_DIP_RADIUS, JUMP_DIP_M, 0.5) if dip is None else dip
    if dip:
        (cx, cz), radius, depth, falloff = dip
        out.append(("terrain.sculpt", {"op": "lower", "center": [cx, cz], "radius_m": radius,
                                       "strength_m": depth, "falloff": falloff}))
    out.append(("water.add", {"name": "Ford", "level_m": WATER_LEVEL, "outline": ford_outline()}))
    return out


def ford_outline():
    """The water of the ford: a pool in the bottom of the basin, round the lowest stretch of
    the track."""
    cx, cz = FORD_CENTRE
    return [[round(cx + 52.0 * math.cos(2 * math.pi * k / 14), 1),
             round(cz + 44.0 * math.sin(2 * math.pi * k / 14), 1)] for k in range(14)]


def forest_command(track):
    """The trees of the forest track: a solid trunk under each, so a car cannot drive through
    it; nothing within reach of the road."""
    # No tree within 10 m of the road, anywhere the wood's circle reaches it: at most 256
    # circles, so one every second sample of the track.
    exclude = [{"center": [round(p[0], 1), round(p[1], 1)], "radius_m": 10.0}
               for p in track.points[::2]]
    commands = []
    for species, count in TREES:
        template = [
            {"type": "plant", "species": species, "seed": 1, "growth": 0.85},
            # The trunk the physics meets: 3 m of a 0.6 m post under the crown, not drawn.
            {"type": "shape", "kind": "box", "size": [0.6, 3.0, 0.6], "solid": True, "visible": False},
        ]
        commands.append(("entity.scatter", {
            "count": count, "components": template, "seed": 5 + len(commands), "name": "Tree",
            "center": FOREST["center"], "radius_m": FOREST["radius_m"], "exclude": exclude,
            "min_distance_m": 5.0, "max_slope_deg": 30.0, "scale_range": [0.8, 1.3],
            "variants": VARIANTS}))
    return commands


# ---------------------------------------------------------------- the gates


def gate_distances(track):
    """Where the gates stand: evenly along the track, the first a ninth of the way."""
    return [track.length * (k + 1) / (GATE_COUNT + 1) for k in range(GATE_COUNT)]


def gate_commands(track):
    """The start arch, eight gates and the finish arch: two poles with a banner over the
    road, and at each gate a marker on the ground that the rules measure the car from."""
    out = []

    def arch(name, point, heading, colour, marker):
        dx, dz = math.sin(math.radians(heading)), -math.cos(math.radians(heading))
        # To the car's left of the track: the axle, +x in its own frame turned by the heading.
        lx, lz = math.cos(math.radians(heading)), math.sin(math.radians(heading))
        half = TRACK_WIDTH / 2 + 0.8
        for side, sign in (("left", 1), ("right", -1)):
            out.append(("entity.add", {
                "name": f"{name} {side} pole",
                "at": [round(point[0] + sign * half * lx, 2), round(point[1] + sign * half * lz, 2)],
                "components": [{"type": "shape", "kind": "cylinder", "size": [0.28, 3.4, 0.28],
                                "color": [0.92, 0.92, 0.90], "solid": False}]}))
        out.append(("entity.add", {
            "name": f"{name} banner", "at": [round(point[0], 2), round(point[1], 2)],
            "offset_m": 3.1, "rotation_y_deg": round(heading, 3),
            "components": [{"type": "shape", "kind": "box", "size": [TRACK_WIDTH + 2.2, 0.6, 0.16],
                            "color": colour, "solid": False}]}))
        if marker:
            out.append(("entity.add", {
                "name": name, "at": [round(point[0], 2), round(point[1], 2)],
                "components": [{"type": "tags", "tags": ["gate"]}]}))
        return dx, dz

    start, heading = track.at(0.0)
    arch("Start", start, heading, [0.95, 0.80, 0.20], marker=False)
    for k, distance in enumerate(gate_distances(track)):
        point, heading = track.at(distance)
        arch(f"Gate {k + 1}", point, heading, [0.95, 0.95, 0.95], marker=True)
    finish, heading = track.at(track.length)
    arch("Finish", finish, heading, [0.95, 0.80, 0.20], marker=True)
    return out


# ---------------------------------------------------------------- the car and its driver


def spawn(track):
    """Where the car starts: on the track, a little before the start arch, and its heading."""
    point, heading = track.at(6.0)
    return point, heading


def car_commands(track):
    point, heading = spawn(track)
    return [
        ("entity.add", {"name": "Car", "at": [round(point[0], 2), round(point[1], 2)],
                        "offset_m": SPAWN_CLEARANCE, "rotation_y_deg": round(heading, 3),
                        "components": car.components()}),
        # The driver: a character without a model and not drawn (`visible: false`): the engine
        # has no pose for a seated character (design/physics.md, *Seats*), and the car is what
        # the player sees. It stands beside the car; the rules seat it when the race starts.
        ("entity.add", {"name": "Driver", "at": [round(point[0] + 2.4, 2), round(point[1], 2)],
                        "offset_m": 0.02, "components": [
                            {"type": "character", "height_m": 1.8, "radius_m": 0.3,
                             "eye_height_m": 1.6, "visible": False},
                            {"type": "tags", "tags": ["player"]}]}),
    ]


def world_commands(track=None, dip=None):
    """The whole world, in the order the commands build it (the rules come after)."""
    track = track or Track()
    out = [("environment.set", environment())]
    out += material_commands()
    out.append(terrain_command())
    out += track_commands(track, dip)
    out += forest_command(track)
    out += gate_commands(track)
    out += car_commands(track)
    return out


def environment():
    """A bright afternoon at the end of summer: enough light to see the ruts, a breeze that
    moves the grass."""
    return {"date": "2026-08-22", "time_of_day_h": 15.4, "latitude_deg": 50.8, "longitude_deg": 4.4,
            "utc_offset_h": 2.0, "time_scale": 1.0, "wind_direction_deg": 270.0,
            "wind_speed_mps": 3.0, "cloud_cover": 0.25, "turbidity": 3.2, "exposure": 0.9,
            "rain": 0.0}


# ---------------------------------------------------------------- the rules of the race

LIMIT_S = 240            # the race is lost when the clock runs out
PENALTY_S = 10           # a missed gate, a reset: seconds added to the time
ROLLED_DEG = 100.0       # further than this from upright, the car is on its roof or side
ROLLED_TICKS = 600       # for this long (10 s) without a reset: the race is lost
RESET_BACK_M = 14.0      # a reset puts the car this far before the gate it is taking again
RESET_CLEARANCE = SPAWN_CLEARANCE + 0.06   # ... a little more air under its wheels: the road
                                           # under four wheels is never one plane
CAMERA = {"offset": [0.0, 2.0, 8.0], "follow_height_m": 0.8}       # behind and above the car


def rule_constants():
    """What the scripts' sources are written with."""
    return {
        "@GATE_COUNT@": str(GATE_COUNT),
        "@GATE_RADIUS@": f"{GATE_RADIUS:.1f}",
        "@PENALTY_S@": f"{PENALTY_S:.1f}",
        "@ROLLED_DEG@": f"{ROLLED_DEG:.1f}",
        "@ROLLED_TICKS@": str(ROLLED_TICKS),
        "@RESET_CLEARANCE@": f"{RESET_CLEARANCE}",
    }


def script_sources():
    """The scripts of the rules, their sources read from tools/rules and written with the
    constants of the course: `(id, when, source)`."""
    here = os.path.dirname(os.path.abspath(__file__))
    out = []
    for sid, when, name in (
            ("race", {"event": "var", "name": "phase"}, "race.rhai"),
            ("clock", {"event": "tick", "period_ticks": 6}, "clock.rhai"),
            ("gates", {"event": "tick", "period_ticks": 6}, "gates.rhai"),
            # Only the press: the event also comes when the key is let go.
            ("reset", {"event": "action", "name": "reset", "on": True}, "reset.rhai"),
            ("weather", {"event": "var", "name": "wet"}, "weather.rhai")):
        with open(os.path.join(here, "rules", name), encoding="utf-8") as f:
            source = f.read()
        for key, value in rule_constants().items():
            source = source.replace(key, value)
        out.append((sid, when, source))
    return out


def read_slopes():
    """What tools/slopes.py measured in the built world: the pitch and the roll of the road
    under the car's wheels at every reset spot, `{"0": {"pitch": .., "roll": ..}, ...}``.
    Without the file (a world built for the first time, before anything measured it) every
    spot is level, and the next build has the measurements."""
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "slopes.json")
    if not os.path.exists(path):
        return {}
    with open(path, encoding="utf-8") as source:
        return json.load(source)


def reset_spots(track):
    """Where a reset puts the car for the gate it is taking: `[x, z]` on the track and its
    heading, from the spawn (nothing taken yet) to the last gate."""
    spots = [spawn(track)]
    for distance in gate_distances(track):
        spots.append(track.at(distance - RESET_BACK_M))
    return spots


def rule_commands(track, slopes=None):
    """The state of the race, its objective, its clock, the places a reset puts the car (and
    the heading and the slope of the road there), the camera behind the car and the scripts of
    the rules."""
    out = []
    measured = read_slopes() if slopes is None else slopes
    for k, (point, heading) in enumerate(reset_spots(track)):
        out.append(("entity.add", {"name": f"Reset {k}", "at": [round(point[0], 2), round(point[1], 2)],
                                   "components": [{"type": "tags", "tags": ["reset"]}]}))
        out.append(("var.set", {"name": f"yaw{k}", "value": round(heading, 3)}))
        tilt = measured.get(str(k), {})
        out.append(("var.set", {"name": f"pitch{k}", "value": float(tilt.get("pitch", 0.0))}))
        out.append(("var.set", {"name": f"roll{k}", "value": float(tilt.get("roll", 0.0))}))
    for name, value in (("phase", 0), ("wet", 0), ("next", 0), ("gate", 0), ("t0", -1),
                        ("penalty_s", 0), ("rolled_since", 0), ("time_s", 0), ("lost_reason", 0),
                        ("has_best", 0)):
        out.append(("var.set", {"name": name, "value": value}))
    out.append(("var.set", {"name": "clock_text", "value": "0:00.0"}))
    out.append(("var.set", {"name": "time_text", "value": ""}))
    out.append(("var.set", {"name": "best_text", "value": ""}))
    out.append(("timer.add", {"id": "limit", "duration_s": float(LIMIT_S)}))
    out.append(("objective.add", {
        "id": "course",
        "title": f"Drive the Ridge course through all {GATE_COUNT} gates before the clock runs out"}))
    out.append(("trigger.add", {
        "id": "time-is-up", "when": {"event": "timer", "timer": "limit"},
        "if": {"var": "phase", "op": "==", "value": 1},
        "do": [cmd("var.set", {"name": "lost_reason", "value": 2}),
               cmd("var.set", {"name": "phase", "value": 4})], "once": True}))
    # Behind and above the car, turning with it; it takes no look input (a driver looks the
    # way the car goes).
    out.append(("camera.set", {"mode": "follow", "target": "Car", "turn_with_entity": True,
                               **CAMERA}))
    for sid, when, source in script_sources():
        out.append(("script.add", {"id": sid, "when": when, "source": source}))
    return out


def cmd(command, params):
    return {"command": command, "params": params}


def all_commands(track=None, slopes=None):
    """Everything, as `[command, params]` pairs: the world and the rules of the race."""
    track = track or Track()
    return world_commands(track) + rule_commands(track, slopes)
