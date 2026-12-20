#!/usr/bin/env python3
"""Drives the loader down the haul road to the scoop point as the playthrough does, and when
it stands still for a while, prints everything about it and tries what gets it going."""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import quarry  # noqa: E402
from cli import Cli  # noqa: E402


def main():
    cli_path = "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join(GAME, "world.gamecraft"),
              extra=("--pack", pack))
    try:
        cli.ask("sim.start")
        cli.ask("var.set", name="phase", value=1)
        cli.ask("sim.step", ticks=60)
        for to in [(4.0, 14.0), (-24.0, -23.0), (-44.0, -36.0), tuple(quarry.SCOOP_AT),
                   tuple(quarry.PIT_LOOP[0])]:
            cli.ask("ai.drive", entity="Player", to=list(to), speed_mps=6.0)
            still = 0
            for k in range(40):
                cli.ask("sim.step", ticks=30)
                d = cli.ask("ai.inspect", entity="Player")["result"]["drive"]
                v = cli.ask("vehicle.inspect", entity="Loader")["result"]
                if d is None or d.get("arrived") or d.get("gave_up"):
                    break
                if abs(v["speed_mps"]) < 0.3:
                    still += 1
                    if still == 6:
                        print(f"STUCK going to {to}:")
                        print(" ai:", json.dumps(d)[:400])
                        v2 = {k: v[k] for k in v if k != "wheels"}
                        print(" vehicle:", json.dumps(v2)[:1500])
                        print(" wheels:", json.dumps(v["wheels"])[:1500])
                        print(" input:", json.dumps(cli.ask("controls.state")["result"])[:600]
                              if cli.ask("controls.state").get("result") else None)
                        print(" character:", json.dumps(cli.ask("entity.get", id="Player")["result"])[:900])
                        break
                else:
                    still = 0
            print(f"leg {to}: {d and {k: d[k] for k in ('arrived', 'gave_up', 'distance_m')}} "
                  f"speed={round(v['speed_mps'], 2)}")
            if d and d.get("gave_up"):
                break
    finally:
        cli.close()


if __name__ == "__main__":
    main()
