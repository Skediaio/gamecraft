#!/usr/bin/env python3
"""Replays the example's scripts with the built CLI and prints what the tests pin: the state
hash of the two winning playthroughs (each twice: a replay repeats it), of the race lost on
the clock and of the race lost on the roof, and what the rules kept of the two short runs (a
gate missed, a reset). A tool for the example's author; it needs a built CLI.

    python3 examples/ridgeback-run/tools/check.py [--no-build]

When a hash changes, the change must be meant (the simulation, the rules or the course
changed): run tools/pin.py, which writes the pins in
`apps/gamecraft-cli/tests/prototypes.rs`, `crates/gamecraft-wasmcheck/tests/scenarios.rs`
and `apps/gamecraft-cli/tests/projects.rs`, and say so in the commit.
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

PACK = "examples/ridgeback-run"
# (script, seconds the CLI's `play` is given, what the test expects of it).
SCRIPTS = [
    ("playthrough.json", "120", "won, dry"),
    ("playthrough-wet.json", "142", "won, in the rain"),
    ("lose-clock.json", "242", "lost: the clock ran out"),
    ("lose-rolled.json", "13", "lost: on its roof"),
]


def play(cli, script, seconds):
    ran = subprocess.run([cli, "play", f"{PACK}/world.gamecraft", "--script", f"{PACK}/{script}",
                          "--seconds", seconds], cwd=ROOT, capture_output=True, text=True)
    if ran.returncode != 0:
        raise SystemExit(f"{script}: {ran.stderr[-1500:]}")
    t = ran.stdout
    return json.loads(t[t.find("{"):t.rfind("}") + 1])


def rules(cli, script):
    """The rules' own state at the end of a script, over `serve`."""
    c = Cli(ROOT, cli=cli, file_=f"{PACK}/world.gamecraft")
    try:
        c.ask("sim.start")
        for command, params in json.load(open(os.path.join(ROOT, PACK, script))):
            c.ask(command, **params)
        state = c.ask("sim.state", hash=False)["result"]
        world = c.ask("world.inspect")["result"]
        car = next(b for b in state["bodies"] if b["name"] == "Car")
        return {"vars": {k: world["vars"].get(k) for k in ("phase", "next", "gate", "penalty_s")},
                "car": {k: car[k] for k in ("position", "rotation_y_deg", "velocity_mps")},
                "trigger_errors": state["trigger_errors"], "problems": state["problems"]}
    finally:
        c.close()


def project(cli):
    """The pack as a project: its warnings when it is opened (there must be none) and, for
    its controls list, every action that is bound and its keys."""
    c = Cli(ROOT, cli=cli, file_=f"{PACK}/project", extra=("--automation-read-root", "."))
    try:
        opened = c.ask("project.open", path=f"{ROOT}/{PACK}/project")["result"]
        actions = c.ask("input.actions")["result"]["actions"]
        bound = {a["id"]: [b["input"] for b in a.get("bindings") or []] for a in actions}
        return {"warnings": opened.get("warnings"), "bound": {k: v for k, v in bound.items() if v}}
    finally:
        c.close()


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
        print(f"{script:22} {what:24} hash {first['hash']} tick {first['tick']} "
              f"objective {first['objectives'][0]['status']} "
              f"timer {first['timers'][0]['state']} errors {first['trigger_errors'][:1]} "
              f"{first['problems'][:1]}")
    for script in ("miss-gate.json", "reset.json"):
        print(f"{script:22} {json.dumps(rules(cli, script))}")
    print("project:", json.dumps(project(cli))[:1800])


if __name__ == "__main__":
    main()
