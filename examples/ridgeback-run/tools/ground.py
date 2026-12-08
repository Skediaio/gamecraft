#!/usr/bin/env python3
"""Dumps the generated terrain of the course as a picture and as numbers, to design the course
on it.

    python3 examples/ridgeback-run/tools/ground.py [--seed 12] [--out probe-out/ground]

Run it on a build server. It makes a world with the generator's terrain (`terrain.terrain()`),
asks `query.ground` for every 4 m and writes `<out>.png` (a hillshade, high is light, north up,
the origin at the centre, 4 m to a pixel) and `<out>.json` (the heights, row by row from the
north-west corner).
"""

import argparse
import json
import math
import os
import struct
import sys
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
import course  # noqa: E402
from cli import Cli, build  # noqa: E402

STEP = 4


def png(width, height, pixel):
    rows = bytearray()
    for y in range(height):
        rows.append(0)
        for x in range(width):
            rows.extend(pixel(x, y))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b""))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    ap.add_argument("--out", default=os.path.join(HERE, "..", "probe-out", "ground"))
    ap.add_argument("--relief", type=float)
    ap.add_argument("--feature", type=float)
    ap.add_argument("--octaves", type=int)
    ap.add_argument("--roughness", type=float)
    ap.add_argument("--seed", type=int)
    args = ap.parse_args()
    build(ROOT)
    c = Cli(ROOT, cli=args.cli)
    c.ask("file.new", name="ground", seed=1)
    for command, params in course.material_commands():
        c.ask(command, **params)
    t = course.terrain.terrain()
    for key in ("relief", "feature", "octaves", "roughness", "seed"):
        if getattr(args, key) is not None:
            t[{"relief": "relief_m", "feature": "feature_m"}.get(key, key)] = getattr(args, key)
    r = c.ask("terrain.set", **t)["result"]
    size, cell = t["size_m"], t["cell_m"]
    n = size // STEP
    xs = [-size / 2 + STEP / 2 + i * STEP for i in range(n)]
    points = [[x, z] for z in xs for x in xs]
    heights = []
    for i in range(0, len(points), 20000):
        got = c.ask("query.ground", points=points[i:i + 20000])["result"]["points"]
        heights += [p["height_m"] for p in got]
    c.close()
    grid = [heights[r * n:(r + 1) * n] for r in range(n)]
    lo, hi = min(heights), max(heights)
    print(f"terrain.set: {json.dumps(r)}")
    print(f"{n} x {n} samples, {lo:.2f} to {hi:.2f} m")
    # The steepest slope between neighbours, and how much of the ground is under 12 degrees.
    slopes = []
    for y in range(1, n - 1):
        for x in range(1, n - 1):
            gx = (grid[y][x + 1] - grid[y][x - 1]) / (2 * STEP)
            gz = (grid[y + 1][x] - grid[y - 1][x]) / (2 * STEP)
            slopes.append(math.degrees(math.atan(math.hypot(gx, gz))))
    slopes.sort()
    print(f"slope: median {slopes[len(slopes) // 2]:.1f} deg, 90% under {slopes[len(slopes) * 9 // 10]:.1f}, "
          f"99% under {slopes[len(slopes) * 99 // 100]:.1f}, max {slopes[-1]:.1f}")

    def shade(x, y):
        """A metre of height a shade: ten bands from deep green (low) to pale sand (high), and
        a dark line on every whole 5 m and a lighter one on every metre in between."""
        h = grid[y][x]
        v = (h - lo) / max(hi - lo, 0.001)
        band = min(9, int(v * 10))
        low, high = (0.22, 0.46, 0.24), (0.93, 0.88, 0.66)
        f = (band + 0.5) / 10
        r, g, b = (int(255 * (low[k] + (high[k] - low[k]) * f)) for k in range(3))
        if abs(h - 5 * round(h / 5)) < 0.12:
            return (20, 20, 20)
        if abs(h - round(h)) < 0.06:
            return (r // 2, g // 2, b // 2)
        return (r, g, b)

    # The heights every 40 m, for the design: rows from the north (z = -size / 2).
    print("heights every 40 m (rows north to south, columns west to east):")
    for r in range(0, n, 10):
        print(" ".join(f"{grid[r][x]:5.1f}" for x in range(0, n, 10)))

    os.makedirs(os.path.dirname(args.out), exist_ok=True)
    # Six pixels to a sample: 4 m of ground in each, legible as a picture. The origin is at
    # the centre of the picture; 40 m is ten samples.
    with open(args.out + ".png", "wb") as f:
        f.write(png(n * 6, n * 6, lambda x, y: shade(x // 6, y // 6)))
    with open(args.out + ".json", "w", encoding="utf-8") as f:
        json.dump({"size_m": size, "step_m": STEP, "heights": grid}, f)
    print("wrote", args.out + ".png", "and .json")


if __name__ == "__main__":
    main()
