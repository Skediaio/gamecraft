#!/usr/bin/env python3
"""Drives the loader leg by leg and prints where it is every two seconds: where the engine's
driver gets stuck (tools/trace.py's legs). A debugging aid.

    python3 examples/spoilbank/tools/drive_debug.py [GAMECRAFT_CLI]
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import quarry  # noqa: E402
from cli import Cli  # noqa: E402
from make_playthrough import DOWN, DOWNHILL, UP  # noqa: E402
from make_playthrough import DOWNHILL_MPS, DRIVE_MPS  # noqa: E402

LEGS = DOWN + UP + [(-22.0, 2.0), (4.0, 14.0), (22.0, 50.0)]


def main():
    cli_path = sys.argv[1] if len(sys.argv) > 1 else "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join("examples", "spoilbank", "world.gamecraft"),
              extra=("--pack", pack))
    try:
        cli.ask("sim.start")
        cli.ask("var.set", name="phase", value=1)
        cli.ask("sim.step", ticks=60)
        for leg, to in enumerate(LEGS):
            speed = DOWNHILL_MPS if tuple(to) in DOWNHILL else DRIVE_MPS
            cli.ask("ai.drive", entity="Player", to=list(to), speed_mps=speed)
            print(f"leg {leg} to {to} at {speed} m/s")
            for k in range(18):
                cli.ask("sim.step", ticks=120)
                d = cli.ask("ai.inspect", entity="Player")["result"]["drive"]
                v = cli.ask("vehicle.inspect", entity="Loader")["result"]
                body = cli.ask("entity.get", id="Loader")["result"]
                body["rotation_y_deg"] = body.get("rotation_y_deg", body.get("yaw_deg", 0.0))
                wheels = [(w["on"] is not None or w["contact"], round(w["compression_m"], 2),
                           round(w["slip_mps"], 1)) for w in v["wheels"]]
                print(f"  t+{(k + 1) * 2:>2}s pos={[round(c, 1) for c in body['position']]} "
                      f"yaw={round(body['rotation_y_deg'], 1)} gear={v['drivetrain']['gear']} "
                      f"steer={round(v['steer_deg'], 1)} dt={v['drivetrain'].get('shifting')} "
                      f"speed={round(v['speed_mps'], 2)} "
                      f"dist={round(d['distance_m'], 1)} arrived={d['arrived']} gave_up={d['gave_up']} "
                      f"wheels={wheels}")
                if d["arrived"] or d["gave_up"]:
                    break
    finally:
        cli.close()


if __name__ == "__main__":
    main()
