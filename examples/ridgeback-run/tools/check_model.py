#!/usr/bin/env python3
"""Checks the Ridgeback's model as the engine reads it, and draws a picture of it.

    python3 examples/ridgeback-run/tools/check_model.py [--cli target/debug/gamecraft-cli]

Run it on a build server. It asks `model.check` for the model with the car's `vehicle`
component (tools/car.py), prints the verdict, the problems and the notes, what the engine
found for each wheel and seat, and writes the picture to `probe-out/ridgeback.png`.
"""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
import car  # noqa: E402
from cli import Cli, build  # noqa: E402

MODEL = "examples/ridgeback-run/project/assets/models/ridgeback.glb"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    args = ap.parse_args()
    build(ROOT)
    c = Cli(ROOT, cli=args.cli, write=True)
    os.makedirs(os.path.join(HERE, "..", "probe-out"), exist_ok=True)
    # The path the host writes is inside the write root (the checkout), without `..`.
    picture = os.path.relpath(os.path.join(HERE, "..", "probe-out", "ridgeback.png"), ROOT)
    try:
        r = c.ask("model.check", path=MODEL, vehicle=car.vehicle(), picture=True,
                  picture_path=picture, width=960, height=540)["result"]
    except RuntimeError as refused:
        print("REFUSED:", refused)
        c.close()
        return 1
    print("verdict:", r.get("verdict"), "| readable:", r.get("readable"), "| triangles:",
          r.get("triangles"), "| bounds:", r.get("bounds"))
    print("problems:", json.dumps(r.get("problems"), indent=1))
    print("notes:", json.dumps(r.get("notes"), indent=1))
    print("warnings:", json.dumps(r.get("warnings"), indent=1))
    print("sockets:", json.dumps([s.get("name") for s in r.get("sockets", [])]))
    print("vehicle:", json.dumps(r.get("vehicle"), indent=1))
    print("picture:", r.get("picture"))
    c.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
