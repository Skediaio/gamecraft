#!/usr/bin/env python3
"""Writes everything of the Skyllop pack except its world files and its sounds.

    python3 examples/skyllop/tools/generate.py

Writes, under this pack: `build.json` (the world as engine commands), `lose.json` and
`lose-time.json` (scripts that lose), the project's `pack.json`, `controls.json`,
`hud/skyllop.json`, `menus/*.json` and `lang/*.json`. The world files under `project/worlds`
come from the built world (`tools/make_project.sh`) and the sounds from
`tools/make_sounds.py`; `playthrough.json` comes from the planner (`tools/playthrough.py`).

The course, the movers, the tokens and the hazards are data below; the rules are the pack's
scripts and triggers, written here as the engine takes them.
"""

import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
PACK = os.path.join(HERE, "..")
PROJECT = os.path.join(PACK, "project")

# The world.
NAME = "Skyllop"
SEED = 11
TICK_HZ = 60


def rgb(hex_text):
    """sRGB as `rrggbb` to the linear [r, g, b] the shapes take."""
    def linear(c):
        c = c / 255.0
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4
    text = hex_text.lstrip("#")
    return [round(linear(int(text[i:i + 2], 16)), 4) for i in (0, 2, 4)]


CREAM = rgb("f2e6c4")
TERRACOTTA = rgb("cc7554")
PLUM = rgb("94607f")
TEAL = rgb("4a9a94")
SAND = rgb("e0b36a")
KEEL = rgb("6e5a52")
CORAL = rgb("d93a2c")
CHARCOAL = rgb("2b2730")
GOLD = rgb("ffc23d")
GLOW_TEAL = rgb("3fe0c8")
WHITE = rgb("f7f5ef")
CLOUD = rgb("e9edf3")

# The player: a small round hopper. Speed 6 m/s, a jump of 7 m/s that rises under the world's
# gravity, slows at once when the button is let go and comes down under its own gravity.
PLAYER = {
    "height_m": 1.3,
    "radius_m": 0.45,
    "eye_height_m": 1.1,
    "walk_speed_mps": 6.0,
    "run_speed_mps": 6.0,
    "jump_speed_mps": 7.0,
    "max_slope_deg": 45.0,
    "jump": {"coyote_ticks": 8, "rise_gravity_mps2": 34.0, "fall_gravity_mps2": 24.0},
}

# The rules.
LIVES = 3
TOKENS_NEEDED = 8
CLOCK_S = 150
CLOCK_TICKS = CLOCK_S * TICK_HZ

# The course, west to east: (x0, x1, top, depth, colour of the base). Every slab is a base
# with a cream cap; the top is where the feet go.
SLABS = [
    (0.0, 10.0, 0.0, 6.0, TERRACOTTA),
    (13.5, 19.0, 0.0, 5.5, PLUM),
    (22.5, 27.0, 1.2, 4.5, TEAL),
    (31.0, 43.0, 1.2, 6.0, SAND),
    (55.5, 63.0, 4.0, 7.5, TERRACOTTA),
    (66.5, 70.0, 5.2, 4.5, PLUM),
    (73.5, 77.0, 6.4, 4.5, TEAL),
    (80.5, 85.0, 7.6, 4.5, SAND),
    (105.0, 117.0, 7.6, 6.0, PLUM),
    (120.2, 122.7, 8.8, 2.5, TEAL),
    (126.2, 129.2, 10.0, 3.0, TERRACOTTA),
    (132.2, 136.2, 9.0, 4.0, SAND),
    (140.2, 152.2, 9.0, 12.0, TEAL),
]
CAP = 0.14
BASE = 0.9

LIFT = {"x0": 47.0, "x1": 51.0, "depth": 4.0, "low": 1.2, "high": 4.2, "period_ticks": 300}
# The ferry: a slab that glides across the long gap and back, moved by a script like the
# lift; its centre travels between x_min and x_max in half a period (2.5 m/s).
FERRY = {"x": 97.0, "top": 7.6, "size": [4.0, 0.5, 6.0], "x_min": 94.0, "x_max": 100.0,
         "period_ticks": 288}

# Sweepers: (name, centre x, amplitude, period ticks, top of their slab).
# A bar's travel leaves a safe end on both sides of the slab: a hopper that jumps over the
# bar as it comes at it lands beyond its reach.
SWEEPERS = [
    ("Sweeper A", 37.6, 2.2, 240, 1.2),
    ("Sweeper B", 112.2, 2.2, 180, 7.6),
]
SWEEPER_SIZE = [0.5, 1.0, 6.0]

# Tokens: (x, y of the zone's base, z).
TOKENS = [
    (6.5, 0.0, 0.0),          # on the start slab, the first one free
    (11.75, 0.0, 0.0),        # over the first gap
    (25.0, 1.2, 0.0),         # on the third slab
    (33.5, 1.2, 0.0),         # on the sweeper's slab, before the bar's reach
    (41.6, 1.2, 0.0),         # and past it
    (49.0, 1.2, 0.0),         # over the lift, whatever its height
    (61.5, 4.0, 0.0),         # on the checkpoint slab
    (88.0, 7.6, 0.0),         # over the long jump
    (108.0, 7.6, 0.0),        # on the second sweeper's slab, before the bar's reach
    (116.0, 7.6, 0.0),        # and past it
    (127.7, 10.0, 0.0),       # on the small high slab
    (130.7, 9.5, 0.0),        # over the gap after it
]

