#!/usr/bin/env python3
"""Generates the cave of Hollow Bell from a seed, as engine commands only.

Writes `build.json` (the `gamecraft-cli run` script that builds the world from nothing) and
`playthrough.json` (the `gamecraft-cli play` script of a player who wins) next to this tool's
parent directory. Standard library only.

    python3 tools/generate.py [--seed 8]

The cave: a hub of 14 m by 14 m with the way out through a gate in its north wall, and five
chambers of about 8 m by 8 m around it, each hung with a bronze chime, each reached from the
hub by a straight tunnel 3 m wide. The seed moves the chambers (their direction and their
distance), their size and the order of the chimes' names; the hub, the gate and the width of
the tunnels are fixed, so the playthrough can walk every leg in a straight line.

Coordinates: x east, z south (north is -z), y up, metres. A yaw turns counter-clockwise from
north, so a box whose long side (its `size` x) must lie along a direction `t` degrees east of
south-less east (the angle in the x-z plane from +x towards +z) is turned by -t. A box shape
stands on its entity's position (its `size` is its extent, its bottom at the position).
"""

import argparse
import json
import math
import random
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXAMPLE = HERE.parent

WALL_H = 4.0          # the walls of every room and tunnel
WALL_T = 0.4          # their thickness
CEIL_T = 0.3
HUB_HALF = 7.0        # the hub's inner half-size
TUNNEL_HALF = 1.5     # a tunnel's inner half-width
EXIT_HALF = 1.5       # the way out's inner half-width
ROCK = [0.16, 0.15, 0.14]
BRONZE = [0.72, 0.45, 0.2]
GATE_COLOR = [0.05, 0.05, 0.06]
GATE_Z = -(HUB_HALF + WALL_T / 2)       # the gate stands in the hub's north wall
EXIT_END_Z = -(HUB_HALF + WALL_T + 4.8)  # the far wall of the way out
EXIT_ZONE_Z = EXIT_END_Z + 1.7
RUN_MPS = 5.0         # a character's running speed
TICK_HZ = 60
STOP_SHORT_M = 2.5    # the playthrough stops this far before a chime
CHIME_HANG_M = 2.2    # a chime hangs this high
CHIME_REACH_M = 4.5
CHIME_NAMES = ["East", "South-East", "South", "South-West", "West"]


def cmd(command, params):
    return [command, params]


def box(position, size, rotation=0.0, solid=True, color=ROCK, extra=None, name=None):
    components = [{"type": "shape", "kind": "box", "size": size, "color": color}]
    if solid:
        components[0]["solid"] = True
    if extra:
        components.extend(extra)
    params = {"position": [round(position[0], 3), round(position[1], 3), round(position[2], 3)],
              "rotation_y_deg": round(rotation, 3), "components": components}
    if name:
        params["name"] = name
    return cmd("entity.add", params)


def tags(*names):
    return {"type": "tags", "tags": list(names)}


def dir_of(angle_deg):
    """The unit vector of `angle_deg`: in the x-z plane from +x towards +z."""
    return math.cos(math.radians(angle_deg)), math.sin(math.radians(angle_deg))


def perp_of(angle_deg):
    dx, dz = dir_of(angle_deg)
    return -dz, dx


def along(point, vector, distance):
    return point[0] + vector[0] * distance, point[1] + vector[1] * distance


def segments(lo, hi, openings):
    """The stretches of a wall from `lo` to `hi` not covered by the (merged) `openings`."""
    out = []
    at = lo
    for (a, b) in sorted(openings):
        if b <= at or a >= hi:
            continue
        if a > at:
            out.append((at, a))
        at = max(at, b)
    if at < hi:
        out.append((at, hi))
    return [(a, b) for (a, b) in out if b - a > 0.05]


def hub_wall_openings(chambers):
    """Per hub wall (`north`, `south`, `east`, `west`): the openings the tunnels need, as
    stretches along the wall (x for the north and south walls, z for the east and west)."""
    openings = {"north": [], "south": [], "east": [], "west": []}
    for chamber in chambers:
        dx, dz = dir_of(chamber["angle"])
        t_x = HUB_HALF / abs(dx) if abs(dx) > 1e-9 else math.inf
        t_z = HUB_HALF / abs(dz) if abs(dz) > 1e-9 else math.inf
        # The tunnel is met by the wall it crosses first; its opening is the tunnel's width
        # as the wall sees it, a little wider for the wall's thickness.
        if t_x < t_z:
            wall = "east" if dx > 0 else "west"
            at = t_x * dz
            half = (TUNNEL_HALF + 0.2) / abs(dx)
        else:
            wall = "south" if dz > 0 else "north"
            at = t_z * dx
            half = (TUNNEL_HALF + 0.2) / abs(dz)
        openings[wall].append((at - half, at + half))
    return openings


