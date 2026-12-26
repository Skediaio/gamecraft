#!/usr/bin/env python3
"""Prints which keys the actions of the game are bound to in a served session: the pack's
`controls.json` over the engine's defaults, and what two actions share.

    python3 examples/spoilbank/tools/controls_probe.py [GAMECRAFT_CLI]
"""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli  # noqa: E402

WATCH = ("move_forward", "run", "jump", "throttle", "steer", "brake", "handbrake", "interact",
         "tool_lift", "arm_reach", "bucket_curl", "swing", "jobs", "shop", "fire", "gear_up", "pace_adjust")


def show(cli, what):
    r = cli.ask("input.actions")["result"]
    print(what, "revision", r.get("revision"), "actions", len(r["actions"]))
    for a in r["actions"]:
        if a["id"] in WATCH:
            print(f"  {a['id']:14} {json.dumps([(b['input'], b.get('source')) for b in a.get('bindings')])}")


def main():
    cli_path = sys.argv[1] if len(sys.argv) > 1 else "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(GAME)
    # 1. a world file with its pack on the command line
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join("examples", "spoilbank", "world.gamecraft"),
              extra=("--pack", pack))
    try:
        show(cli, "--file + --pack:")
    finally:
        cli.close()
    # 2. a project opened over the control channel, as the window opens a folder
    import shutil
    import tempfile
    tmp = tempfile.mkdtemp(prefix="spoilbank-controls-")
    shutil.copytree(GAME, os.path.join(tmp, "spoilbank"), ignore=shutil.ignore_patterns("probe-out", "shots"))
    cli = Cli(ROOT, cli=cli_path, extra=("--automation-read-root", tmp, "--automation-write-root", tmp))
    try:
        cli.ask("project.open", path="spoilbank")
        show(cli, "project.open:")
        cli.ask("sim.start")
        cli.ask("var.set", name="phase", value=1)
        cli.ask("sim.step", ticks=6)
        show(cli, "project.open, seated:")
    finally:
        cli.close()
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    main()
