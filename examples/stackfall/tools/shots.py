#!/usr/bin/env python3
"""Writes the protocol lines that render the example's pictures (docs/control-protocol.md):
the start screen (English and Flemish Dutch), a game in play, the won screen and the
game-over screen. `tools/shots.sh`
pipes them into `gamecraft-cli serve` over the project, so the pack's HUD, menus and language
are used. Run from the root of the repository:

    python3 examples/stackfall/tools/shots.py OUT_DIR
"""

import json
import pathlib
import sys

MID_GAME_TICK = 120


def main():
    out = pathlib.Path(sys.argv[1]).resolve()
    play = json.loads(pathlib.Path("examples/stackfall/playthrough.json").read_text())
    lines = []

    def ask(command, params):
        lines.append(
            {"id": len(lines) + 1, "method": "engine.execute",
             "params": {"command": command, "params": params}}
        )

    def picture(name, ui=None):
        # A picture draws the HUD or a menu over the world, one of them (`view.render`).
        params = {"path": str(out / f"{name}.png"), "width": 1280, "height": 720,
                  "ui" if ui else "hud": ui or "stackfall"}
        ask("view.render", params)

    # The start screen, with the world as the document has it, in English and in Flemish Dutch
    # (the pack's two languages).
    picture("start", "start")
    ask("ui.setting", {"lang": "nl-BE"})
    picture("start-nl-BE", "start")
    ask("ui.setting", {"lang": "en"})
    ask("sim.start", {})
    # The playthrough up to its 120th tick: a game in play.
    before, after, ticks = [], [], 0
    for command, params in play:
        if command != "sim.step":
            (before if ticks < MID_GAME_TICK else after).append([command, params])
            continue
        n = params["ticks"]
        if ticks + n <= MID_GAME_TICK:
            before.append([command, params])
        elif ticks >= MID_GAME_TICK:
            after.append([command, params])
        else:
            before.append(["sim.step", {"ticks": MID_GAME_TICK - ticks}])
            after.append(["sim.step", {"ticks": n - (MID_GAME_TICK - ticks)}])
        ticks += n
    for command, params in before:
        ask(command, params)
    picture("mid-game")
    # The rest of the playthrough wins; the last clear's shift and the won screen follow.
    for command, params in after:
        ask(command, params)
    ask("sim.step", {"ticks": 120})
    picture("won", "won")
    # Play again (what the button does: the simulation stops and starts from the document), and
    # touch nothing: the stack reaches the top and the game-over screen comes up.
    ask("sim.stop", {})
    ask("sim.start", {})
    ask("var.set", {"name": "phase", "value": 1})
    ask("sim.step", {"ticks": 7200})
    picture("gameover", "gameover")
    for line in lines:
        print(json.dumps(line))


if __name__ == "__main__":
    main()