def build(seed):
    rng = random.Random(seed)
    angles = [0.0, 30.0, 90.0, 150.0, 180.0]
    chambers = []
    for i, base in enumerate(angles):
        chambers.append({
            "angle": base + rng.uniform(-5.0, 5.0),
            "distance": rng.uniform(21.0, 26.0),
            "half": rng.uniform(3.6, 4.4),
            "name": CHIME_NAMES[i],
        })
    script = []
    add = script.append

    add(cmd("terrain.set", {"kind": "flat", "size_m": 96, "cell_m": 2}))
    add(cmd("environment.set", {"time_of_day_h": 0.0, "dark_night": True,
                                "cloud_cover": 1.0, "wind_speed_mps": 0.0, "mist": 0.0}))
    add(cmd("sound.set", {}))

    # The hub: four walls with the openings of the tunnels and of the way out, a ceiling.
    openings = hub_wall_openings(chambers)
    openings["north"].append((-EXIT_HALF, EXIT_HALF))
    span = HUB_HALF + WALL_T
    for (a, b) in segments(-span, span, openings["north"]):
        add(box([(a + b) / 2, 0.0, -(HUB_HALF + WALL_T / 2)], [b - a, WALL_H, WALL_T]))
    for (a, b) in segments(-span, span, openings["south"]):
        add(box([(a + b) / 2, 0.0, HUB_HALF + WALL_T / 2], [b - a, WALL_H, WALL_T]))
    for (a, b) in segments(-span, span, openings["east"]):
        add(box([HUB_HALF + WALL_T / 2, 0.0, (a + b) / 2], [WALL_T, WALL_H, b - a]))
    for (a, b) in segments(-span, span, openings["west"]):
        add(box([-(HUB_HALF + WALL_T / 2), 0.0, (a + b) / 2], [WALL_T, WALL_H, b - a]))
    add(box([0.0, WALL_H, 0.0], [2 * span, CEIL_T, 2 * span]))
    add(cmd("entity.add", {"name": "Hub", "position": [0.0, 0.0, 0.0], "components": [
        {"type": "zone", "shape": "circle", "radius_m": HUB_HALF - 0.5},
        {"type": "audio_zone", "shape": "box", "size": [2 * HUB_HALF - 0.4, 2 * HUB_HALF - 0.4],
         "height_m": WALL_H, "environment": "hub", "priority": 2},
        tags("hub")]}))

    # The way out: a short passage north of the hub, closed by the gate until it opens.
    passage_len = -EXIT_END_Z - (HUB_HALF + WALL_T)
    mid_z = (GATE_Z - WALL_T / 2 + EXIT_END_Z) / 2
    add(box([-(EXIT_HALF + WALL_T / 2), 0.0, mid_z], [WALL_T, WALL_H, passage_len + WALL_T]))
    add(box([EXIT_HALF + WALL_T / 2, 0.0, mid_z], [WALL_T, WALL_H, passage_len + WALL_T]))
    add(box([0.0, 0.0, EXIT_END_Z - WALL_T / 2], [2 * EXIT_HALF + 2 * WALL_T, WALL_H, WALL_T]))
    add(box([0.0, WALL_H, mid_z], [2 * EXIT_HALF + 2 * WALL_T, CEIL_T, passage_len + WALL_T]))
    add(box([0.0, 0.0, GATE_Z], [2 * EXIT_HALF, WALL_H, WALL_T], color=GATE_COLOR,
            name="Gate"))
    add(cmd("entity.add", {"name": "Way out", "position": [0.0, 0.0, EXIT_ZONE_Z], "components": [
        {"type": "zone", "shape": "circle", "radius_m": 1.3},
        {"type": "audio_zone", "shape": "box", "size": [2 * EXIT_HALF, 4.8], "height_m": WALL_H,
         "environment": "tunnel"},
        tags("exit")]}))

    # The chambers and their tunnels.
    for chamber in chambers:
        angle, d, h = chamber["angle"], chamber["distance"], chamber["half"]
        dx, dz = dir_of(angle)
        px, pz = perp_of(angle)
        centre = (d * dx, d * dz)
        yaw = -angle
        # The tunnel: from a little inside the hub's opening to the chamber's near wall.
        r0, r1 = HUB_HALF - 0.4, d - h
        length = r1 - r0
        rm = (r0 + r1) / 2
        for side in (-1, 1):
            wx, wz = along((rm * dx, rm * dz), (px, pz), side * (TUNNEL_HALF + WALL_T / 2))
            add(box([wx, 0.0, wz], [length, WALL_H, WALL_T], rotation=yaw))
        add(box([rm * dx, WALL_H, rm * dz], [length, CEIL_T, 2 * TUNNEL_HALF + 2 * WALL_T],
                rotation=yaw))
        add(cmd("entity.add", {"position": [round(rm * dx, 3), 0.0, round(rm * dz, 3)],
                               "rotation_y_deg": round(yaw, 3), "components": [
            {"type": "audio_zone", "shape": "box", "size": [length, 2 * TUNNEL_HALF],
             "height_m": WALL_H, "environment": "tunnel"}]}))
        # The chamber: a near wall with the tunnel's gap, a far wall, two side walls, a ceiling.
        gap = TUNNEL_HALF
        seg = (2 * h - 2 * gap) / 2
        for side in (-1, 1):
            wx, wz = along(centre, (dx, dz), -(h + WALL_T / 2))
            wx, wz = along((wx, wz), (px, pz), side * (gap + seg / 2))
            add(box([wx, 0.0, wz], [WALL_T, WALL_H, seg], rotation=yaw))
        wx, wz = along(centre, (dx, dz), h + WALL_T / 2)
        add(box([wx, 0.0, wz], [WALL_T, WALL_H, 2 * h + 2 * WALL_T], rotation=yaw))
        for side in (-1, 1):
            wx, wz = along(centre, (px, pz), side * (h + WALL_T / 2))
            add(box([wx, 0.0, wz], [2 * h + 2 * WALL_T, WALL_H, WALL_T], rotation=yaw))
        add(box([centre[0], WALL_H, centre[1]], [2 * h + 2 * WALL_T, CEIL_T, 2 * h + 2 * WALL_T],
                rotation=yaw))
        add(cmd("entity.add", {"name": f"{chamber['name']} chamber",
                               "position": [round(centre[0], 3), 0.0, round(centre[1], 3)],
                               "rotation_y_deg": round(yaw, 3), "components": [
            {"type": "zone", "shape": "circle", "radius_m": round(h - 0.3, 3)},
            {"type": "audio_zone", "shape": "box", "size": [2 * h, 2 * h], "height_m": WALL_H,
             "environment": "chamber", "priority": 2},
            tags("chamber")]}))
        # The chime, hanging over the chamber's centre.
        add(cmd("entity.add", {"name": f"Chime {chamber['name']}",
                               "position": [round(centre[0], 3), CHIME_HANG_M, round(centre[1], 3)],
                               "components": [
            {"type": "shape", "kind": "cylinder", "size": [0.6, 1.6, 0.6], "color": BRONZE},
            {"type": "interactable", "reach_m": CHIME_REACH_M, "prompt": "Ring the chime"},
            tags("chime")]}))

    # The player, a faint light at the belt, and the bell in hand.
    add(cmd("entity.add", {"name": "Player", "at": [0, 0], "components": [
        {"type": "character"},
        {"type": "light", "color": [1.0, 0.85, 0.6], "intensity_cd": 0.5, "range_m": 3},
        tags("player")]}))

    # The scenario.
    add(cmd("var.set", {"name": "found", "value": 0}))
    add(cmd("var.set", {"name": "rung", "value": 1}))
    add(cmd("var.set", {"name": "open", "value": 0}))
    add(cmd("objective.add", {"id": "escape",
                              "title": "Find the five bronze chimes, ring your bell beside the last one and leave by the north gate"}))
    for chamber in chambers:
        add(cmd("objective.add", {"id": f"chime-{slug(chamber['name'])}",
                                  "title": f"Ring the chime of the {chamber['name']} chamber"}))
    add(cmd("objective.add", {"id": "open-way", "title": "Ring your bell beside the last chime"}))
    add(cmd("objective.add", {"id": "reach-exit", "title": "Leave by the north gate"}))
    add(cmd("timer.add", {"id": "ring-again", "duration_s": 2}))
    add(cmd("timer.add", {"id": "tide", "duration_s": 600}))
    add(cmd("audio.bus.add", {"name": "bell", "parent": "effects", "volume_db": 0}))
    add(cmd("audio.bus.add", {"name": "ambience", "parent": "music", "volume_db": -4}))
    add(cmd("music.add", {"id": "cave-dark", "files": ["assets/audio/music-cave-dark.wav"],
                          "loop": True, "volume_db": -8}))
    add(cmd("music.add", {"id": "cave-found", "files": ["assets/audio/music-cave-found.wav"],
                          "loop": True, "volume_db": -8}))
    add(cmd("music.add", {"id": "cave-open", "files": ["assets/audio/music-cave-open.wav"],
                          "loop": True, "volume_db": -6}))

    add(cmd("trigger.add", {"id": "start", "when": {"event": "start"}, "do": [
        {"command": "timer.start", "params": {"id": "tide"}},
        {"command": "music.play", "params": {"track": "cave-dark", "fade_s": 0}},
        {"command": "message.show", "params": {
            "text": "It is dark. Ring your bell (R) and the cave answers in light. Five chimes hang in the chambers around you.",
            "seconds": 12}}]}))
    # The bell: a ring of the hand bell, with its echoes, then two seconds before the next.
    add(cmd("trigger.add", {"id": "ring", "once": False,
                            "when": {"event": "action", "name": "ring", "on": True, "who": "tag:player"},
                            "if": {"var": "rung", "op": "==", "value": 1}, "do": [
        {"command": "sound.emit", "params": {"entity": "$who", "height_m": 1.2, "level_db": 95,
                                             "event": "bell.ring", "echo_rays": 48,
                                             "echo_max_m": 30, "reveal_s": 3,
                                             "color": [0.35, 0.65, 1.0]}},
        {"command": "var.set", "params": {"name": "rung", "value": 0}},
        {"command": "timer.start", "params": {"id": "ring-again"}}]}))
    add(cmd("trigger.add", {"id": "ring-again", "once": False,
                            "when": {"event": "timer", "timer": "ring-again"}, "do": [
        {"command": "var.set", "params": {"name": "rung", "value": 1}}]}))
    for chamber in chambers:
        name, slug_ = chamber["name"], slug(chamber["name"])
        chime = f"Chime {name}"
        # Entering a chamber: its chime hums, and the hum shows the room in a golden light.
        add(cmd("trigger.add", {"id": f"enter-{slug_}", "once": False,
                                "when": {"event": "enter", "zone": f"{name} chamber",
                                         "who": "tag:player"}, "do": [
            {"command": "message.show", "params": {
                "text": f"The {name} chamber. Something bronze hums in the dark.",
                "seconds": 6}},
            {"command": "sound.emit", "params": {"entity": chime, "level_db": 70,
                                                 "event": "chime.hum", "echo_rays": 48,
                                                 "echo_max_m": 12, "reveal_s": 3,
                                                 "color": [1.0, 0.85, 0.4]}}]}))
        add(cmd("trigger.add", {"id": f"chime-{slug_}",
                                "when": {"event": "interact", "target": chime, "who": "tag:player"},
                                "do": [
            {"command": "objective.set", "params": {"id": f"chime-{slug_}", "status": "done"}},
            {"command": "var.set", "params": {"name": "found", "add": 1}},
            {"command": "sound.emit", "params": {"entity": "$target", "height_m": 0.0,
                                                 "level_db": 100, "event": "chime.ring",
                                                 "echo_rays": 64, "echo_max_m": 14,
                                                 "reveal_s": 4, "color": [1.0, 0.85, 0.4]}},
            {"command": "music.play", "params": {"track": "cave-found", "fade_s": 3}},
            {"command": "message.show", "params": {
                "text": f"The chime of the {name} chamber rings: {{var:found}} of 5 found.",
                "seconds": 8}}]}))
        # The bell beside the last chime, once all five are found: the way out opens.
        add(cmd("trigger.add", {"id": f"open-{slug_}",
                                "when": {"event": "action", "name": "ring", "on": True,
                                         "who": "tag:player"},
                                "if": {"all": [
                                    {"var": "found", "op": ">=", "value": 5},
                                    {"expr": f"distance($who, \"{chime}\") < {CHIME_REACH_M}"},
                                ]}, "do": [
            {"command": "objective.set", "params": {"id": "open-way", "status": "done"}},
            {"command": "var.set", "params": {"name": "open", "value": 1}},
            {"command": "sound.emit", "params": {"entity": "Gate", "height_m": 2.0,
                                                 "level_db": 110, "event": "gate.open",
                                                 "echo_rays": 96, "echo_max_m": 30,
                                                 "reveal_s": 5, "color": [1.0, 0.6, 0.2]}},
            {"command": "entity.remove", "params": {"id": "Gate"}},
            {"command": "music.play", "params": {"track": "cave-open", "fade_s": 2}},
            {"command": "message.show", "params": {
                "text": "The last chime answers your bell. Far off, stone grinds aside: the north gate is open.",
                "seconds": 12}}]}))
    add(cmd("trigger.add", {"id": "escape",
                            "when": {"event": "enter", "zone": "Way out", "who": "tag:player"},
                            "if": {"var": "open", "op": "==", "value": 1}, "do": [
        {"command": "objective.set", "params": {"id": "reach-exit", "status": "done"}},
        {"command": "objective.set", "params": {"id": "escape", "status": "done"}},
        {"command": "message.show", "params": {
            "text": "You step out of the cave into the night. Hollow Bell is won.",
            "seconds": 30}}]}))
    add(cmd("trigger.add", {"id": "tide",
                            "when": {"event": "timer", "timer": "tide"},
                            "if": {"objective": "escape", "status": "open"}, "do": [
        {"command": "objective.set", "params": {"id": "escape", "status": "failed"}},
        {"command": "message.show", "params": {
            "text": "The spring tide fills the cave. Hollow Bell is lost.",
            "seconds": 30}}]}))
    return script, chambers


