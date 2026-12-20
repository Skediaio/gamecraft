#!/usr/bin/env python3
"""Writes examples/kindle-isle/build.json: the `gamecraft-cli run` script that builds the
world of Kindle Isle from nothing, with engine commands only.

The world is small enough to read here and tedious to write by hand (six braziers, six
flames, a judge with the rules in Rhai), so this script is the source and `build.json` the
artifact, as Skyllop's `tools/generate.py` is. Run it after a change, then
`tools/make_project.sh`.

    python3 examples/kindle-isle/tools/make_build.py
"""
import json
import os

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "build.json")

# The island: a plateau 32 m across, 1.2 m over the sea, a beach down to the water at 32 m
# from the centre, then the sea floor. A grid of 9 by 9 nodes 16 m apart over 128 m.
TOP = 1.2
SHORE = 0.0
FLOOR = -4.0
DEEP = -9.0
NODES = 9


def height(row: int, col: int) -> float:
    d = max(abs(row - 4), abs(col - 4))
    return {0: TOP, 1: TOP, 2: SHORE, 3: FLOOR, 4: DEEP}[d]


HEIGHTS = [[height(r, c) for c in range(NODES)] for r in range(NODES)]

# The lawn inside the walls, and where everything stands.
WEST = -11.0
EAST = 11.0
ZS = [-4.0, 0.0, 4.0]
# Facing is yaw in degrees counter-clockwise from north: 270 looks east, 90 looks west.
# The players are the engine's mannequin (`examples/characters/mannequin.glb`) in the colour of
# their side (tools/make_players.py writes the two files): posed by its stance clips and its
# locomotion clips, so they stand, walk and run. The character's capsule is what collides; the
# model is drawn only.
PLAYERS = [
    ("Liese", [-7.0, TOP, 0.0], 270.0, "characters/liese.glb"),
    ("Senne", [7.0, TOP, 0.0], 90.0, "characters/senne.glb"),
]
BRAZIERS = (
    [("West Brazier %d" % (i + 1), [WEST, TOP, z]) for i, z in enumerate(ZS)]
    + [("East Brazier %d" % (i + 1), [EAST, TOP, z]) for i, z in enumerate(ZS)]
)
WALL = 14.0
WALL_H = 1.6
WALL_T = 0.5

# The throw block of a carrier: a lantern of 2 kg is light, a throw is 4 to 12 m/s over
# 0.6 s of charge, 15 degrees up over the look, and a jump or a bump of 3 m/s (a run into
# the carrier; a walk is 1.6 m/s) makes it let go.
THROW = {
    "max_mass_kg": 5.0,
    "min_speed_mps": 4.0,
    "max_speed_mps": 12.0,
    "charge_s": 0.6,
    "up_bias_deg": 15.0,
    "drop_on_jump": True,
    "drop_on_bump_mps": 3.0,
}

# Iron, for the frame of a lantern and the post of a brazier.
IRON = [0.13, 0.12, 0.11]

# A brazier: an iron post 0.95 m high (the entity, standing on the ground), a bronze bowl on
# it (a child entity), and the light over the bowl, off until a lantern is set in it. Nothing
# of it collides: a runner passes a brazier as over the old disc.
POST = {"type": "shape", "kind": "cylinder", "size": [0.14, 0.95, 0.14], "color": IRON, "solid": False}
BOWL = {"type": "shape", "kind": "cylinder", "size": [0.8, 0.2, 0.8], "color": [0.24, 0.2, 0.16], "solid": False}
BOWL_Y = 0.95
LIGHT = {"type": "light", "color": [1.0, 0.55, 0.2], "intensity_cd": 450.0, "range_m": 13.0,
         "offset_m": [0.0, 1.25, 0.0]}

