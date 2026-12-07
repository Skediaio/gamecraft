#!/usr/bin/env python3
"""Replays the pack's two plays with the built CLI and prints what the tests pin: the state
hash of the game won with the keys (`playthrough.json`) and of the colony lost because it
was left alone (`lose.json`). A tool for the pack's author; it needs a built CLI on a build
server.

    python3 examples/burrow-keeper/tools/check.py [--no-build]

When a hash changes, the change must be meant (the simulation, the rules or the hill
changed): update the pins in `apps/gamecraft-cli/tests/prototypes.rs` and
`crates/gamecraft-wasmcheck/tests/scenarios.rs` and say so in the commit.
"""

import argparse
import json
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402

PACK = "examples/burrow-keeper"
# (script, seconds the CLI's `play` is given, what the test expects of it).
SCRIPTS = [
    ("playthrough.json", "160", "won with the keys"),
    ("lose.json", "165", "lost: left alone"),
]


def errors(answer):
    """What a step's answer or a play's state says went wrong, at most two of each."""
    out = []
    for key in ("trigger_errors", "problems"):
        for e in answer.get(key, []) or []:
            if len(out) < 6:
                out.append(f"{key}: {json.dumps(e)[:300]}")
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true",
                    help="do not build the CLI in this checkout first")
    args = ap.parse_args()
    if not args.no_build:
        build(ROOT)
    cli = os.path.join(ROOT, "target/debug/gamecraft-cli")
    for script, seconds, what in SCRIPTS:
        runs = []
        for _ in range(2):
            out = subprocess.run([cli, "play", f"{PACK}/world.gamecraft", "--script",
                                  f"{PACK}/{script}", "--seconds", seconds],
                                 cwd=ROOT, capture_output=True, text=True, check=True)
            t = out.stdout
            runs.append(json.loads(t[t.find("{"):t.rfind("}") + 1]))
        first, second = runs
        print(f"{script:18} {what:20} hash {first['hash']} tick {first['tick']} "
              f"objective {first['objectives'][0]['status']} "
              f"errors {errors(first)}")
        if first["hash"] != second["hash"]:
            raise SystemExit(f"{script}: two runs gave two hashes: "
                             f"{first['hash']} != {second['hash']}")
    # The rules' own state at the end of each play, over `serve`.
    for script, seconds, _what in SCRIPTS:
        c = Cli(ROOT, cli=cli, file_=f"{PACK}/world.gamecraft")
        c.ask("sim.start")
        for command, params in json.loads(open(os.path.join(PACK, script)).read()):
            c.ask(command, **params)
        s = c.ask("scenario.inspect")["result"]
        v = s["vars"]
        cells = [k for k in v if re.match(r"^s-?\d+_-?\d+$", k)]
        roots = sum(1 for k in cells if v[k] in (2.0, 4.0))
        open_cells = sum(1 for k in cells if v[k] >= 1)
        print(f"{script:18} tick {s['tick']:5d} phase {v['phase']:.0f} day {v['day']:.0f} "
              f"food {v['food']:.0f} alive {v['alive']:.0f} over_reason {v['over_reason']:.0f} "
              f"open cells {open_cells} roots {roots} errors {errors(s)}")
        c.close()


if __name__ == "__main__":
    main()
