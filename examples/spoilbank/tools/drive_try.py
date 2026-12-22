#!/usr/bin/env python3
"""Puts the loader at a place and heading, orders a drive and prints what it does."""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli  # noqa: E402


def main():
    cli_path = sys.argv[1] if len(sys.argv) > 1 else "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    x, z, yaw, tx, tz, speed = [float(a) for a in sys.argv[2:8]]
    every = int(sys.argv[8]) if len(sys.argv) > 8 else 60
    count = int(sys.argv[9]) if len(sys.argv) > 9 else 10
    detail = len(sys.argv) > 10
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join("examples", "spoilbank", "world.gamecraft"),
              extra=("--pack", pack))
    try:
        cli.ask("sim.start")
        cli.ask("var.set", name="phase", value=1)
        cli.ask("sim.step", ticks=60)
        g = cli.ask("query.ground_height", x=x, z=z)["result"]
        print("ground:", json.dumps(g)[:300])
        cli.ask("entity.set", id="Loader", position=[x, g["height_m"] + 0.6, z],
                rotation_y_deg=yaw)
        cli.ask("sim.step", ticks=60)
        v = cli.ask("vehicle.inspect", entity="Loader")["result"]
        print("vehicle keys:", [k for k in v.keys()])
        print("settled:", json.dumps({k: v[k] for k in v if k not in ("wheels",)})[:900])
        cli.ask("ai.drive", entity="Player", to=[tx, tz], speed_mps=speed)
        for k in range(count):
            cli.ask("sim.step", ticks=every)
            d = cli.ask("ai.inspect", entity="Player")["result"]["drive"]
            v = cli.ask("vehicle.inspect", entity="Loader")["result"]
            state = cli.ask("sim.state", hash=False)["result"]
            body = [b for b in state["bodies"] if b["name"] == "Loader"][0]
            wheels = [(w.get("contact"), round(w["compression_m"], 2), round(w["slip_mps"], 1),
                       round(w.get("steer_deg", 0) or 0, 1), round(w.get("drive_force_n", 0) or 0))
                      for w in v["wheels"]]
            print(f"t+{k + 1}s pos={[round(c, 1) for c in body['position']]} "
                  f"yaw={round(body['rotation_y_deg'])} pitch={round(body['pitch_deg'], 1)} "
                  f"roll={round(body['roll_deg'], 1)} speed={round(v['speed_mps'], 2)} "
                  f"dist={round(d['distance_m'], 1)} arrived={d['arrived']} gave_up={d['gave_up']} "
                  f"wheels={wheels}")
            dt = v["drivetrain"]
            print("    gear", dt["gear"], "rpm", round(dt["engine_rpm"]), "torque", round(dt["engine_torque_nm"]),
                  "clutch", round(dt["clutch"], 2), "slip", dt["clutch_slipping"], "ctorque", round(dt["clutch_torque_nm"]),
                  "shifting", dt["shifting"], "steer", round(v["steer_deg"], 1), "input", v["input"],
                  "sleeping", v["sleeping"], "problem", v["problem"], "yaw_rate", round(v["yaw_rate_dps"], 1))
            if detail:
                for w in v["wheels"]:
                    print("      w", w["index"], "Fz", round(w["force_n"]), "Fdx", round(w["longitudinal_force_n"]),
                          "Fy", round(w["lateral_force_n"]), "Tdrive", round(w["drive_torque_nm"]),
                          "slipr", round(w["slip_ratio"], 2), "spin", round(w["spin_rad_s"], 2), "skid", round(w["skid"], 2),
                          "surface", w["surface"], "grip", w["grip"])
            if d["arrived"] or d["gave_up"]:
                break
    finally:
        cli.close()


if __name__ == "__main__":
    main()