# The flame over a lit brazier: a small glowing shape, hidden until a trigger shows it and
# gives it its embers (an effect emits from the moment it is on an entity, visible or not).
FLAME = {
    "shape": {
        "type": "shape",
        "kind": "sphere",
        "size": [0.34, 0.34, 0.34],
        "color": [1.0, 0.62, 0.22],
        "solid": False,
    },
    # The flame glows: a lit pane a lamp's strength, seen from both sides.
    "glow": {"type": "glow", "size_m": [0.6, 0.6], "color": [1.0, 0.62, 0.22], "strength": 25.0, "two_sided": True},
}
EMBERS = {
    "type": "effect",
    "preset": "sparks",
    "per_s": 36.0,
    "lifetime_s": [0.5, 1.0],
    "speed_mps": [0.8, 1.8],
    "spread_deg": 20.0,
    "gravity": -1.5,
    "size_m": [0.035, 0.01],
    "color": [[1.0, 0.72, 0.28, 0.9], [1.0, 0.36, 0.06, 0.0]],
    "lit": False,
}

# The lantern the judge sets down in the middle: a small amber glass box of 2 kg that glows
# and lights the ground round it. It is a prefab: the box is the body (what collides), and the
# frame (a square ring of four posts, a base and a top, of iron) and the handle over it are its
# children, drawn with it and carried by it wherever it goes. It is carried in ONE hand, by its
# handle (`carry` of the body): the engine's default would give it to both hands, as the box
# reaches 0.223 m from its centre, over the 0.2 m of CARRY_ONE_HAND_MAX_M, however light it is.
GLASS = {"type": "shape", "kind": "box", "size": [0.22, 0.32, 0.22], "color": [1.0, 0.78, 0.42]}


def ring(outer: float, inner: float, height: float) -> dict:
    """A square ring standing on the entity's position, as a prism with a hole (four posts)."""
    o, i = outer / 2, inner / 2
    return {"type": "shape", "kind": "prism", "height_m": height, "color": IRON, "solid": False,
            "outline": [[-o, -o], [o, -o], [o, o], [-o, o]],
            "holes": [[[-i, -i], [-i, i], [i, i], [i, -i]]]}


def bar(name: str, size: list, at: list) -> dict:
    """A child of iron: a box standing on `at`, in the parent's frame."""
    return {"name": name, "offset": at,
            "components": [{"type": "shape", "kind": "box", "size": size, "color": IRON, "solid": False}]}


LANTERN_PARTS = [
    {"name": "Frame", "offset": [0.0, 0.0, 0.0], "components": [ring(0.27, 0.23, 0.33)]},
    bar("Base", [0.28, 0.03, 0.28], [0.0, 0.0, 0.0]),
    bar("Top", [0.28, 0.03, 0.28], [0.0, 0.30, 0.0]),
    bar("Handle West", [0.02, 0.10, 0.02], [-0.09, 0.33, 0.0]),
    bar("Handle East", [0.02, 0.10, 0.02], [0.09, 0.33, 0.0]),
    bar("Handle Top", [0.20, 0.02, 0.02], [0.0, 0.42, 0.0]),
]

# The rules, as scripts that run every sixth tick, in id order (a script holds at most 2000
# characters, so the judge is five). `emit` queues a command; the session commits what a script
# queued once it ended.
EVERY = {"event": "tick", "period_ticks": 6}

SCRIPT_CLOCK = """// The clock: two seconds before a round begins by itself (a session of peers starts stepping
// with nobody pressing Play), then the three minutes of the round on the HUD.
let phase = variable("phase");
if phase == 0.0 {
    let count = variable("count") + 6.0;
    if count >= 120.0 {
        emit("var.set", #{name: "count", value: 0.0});
        emit("var.set", #{name: "phase", value: 1.0});
    } else {
        emit("var.set", #{name: "count", value: count});
    }
} else if phase == 1.0 {
    let ticks = variable("round_ticks") + 6.0;
    emit("var.set", #{name: "round_ticks", value: ticks});
    let secs = 180.0 - floor(ticks / 60.0);
    if secs < 0.0 { secs = 0.0; }
    emit("var.set", #{name: "time_left", value: secs});
    // Minutes and seconds, 3:00 down to 0:00.
    let clock = text(whole(floor(secs / 60.0))) + ":" + (if secs % 60.0 < 10.0 { "0" } else { "" }) + text(whole(secs % 60.0));
    if variable("time_text") != clock {
        emit("var.set", #{name: "time_text", value: clock});
    }
}
"""