def slug(name):
    return name.lower().replace(" ", "-")


def ticks(distance):
    return int(round(distance / RUN_MPS * TICK_HZ))


def playthrough(chambers):
    """A player who rings the bell once at the start, walks to every chime in a straight line,
    stops `STOP_SHORT_M` before it, rings it, walks back to the hub's centre, and after the
    fifth rings the bell beside it and leaves by the north gate."""
    script = [
        ["sim.input", {"entity": "Player", "actions": {"ring": True}}],
        ["sim.step", {"ticks": 1}],
        ["sim.input", {"entity": "Player", "actions": {"ring": False}}],
        ["sim.step", {"ticks": 120}],
    ]
    for i, chamber in enumerate(chambers):
        dx, dz = dir_of(chamber["angle"])
        d = chamber["distance"]
        target = [round(dx * d, 2), round(dz * d, 2)]
        script.append(["sim.input", {"entity": "Player", "face": target, "forward": 1,
                                     "run": True, "interact": False}])
        script.append(["sim.step", {"ticks": ticks(d - STOP_SHORT_M)}])
        script.append(["sim.input", {"entity": "Player", "forward": 0, "interact": True}])
        script.append(["sim.step", {"ticks": 1}])
        if i == len(chambers) - 1:
            # Beside the last chime: the bell opens the way out.
            script.append(["sim.input", {"entity": "Player", "interact": False,
                                         "actions": {"ring": True}}])
            script.append(["sim.step", {"ticks": 1}])
            script.append(["sim.input", {"entity": "Player", "actions": {"ring": False}}])
            script.append(["sim.step", {"ticks": 1}])
        script.append(["sim.input", {"entity": "Player", "face": [0, 0], "forward": 1,
                                     "run": True, "interact": False}])
        script.append(["sim.step", {"ticks": ticks(d - STOP_SHORT_M)}])
    script.append(["sim.input", {"entity": "Player", "face": [0, round(EXIT_ZONE_Z, 2)],
                                 "forward": 1, "run": True}])
    # The far wall of the way out stops the player.
    script.append(["sim.step", {"ticks": ticks(-EXIT_END_Z + 2.0) + 60}])
    script.append(["sim.input", {"entity": "Player", "forward": 0}])
    return script


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--seed", type=int, default=8)
    args = parser.parse_args()
    script, chambers = build(args.seed)
    script_text = json.dumps(script, indent=1, ensure_ascii=False)
    (EXAMPLE / "build.json").write_text(script_text + "\n", encoding="utf-8")
    (EXAMPLE / "playthrough.json").write_text(
        json.dumps(playthrough(chambers), indent=1) + "\n", encoding="utf-8")
    for chamber in chambers:
        print(f"{chamber['name']}: angle {chamber['angle']:.1f}, distance {chamber['distance']:.1f}, "
              f"half {chamber['half']:.1f}")


if __name__ == "__main__":
    main()
