#!/usr/bin/env python3
"""Prints the ticks a playthrough's own steps add up to: what `play --ticks` is given to stop
where the script stops."""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
for name in sys.argv[1:] or ["haul", "playthrough"]:
    path = name if os.path.exists(name) else os.path.join(HERE, "..", name + ".json")
    with open(path, encoding="utf-8") as f:
        steps = json.load(f)
    ticks = sum(p["ticks"] for c, p in steps if c == "sim.step")
    print(f"{os.path.basename(path)}: {len(steps)} commands, {ticks} ticks = {ticks / 60:.2f} s")