SCRIPT_SPAWN = """// The lantern in play and the next one. One that goes over the wall and into the sea is lost:
// another comes two seconds on. Two seconds after the last one was set or lost, the next
// appears over the stone in the middle and drops on it.
let live = variable("lantern");
if variable("phase") == 1.0 {
    let name = "Lantern " + text(whole(live));
    if live > 0.0 {
        let p = position(name);
        if p[1] < 0.9 || abs(p[0]) > 15.5 || abs(p[2]) > 15.5 {
            emit("entity.remove", #{id: name});
            emit("var.set", #{name: "lantern", value: 0.0});
            emit("var.set", #{name: "quiet", value: 0.0});
            emit("message.show", #{text: #{key: "kindle_isle.msg_lost"}, seconds: 4, role: "warning"});
            live = 0.0;
        }
    }
    if live == 0.0 {
        let quiet = variable("quiet") + 6.0;
        if quiet >= 120.0 {
            let n = variable("spawned") + 1.0;
            emit("var.set", #{name: "spawned", value: n});
            emit("var.set", #{name: "lantern", value: n});
            emit("var.set", #{name: "quiet", value: 0.0});
            emit("prefab.spawn", #{prefab: "lantern", name: "Lantern " + text(whole(n)), position: [0.0, 2.6, 0.0]});
        } else {
            emit("var.set", #{name: "quiet", value: quiet});
        }
    }
}
"""

SCRIPT_LIGHT = f"""// A lantern at rest on a dark brazier's disc lights it (the variable says so; a trigger shows
// the flame and the light); the lantern is gone. What this run queues is not committed yet,
// so the score it says counts the lighting by hand.
let live = variable("lantern");
if variable("phase") == 1.0 && live > 0.0 {{
    let name = "Lantern " + text(whole(live));
    let p = position(name);
    if held("Liese") != id(name) && held("Senne") != id(name) && speed(name) < 1.0 {{
        let lit = "";
        let who = "";
        let w = variable("lit_w1") + variable("lit_w2") + variable("lit_w3");
        let e = variable("lit_e1") + variable("lit_e2") + variable("lit_e3");
        for side in ["West", "East"] {{
            let west = side == "West";
            for i in 0..3 {{
                let key = "lit_" + (if west {{ "w" }} else {{ "e" }}) + text(i + 1);
                if lit == "" && variable(key) == 0.0
                    && distance(p, [if west {{ {WEST} }} else {{ {EAST} }}, 1.35, (i - 1) * 4.0]) < 0.8 {{
                    lit = key;
                    who = if west {{ "Liese" }} else {{ "Senne" }};
                    if west {{ w += 1.0; }} else {{ e += 1.0; }}
                    emit("var.set", #{{name: key, value: 1.0}});
                }}
            }}
        }}
        if lit != "" {{
            emit("entity.remove", #{{id: name}});
            emit("var.set", #{{name: "lantern", value: 0.0}});
            emit("var.set", #{{name: "quiet", value: 0.0}});
            emit("message.show", #{{text: #{{key: "kindle_isle.msg_score", args: #{{who: who, w: w, e: e}}}}, seconds: 4, role: "objective"}});
        }}
    }}
}}
"""