START = [2.0, 0.0, 0.0]
CHECKPOINT_X = 59.0
BEACON_X = 146.2

assert len(TOKENS) == 12


def r3(v):
    """A number with three decimals at most, as the engine writes them."""
    if isinstance(v, list):
        return [r3(x) for x in v]
    return round(float(v), 3)


def box(name, x0, x1, y0, y1, depth, colour, solid=True, visible=True, z=0.0):
    """An axis-aligned box by its extents in x and y, `depth` deep, centred on z = `z`."""
    comp = {"type": "shape", "kind": "box",
            "size": r3([x1 - x0, y1 - y0, depth]),
            "color": colour}
    if not solid:
        comp["solid"] = False
    if not visible:
        comp["visible"] = False
    return ["entity.add", {"name": name,
                           "position": r3([(x0 + x1) / 2, y0, z]),
                           "components": [comp]}]


def slab(index, x0, x1, top, depth, colour):
    """A floating slab: a base with a cream cap, and a keel hanging under it."""
    out = [
        box(f"Slab {index} base", x0, x1, top - CAP - BASE, top - CAP, depth, colour),
        box(f"Slab {index} cap", x0, x1, top - CAP, top, depth, CREAM),
    ]
    # A round bottom of rock under the base, a little narrower than the slab on all sides,
    # so the base overhangs it: the look of a floating island.
    belly = 1.8
    radius = min((x1 - x0) * 0.3, depth * 0.3)
    out.append(["entity.add", {"name": f"Slab {index} keel",
                               "position": r3([(x0 + x1) / 2, top - CAP - BASE - belly / 2 + 0.1,
                                               0.0]),
                               "components": [{"type": "shape", "kind": "cylinder",
                                               "size": r3([2 * radius, belly, 2 * radius]),
                                               "color": KEEL, "solid": False}]}])
    return out


