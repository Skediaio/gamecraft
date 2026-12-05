#!/usr/bin/env python3
"""Asks the navigation mesh for the ways between the Courier's places over the control
protocol and prints each length against the straight distance: a development probe for the
town's layout (a way much longer than the line means a street is blocked or the mesh detours).
Run on a build host:

    python3 tools/paths.py CLI WORLD [FROM_X FROM_Z TO_X TO_Z ...]

Without places on the command line it asks the ways of the six legs of the playthrough.
"""

import json
import math
import subprocess
import sys

DEPOT, MARKET, WELL = (-27.0, -14.6), (27.0, 14.6), (-27.0, 14.6)
DOORS = {"Bakery": (-8.5, -0.9), "Forge": (0.0, 0.9), "Chandlery": (14.6, -10.5),
         "Mill": (-28.25, 0.9), "School": (14.6, 10.5), "Inn": (-15.7, -10.5)}
LEGS = [(DEPOT, DOORS["Bakery"]), (DEPOT, DOORS["Forge"]), (MARKET, DOORS["Chandlery"]),
        (WELL, DOORS["Mill"]), (MARKET, DOORS["School"]), (DEPOT, DOORS["Inn"])]


def main():
    cli, world = sys.argv[1], sys.argv[2]
    rest = [float(v) for v in sys.argv[3:]]
    legs = ([(tuple(rest[i:i + 2]), tuple(rest[i + 2:i + 4])) for i in range(0, len(rest), 4)]
            if rest else LEGS)
    lines = []
    for i, (a, b) in enumerate(legs):
        lines.append(json.dumps({"id": i, "method": "engine.execute", "params": {
            "command": "nav.path", "params": {"from": list(a), "to": list(b)}}}))
    ran = subprocess.run([cli, "serve", "--file", world], input="\n".join(lines),
                         capture_output=True, text=True)
    for line in ran.stdout.splitlines():
        if not line.startswith("{"):
            continue
        r = json.loads(line)
        res = r.get("result") or {}
        a, b = legs[r["id"]]
        straight = math.hypot(b[0] - a[0], b[1] - a[1])
        if res.get("ok"):
            print(f"{a} -> {b}: {res['length_m']:.1f} m over {res['polygons']} polygons "
                  f"(straight {straight:.1f} m)")
            print("   ", [[round(p[0], 2), round(p[2], 2)] for p in res["points"]])
        else:
            print(f"{a} -> {b}: NO WAY: {res.get('reason')}")


if __name__ == "__main__":
    main()