SCRIPT_END = """// The end of the round: three lit on a side, or the three minutes gone. The result stands
// ten seconds (the judge's last script makes the next round then).
if variable("phase") == 1.0 {
    let w = variable("lit_w1") + variable("lit_w2") + variable("lit_w3");
    let e = variable("lit_e1") + variable("lit_e2") + variable("lit_e3");
    emit("var.set", #{name: "score_w", value: w});
    emit("var.set", #{name: "score_e", value: e});
    let ticks = variable("round_ticks");
    if w >= 3.0 || e >= 3.0 || ticks >= 10800.0 {
        let winner = "none";
        if w >= 3.0 || (ticks >= 10800.0 && w > e) { winner = "Liese"; }
        else if e >= 3.0 || (ticks >= 10800.0 && e > w) { winner = "Senne"; }
        // A lantern still in play goes with the round.
        let live = variable("lantern");
        if live > 0.0 { emit("entity.remove", #{id: "Lantern " + text(whole(live))}); }
        emit("var.set", #{name: "lantern", value: 0.0});
        emit("var.set", #{name: "winner", value: winner});
        emit("var.set", #{name: "phase", value: 3.0});
        emit("objective.set", #{id: "match", status: if winner == "none" { "failed" } else { "done" }});
        emit("sound.emit", #{entity: "Lantern Stone", level_db: 100.0,
            event: if w >= 3.0 || e >= 3.0 { "kindle_isle.won" } else if winner == "none" { "kindle_isle.draw" } else { "kindle_isle.lost" }});
        emit("message.show", #{text: #{key: "kindle_isle.msg_" + (if w >= 3.0 || e >= 3.0 { "win" } else if winner == "none" { "draw" } else { "time" }),
            args: #{winner: winner}}, seconds: 10, role: "objective"});
    }
}
"""

SCRIPT_REMATCH = f"""// Ten seconds after the round, or when a player asks (the pack's `rematch` action, in a
// record: every peer sees it), the braziers go out and the round begins again.
if variable("phase") == 3.0 {{
    let t = variable("result_ticks") + 6.0;
    let again = action("Liese", "rematch") + action("Senne", "rematch");
    if t >= 600.0 || again > 0.0 {{
        for brazier in ["West Brazier 1", "West Brazier 2", "West Brazier 3", "East Brazier 1", "East Brazier 2", "East Brazier 3"] {{
            emit("entity.set_component", #{{id: brazier, component: #{{type: "light",
                color: [1.0, 0.55, 0.2], intensity_cd: 450.0, range_m: 13.0, offset_m: [0.0, 1.25, 0.0], on: false}}}});
            emit("entity.set", #{{id: brazier + " Flame", visible: false}});
        }}
        for key in ["lit_w1", "lit_w2", "lit_w3", "lit_e1", "lit_e2", "lit_e3"] {{
            emit("var.set", #{{name: key, value: 0.0}});
        }}
        emit("entity.set", #{{id: "Liese", position: [{PLAYERS[0][1][0]}, {TOP}, {PLAYERS[0][1][2]}], rotation_y_deg: {PLAYERS[0][2]}}});
        emit("entity.set", #{{id: "Senne", position: [{PLAYERS[1][1][0]}, {TOP}, {PLAYERS[1][1][2]}], rotation_y_deg: {PLAYERS[1][2]}}});
        for pair in [["score_w", 0.0], ["score_e", 0.0], ["lantern", 0.0], ["spawned", 0.0], ["quiet", 0.0],
            ["round_ticks", 0.0], ["time_left", 180.0], ["result_ticks", 0.0]] {{
            emit("var.set", #{{name: pair[0], value: pair[1]}});
        }}
        emit("var.set", #{{name: "time_text", value: "3:00"}});
        emit("var.set", #{{name: "winner", value: "none"}});
        emit("var.set", #{{name: "round", add: 1}});
        emit("objective.set", #{{id: "match", status: "open"}});
        emit("var.set", #{{name: "phase", value: 1.0}});
        emit("message.show", #{{text: #{{key: "kindle_isle.msg_round", args: #{{round: variable("round") + 1.0}}}}, seconds: 4, role: "objective"}});
    }} else {{
        emit("var.set", #{{name: "result_ticks", value: t}});
    }}
}}
"""