def world_commands():
    out = []
    # The morning, high above the ground: the sun low in the east, to the right of the course.
    out.append(["environment.set", {"time_of_day_h": 7.4, "day_of_year": 100,
                                    "latitude_deg": 51.0, "longitude_deg": 4.4,
                                    "utc_offset_h": 2.0, "cloud_cover": 0.45,
                                    "turbidity": 3.0, "mist": 0.12,
                                    "wind_speed_mps": 2.0, "wind_direction_deg": 80.0,
                                    "exposure": 0.2}])
    # No terrain: the sea of clouds far below is drawn, it does not hold anybody.
    out.append(box("Cloud sea", -2000.0, 2000.0, -62.0, -60.0, 4000.0, CLOUD, solid=False))

    for i, (x0, x1, top, depth, colour) in enumerate(SLABS, start=1):
        out += slab(i, x0, x1, top, depth, colour)

    # The prefabs are defined in the order of their ids (`ferry`, `lift`, `token`): a project
    # keeps them as files named by id, in that order, and the state hash is taken of the
    # world's text, prefabs included. In another order the project and the lone world file
    # would hash differently from the first tick.
    # The ferry: a slab that glides back and forth across the long gap, moved by a script
    # that carries a hopper standing on it; its cap is its child and goes with it.
    out.append(["prefab.add", {"id": "ferry", "name": "Ferry",
                               "components": [
                                   {"type": "shape", "kind": "box", "size": FERRY["size"],
                                    "color": SAND}],
                               "children": [
                                   {"name": "Ferry cap", "offset": [0.0, FERRY["size"][1], 0.0],
                                    "components": [
                                        {"type": "shape", "kind": "box",
                                         "size": r3([FERRY["size"][0], CAP, FERRY["size"][2]]),
                                         "color": CREAM}]}]}])
    # The lift: a slab that rises and falls, moved by a script; its cap is its child and
    # goes with it.
    out.append(["prefab.add", {"id": "lift", "name": "Lift",
                               "components": [
                                   {"type": "shape", "kind": "box",
                                    "size": r3([LIFT["x1"] - LIFT["x0"], BASE, LIFT["depth"]]),
                                    "color": PLUM}],
                               "children": [
                                   {"name": "Lift cap", "offset": [0.0, BASE, 0.0],
                                    "components": [
                                        {"type": "shape", "kind": "box",
                                         "size": r3([LIFT["x1"] - LIFT["x0"], CAP, LIFT["depth"]]),
                                         "color": CREAM}]}]}])
    out.append(["prefab.spawn", {"prefab": "lift", "name": "Lift",
                                 "position": r3([(LIFT["x0"] + LIFT["x1"]) / 2,
                                                 LIFT["low"] - BASE - CAP, 0.0])}])
    out.append(["prefab.spawn", {"prefab": "ferry", "name": "Ferry",
                                 "position": r3([FERRY["x"], FERRY["top"] - CAP - FERRY["size"][1],
                                                 0.0])}])

    # Sweepers: a bar that glides back and forth over a slab; touching it costs a life.
    for name, cx, amplitude, period, top in SWEEPERS:
        out.append(["entity.add", {"name": name,
                                   "position": r3([cx - amplitude, top, 0.0]),
                                   "components": [
                                       {"type": "shape", "kind": "box", "size": SWEEPER_SIZE,
                                        "color": CORAL, "solid": False},
                                       {"type": "zone", "shape": "box",
                                        "size": SWEEPER_SIZE[:1] + SWEEPER_SIZE[2:],
                                        "height_m": SWEEPER_SIZE[1]}]}])

    # A token: a zone with a gem floating in it and a light, placed twelve times.
    out.append(["prefab.add", {"id": "token", "name": "Token",
                               "components": [
                                   {"type": "zone", "shape": "circle", "radius_m": 0.9,
                                    "height_m": 3.2},
                                   {"type": "light", "color": GOLD, "intensity_cd": 10.0,
                                    "range_m": 7.0, "on": True}],
                               "children": [
                                   {"name": "Gem", "offset": [0.0, 1.0, 0.0],
                                    "components": [
                                        {"type": "shape", "kind": "sphere", "size": [0.6] * 3,
                                         "color": GOLD, "solid": False}]}]}])
    for k, (x, y, z) in enumerate(TOKENS, start=1):
        out.append(["prefab.spawn", {"prefab": "token", "position": r3([x, y, z]),
                                     "name": f"Token {k}"}])

    # The checkpoint: a teal pad that lights up.
    out.append(["entity.add", {"name": "Checkpoint pad",
                               "position": r3([CHECKPOINT_X, 4.0, 0.0]),
                               "components": [
                                   {"type": "shape", "kind": "cylinder", "size": [2.4, 0.1, 2.4],
                                    "color": TEAL, "solid": False},
                                   {"type": "zone", "shape": "circle", "radius_m": 1.3,
                                    "height_m": 2.5},
                                   {"type": "light", "color": GLOW_TEAL, "intensity_cd": 6.0,
                                    "range_m": 8.0, "on": True}]}])
    out.append(["entity.add", {"name": "Checkpoint pole",
                               "position": r3([CHECKPOINT_X + 1.0, 4.0, -2.4]),
                               "components": [
                                   {"type": "shape", "kind": "cylinder", "size": [0.14, 3.2, 0.14],
                                    "color": WHITE, "solid": False}]}])
    out.append(["entity.add", {"name": "Checkpoint flag",
                               "position": r3([CHECKPOINT_X + 1.6, 6.4, -2.4]),
                               "components": [
                                   {"type": "shape", "kind": "box", "size": [1.2, 0.7, 0.06],
                                    "color": TEAL, "solid": False}]}])

    # The beacon: a white tower with a flame that is dark until eight tokens are found.
    goal_top = SLABS[-1][2]
    out.append(["entity.add", {"name": "Beacon",
                               "position": r3([BEACON_X, goal_top, 0.0]),
                               "components": [
                                   {"type": "shape", "kind": "cylinder", "size": [1.6, 7.0, 1.6],
                                    "color": WHITE, "solid": False},
                                   {"type": "zone", "shape": "circle", "radius_m": 2.0,
                                    "height_m": 8.0}]}])
    out.append(["entity.add", {"name": "Beacon flame",
                               "position": r3([BEACON_X, goal_top + 7.0, 0.0]),
                               "components": [
                                   {"type": "shape", "kind": "sphere", "size": [1.6] * 3,
                                    "color": CHARCOAL, "solid": False},
                                   {"type": "light", "color": GLOW_TEAL, "intensity_cd": 60.0,
                                    "range_m": 40.0, "on": True}]}])
    out.append(["entity.set", {"id": "Beacon flame", "visible": False}])
    out.append(["entity.add", {"name": "Beacon halo",
                               "position": r3([BEACON_X, goal_top + 7.0, 0.0]),
                               "components": [{"type": "shape", "kind": "sphere",
                                               "size": [1.6] * 3, "color": CHARCOAL,
                                               "solid": False}]}])

    # The player.
    out.append(["entity.add", {"name": "Player", "position": r3(START),
                               "rotation_y_deg": -90.0,
                               "components": [{"type": "character", **PLAYER},
                                              {"type": "tags", "tags": ["player"]}]}])
    out.append(["entity.add", {"name": "Start pad", "position": r3(START),
                               "components": [{"type": "shape", "kind": "cylinder",
                                               "size": [2.0, 0.06, 2.0], "color": TEAL,
                                               "solid": False}]}])

    # No other big shapes in the picture: anything slab-like that cannot be stood on
    # misleads (tried and looked at, 2026-12-05). Only small pebbles give the parallax.
    # Pebbles drifting near the course.
    pebbles = [(14.0, -6.0, 7.0, 1.2), (29.0, 8.0, -9.0, 1.6), (44.0, 10.0, 9.0, 1.0),
               (58.0, -3.0, -10.0, 1.4), (72.0, 12.0, 8.0, 1.1), (90.0, 2.0, -12.0, 2.0),
               (104.0, 14.0, 10.0, 1.3), (125.0, 16.0, -9.0, 1.5), (140.0, -2.0, 11.0, 1.8),
               (160.0, 20.0, -14.0, 2.4)]
    for i, (x, y, z, s) in enumerate(pebbles, start=1):
        out.append(["entity.add", {"name": f"Pebble {i}", "position": r3([x, y, z]),
                                   "components": [{"type": "shape", "kind": "box",
                                                   "size": [s, s * 0.7, s], "color": SAND,
                                                   "solid": False}]}])

    # The camera: side on, a little above the hopper's feet, looking north.
    out.append(["camera.set", {"mode": "follow", "projection": "perspective", "fov_deg": 40.0,
                               "target": "Player", "offset": [0.0, 0.0, 12.5],
                               "follow_height_m": 1.6, "turn_with_entity": False}])

    # Sound: the world has settings, so a thing that sounds is heard.
    out.append(["sound.set", {"enabled": True}])

    # The rules' state.
    for name, value in [("phase", 0), ("lives", LIVES), ("tokens", 0), ("checkpoint", 0),
                        ("hurt", 0), ("t0", 0), ("clock_text", "2:30"), ("score", 0),
                        ("over_reason", 0)]:
        out.append(["var.set", {"name": name, "value": value}])
    out.append(["timer.add", {"id": "clock", "duration_s": CLOCK_S}])
    out.append(["objective.add", {"id": "run",
                                  "title": f"Reach the beacon with {TOKENS_NEEDED} tokens before the clock runs out"}])
    out.append(["music.add", {"id": "sky", "files": ["assets/audio/music-sky.wav"], "loop": True,
                              "volume_db": -9.0, "bus": "music"}])

    out += triggers()
    out += scripts()
    return out


