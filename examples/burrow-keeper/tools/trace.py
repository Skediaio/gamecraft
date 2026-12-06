#!/usr/bin/env python3
"""Plays one of the pack's scripts over `serve` and prints the rules' state after every
step: for the author who tunes the numbers. Needs a built CLI on a build server.

    python3 examples/burrow-keeper/tools/trace.py [SCRIPT] [--brief]

SCRIPT is `playthrough.json` (default) or `lose.json` under the pack. Each line shows the
tick, the day, the store, the workers alive, the open cells and the roots standing, and what
the step's answer says went wrong (trigger and script errors).
"""

import json
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli  # noqa: E402

PACK = "examples/burrow-keeper"


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    brief = "--brief" in sys.argv
    script = args[0] if args else "playthrough.json"
    c = Cli(ROOT, cli="target/debug/gamecraft-cli", file_=f"{PACK}/world.gamecraft")
    c.ask("sim.start")
    keys_shown = False
    step = 0
    for command, params in json.loads(open(os.path.join(ROOT, PACK, script)).read()):
        r = c.ask(command, **params)["result"] or {}
        if command != "sim.step":
            continue
        step += 1
        if not keys_shown:
            print("a step answers:", sorted(r.keys()))
            keys_shown = True
        s = c.ask("scenario.inspect")["result"]
        v = s["vars"]
        cells = [k for k in v if re.match(r"^s-?\d+_-?\d+$", k)]
        roots = sum(1 for k in cells if v[k] in (2.0, 4.0))
        open_cells = sum(1 for k in cells if v[k] >= 1)
        marked = sum(1 for k in cells if v[k] == 6)
        tilled = sum(1 for k in cells if v[k] in (3.0, 4.0))
        wrong = [json.dumps(e)[:260] for key in ("trigger_errors", "problems")
                 for e in (r.get(key) or [])][:3]
        if brief and not wrong and step % 12:
            continue
        print(f"step {step:3d} tick {s['tick']:5d} day {v['day']:.0f} food {v['food']:.0f} "
              f"alive {v['alive']:.0f} open {open_cells:2d} marked {marked} tilled {tilled} "
              f"roots {roots:2d} sel {v['sel']:.0f} "
              + (" ".join(wrong) if wrong else ""))
    s = c.ask("scenario.inspect")["result"]
    print("end:", json.dumps({k: s["vars"][k] for k in ("phase", "day", "food", "alive",
                                                     "over_reason")}))
    if not brief:
        print("budget:", json.dumps(s.get("script_budget")))
    c.close()


if __name__ == "__main__":
    main()
