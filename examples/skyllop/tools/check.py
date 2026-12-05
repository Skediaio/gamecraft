#!/usr/bin/env python3
"""Replays the pack's three scripts with the built CLI and prints what the tests pin: the
state hash of the winning playthrough (twice: a replay repeats it), of the game lost by
three falls and of the game lost on the clock. A tool for the pack's author; it needs a
built CLI.

    python3 examples/skyllop/tools/check.py [--no-build]

When a hash changes, the change must be meant (the simulation, the rules or the course
changed): update the pins in `apps/gamecraft-cli/tests/prototypes.rs` and
`crates/gamecraft-wasmcheck/tests/scenarios.rs` and say so in the commit.
"""

import argparse
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402

PACK = "examples/skyllop"
# (script, seconds the CLI's `play` is given, what the test expects of it).
SCRIPTS = [
    ("playthrough.json", "35", "won"),
    ("lose.json", "7", "lost: three falls"),
    ("lose-time.json", "152", "lost: the clock"),
]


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
        s = first["characters"][0]
        print(f"{script:18} {what:20} hash {first['hash']} tick {first['tick']} "
              f"objective {first['objectives'][0]['status']} "
              f"x={s['position'][0]:.2f} y={s['position'][1]:.2f} grounded={s['grounded']} "
              f"timer {first['timers'][0]['state']} errors={first['trigger_errors'][:1]}")
        if first["hash"] != second["hash"]:
            raise SystemExit(f"{script}: two runs gave two hashes: {first['hash']} != {second['hash']}")
    # The rules' own state at the end of each script, over `serve`.
    for script, seconds, _what in SCRIPTS:
        c = Cli(ROOT, cli=cli, file_=f"{PACK}/world.gamecraft")
        c.ask("sim.start")
        for command, params in json.loads(open(os.path.join(PACK, script)).read()):
            c.ask(command, **params)
        s = c.ask("scenario.inspect")["result"]
        v = s["vars"]
        print(f"{script:18} tick {s['tick']:5d} phase {v['phase']:.0f} lives {v['lives']:.0f} "
              f"tokens {v['tokens']:.0f} score {v['score']:.0f} over_reason {v['over_reason']:.0f} "
              f"clock {v['clock_text']} errors={s['trigger_errors'][:1]}")
        c.close()


if __name__ == "__main__":
    main()
