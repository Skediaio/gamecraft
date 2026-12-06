#!/usr/bin/env python3
"""Renders the pictures of the example over its project (so the pack's HUD, menus and
language are used): the start screen in English and in Flemish Dutch, three games in play
(the early dig, a busy colony in mid-summer, the winter stores) with the HUD, the won screen
and the game-over screen the losing play opens by itself. Needs a built CLI and a GPU.

    python3 examples/burrow-keeper/tools/shots.py [OUT_DIR] [GAMECRAFT_CLI] [--file PROJECT]

(default: examples/burrow-keeper/shots, the checkout's CLI, the checkout's project). With
`GAMECRAFT_CLI` the `AppRun` of an exported bundle and `--file` the game's folder in that
bundle, the pictures prove the exported game. The pictures land in OUT_DIR as start.png,
start-nl-BE.png, burrow-keeper-early-dig.png, burrow-keeper-mid-summer.png,
burrow-keeper-winter-stores.png, won.png and gameover.png.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402

# Ticks of the playthrough at which a game in play is drawn: the second day, while the first
# blocks of the ring come out; the fifth day, summer, with the diggers, the haulers and the
# farmer at work; the tenth day, the first of the winter, the store full.
MID_GAME_TICKS = [
    ("burrow-keeper-early-dig", 1900),
    ("burrow-keeper-mid-summer", 4600),
    ("burrow-keeper-winter-stores", 8000),
]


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
    project = "examples/burrow-keeper/project"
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
                  "ui" if ui else "hud": ui or "burrow-keeper"}
        r = cli.ask("view.render", **params)
        print(name, json.dumps(r.get("result"))[:240])

    def opened(expected):
        """The menu the engine opened by itself as the rules' variables stand (`ui.state`):
        `expected` is what the play should have opened. Another one, or none, is said."""
        state = cli.ask("ui.state")["result"]
        menu = state.get("menu") if state.get("open") else None
        print("open by itself:", menu or "no menu", "(expected", expected + ")")
        if menu != expected:
            cli.ask("ui.open", menu=expected)
        return expected

    try:
        picture("start", opened("start"))
        cli.ask("ui.setting", lang="nl-BE")
        picture("start-nl-BE", "start")
        cli.ask("ui.setting", lang="en")
        cli.ask("ui.close")
        cli.ask("sim.start")
        play = Script(cli, os.path.join(HERE, "..", "playthrough.json"))
        for name, tick in MID_GAME_TICKS:
            play.run_to(tick)
            picture(name)
        play.run_to(10 ** 9)
        cli.ask("sim.step", ticks=60)
        picture("won", opened("won"))
        # A colony left alone: three workers are left on the fifth day, and that ends it.
        cli.ask("ui.close")
        cli.ask("sim.stop")
        cli.ask("sim.start")
        Script(cli, os.path.join(HERE, "..", "lose.json")).run_to(10 ** 9)
        cli.ask("sim.step", ticks=60)
        picture("gameover", opened("gameover-few"))
    finally:
        cli.close()
    print("wrote", out)


if __name__ == "__main__":
    main()