def step(command, **params):
    return {"command": command, "params": params}


def var_eq(name, value):
    return {"var": name, "op": "==", "value": value}


def triggers():
    out = []
    playing = var_eq("phase", 1)

    def trigger(tid, when, cond, do, once=True):
        out.append(["trigger.add", {"id": tid, "when": when, "if": cond, "do": do,
                                    "once": once}])

    # Tokens: each one is taken by walking through it.
    for k in range(1, len(TOKENS) + 1):
        trigger(f"token-{k}", {"event": "enter", "zone": f"Token {k}", "who": "Player"}, playing, [
            step("entity.remove", id=f"Token {k}"),
            step("var.set", name="tokens", add=1),
            step("sound.emit", entity="Player", level_db=86.0, event="skyllop.token"),
            step("message.show", text={"key": "skyllop.msg_token"},
                 to="Player", seconds=1.5, role="objective"),
        ])
    # Eight tokens light the beacon.
    trigger("beacon-lit", {"event": "var", "name": "tokens"},
            {"all": [playing, {"var": "tokens", "op": ">=", "value": TOKENS_NEEDED}]}, [
                step("entity.set", id="Beacon flame", visible=True),
                step("entity.set", id="Beacon halo", visible=False),
                step("sound.emit", entity="Beacon", level_db=100.0, event="skyllop.lit"),
                step("message.show", text={"key": "skyllop.msg_lit"}, seconds=4, role="objective"),
            ], once=False)
    # The checkpoint.
    trigger("checkpoint", {"event": "enter", "zone": "Checkpoint pad", "who": "Player"},
            {"all": [playing, var_eq("checkpoint", 0)]}, [
                step("var.set", name="checkpoint", value=1),
                step("sound.emit", entity="Checkpoint pad", level_db=92.0, event="skyllop.checkpoint"),
                step("message.show", text={"key": "skyllop.msg_checkpoint"}, seconds=3,
                     role="objective"),
            ])
    # The goal.
    trigger("goal", {"event": "enter", "zone": "Beacon", "who": "Player"},
            {"all": [playing, {"var": "tokens", "op": ">=", "value": TOKENS_NEEDED}]}, [
                step("objective.set", id="run", status="done"),
                step("var.set", name="phase", value=3),
                step("timer.stop", id="clock"),
                step("music.stop", fade_s=2.0),
                step("sound.emit", entity="Beacon", level_db=100.0, event="skyllop.won"),
            ])
    # Too few tokens at the beacon: a hint, every time.
    trigger("goal-shut", {"event": "enter", "zone": "Beacon", "who": "Player"},
            {"all": [playing, {"var": "tokens", "op": "<", "value": TOKENS_NEEDED}]}, [
                step("message.show", text={"key": "skyllop.msg_shut"}, seconds=3,
                     role="warning"),
            ], once=False)
    # The clock runs out.
    trigger("time-up", {"event": "timer", "timer": "clock"}, playing, [
        step("objective.set", id="run", status="failed"),
        step("var.set", name="over_reason", value=2),
        step("var.set", name="phase", value=2),
        step("music.stop", fade_s=1.0),
        step("sound.emit", entity="Player", level_db=96.0, event="skyllop.lost"),
    ])
    # The sweepers.
    for name, _cx, _amplitude, _period, _top in SWEEPERS:
        trigger(f"hazard-{name.lower().replace(' ', '-')}",
                {"event": "enter", "zone": name, "who": "Player"},
                {"all": [playing, var_eq("hurt", 0)]},
                [step("var.set", name="hurt", value=1)], once=False)
    return out


