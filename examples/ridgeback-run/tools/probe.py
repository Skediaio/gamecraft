#!/usr/bin/env python3
"""Drives the course car on flat ground through `gamecraft-cli serve` and prints what it does.

    python3 examples/ridgeback-run/tools/probe.py [--cli target/debug/gamecraft-cli]

Run it on a build server. It builds the car of tools/car.py on a flat world, seats a driver and
drives: straight, a turn, a stop, a slope, a crest. Every line is a reading.
"""

import argparse
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli  # noqa: E402


def ask(c, command, **params):
    return c.ask(command, **params)["result"]


def car_json(wheel, drivetrain=None, brakes=None, extra=None):
    v = {"type": "vehicle", "wheels": wheel, "max_steer_deg": 36.0, "drag": 1.3,
         "rolling_resistance": 0.02}
    if drivetrain:
        v["drivetrain"] = drivetrain
    if brakes:
        v["brakes"] = brakes
    if extra:
        v.update(extra)
    return v


def wheel(x, z, steer=False, drive=True):
    return {"position": [x, 0.0, z], "radius_m": 0.42, "suspension_m": 0.42, "drive": drive,
            "steer": steer, "tyre_pressure_kpa": 190.0, "tyre_width_m": 0.26,
            "tyre_sidewall_m": 0.17, "wheel_mass_kg": 38.0, "travel_m": 0.5, "bump_stop_m": 0.1,
            "spring_n_per_m": 52000.0, "bump_n_s_per_m": 6500.0, "rebound_n_s_per_m": 8000.0}


DRIVETRAIN = {
    "engine": {"torque_curve": [[900, 150], [2000, 250], [3500, 265], [5000, 215], [6200, 150]],
               "braking_nm": 60.0, "inertia_kg_m2": 0.25},
    "clutch": {"torque_nm": 450.0},
    "gearbox": {"ratios": [3.9, 2.4, 1.7, 1.25, 1.0], "final_drive": 4.1, "mode": "automatic"},
    "axles": [{"wheels": [0, 1], "differential": {"kind": "limited_slip", "bias_ratio": 2.0}},
              {"wheels": [2, 3], "differential": {"kind": "limited_slip", "bias_ratio": 2.0,
                                                  "lockable": True}}],
    "transfer": {"kind": "locked"},
}
BRAKES = {"torque_nm": 2400.0, "bias": 0.6, "handbrake_wheels": [2, 3]}


def build(c, terrain="flat", slope=None):
    ask(c, "file.new", name="probe", seed=3)
    if terrain == "flat":
        ask(c, "terrain.set", kind="flat", size_m=512, cell_m=2.0, height_m=0.0)
    elif terrain == "noise":
        ask(c, "terrain.set", kind="noise", size_m=512, cell_m=2.0, relief_m=18.0, feature_m=160.0,
            octaves=4, roughness=0.5, material="grass")
    ask(c, "environment.set", time_of_day_h=11.0, wind_speed_mps=2.0, cloud_cover=0.4)
    wheels = [wheel(-0.85, -1.35, steer=True), wheel(0.85, -1.35, steer=True),
              wheel(-0.85, 1.35), wheel(0.85, 1.35)]
    v = car_json(wheels, DRIVETRAIN, BRAKES, {"seats": [
        {"id": "driver", "role": "driver", "position": [-0.4, 0.25, -0.3], "exit": [-2.2, 0.0, -0.3],
         "camera": {"mode": "follow", "turn_with_entity": True, "offset": [0.0, 1.6, 7.5],
                    "follow_height_m": 0.6, "look": "yaw"}}]})
    ask(c, "entity.add", name="Car", at=[0.0, 0.0], offset_m=1.3, components=[
        {"type": "shape", "kind": "box", "size": [1.75, 0.7, 3.9], "color": [0.8, 0.45, 0.1]},
        {"type": "body", "mass_kg": 1350.0}, v])
    ask(c, "entity.add", name="Driver", at=[-2.4, -0.3], components=[{"type": "character"}])
    ask(c, "sim.start")
    ask(c, "vehicle.enter", entity="Driver", vehicle="Car")


def read(c):
    v = ask(c, "vehicle.inspect", entity="Car")
    st = ask(c, "sim.state", **{"for": "Driver", "hash": False})
    car = None
    for b in st.get("bodies", []):
        if b.get("name") == "Car" or b.get("id") == v["entity"]:
            car = b
    return v, car


def line(c, label):
    v, car = read(c)
    d = v.get("drivetrain") or {}
    print(f"{label:28s} speed {v['speed_mps']:7.2f} yaw {v['yaw_rate_dps']:7.1f} gear {d.get('gear')} "
          f"rpm {d.get('engine_rpm', 0):6.0f} pos {[round(x, 2) for x in (car or {}).get('position', [])]} "
          f"rot {[round(x, 1) for x in (car or {}).get('rotation', [])] if car else None}")


def drive(c, throttle, steer, brake, ticks, label="", every=60):
    ask(c, "sim.input", **{"entity": "Driver", "throttle": throttle, "steer": steer, "brake": brake})
    for t in range(0, ticks, every):
        n = min(every, ticks - t)
        ask(c, "sim.step", ticks=n)
        if label:
            line(c, f"{label} +{t + n}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    args = ap.parse_args()
    c = Cli(ROOT, cli=args.cli)
    ask(c, "file.new", name="empty", seed=1)
    build(c)
    ask(c, "sim.step", ticks=90)
    v, car = read(c)
    print("keys of vehicle.inspect:", sorted(v.keys()))
    print("wheel keys:", sorted(v["wheels"][0].keys()))
    print("state body keys:", sorted((car or {}).keys()))
    line(c, "settled")
    drive(c, 1.0, 0.0, 0.0, 480, "full throttle")
    drive(c, 0.0, 0.0, 0.0, 60, "coast")
    drive(c, 0.3, 0.6, 0.0, 180, "turn left")
    drive(c, 0.0, 0.0, 1.0, 240, "brake")
    v, car = read(c)
    print(json.dumps(v["drivetrain"]))
    c.close()


if __name__ == "__main__":
    main()
