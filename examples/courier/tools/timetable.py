#!/usr/bin/env python3
"""Writes the patrol timetable of the Courier's world: where every character stands at each
second while the courier does nothing. A development tool of the example, run on a build host
through `tools/probe.sh`'s pattern:

    python3 tools/timetable.py CLI WORLD OUT.json [SECONDS=200]

`OUT.json` is a list, one entry per second: `{tick, characters: [{id, name, x, z, yaw, state}]}`.
"""

import json
import subprocess
import sys
import tempfile
from pathlib import Path


def main():
    cli, world, out = sys.argv[1], sys.argv[2], sys.argv[3]
    seconds = int(sys.argv[4]) if len(sys.argv) > 4 else 200
    lines = [json.dumps({"id": 1, "method": "engine.execute", "params": {"command": "sim.start", "params": {}}})]
    for i in range(seconds):
        lines.append(json.dumps({"id": 10 + i, "method": "engine.execute",
                                 "params": {"command": "sim.step", "params": {"ticks": 60}}}))
    with tempfile.NamedTemporaryFile("w", suffix=".jsonl", delete=False) as f:
        f.write("\n".join(lines) + "\n")
        name = f.name
    ran = subprocess.run([cli, "serve", "--file", world], stdin=open(name, encoding="utf-8"), capture_output=True,
                         text=True)
    Path(name).unlink()
    Path(out + ".log").write_text(ran.stdout, encoding="utf-8")
    if ran.returncode != 0:
        sys.exit(ran.stderr)
    table = []
    for line in ran.stdout.splitlines():
        if not line.startswith("{"):
            continue
        reply = json.loads(line)
        if not reply.get("ok"):
            print("error:", reply.get("error"), file=sys.stderr)
            continue
        result = reply["result"]
        if "characters" in result:
            table.append({
                "tick": result["tick"],
                "characters": [
                    {"id": c["id"], "name": c["name"], "x": round(c["position"][0], 2),
                     "z": round(c["position"][2], 2), "yaw": round(c.get("rotation_y_deg", 0.0), 1),
                     "state": (c.get("behaviour") or {}).get("state"),
                     "target": (c.get("behaviour") or {}).get("target")}
                    for c in result["characters"] if isinstance(c, dict)],
                "events": [e for e in result.get("events", []) if e.get("event") != "footstep"],
                "fired": result.get("fired"),
            })
    Path(out).write_text(json.dumps(table), encoding="utf-8")
    print(f"{len(table)} seconds written to {out}")


if __name__ == "__main__":
    main()
