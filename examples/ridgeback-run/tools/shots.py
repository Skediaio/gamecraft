#!/usr/bin/env python3
"""Renders the pictures of the example over its project (so the pack's HUD, menus and language
are used): the start screen in English and in Flemish Dutch, five moments of the race, the
won screen, the two lost screens and the pause menu. Needs a built CLI and something that
draws.

    python3 examples/ridgeback-run/tools/shots.py [OUT_DIR] [GAMECRAFT_CLI] [--file PROJECT]

(default: the checkout's CLI and project). With `GAMECRAFT_CLI` the `AppRun` of an exported
bundle and `--file` the game's folder in that bundle, the pictures prove the exported game
(`tools/shots.sh`). The pictures land in OUT_DIR as start.png, start-nl-BE.png,
race-<tick>.png, won.png, lost-rolled.png, lost-time.png and pause.png.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402

# Ticks of the playthrough at which the race is drawn: off the mark on the meadow (7 s), in
# the mud of the hollow (40 s), the climb to the ridge (60 s), the landing of the jump (69 s)
# and the wood (87 s), the places of the lap recorded on 2026-12-10. The playthrough's own
# clock starts 60 ticks before the race does.
RACE_TICKS = [480, 2460, 3660, 4200, 5280]


class Script:
    """A `[command, params]` file sent to the host, up to a number of ticks."""

    def __init__(self, cli, path):
        self.cli = cli
        self.lines = json.loads(open(path).read())
        self.i = 0
        self.done = 0

    def run_to(self, up_to):
        while self.i < len(self.lines):
            command, params = self.lines[self.i]
            if command != "sim.step":
                self.cli.ask(command, **params)
                self.i += 1
                continue
            n = params["ticks"]
            if self.done + n <= up_to:
                self.cli.ask("sim.step", ticks=n)
                self.done += n
                self.i += 1
            else:
                self.cli.ask("sim.step", ticks=up_to - self.done)
                self.lines[self.i] = ["sim.step", {"ticks": n - (up_to - self.done)}]
                self.done = up_to
                break


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    project = "examples/ridgeback-run/project"
    for i, a in enumerate(sys.argv):
        if a == "--file":
            project = sys.argv[i + 1]
            args.remove(sys.argv[i + 1])
    out = os.path.abspath(args[0] if args else os.path.join(HERE, "..", "shots"))
    cli_path = args[1] if len(args) > 1 else "target/debug/gamecraft-cli"
    os.makedirs(out, exist_ok=True)
    if cli_path == "target/debug/gamecraft-cli":
        build(ROOT)
    # A bundle's `AppRun` runs the command line after a first argument `cli`.
    pre = ["cli"] if os.path.basename(cli_path) == "AppRun" else []
    cli = Cli(ROOT, cli=cli_path, file_=project, extra=["--automation-write-root", ROOT],
              pre=pre)
    rel = os.path.relpath(out, ROOT)

    def picture(name, ui=None):
        params = {"path": os.path.join(rel, f"{name}.png"), "width": 1280, "height": 720,
                  "ui" if ui else "hud": ui or "ridgeback"}
        r = cli.ask("view.render", **params)
        print(name, json.dumps(r.get("result"))[:240])

    def again(script):
        """A new game that plays `script` to its end (the screen of how it ended is up)."""
        cli.ask("sim.stop")
        cli.ask("sim.start")
        Script(cli, os.path.join(HERE, "..", script)).run_to(10 ** 9)
        cli.ask("sim.step", ticks=120)

    try:
        picture("start", "start")
        cli.ask("ui.setting", lang="nl-BE")
        picture("start-nl-BE", "start")
        cli.ask("ui.setting", lang="en")
        cli.ask("sim.start")
        play = Script(cli, os.path.join(HERE, "..", "playthrough.json"))
        for tick in RACE_TICKS:
            play.run_to(tick)
            picture(f"race-{tick}")
        play.run_to(10 ** 9)
        cli.ask("sim.step", ticks=120)
        picture("won", "won")
        again("lose-rolled.json")
        picture("lost-rolled", "lost-rolled")
        again("lose-clock.json")
        picture("lost-time", "lost-time")
        again("playthrough.json")
        Script(cli, os.path.join(HERE, "..", "playthrough.json")).run_to(3660)
        picture("pause", "pause")
    finally:
        cli.close()
    print("wrote", out)


if __name__ == "__main__":
    main()
