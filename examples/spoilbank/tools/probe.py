#!/usr/bin/env python3
"""Prints what the engine says of the machines of the committed world after a second of
play: each vehicle, the actuators of its joints and its tool, and the ground at the stakes.
A debugging aid.

    python3 examples/spoilbank/tools/probe.py [GAMECRAFT_CLI]
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import machines  # noqa: E402
import quarry  # noqa: E402
from cli import Cli  # noqa: E402


def main():
    cli_path = sys.argv[1] if len(sys.argv) > 1 else "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join("examples", "spoilbank", "world.gamecraft"),
              extra=("--pack", pack))
    ask = lambda c, **p: cli.ask(c, **p)["result"]  # noqa: E731
    try:
        ask("sim.start")
        ask("sim.step", ticks=60)
        for name, make in machines.MACHINES.items():
            v = ask("vehicle.inspect", entity=name)
            print(name, json.dumps({k: v.get(k) for k in ("speed_mps", "gear", "problem")}),
                  [round(c, 2) for c in ask("entity.get", id=name)["position"]])
            entity, _ = make()
            for part in entity.get("parts", []):
                a = ask("joint.inspect", entity=part["name"]).get("actuator") or {}
                print("  ", part["name"], json.dumps({k: a.get(k) for k in
                                                      ("position_deg", "position_m", "stalled")}))
            tool = ask("tool.inspect", entity=machines.TOOL_OF[name])
            print("  ", machines.TOOL_OF[name], json.dumps({k: tool.get(k) for k in
                                                            ("kind", "load_m3", "tilt_deg", "edge")}))
        print("stakes:", [(x, z, round(ask("query.ground_height", x=x, z=z)["height_m"], 3))
                          for x, z in quarry.stake_points()])
    finally:
        cli.close()


if __name__ == "__main__":
    main()