def scripts():
    out = []

    def script(sid, when, source):
        out.append(["script.add", {"id": sid, "when": when, "source": source.strip()}])

    # The movers: triangle waves of the tick, the same on every run.
    movers = []
    for name, cx, amplitude, period, top in SWEEPERS:
        movers.append(f'''
let f = ((event.tick % {period}) * 1.0) / {period}.0;
let tri = 2.0 * abs(2.0 * f - 1.0) - 1.0;
emit("entity.set", #{{
  id: "{name}",
  position: [{cx} + {amplitude} * tri, {top}, 0.0]
}});''')
    movers.append(f'''
let f = ((event.tick % {LIFT["period_ticks"]}) * 1.0) / {LIFT["period_ticks"]}.0;
let tri = 2.0 * abs(2.0 * f - 1.0) - 1.0;
emit("entity.set", #{{
  id: "Lift",
  position: [{(LIFT["x0"] + LIFT["x1"]) / 2}, {LIFT["low"] - BASE - CAP} + {(LIFT["high"] - LIFT["low"]) / 2} * (1.0 - tri), 0.0]
}});
// The ferry glides across the gap and back, and carries a hopper that stands on it.
let f = ((event.tick % {FERRY["period_ticks"]}) * 1.0) / {FERRY["period_ticks"]}.0;
let tri = 2.0 * abs(2.0 * f - 1.0) - 1.0;
let ferry = position("Ferry");
let fx = {FERRY["x"]} + {(FERRY["x_max"] - FERRY["x_min"]) / 2} * tri;
emit("entity.set", #{{id: "Ferry", position: [fx, ferry[1], ferry[2]]}});
let p = position("Player");
let on_ferry = abs(p[1] - (ferry[1] + {FERRY["size"][1] + CAP})) < 0.001
  && abs(p[0] - ferry[0]) <= {FERRY["size"][0] / 2 + 0.45}
  && abs(p[2] - ferry[2]) <= {FERRY["size"][2] / 2 + 0.45};
if on_ferry {{
  emit("entity.set", #{{id: "Player", position: [p[0] + (fx - ferry[0]), p[1], p[2]]}});
}}''')
    script("movers", {"event": "tick", "period_ticks": 1}, "".join(movers))

    # The clock: the time left as a text for the HUD, the score, and a fall.
    script("clock", {"event": "tick", "period_ticks": 1}, f'''
if variable("phase") == 1 {{
  let left = {CLOCK_TICKS} - (event.tick - whole(variable("t0")));
  if left < 0 {{ left = 0; }}
  if left % 6 == 0 {{
    emit("var.set", #{{name: "score", value: variable("tokens") * 100 + left / 6}});
  }}
  // The time left as m:ss, written when the second changes.
  if left % 60 == 0 {{
    let s = left / 60;
    let r = s - s / 60 * 60;
    let ss = text(r);
    if r < 10 {{ ss = "0" + ss; }}
    emit("var.set", #{{name: "clock_text", value: text(s / 60) + ":" + ss}});
  }}
  // Off the course: four metres under the lowest slab.
  if position("Player")[1] < -4.0 && variable("hurt") == 0 {{
    emit("var.set", #{{name: "hurt", value: 1}});
  }}
}}''')

    # A hit or a fall: a life, and back to the last pad, or the end.
    script("respawn", {"event": "var", "name": "hurt"}, '''
if variable("hurt") == 1 {
  emit("var.set", #{name: "hurt", value: 0});
  let lives = whole(variable("lives")) - 1;
  emit("var.set", #{name: "lives", value: lives});
  emit("sound.emit", #{entity: "Player", level_db: 96.0, event: "skyllop.hurt"});
  let at = position("Start pad");
  if variable("checkpoint") == 1 { at = position("Checkpoint pad"); }
  emit("entity.set", #{id: "Player", position: [at[0], at[1] + 0.02, at[2]]});
  if lives <= 0 {
    emit("var.set", #{name: "over_reason", value: 1});
    emit("var.set", #{name: "phase", value: 2});
  } else {
    emit("message.show", #{text: #{key: "skyllop.msg_back", args: #{value: lives}}, seconds: 2.5, role: "warning"});
  }
}''')

    # The phases: the clock starts with the game, and the last score is exact at the end.
    script("phases", {"event": "var", "name": "phase"}, f'''
if variable("phase") == 1 {{
  emit("var.set", #{{name: "t0", value: event.tick}});
  emit("timer.start", #{{id: "clock"}});
  emit("music.play", #{{track: "sky", fade_s: 0.5}});
  emit("message.show", #{{text: #{{key: "skyllop.msg_go"}}, seconds: 3, role: "objective"}});
}}
if variable("phase") == 2 {{
  let left = {CLOCK_TICKS} - (event.tick - whole(variable("t0")));
  if left < 0 {{ left = 0; }}
  emit("var.set", #{{name: "score", value: variable("tokens") * 100 + left / 6}});
  emit("objective.set", #{{id: "run", status: "failed"}});
  emit("timer.stop", #{{id: "clock"}});
  emit("music.stop", #{{fade_s: 1.0}});
}}
if variable("phase") == 3 {{
  let left = {CLOCK_TICKS} - (event.tick - whole(variable("t0")));
  if left < 0 {{ left = 0; }}
  emit("var.set", #{{name: "score", value: variable("tokens") * 100 + left / 6}});
}}''')
    return out


