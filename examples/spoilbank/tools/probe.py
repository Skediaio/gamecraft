#!/usr/bin/env python3
"""Prints what the engine says of the machines of the committed world (vehicle.inspect) and
what happens when the site opens after a second of play. A debugging aid for tools/trace.py.

    python3 examples/spoilbank/tools/probe.py [GAMECRAFT_CLI]
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli  # noqa: E402


def show(label, reply):
    print(label, json.dumps(reply["result"] if "result" in reply else reply)[:1800])


def main():
    cli_path = sys.argv[1] if len(sys.argv) > 1 else "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join("examples", "spoilbank", "world.gamecraft"),
              extra=("--pack", pack))
    try:
        show("sim.start", cli.ask("sim.start"))
        import quarry
        print("stakes:", [(x, z, round(cli.ask("query.ground_height", x=x, z=z)["result"]["height_m"], 3))
                          for x, z in quarry.stake_points()])
        show("sim.step", cli.ask("sim.step", ticks=60))
        show("loader", cli.ask("entity.get", id="Loader"))
        for name in ("Loader", "Dumper", "Dumper HD", "Excavator", "Dozer"):
            r = cli.proc
            line = json.dumps({"id": 1000, "method": "engine.execute", "params": {
                "command": "vehicle.inspect", "params": {"entity": name}}})
            cli.proc.stdin.write(line + "\n")
            cli.proc.stdin.flush()
            reply = json.loads(cli.proc.stdout.readline())
            show(name, reply)
        cli.ask("var.set", name="phase", value=1)
        cli.ask("sim.step", ticks=60)
        show("scenario", cli.ask("scenario.inspect"))
        show("player", cli.ask("entity.get", id="Player"))
        show("ai", cli.ask("ai.inspect", entity="Player"))
        # The pedal: what the vehicle says of itself under the driver's own input.
        cli.ask("sim.input", entity="Player", throttle=1.0, steer=0.0, brake=0.0)
        for _ in range(4):
            cli.ask("sim.step", ticks=60)
            state = cli.ask("vehicle.inspect", entity="Loader")["result"]
            wheels = [{k: w.get(k) for k in ("on", "compression_m", "force_n", "spin_rad_s", "slip_ratio")}
                      for w in state["wheels"]]
            print("under throttle:", json.dumps({k: state.get(k) for k in (
                "speed_mps", "sleeping", "problem", "input", "engine_runs", "substeps")}),
                  json.dumps(wheels))
        cli.ask("sim.input", entity="Player", throttle=0.0, steer=0.0, brake=1.0)
        cli.ask("sim.step", ticks=60)
        # The engine's driver: what it asks and what the loader does with it.
        cli.ask("ai.drive", entity="Player", to=[22.0, 20.0], speed_mps=5.0)
        for _ in range(3):
            cli.ask("sim.step", ticks=60)
            d = cli.ask("ai.inspect", entity="Player")["result"]["drive"]
            v = cli.ask("vehicle.inspect", entity="Loader")["result"]
            print("ai.drive:", json.dumps(d), "speed", v["speed_mps"], "input", json.dumps(v["input"]))
    finally:
        cli.close()
        print("STDERR:", cli.proc.stderr.read()[-6000:])


if __name__ == "__main__":
    main()
