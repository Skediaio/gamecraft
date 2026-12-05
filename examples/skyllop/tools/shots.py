#!/usr/bin/env python3
"""Renders the pictures of the example over its project (so the pack's HUD, menus and language
are used): the start screen in English and in Flemish Dutch, games in play with the HUD, the
won screen and the game-over screen. Needs a built CLI and a GPU.

    python3 examples/skyllop/tools/shots.py [OUT_DIR] [GAMECRAFT_CLI]   (default: examples/skyllop/shots)

`tools/shots.sh` is the same for an exported bundle's `AppRun`. The pictures land in OUT_DIR as
start.png, start-nl-BE.png, mid-game-<tick>.png, won.png and gameover.png.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402

# Ticks of the playthrough at which a game in play is drawn: waiting for the first bar, on
# the ferry, waiting for the second bar.
MID_GAME_TICKS = [560, 1380, 1650]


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
    out = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, "..", "shots"))
    cli_path = sys.argv[2] if len(sys.argv) > 2 else "target/debug/gamecraft-cli"
    os.makedirs(out, exist_ok=True)
    if cli_path == "target/debug/gamecraft-cli":
        build(ROOT)
    cli = Cli(ROOT, cli=cli_path, file_="examples/skyllop/project",
              extra=["--automation-write-root", ROOT])
    rel = os.path.relpath(out, ROOT)

    def picture(name, ui=None):
        params = {"path": os.path.join(rel, f"{name}.png"), "width": 1280, "height": 720,
                  "ui" if ui else "hud": ui or "skyllop"}
        r = cli.ask("view.render", **params)
        print(name, json.dumps(r.get("result"))[:240])

    try:
        picture("start", "start")
        cli.ask("ui.setting", lang="nl-BE")
        picture("start-nl-BE", "start")
        cli.ask("ui.setting", lang="en")
        cli.ask("sim.start")
        play = Script(cli, os.path.join(HERE, "..", "playthrough.json"))
        for tick in MID_GAME_TICKS:
            play.run_to(tick)
            picture(f"mid-game-{tick}")
        play.run_to(10 ** 9)
        cli.ask("sim.step", ticks=60)
        picture("won", "won")
        # A game lost by three falls.
        cli.ask("sim.stop")
        cli.ask("sim.start")
        Script(cli, os.path.join(HERE, "..", "lose.json")).run_to(10 ** 9)
        cli.ask("sim.step", ticks=60)
        picture("gameover", "gameover")
    finally:
        cli.close()
    print("wrote", out)


if __name__ == "__main__":
    main()