def lang(messages):
    return {"gamecraft_lang": 1, "lang": messages.pop("_lang"), "messages": messages}


# Play again: the world from its file, straight into play (`phase` 1 is what Play sets).
PLAY_AGAIN = {"op": "restart", "then": [
    {"command": "var.set", "params": {"name": "phase", "value": 1}}]}


def gameover_menu(menu_id, reason, why_key):
    """A game-over screen that opens when the game ended for `reason` (`over_reason`)."""
    return {
        "gamecraft_menu": 1,
        "id": menu_id,
        "pause": True,
        "opens": {"all": [var_eq("phase", 2), var_eq("over_reason", reason)]},
        "screens": [{
            "id": menu_id,
            "title": {"key": "skyllop.over"},
            "columns": [{"items": [
                {"kind": "text", "id": "why", "text": {"key": why_key}},
                {"kind": "text", "id": "score", "text": {"key": "skyllop.over_score",
                                                         "args": {"score": {"bind": "var.score"},
                                                                  "tokens": {"bind": "var.tokens"}}}},
                {"kind": "button", "id": "again", "text": {"key": "skyllop.again"},
                 "act": PLAY_AGAIN},
                {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                 "act": {"op": "quit"}},
            ]}],
        }],
    }


def project_files():
    files = {}
    files["pack.json"] = {
        "gamecraft_pack": 1,
        "id": "skyllop",
        "name": NAME,
        "version": "0.1.0",
        "worlds": ["climb"],
        "license": "MIT",
        "hud": {"profiles": ["hud/skyllop.json"], "default": "skyllop"},
        "sounds": {
            "events": {
                "skyllop.token": {"loudness_db": 86.0, "layers": [
                    {"name": "ding", "files": ["assets/audio/token.wav"],
                     "distance_m": [0, 0, 30, 40]}]},
                "skyllop.hurt": {"loudness_db": 96.0, "layers": [
                    {"name": "thud", "files": ["assets/audio/hurt.wav"],
                     "distance_m": [0, 0, 30, 40]}]},
                "skyllop.checkpoint": {"loudness_db": 92.0, "layers": [
                    {"name": "chime", "files": ["assets/audio/checkpoint.wav"],
                     "distance_m": [0, 0, 30, 40]}]},
                "skyllop.lit": {"loudness_db": 100.0, "layers": [
                    {"name": "chime", "files": ["assets/audio/lit.wav"],
                     "distance_m": [0, 0, 80, 120]}]},
                "skyllop.won": {"loudness_db": 100.0, "layers": [
                    {"name": "jingle", "files": ["assets/audio/won.wav"],
                     "distance_m": [0, 0, 80, 120]}]},
                "skyllop.lost": {"loudness_db": 96.0, "layers": [
                    {"name": "womp", "files": ["assets/audio/lost.wav"],
                     "distance_m": [0, 0, 30, 40]}]},
            },
        },
    }
    # The keys: the engine's actions, bound for a side-on course. The engine has one walking
    # axis, `move_forward`: west is it at scale -1 (`move_back` is not an engine action: a file
    # that names it is refused as a whole). The look is not unbound: the camera the world
    # places takes none of it (`docs/design/camera.md`, *Look*), so the hopper keeps facing
    # east and the mouse turns nothing; left and right are west and east.
    files["controls.json"] = {
        "gamecraft_controls": 1,
        "bindings": {
            "aim": [],
            "fire": [],
            "flashlight": [],
            "focus": [],
            "interact": [],
            "map": [],
            "map_erase": [],
            "map_tool": [],
            "move_forward": [
                "KeyD",
                "ArrowRight",
                {"input": "PadLeftStickX", "scale": 1},
                {"input": "KeyA", "scale": -1},
                {"input": "ArrowLeft", "scale": -1},
            ],
            "move_right": [],
            "pace_adjust": [],
            "raise_held": [],
            "toggle_view": [],
            "vault": [],
            "weapon_slot_1": [],
            "weapon_slot_2": [],
            "weapon_slot_3": [],
            "weapon_slot_4": [],
            "weapon_slot_5": [],
            "weapon_slot_6": [],
            "weapon_slot_7": [],
            "weapon_slot_8": [],
            "weapon_switch": [],
        },
    }

    hud_colour = [1, 1, 1, 1]
    soft = [0.93, 0.95, 0.98, 0.85]
    playing = {"bind": "var.phase", "op": "==", "value": 1}

    def text(anchor, offset, size, bind, fmt=None, when=None, colour=None):
        w = {"kind": "text", "anchor": anchor, "offset": offset, "size": size, "bind": bind}
        if fmt is not None:
            w["format"] = fmt
        if when is not None:
            w["when"] = when
        w["color"] = colour or soft
        return w

    files["hud/skyllop.json"] = {
        "gamecraft_hud": 1,
        "id": "skyllop",
        "name": NAME,
        "inventory_rounds": False,
        "widgets": [
            text("top_left", [0.03, 0.05], 0.05, "var.tokens",
                 {"key": "skyllop.hud_tokens"}, playing, hud_colour),
            text("top_left", [0.03, 0.115], 0.028, "var.score", {"key": "skyllop.hud_score"},
                 playing),
            text("top", [0.0, 0.05], 0.065, "var.clock_text", "{}", playing, hud_colour),
            text("top_right", [-0.03, 0.05], 0.05, "var.lives", {"key": "skyllop.hud_lives"},
                 playing, hud_colour),
            text("bottom", [0.0, -0.06], 0.03, "var.tokens", {"key": "skyllop.hud_hint"},
                 {"all": [playing, {"bind": "var.tokens", "op": "<", "value": TOKENS_NEEDED}]}),
            text("bottom", [0.0, -0.06], 0.03, "var.tokens", {"key": "skyllop.hud_go"},
                 {"all": [playing, {"bind": "var.tokens", "op": ">=", "value": TOKENS_NEEDED}]}),
            {"kind": "notices", "anchor": "top", "offset": [0.0, 0.2], "size": 0.03,
             "lines": 3, "fade_s": 0.5, "backing": [0.08, 0.1, 0.16, 0.55]},
        ],
    }

    files["menus/start.json"] = {
        "gamecraft_menu": 1,
        "id": "start",
        "pause": True,
        "opens": var_eq("phase", 0),
        "screens": [{
            "id": "start",
            "title": {"key": "skyllop.title"},
            "columns": [{"width": 0.8, "items": [
                {"kind": "text", "id": "rules1", "text": {"key": "skyllop.rules1"}},
                {"kind": "text", "id": "rules2", "text": {"key": "skyllop.rules2"}},
                {"kind": "text", "id": "rules3", "text": {"key": "skyllop.rules3"}},
                {"kind": "text", "id": "rules4", "text": {"key": "skyllop.rules4"}},
                {"kind": "text", "id": "keys1", "text": {"key": "skyllop.keys1"}},
                {"kind": "text", "id": "keys2", "text": {"key": "skyllop.keys2"}},
                {"kind": "button", "id": "play", "text": {"key": "menu.play"}, "space": 1,
                 "act": {"op": "command", "command": "var.set",
                         "params": {"name": "phase", "value": 1}}},
                {"kind": "button", "id": "settings", "text": {"key": "menu.settings"},
                 "act": {"op": "open", "menu": "settings"}},
            ]}],
            "foot": {"refusal": True, "items": [
                {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                 "act": {"op": "quit"}}]},
        }],
    }
    files["menus/pause.json"] = {
        "gamecraft_menu": 1,
        "id": "pause",
        "pause": True,
        "screens": [{
            "id": "pause",
            "title": {"key": "menu.paused"},
            "columns": [
                {"width": 0.3, "items": [
                    {"kind": "button", "id": "resume", "text": {"key": "menu.resume"},
                     "act": {"op": "resume"}},
                    {"kind": "choice", "id": "language", "setting": "language",
                     "heading": {"key": "menu.language"}, "max_rows": 6, "min_rows": 2},
                ]},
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
                    {"kind": "slider", "id": "effects", "bus": "effects"},
                ]},
                {"width": 0.3, "items": [
                    {"kind": "bindings", "id": "controls", "heading": {"key": "menu.controls"}},
                ]},
            ],
            "foot": {"refusal": True, "items": [
                {"kind": "button", "id": "again", "text": {"key": "skyllop.again"},
                 "act": PLAY_AGAIN},
                {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                 "act": {"op": "quit"}},
            ]},
        }],
    }
    files["menus/won.json"] = {
        "gamecraft_menu": 1,
        "id": "won",
        "pause": True,
        "opens": var_eq("phase", 3),
        "screens": [{
            "id": "won",
            "title": {"key": "skyllop.won"},
            "columns": [{"items": [
                {"kind": "text", "id": "score", "text": {"key": "skyllop.won_score",
                                                         "args": {"score": {"bind": "var.score"},
                                                                  "tokens": {"bind": "var.tokens"}}}},
                {"kind": "button", "id": "again", "text": {"key": "skyllop.again"},
                 "act": PLAY_AGAIN},
                {"kind": "button", "id": "quit", "text": {"key": "menu.quit"},
                 "act": {"op": "quit"}},
            ]}],
        }],
    }
    # Two game-over screens: the one for why the game ended opens (`over_reason` 1: the
    # lives, 2: the clock).
    files["menus/gameover.json"] = gameover_menu("gameover", 1, "skyllop.over_lives")
    files["menus/gameover-time.json"] = gameover_menu("gameover-time", 2, "skyllop.over_time")

    en = {
        "_lang": "en",
        "skyllop.title": "Skyllop",
        "skyllop.rules1": "Hop east across the floating slabs to the beacon.",
        "skyllop.rules2": "Gather tokens: the beacon lights at 8 of the 12.",
        "skyllop.rules3": "Red bars sweep two slabs: jump over them. A fall costs a life too.",
        "skyllop.rules4": "Three lives, one checkpoint halfway, 2:30 on the clock.",
        "skyllop.keys1": "D or right: run east.  A or left: run west.",
        "skyllop.keys2": "Space: jump; hold it for a higher jump.  Esc: pause.",
        "skyllop.again": "Play again",
        "skyllop.won": "The beacon is reached",
        "skyllop.won_score": "Score {score}: {tokens} tokens and the time left",
        "skyllop.over": "Out of the sky",
        "skyllop.over_score": "Score {score} with {tokens} tokens",
        "skyllop.over_lives": "Three lives lost",
        "skyllop.over_time": "The clock ran out",
        "skyllop.hud_tokens": "Tokens {value} / 12",
        "skyllop.hud_score": "Score {value}",
        "skyllop.hud_lives": "Lives {value}",
        "skyllop.hud_hint": "The beacon lights at 8 tokens",
        "skyllop.hud_go": "The beacon is lit: reach it!",
        "skyllop.msg_token": "A token!",
        "skyllop.msg_lit": "The beacon is lit. Reach it!",
        "skyllop.msg_shut": "The beacon is dark: 8 tokens light it",
        "skyllop.msg_checkpoint": "Checkpoint reached",
        "skyllop.msg_back": "Back to the pad. Lives left: {value}",
        "skyllop.msg_go": "Go east!",
    }
    nl = {
        "_lang": "nl-BE",
        "skyllop.title": "Skyllop",
        "skyllop.rules1": "Hop naar het oosten over de zwevende platen tot bij de baken.",
        "skyllop.rules2": "Verzamel penningen: de baken licht op bij 8 van de 12.",
        "skyllop.rules3": "Rode balken vegen twee platen af: spring erover. Een val kost ook een leven.",
        "skyllop.rules4": "Drie levens, één checkpoint op het halve pad, 2:30 op de klok.",
        "skyllop.keys1": "D of rechts: naar het oosten.  A of links: naar het westen.",
        "skyllop.keys2": "Spatie: springen; inhouden voor een hogere sprong.  Esc: pauze.",
        "skyllop.again": "Opnieuw spelen",
        "skyllop.won": "De baken is bereikt",
        "skyllop.won_score": "Score {score}: {tokens} penningen en de resterende tijd",
        "skyllop.over": "Uit de lucht",
        "skyllop.over_lives": "Drie levens verloren",
        "skyllop.over_time": "De klok is afgelopen",
        "skyllop.hud_tokens": "Penningen {value} / 12",
        "skyllop.hud_score": "Score {value}",
        "skylopp.hud_lives": "Levens {value}",
        "skyllop.hud_hint": "De baken licht op bij 8 penningen",
        "skyllop.hud_go": "De baken brandt: bereik hem!",
        "skyllop.msg_token": "Een penning!",
        "skyllop.msg_lit": "De baken brandt. Bereik hem!",
        "skyllop.msg_shut": "De baken is donker: 8 penningen lichten hem op",
        "skyllop.msg_checkpoint": "Checkpoint bereikt",
        "skyllop.msg_back": "Terug naar het beginpunt. Levens over: {value}",
        "skyllop.msg_go": "Naar het oosten!",
    }
    nl["skyllop.hud_lives"] = nl.pop("skylopp.hud_lives")
    files["lang/en.json"] = lang(en)
    files["lang/nl-BE.json"] = lang(nl)
    return files


