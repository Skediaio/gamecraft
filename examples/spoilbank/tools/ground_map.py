#!/usr/bin/env python3
"""Prints the ground's height and slope along a line of the site: to see what a machine
must climb.

    python3 examples/spoilbank/tools/ground_map.py X0 Z0 X1 Z1 [STEPS]
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli  # noqa: E402


def main():
    x0, z0, x1, z1 = [float(a) for a in sys.argv[1:5]]
    steps = int(sys.argv[5]) if len(sys.argv) > 5 else 20
    cli_path = "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join(GAME, "world.gamecraft"))
    try:
        for i in range(steps + 1):
            t = i / steps
            x, z = x0 + (x1 - x0) * t, z0 + (z1 - z0) * t
            g = cli.ask("query.ground_height", x=x, z=z)["result"]
            print(f"({x:7.1f}, {z:7.1f})  h={g['height_m']:7.2f}  slope={g['slope_deg']:5.1f}  "
                  f"mat={g['material']}")
    finally:
        cli.close()


if __name__ == "__main__":
    main()
