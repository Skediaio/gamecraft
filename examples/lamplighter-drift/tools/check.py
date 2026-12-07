#!/usr/bin/env python3
"""Replays the pack's three scripts with the built CLI and prints what the tests pin: the
state hash of the winning playthrough (twice: a replay repeats it), of the game lost by three
crashes and of the game lost on the clock. A tool for the pack's author; it needs a built CLI.

    python3 examples/lamplighter-drift/tools/check.py [--no-build]

When a hash changes, the change must be meant (the simulation, the rules or the town changed):
update the pins in `apps/gamecraft-cli/tests/prototypes.rs` and say so in the commit.
"""

import argparse
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import build  # noqa: E402

PACK = "examples/lamplighter-drift"
# (script, seconds the CLI's `play` is given, what the test expects of it).
SCRIPTS = [
    ("playthrough.json", "40", "won"),
    ("lose-crash.json", "40", "lost: three crashes"),
    ("lose-night.json", "155", "lost: the night"),
]


def play(cli, script, seconds):
    ran = subprocess.run([cli, "play", f"{PACK}/world.gamecraft", "--script", f"{PACK}/{script}",
                          "--seconds", seconds], cwd=ROOT, capture_output=True, text=True)
    if ran.returncode != 0:
        raise SystemExit(f"{script}: {ran.stderr[-1500:]}")
    t = ran.stdout
    return json.loads(t[t.find("{"):t.rfind("}") + 1])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true",
                    help="do not build the CLI in this checkout first")
    args = ap.parse_args()
    if not args.no_build:
        build(ROOT)
    cli = os.path.join(ROOT, "target/debug/gamecraft-cli")
    for script, seconds, what in SCRIPTS:
        first, second = play(cli, script, seconds), play(cli, script, seconds)
        if first["hash"] != second["hash"]:
            raise SystemExit(f"{script}: two runs gave two hashes: {first['hash']} != {second['hash']}")
        print(f"{script:18} {what:22} hash {first['hash']} tick {first['tick']} "
              f"objective {first['objectives'][0]['status']} "
              f"timer {first['timers'][0]['state']} in error {first['trigger_errors'][:1]}")
    # The rules' own state at the end of each script, over `serve`.
    sys.path.insert(0, HERE)
    from cli import Cli
    for script, _, _what in SCRIPTS:
        c = Cli(ROOT, cli=cli, file_=f"{PACK}/world.gamecraft")
        c.ask("sim.start")
        for command, params in json.load(open(os.path.join(ROOT, PACK, script))):
            c.ask(command, **params)
        s = c.ask("scenario.inspect")["result"]
        v = s["vars"]
        lamps = sum(1 for k, on in v.items() if k[0] == "l" and k[1:].isdigit() and on == 1)
        print(f"{script:18} tick {s['tick']:5d} phase {v['phase']:.0f} lit {lamps} lives {v['lives']:.0f} "
              f"score {v['score']:.0f} over_reason {v['over_reason']:.0f} clock {v['clock_text']} "
              f"x {v['x']:.1f} y {v['y']:.1f} errors {s['trigger_errors'][:1]}")
        c.close()


if __name__ == "__main__":
    main()
