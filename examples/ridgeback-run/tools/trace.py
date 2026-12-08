#!/usr/bin/env python3
"""Replays one of the example's fixed scripts over `gamecraft-cli serve` and prints the car
after every step: where it is, how it moves, and what `vehicle.inspect` says of it. To see why
a car rolls, sticks or lands wrong after a script.

    python3 examples/ridgeback-run/tools/trace.py reset.json [--after 150] [--every 1]

It builds the world of tools/course.py, starts the simulation and runs the script as the tests
do (`apps/gamecraft-cli/tests/prototypes.rs`), a line at a time: every `sim.step` of more than
`--every` ticks is stepped in pieces of that many, and the car is printed after each piece.
After the script it steps `--after` more ticks (150: the 2.5 s the reset test steps) and prints
the car every `--every`. Run it on a build server: it builds the CLI.
"""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
GAME = os.path.abspath(os.path.join(HERE, ".."))
sys.path.insert(0, HERE)
import course  # noqa: E402
from cli import Cli, build  # noqa: E402
from drive import Drive  # noqa: E402

WHEEL_KEYS = ("contact", "surface", "spin_rad_s", "slip_longitudinal", "slip_lateral",
              "compression_m", "sinkage_m")


def show(drive, tag):
    """One line: the car's body, and what `vehicle.inspect` says of it and its wheels."""
    state = drive.ask("sim.state", **{"for": "Driver", "hash": False})
    body = next(b for b in state["bodies"] if b["name"] == "Car")
    v = drive.ask("vehicle.inspect", entity="Car")
    rest = {k: v[k] for k in v if k not in ("wheels",) and not isinstance(v[k], (list, dict))}
    nested = {k: v[k] for k in v if isinstance(v[k], dict) and k != "wheels"}
    wheels = [{k: w[k] for k in WHEEL_KEYS if k in w} for w in v.get("wheels", [])]
    print(tag, "pos", [round(q, 3) for q in body["position"]], "vel",
          [round(q, 3) for q in body["velocity_mps"]], "pitch", round(body["pitch_deg"], 2),
          "roll", round(body["roll_deg"], 2), "yaw", round(body["rotation_y_deg"], 1),
          "sleep", body["sleeping"], json.dumps(rest)[:500], json.dumps(nested)[:500],
          json.dumps(wheels)[:900], flush=True)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("script", help="a fixed script of the example, by its file name")
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    ap.add_argument("--after", type=int, default=150,
                    help="ticks stepped after the script (150: the reset test's 2.5 s)")
    ap.add_argument("--every", type=int, default=1,
                    help="the car is printed after every so many ticks")
    args = ap.parse_args()
    build(ROOT)
    c = Cli(ROOT, cli=args.cli)
    d = Drive(c, course.Track())
    d.build()
    d.ask("sim.start")
    steps = json.load(open(os.path.join(GAME, args.script), encoding="utf-8"))
    for command, params in steps:
        if command == "sim.step" and params.get("ticks"):
            left = params["ticks"]
            while left > 0:
                n = min(args.every, left)
                d.ask("sim.step", ticks=n)
                left -= n
                show(d, f"{command} +{n}")
        else:
            r = d.ask(command, **params)
            show(d, f"{command} {json.dumps(params)[:200]} -> {json.dumps(r)[:300]}")
    print(f"--- {args.after} more ticks")
    for _ in range(args.after // args.every):
        d.ask("sim.step", ticks=args.every)
        show(d, "after +{}".format(args.every))
    c.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
EOF