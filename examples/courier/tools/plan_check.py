#!/usr/bin/env python3
"""Checks a playthrough of `tools/generate.py` against the patrol timetable (the idle run
`tools/timetable.py` wrote) and, with `--auto`, finds when the courier leaves each hiding
place so that no patrol sees, hears or catches it. A development tool for tuning a
playthrough; the engine decides in the end.

    python3 tools/plan_check.py [.scratch/timetable.json] [--auto] [--lose]

The plan is a list of legs; a leg that ends at a hiding place (a point named `hide_*`, a
courtyard, a deep passage) or at a pick-up may be waited at. With `--auto` the tool moves the
departure from such a place later, one second at a time, until the legs up to the next hiding
place are clear; without it, it only reports what the watch would do.
"""

import argparse
import importlib.util
import json
import math
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("generate", HERE / "generate.py")
generate = importlib.util.module_from_spec(spec)
sys.modules["generate"] = generate
spec.loader.exec_module(generate)

SEE_M = generate.VIEW_M   # the watch's view range (the patrols' behaviour component)
FOV_DEG = 100.0     # and its field of view
CATCH_M = 1.3       # the radius of a patrol's catch zone
THRESHOLD_DB = 40.0
# Margins: the timetable has the patrols to half a metre and the engine steps its own way, so
# a plan that passes a threshold exactly is a plan that fails one run in two.
HEAR_BY = 1.5       # a step is taken as heard half again as far
SEE_BY = 1.15       # a character as seen a little farther
TOO_NEAR_M = 4.0    # a patrol this close is a danger whatever it looks at


def footprints():
    """`HOUSE`: the footprints of the houses, which block a line of sight; `SOLID`: those and
    every solid box the build script puts on the ground (a market counter, a post), which no
    leg may cross. The depot's roof is at 3.2 m and stops nobody."""
    houses, solid = [], []
    for block in generate.BLOCKS.values():
        for (x0, z0, w, d, _door, _tag) in block.houses():
            houses.append((x0, z0, x0 + w, z0 + d))
    solid += houses
    script, _doors = generate.build(5)
    for command, params in script:
        if command != "entity.add":
            continue
        for component in params.get("components", []):
            if component.get("type") == "shape" and component.get("solid", True) \
                    and component.get("kind") == "box" and params["position"][1] < 2.0:
                px, _py, pz = params["position"]
                sx, _sy, sz = component["size"]
                solid.append((px - sx / 2, pz - sz / 2, px + sx / 2, pz + sz / 2))
    return houses, solid


HOUSE, SOLID = footprints()


def blocked(ax, az, bx, bz):
    """Whether the segment a-b crosses a house."""
    for (x0, z0, x1, z1) in HOUSE:
        # Liang-Barsky: clip the segment to the rectangle.
        dx, dz = bx - ax, bz - az
        t0, t1 = 0.0, 1.0
        inside = True
        for p, q in ((-dx, ax - x0), (dx, x1 - ax), (-dz, az - z0), (dz, z1 - az)):
            if p == 0:
                if q < 0:
                    inside = False
                    break
            else:
                r = q / p
                if p < 0:
                    if r > t1:
                        inside = False
                        break
                    t0 = max(t0, r)
                else:
                    if r < t0:
                        inside = False
                        break
                    t1 = min(t1, r)
        if inside and t0 < t1:
            return True
    return False


def facing(yaw):
    return (-math.sin(math.radians(yaw)), -math.cos(math.radians(yaw)))


def hear_m(pace, crouch=False):
    """How far a step is heard: 60 dB at 1 m at the walking speed (50 crouched), softer by
    20 log10(pace) below it (design/sound.md); nothing standing still."""
    if pace <= 0.0:
        return 0.0
    level = (50.0 if crouch else 60.0) - 20.0 * math.log10(pace)
    return 2.0 ** ((level - THRESHOLD_DB) / 6.0)


def see_m(speed):
    """How far a moving character is seen: x1.5 at the walking speed, x2 running, in between
    in proportion (design/ballistics.md)."""
    return SEE_M * (1.0 + 0.5 * min(speed / generate.WALK, 2.0))


def leg(table, x, z, t, bx, bz, speed, crouch=False):
    """The courier walks from (x, z) to (b) from time t at `speed`: the flags, the nearest
    approach per patrol, the arrival time and the distance."""
    pace = speed / (generate.WALK * (generate.CROUCH_SHARE if crouch else 1.0))
    d = math.hypot(bx - x, bz - z)
    seconds = d / speed
    n = max(1, int(seconds * 4))
    nearest = {}
    for i in range(n + 1):
        tt = t + seconds * i / n
        sec = min(int(tt), len(table) - 1)
        px, pz = x + (bx - x) * i / n, z + (bz - z) * i / n
        for c in table[sec]["characters"]:
            if c["name"] == "Player":
                continue
            dist = math.hypot(c["x"] - px, c["z"] - pz)
            fx, fz = facing(c["yaw"])
            dot = (fx * (px - c["x"]) + fz * (pz - c["z"])) / dist if dist > 1e-6 else 1.0
            angle = math.degrees(math.acos(max(-1.0, min(1.0, dot))))
            seen = (dist <= see_m(speed) * SEE_BY and angle <= FOV_DEG / 2
                    and not blocked(c["x"], c["z"], px, pz))
            heard = dist <= hear_m(pace, crouch) * HEAR_BY
            prev = nearest.get(c["name"])
            better = prev is None or (seen and not prev[3]) or (not seen and not prev[3] and (
                (heard and not prev[4]) or (heard == prev[4] and dist < prev[0])))
            if better:
                nearest[c["name"]] = (dist, sec, angle, seen, heard)
    flags = []
    for name, (dist, sec, angle, seen, heard) in sorted(nearest.items()):
        if dist < TOO_NEAR_M:
            flags.append(f"CAUGHT by {name} at {sec}s")
        elif seen:
            flags.append(f"SEEN by {name} at {sec}s ({dist:.1f} m, {angle:.0f} deg)")
        elif heard:
            flags.append(f"heard by {name} at {sec}s ({dist:.1f} m)")
    return flags, nearest, t + seconds, d