def write_json(path, value):
    """JSON with two spaces of indent, or one command a line for a list of `[command, params]`."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        if isinstance(value, list) and value and isinstance(value[0], list):
            f.write("[\n")
            for i, (command, params) in enumerate(value):
                comma = "," if i + 1 < len(value) else ""
                f.write(" " + json.dumps([command, params], ensure_ascii=False) + comma + "\n")
            f.write("]\n")
        else:
            json.dump(value, f, indent=2, ensure_ascii=False)
            f.write("\n")


def main():
    write_json(os.path.join(PACK, "build.json"), world_commands())
    # Losing: run east and never jump, three times over the first gap (the third fall ends
    # the game at 5.8 s and brings the hopper back to the pad), then stop running: the
    # hopper stands on the pad as the game-over screen leaves it.
    write_json(os.path.join(PACK, "lose.json"), [
        ["var.set", {"name": "phase", "value": 1}],
        ["sim.input", {"entity": "Player", "yaw_deg": -90.0, "forward": 1.0}],
        ["sim.step", {"ticks": 360}],
        ["sim.input", {"entity": "Player", "forward": 0.0}],
        ["sim.step", {"ticks": 90}],
    ])
    # Losing: stand still until the clock runs out.
    write_json(os.path.join(PACK, "lose-time.json"), [
        ["var.set", {"name": "phase", "value": 1}],
        ["sim.step", {"ticks": (CLOCK_S + 2) * TICK_HZ}],
    ])
    for rel, value in project_files().items():
        write_json(os.path.join(PROJECT, rel), value)
    print("wrote build.json, lose.json, lose-time.json and the project's pack files")


if __name__ == "__main__":
    main()
