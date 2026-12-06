#!/usr/bin/env python3
"""Writes the protocol lines that render Mirror Garden's stills (docs/control-protocol.md), each
named `mirror-garden-*.png` in OUT_DIR:

- `title`, `title-nl-BE`: the start screen in English and in Flemish Dutch;
- `start`: the first level as it opens, with the pack's HUD;
- `mid-game`: it after two presses, beams half solved; `mid-game-deuteranopia`: the same under
  the engine's deuteranopia palette for the HUD and menus (`ui.setting`);
- `won`: the won screen; `solved`: the same board as it stands solved, every crystal lit (a
  picture asked with the HUD draws no menu, open or not);
- `level-2`: the second level after two of its presses; `undo`: it after a move is taken back.

`tools/shots.sh` pipes them into `gamecraft-cli serve` over the project, so the pack's HUD, menus
and language are used. Run from the root of the repository:

    python3 examples/mirror-garden/tools/shots.py OUT_DIR
"""

import json
import pathlib
import sys

PREFIX = "mirror-garden-"


def main():
    out = pathlib.Path(sys.argv[1]).resolve()
    play = json.loads(pathlib.Path("examples/mirror-garden/playthrough.json").read_text())
    level_end = next(
        n for n, (command, params) in enumerate(play)
        if command == "var.set" and params["name"] == "next"
    )
    # The first step starts the game (`phase` 1); then two presses are four steps: each press
    # is an input and the tick it gives.
    (start, two) = (1, 4)
    lines = []

    def ask(command, params):
        lines.append(
            {"id": len(lines) + 1, "method": "engine.execute",
             "params": {"command": command, "params": params}}
        )

    def picture(name, ui=None, palette=None):
        """A picture of 1280 by 720 with the HUD or one menu over the world (`view.render`)."""
        if palette:
            ask("ui.setting", {"palette": palette})
        params = {"path": str(out / f"{PREFIX}{name}.png"), "width": 1280, "height": 720,
                  "ui" if ui else "hud": ui or "mirror-garden"}
        ask("view.render", params)
        if palette:
            ask("ui.setting", {"palette": "default"})

    def press(steps):
        for command, params in steps:
            ask(command, params)

    # The start screen, with the world as the document has it, in English and in Flemish Dutch.
    picture("title", "start")
    ask("ui.setting", {"lang": "nl-BE"})
    picture("title-nl-BE", "start")
    ask("ui.setting", {"lang": "en"})
    # The first level: as it opens, two presses in (under both palettes), won, and solved.
    ask("sim.start", {})
    press(play[:start])
    picture("start")
    press(play[start:start + two])
    picture("mid-game")
    picture("mid-game-deuteranopia", palette="deuteranopia")
    press(play[start + two:level_end])
    picture("won", "won")
    picture("solved")
    # The second level after two of its presses, and it after a move is taken back.
    press(play[level_end:level_end + 1 + two])
    picture("level-2")
    ask("sim.undo", {})
    picture("undo")
    for line in lines:
        print(json.dumps(line))
    return 0


if __name__ == "__main__":
    sys.exit(main())
