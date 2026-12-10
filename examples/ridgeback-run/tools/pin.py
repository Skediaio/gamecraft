#!/usr/bin/env python3
"""Writes the hashes the tests pin, from what the engine replays now.

    python3 examples/ridgeback-run/tools/pin.py [--no-build]

Runs what tools/check.py replays, and the playthrough of the project as
`apps/gamecraft-cli/tests/projects.rs` plays it, and writes each state hash into the test
that pins it (`const ..._HASH: &str = "..."`). Run it when a hash changed on purpose: the
simulation, the rules or the course changed, or after a merge that moved the simulation. A
hash that changes without such a change is a bug, not a pin to move. Needs a built CLI; run
it on a build server.
"""

import argparse
import json
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import check  # noqa: E402
from cli import build  # noqa: E402

# The constants each hash goes into, by file: the script (as tools/check.py replays it, or
# "project" for the playthrough played from the project) and the constant's name.
PINS = {
    "apps/gamecraft-cli/tests/prototypes.rs": {
        "playthrough.json": "RIDGEBACK_WON_HASH",
        "playthrough-wet.json": "RIDGEBACK_WET_HASH",
        "lose-clock.json": "RIDGEBACK_SLOW_HASH",
        "lose-rolled.json": "RIDGEBACK_ROOFED_HASH",
    },
    "crates/gamecraft-wasmcheck/tests/scenarios.rs": {
        "playthrough.json": "RIDGEBACK_END_HASH",
        "lose-rolled.json": "RIDGEBACK_ROOFED_HASH",
    },
    "apps/gamecraft-cli/tests/projects.rs": {"project": "RIDGEBACK_PROJECT_HASH"},
}


def project_hash(cli):
    """The state hash after the playthrough played from the pack's project, 120 s in."""
    ran = subprocess.run(
        [cli, "play", os.path.join(GAME, "project"), "--script",
         os.path.join(GAME, "playthrough.json"), "--seconds", "120"],
        cwd=ROOT, capture_output=True, text=True)
    if ran.returncode != 0:
        raise SystemExit(f"the project: {ran.stderr[-1500:]}")
    out = ran.stdout
    return json.loads(out[out.find("{"):out.rfind("}") + 1])["hash"]


def write(path, name, value):
    """Puts `value` in the constant `name` of `path`; its line must be there already."""
    with open(path, encoding="utf-8") as source:
        text = source.read()
    pattern = re.compile(r'(const ' + name + r': &str = ")[0-9a-f]*(";)')
    if len(pattern.findall(text)) != 1:
        raise SystemExit(f"{path}: no single constant {name}")
    with open(path, "w", encoding="utf-8") as target:
        target.write(pattern.sub(lambda m: m.group(1) + value + m.group(2), text))
    print(f"{os.path.relpath(path, ROOT)}: {name} = {value}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true",
                    help="do not build the CLI in this checkout first")
    args = ap.parse_args()
    if not args.no_build:
        build(ROOT)
    cli = os.path.join(ROOT, "target/debug/gamecraft-cli")
    hashes = {script: check.play(cli, script, seconds)["hash"]
              for script, seconds, _ in check.SCRIPTS}
    hashes["project"] = project_hash(cli)
    for path, pins in PINS.items():
        for script, name in pins.items():
            write(os.path.join(ROOT, path), name, hashes[script])


if __name__ == "__main__":
    main()
