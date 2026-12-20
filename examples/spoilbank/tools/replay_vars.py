#!/usr/bin/env python3
"""Replays a playthrough's steps and prints the rules' variables and the objectives at its
end, then steps on six ticks at a time and prints them again: to see when a job is paid."""
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli  # noqa: E402

WATCH = ("phase", "job", "cash", "hauled_m3", "jobs_done", "load_m3", "dump_ask")


def show(cli, what):
    state = cli.ask("scenario.inspect")["result"]
    sim = cli.ask("sim.state", hash=False)["result"]
    objs = [(o["id"], o["status"]) for o in sim["objectives"]]
    print(f"{what}: tick {sim['tick']} {json.dumps({k: state['vars'].get(k) for k in WATCH})} {objs}"
          f" errors={json.dumps(state.get('trigger_errors'))[:300]}")


def main():
    cli_path = sys.argv[1] if len(sys.argv) > 1 else "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    name = sys.argv[2] if len(sys.argv) > 2 else "haul"
    tail = int(sys.argv[3]) if len(sys.argv) > 3 else 6
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    cli = Cli(ROOT, cli=cli_path, file_=os.path.join("examples", "spoilbank", "world.gamecraft"),
              extra=("--pack", pack))
    try:
        cli.ask("sim.start")
        with open(os.path.join(GAME, name + ".json"), encoding="utf-8") as f:
            steps = json.load(f)
        for i, (command, params) in enumerate(steps):
            if i >= len(steps) - tail:
                show(cli, f"before step {i} {command} {json.dumps(params)[:60]}")
            cli.ask(command, **params)
        show(cli, "end")
        for _ in range(3):
            cli.ask("sim.step", ticks=6)
            show(cli, "after +6")
    finally:
        cli.close()


if __name__ == "__main__":
    main()