def standing(table, x, z, t, seconds):
    """What the watch does while the courier stands still from t for `seconds`."""
    flags = []
    for sec in range(int(t), min(int(t) + int(seconds) + 1, len(table))):
        for c in table[sec]["characters"]:
            if c["name"] == "Player":
                continue
            dist = math.hypot(c["x"] - x, c["z"] - z)
            fx, fz = facing(c["yaw"])
            dot = (fx * (x - c["x"]) + fz * (z - c["z"])) / dist if dist > 1e-6 else 1.0
            angle = math.degrees(math.acos(max(-1.0, min(1.0, dot))))
            if dist < TOO_NEAR_M:
                flags.append(f"CAUGHT by {c['name']} at {sec}s")
            elif (dist <= SEE_M * SEE_BY and angle <= FOV_DEG / 2
                  and not blocked(c["x"], c["z"], x, z)):
                flags.append(f"SEEN by {c['name']} at {sec}s ({dist:.1f} m)")
    return flags


SAFE = ("depot", "well", "market", "es_court")


def is_safe(name):
    return name is not None and (name.startswith("hide") or name in SAFE)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("timetable", nargs="?", default=str(HERE.parent / ".scratch/timetable.json"))
    parser.add_argument("--lose", action="store_true")
    parser.add_argument("--auto", action="store_true")
    parser.add_argument("--max-wait", type=float, default=90.0)
    parser.add_argument("--verbose", action="store_true")
    parser.add_argument("--debug", action="store_true", help="show every tried departure time")
    args = parser.parse_args()
    table = json.load(open(args.timetable, encoding="utf-8"))
    script, doors = generate.build(5)
    route = generate.lose(doors) if args.lose else generate.playthrough(doors)
    ops = route.ops
    x, z = -27.0, -14.6
    t = 0.0
    total = 0.0
    waits = []
    bad = 0
    # The plan in stretches: a stretch starts where the courier may stand (the start, a
    # pick-up, a hiding place) and goes on to the next such place.
    stretches = []
    current = []
    for op in ops:
        current.append(op)
        name = op[4] if op[0] == "go" else None
        if op[0] == "interact" or is_safe(name):
            stretches.append(current)
            current = []
    if current:
        stretches.append(current)
    for stretch in stretches:
        waited = 0.0
        problem = ""
        while True:
            px, pz, pt = x, z, t
            lines = []
            flags_all = []
            still = standing(table, px, pz, pt, waited + 1.0) if args.auto else []
            for op in stretch:
                if op[0] == "go":
                    _, bx, bz, speed, name, crouch = op
                    flags, nearest, arrival, d = leg(table, px, pz, pt, bx, bz, speed, crouch)
                    lines.append((pt, arrival, op, flags, nearest, d))
                    flags_all += flags
                    px, pz, pt = bx, bz, arrival
                elif op[0] == "interact":
                    lines.append((pt, pt + 0.05, op, [], {}, 0.0))
                    pt += 0.05
            if not flags_all and not still:
                break
            problem = "; ".join(flags_all + still)
            if args.debug and int(t) % 1 == 0:
                print(f"        try t={t:.0f}: {problem[:150]}")
            if not args.auto or waited >= args.max_wait:
                break
            t += 1.0
            waited += 1.0
        if waited:
            waits.append((round(t - waited, 1), waited, problem[:90]))
            if args.verbose or flags_all:
                print(f"    wait {waited:.0f} s at ({x:.1f},{z:.1f}) until t={t:.1f}s   (first problem: {problem[:110]})")
        if flags_all:
            bad += 1
        for (t0, t1, op, flags, nearest, d) in lines:
            if op[0] != "go":
                print(f"t={t0:6.1f}s {op[0]} at ({x:.1f},{z:.1f})")
                continue
            name = op[4]
            stance = "crouch " if op[5] else ""
            print(f"t={t0:6.1f}->{t1:6.1f}s go {name:<12} ({op[1]:6.1f},{op[2]:6.1f}) {stance}{op[3]:.1f} m/s {d:5.1f} m  "
                  + ("; ".join(flags) if flags else "clear")
                  + ("  | " + " ".join(f"{n[-4:]}:{v[0]:.1f}" for n, v in sorted(nearest.items())) if args.verbose else ""))
            total += d
        x, z, t = px, pz, pt
    print(f"total {total:.0f} m, ends at {t:.1f}s, {bad} stretches with problems; waits: "
          + ", ".join(f"{a}->{a + b:.0f}s" for a, b, _ in waits))


if __name__ == "__main__":
    main()
