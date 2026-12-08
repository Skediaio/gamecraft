#!/usr/bin/env python3
"""Measures the road under the car's wheels at every reset spot, for the reset rule.

    python3 examples/ridgeback-run/tools/slopes.py

Opens the world that build.json built (world.gamecraft), asks `query.ground` under the four
wheels of a car standing on each `Reset k` (its heading is the world's `yaw<k>`), and writes
slopes.json: the pitch and roll that put the car level with the road there, per spot.
tools/generate.py reads that file into build.json (`var.set pitch<k>`, `roll<k>`), so the
committed world holds the measurements and the reset rule stands the car on the road as it
is, without working anything out while the race runs. tools/make_project.sh runs this after a
first build and builds again when a measurement changed. Needs a built CLI; run it on a
build server.
"""

import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import car  # noqa: E402
from cli import Cli, build  # noqa: E402


def axles():
    """How far the car's front axle is ahead of its origin and its rear axle behind it (the
    car's front is -z in its own frame), and how far its wheels are to each side."""
    front = -min(wheel["position"][2] for wheel in car.wheels())
    rear = max(wheel["position"][2] for wheel in car.wheels())
    half_track = max(abs(wheel["position"][0]) for wheel in car.wheels())
    return front, rear, half_track


def level_with(ground, x, z, heading):
    """The pitch (the front raised is positive) and the roll (the top tipped to the left is
    positive) of a car on `heading` whose wheels all touch the ground around (`x`, `z`)."""
    ahead, behind, half = axles()
    radians = math.radians(heading)
    forward = (-math.sin(radians), -math.cos(radians))
    left = (-math.cos(radians), math.sin(radians))

    def atalong(dx, dz):
        return ground(round(x + dx, 3), round(z + dz, 3))

    front = atalong(ahead * forward[0], ahead * forward[1])
    rear = atalong(-behind * forward[0], -behind * forward[1])
    left_side = atalong(half * left[0], half * left[1])
    right_side = atalong(-half * left[0], -half * left[1])
    pitch = math.degrees(math.atan2(front - rear, ahead + behind))
    roll = math.degrees(math.atan2(right_side - left_side, 2 * half))
    return {"pitch": round(pitch, 3), "roll": round(roll, 3)}


def main():
    build(ROOT)
    cli = Cli(ROOT, file_="examples/ridgeback-run/world.gamecraft")
    try:
        world = cli.ask("world.inspect", limit=1000)["result"]
        spots = sorted((e for e in world["entities"] if e["name"].startswith("Reset ")),
                       key=lambda e: int(e["name"].split()[1]))
        # Every reset spot: where it is, and the heading the world keeps for it.
        points = {int(spot["name"].split()[1]): (spot["position"][0], spot["position"][2], 0.0)
                  for spot in spots}
        for k in points:
            x, z, _ = points[k]
            points[k] = (x, z, world["vars"][f"yaw{k}"])
        ahead, behind, half = axles()
        wheels = []
        for x, z, heading in points.values():
            radians = math.radians(heading)
            forward = (-math.sin(radians), -math.cos(radians))
            left = (-math.cos(radians), math.sin(radians))
            for distance, side in ((ahead, 0.0), (-behind, 0.0), (0.0, half), (0.0, -half)):
                wheels.append([round(x + distance * forward[0] + side * left[0], 3),
                               round(z + distance * forward[1] + side * left[1], 3)])
        asked = cli.ask("query.ground", points=wheels)["result"]["points"]
        heights = {(round(p["x"], 3), round(p["z"], 3)): p["height_m"] for p in asked}

        def height(x, z):
            return heights[(x, z)]

        out = {str(k): level_with(height, x, z, heading)
               for k, (x, z, heading) in sorted(points.items())}
    finally:
        cli.close()
    print("spots:", {k: [round(v[0], 2), round(v[1], 2), round(v[2], 1)]
                     for k, v in sorted(points.items())})
    path = os.path.join(GAME, "slopes.json")
    with open(path, "w", encoding="utf-8") as file:
        json.dump(out, file, indent=1, sort_keys=True)
        file.write("\n")
    print("wrote", path, json.dumps(out))


if __name__ == "__main__":
    main()
