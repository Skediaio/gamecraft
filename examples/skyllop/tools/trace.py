#!/usr/bin/env python3
"""Runs a script over a world or a project through `gamecraft-cli serve` and prints a trace:
the player's place and body, the scenario's variables and the rule errors, every `--every`
ticks. A tool for the pack's author; it needs a built CLI.

    python3 examples/skyllop/tools/trace.py examples/skyllop/world.gamecraft lose.json --every 60
    python3 examples/skyllop/tools/trace.py examples/skyllop/project --bare --seconds 3

`--bare` starts the simulation and steps `--seconds` with no input, without a script.
"""

import argparse
import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402


def state(cli):
    e = cli.ask("entity.get", id="Player")["result"]
    s = cli.ask("scenario.inspect")["result"]
    body = e.get("body") or {}
    return e, body, s


def line(cli, tick):
    e, body, s = state(cli)
    p = e["position"]
    chars = ", ".join(f"{k}={v}" for k, v in sorted(s.get("vars", s.get("variables", {})).items()))
    timers = [(t.get("id"), t.get("remaining_s"), t.get("state")) for t in s.get("timers", [])]
    errs = s.get("trigger_errors") or []
    msgs = [m.get("text") for m in s.get("messages", [])]
    print(f"tick {tick:6d} (sim {s.get('tick')}) x={p[0]:7.2f} y={p[1]:7.2f} z={p[2]:5.2f} "
          f"vy={body.get('velocity', [0, 0, 0])[1]:6.2f} grounded={body.get('grounded')} "
          f"off={body.get('off_ground_ticks')} | {chars} | {timers} | {msgs} | {errs}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("file")
    ap.add_argument("script", nargs="?")
    ap.add_argument("--every", type=int, default=60)
    ap.add_argument("--bare", action="store_true")
    ap.add_argument("--seconds", type=float, default=3.0)
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    args = ap.parse_args()
    file_ = args.file if os.path.isabs(args.file) else os.path.relpath(args.file, ROOT)
    if args.cli == "target/debug/gamecraft-cli":
        build(ROOT)
    cli = Cli(ROOT, cli=args.cli, file_=file_)
    try:
        cli.ask("sim.start")
        if args.bare:
            left = int(args.seconds * 60)
            while left > 0:
                n = min(args.every, left)
                cli.ask("sim.step", ticks=n)
                left -= n
                line(cli, int(args.seconds * 60) - left)
        else:
            script = json.load(open(args.script))
            tick = 0
            for command, params in script:
                if command != "sim.step":
                    cli.ask(command, **params)
                    continue
                left = params.get("ticks", 1)
                while left > 0:
                    n = min(args.every, left)
                    cli.ask("sim.step", ticks=n)
                    left -= n
                    tick += n
                    line(cli, tick)
    finally:
        cli.close()


if __name__ == "__main__":
    main()