SCRIPTS = [
    ("judge-1-clock", SCRIPT_CLOCK), ("judge-2-spawn", SCRIPT_SPAWN), ("judge-3-light", SCRIPT_LIGHT),
    ("judge-4-end", SCRIPT_END), ("judge-5-rematch", SCRIPT_REMATCH),
]

def step(command: str, params) -> list:
    return [command, params]


def main() -> None:
    b = []
    add = lambda name, position, components, **more: b.append(
        step("entity.add", dict(name=name, position=position, components=components, **more))
    )
    b.append(step("terrain.set", {"kind": "grid", "size_m": 128, "cell_m": 1,
                                  "cols": NODES, "rows": NODES,
                                  "heights": [h for row in HEIGHTS for h in row]}))
    b.append(step("terrain.layers", {"layers": [
        {"name": "grass", "color": [0.23, 0.3, 0.15], "roughness": 0.95}]}))
    b.append(step("environment.set", {
        "time_of_day_h": 18.3, "day_of_year": 290, "latitude_deg": 50.85,
        "cloud_cover": 0.3, "mist": 0.12, "wind_direction_deg": 240, "wind_speed_mps": 1.5}))
    b.append(step("camera.set", {"mode": "third_person", "fov_deg": 70.0}))
    b.append(step("sound.set", {"enabled": True}))
    # The sea, everywhere past the island.
    add("Sea", [0.0, 0.0, 0.0], [{"type": "water"}])
    # The parapet: four walls round the lawn, too high to jump and higher than a throw goes.
    half = WALL + WALL_T / 2
    stone = [0.42, 0.41, 0.38]
    for name, position, size in [
        ("Wall North", [0.0, TOP, -WALL], [2 * half, WALL_H, WALL_T]),
        ("Wall South", [0.0, TOP, WALL], [2 * half, WALL_H, WALL_T]),
        ("Wall West", [-WALL, TOP, 0.0], [WALL_T, WALL_H, 2 * half]),
        ("Wall East", [WALL, TOP, 0.0], [WALL_T, WALL_H, 2 * half]),
    ]:
        add(name, position, [{"type": "shape", "kind": "box", "size": size, "color": stone, "solid": True}])
    # The stone in the middle where every lantern appears and rests: a low slab a character
    # steps onto.
    add("Lantern Stone", [0.0, TOP, 0.0], [
        {"type": "shape", "kind": "cylinder", "size": [1.4, 0.08, 1.4], "color": [0.56, 0.54, 0.5], "solid": True}])
    # Six braziers: an iron post with a light that is off, a bronze bowl on it, and a flame
    # over the bowl (its glow and embers with it) that is hidden until the judge lights it.
    for name, position in BRAZIERS:
        add(name, position, [POST, dict(LIGHT, on=False)])
        add(name + " Bowl", [position[0], TOP + BOWL_Y, position[2]], [BOWL])
        add(name + " Flame", [position[0], TOP + 1.08, position[2]], [FLAME["shape"], FLAME["glow"], EMBERS])
        b.append(step("entity.set", {"id": name + " Flame", "visible": False}))
    # The lantern, once, as a prefab: the judge spawns it with its frame and handle.
    b.append(step("prefab.add", {"id": "lantern", "name": "Lantern", "components": [
        GLASS,
        {"type": "body", "mass_kg": 2.0, "friction": 0.8, "restitution": 0.15, "carry": "one_hand"},
        {"type": "light", "color": [1.0, 0.62, 0.25], "intensity_cd": 110.0, "range_m": 10.0, "on": True},
        {"type": "glow", "size_m": [0.2, 0.26], "color": [1.0, 0.78, 0.42], "strength": 0.8, "two_sided": True},
        {"type": "tags", "tags": ["lantern"]},
    ], "children": LANTERN_PARTS}))
    # A brazier lit (the judge sets its variable): the light goes on, the flame shows (shape,
    # glow and embers together), and it sounds.
    for tag, side in (("w", "West"), ("e", "East")):
        for i, z in enumerate(ZS):
            name = f"{side} Brazier {i + 1}"
            b.append(step("trigger.add", {
                "id": f"light-{tag}{i + 1}", "once": False,
                "when": {"event": "var", "name": f"lit_{tag}{i + 1}"},
                "if": {"var": f"lit_{tag}{i + 1}", "op": "==", "value": 1},
                "do": [
                    step("entity.set_component", {"id": name, "component": dict(LIGHT, on=True)}),
                    step("entity.set", {"id": name + " Flame", "visible": True}),
                    step("sound.emit", {"entity": name, "event": "kindle_isle.lit", "level_db": 96.0}),
                ]}))
    # The two players: Liese in the west facing east, Senne in the east facing west, each the
    # mannequin in the colour of her or his side.
    for name, position, facing, model in PLAYERS:
        add(name, position, [
            {"type": "character", "throw": THROW},
            {"type": "model", "asset": model, "collider": "none"},
            {"type": "tags", "tags": ["player"]}], rotation_y_deg=facing)
    # The rules' state.
    for name, value in [
        ("phase", 0), ("count", 0), ("score_w", 0), ("score_e", 0),
        ("lit_w1", 0), ("lit_w2", 0), ("lit_w3", 0), ("lit_e1", 0), ("lit_e2", 0), ("lit_e3", 0),
        ("lantern", 0), ("spawned", 0), ("quiet", 0), ("round_ticks", 0), ("time_left", 180),
        ("winner", "none"), ("result_ticks", 0), ("round", 1), ("time_text", "3:00"),
    ]:
        b.append(step("var.set", {"name": name, "value": value}))
    b.append(step("objective.add", {"id": "match", "title": "Light three of your braziers before the other side does"}))
    for sid, source in SCRIPTS:
        assert len(source) <= 2000, (sid, len(source))
        b.append(step("script.add", {"id": sid, "when": dict(EVERY), "source": source}))
    message = lambda key, seconds, role=None: step("message.show", {
        "text": {"key": key}, "seconds": seconds, **({"role": role} if role else {})})
    b.append(step("trigger.add", {"id": "welcome", "once": True, "when": {"event": "start"},
                                  "do": [message("kindle_isle.msg_welcome", 6)]}))
    b.append(step("trigger.add", {"id": "go", "when": {"event": "var", "name": "phase"},
                                  "if": {"var": "phase", "op": "==", "value": 1},
                                  "do": [message("kindle_isle.msg_go", 4, "objective")]}))
    # The lantern's sounds, as it is taken, set down or dropped, thrown, and as it lands: the
    # body events say who handled it (`who`) and the body (`$target`).
    sound = lambda entity, event_id, level: step("sound.emit", {
        "entity": entity, "event": event_id, "level_db": level})
    for tid, when, entity, event_id, level in [
        ("taken", {"event": "picked_up", "who": "tag:player"}, "$target", "kindle_isle.take", 80.0),
        ("dropped", {"event": "put_down", "who": "tag:player"}, "$target", "kindle_isle.drop", 86.0),
        ("thrown", {"event": "thrown", "who": "tag:player"}, "$who", "kindle_isle.throw", 84.0),
        ("landed", {"event": "item_landed", "item": "tag:lantern"}, "$target", "kindle_isle.land", 92.0),
    ]:
        b.append(step("trigger.add", {"id": tid, "once": False, "when": when,
                                      "do": [sound(entity, event_id, level)]}))
    with open(OUT, "w", encoding="utf-8") as f:
        json.dump(b, f, indent=1, ensure_ascii=False)
        f.write("\n")
    print("wrote", os.path.normpath(OUT), len(b), "steps")


if __name__ == "__main__":
    main()
