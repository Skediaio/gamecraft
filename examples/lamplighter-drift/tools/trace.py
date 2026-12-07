#!/usr/bin/env python3
"""Replays a playthrough over `serve`, tick by tick, next to the planner's model of the flight,
and prints where the two first drift apart. A tool for the pack's author when the planner and
the game disagree; it needs a built CLI.

    python3 examples/lamplighter-drift/tools/trace.py [SCRIPT] [--from TICK] [--ticks N]
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
import generate as G  # noqa: E402
import playthrough as P  # noqa: E402
from cli import Cli  # noqa: E402

PACK = "examples/lamplighter-drift"


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    script = args[0] if args else "playthrough.json"
    town = P.Town()
    c = Cli(ROOT, file_=f"{PACK}/world.gamecraft")
    c.ask("sim.start")
    state, tick, pitch = None, 0, 0.0
    drift = 0.0
    for command, params in json.load(open(os.path.join(ROOT, PACK, script))):
        if command == "sim.step":
            for _ in range(int(params.get("ticks", 1))):
                real = c.ask("scenario.inspect")["result"]["vars"]
                if state is None:
                    state = (real["x"], real["y"], real["s"])
                # The model one tick on from where the game is now; then the game's own tick.
                model = P.step(state, pitch, tick, 0, town)
                c.ask("sim.step", ticks=1)
                after = c.ask("scenario.inspect")["result"]["vars"]
                drift = max(abs(model[0] - after["x"]), abs(model[1] - after["y"]),
                            abs(model[2] - after["s"]))
                if drift > 0.05:
                    print(f"tick {tick}: model x {model[0]:.3f} y {model[1]:.3f} s {model[2]:.3f}; "
                          f"game x {after['x']:.3f} y {after['y']:.3f} s {after['s']:.3f} "
                          f"(pitch {pitch}, wind {P.wind_x(tick, 0):.2f}, "
                          f"lift {town.lift(state[0], state[1]):.1f})")
                    return
                tick += 1
                if after["phase"] != 1:
                    print(f"tick {tick}: phase {after['phase']:.0f} lit {after['lit']:.0f} "
                          f"lives {after['lives']:.0f}; the model was never more than {drift:.3f} off")
                    return
                state = (after["x"], after["y"], after["s"])
        else:
            c.ask(command, **params)
            if command == "sim.input":
                pitch = params["actions"]["pitch"]
    print(f"tick {tick}: the model was never more than {drift:.3f} off")


if __name__ == "__main__":
    main()
