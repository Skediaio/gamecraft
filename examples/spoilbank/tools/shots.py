#!/usr/bin/env python3
"""Renders the pictures of the example over its project (so the pack's HUD, menus and language
are used): the start screen in English and in Flemish Dutch, the site from above, three
moments of the work (on the haul road, a bucket scooped at the stockpile, the first load
dumped at the crusher), the paid card, the job board with the first job done, the shop's
refusal, the pause menu and the card of a finished site. Needs a built CLI and something
that draws.

    python3 examples/spoilbank/tools/shots.py [OUT_DIR] [GAMECRAFT_CLI] [--file PROJECT]

(default: the checkout's CLI and project). The pictures land in OUT_DIR as start.png,
start-nl-BE.png, site.png, haul.png, scoop.png, crusher.png, paid.png, jobs.png, shop.png,
pause.png and done.png.
"""

import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402

# From the south-east above the yard: the pit with its stockpile, the haul road, the crusher
# and the building pad.
# Over the yard, along the haul road into the pit: the depth of the cut shows from here.
SITE = {"position": [34.0, 21.0, 46.0], "target": [-58.0, -6.0, -42.0], "fov_y_deg": 55}
# A picture of the loader at work: the camera behind it and to its right, over its shoulder.
BACK_M, UP_M, SIDE_M, AHEAD_M = 13.0, 5.5, 5.0, 5.0


class Script:
    """A `[command, params]` file sent to the host, command by command."""

    def __init__(self, cli, path):
        self.cli = cli
        self.lines = json.loads(open(path).read())
        self.i = 0
        self.ticks = 0

    def run_to(self, end):
        """Sends the commands from where it stands up to the one before index `end`."""
        while self.i < end:
            self.advance()

    def run_ticks(self, up_to):
        """Plays on until the steps add up to `up_to` ticks since the start, cutting the
        step it stops in (the rest of that step is played by the next call)."""
        while self.i < len(self.lines) and self.ticks < up_to:
            self.advance(up_to - self.ticks)

    def advance(self, most=None):
        """Sends the next command; a step plays at most `most` ticks when told to."""
        command, params = self.lines[self.i]
        if command == "sim.step":
            n = params["ticks"] if most is None else min(most, params["ticks"])
            self.cli.ask("sim.step", ticks=n)
            self.ticks += n
            if n < params["ticks"]:
                self.lines[self.i] = [command, dict(params, ticks=params["ticks"] - n)]
                return
        else:
            self.cli.ask(command, **params)
        self.i += 1

    def run_all(self):
        self.run_to(len(self.lines))

    def drives(self):
        """The indices of the orders to drive (one a leg)."""
        return [i for i, (c, _) in enumerate(self.lines) if c == "ai.drive"]

    def presses(self, action):
        """The indices of the presses of `action` that turn it on."""
        return [i for i, (c, p) in enumerate(self.lines)
                if c == "sim.input" and p.get("actions", {}).get(action) is True]


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    project = os.path.join(GAME, "world.gamecraft")
    for i, a in enumerate(sys.argv):
        if a == "--file":
            project = sys.argv[i + 1]
            args.remove(sys.argv[i + 1])
    out = os.path.abspath(args[0] if args else os.path.join(GAME, "shots"))
    cli_path = args[1] if len(sys.argv) > 1 and not sys.argv[1].startswith("--") else ""
    cli_path = cli_path or "target/debug/gamecraft-cli"
    if os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    os.makedirs(out, exist_ok=True)
    if cli_path == "target/debug/gamecraft-cli":
        build(ROOT)
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    if project == os.path.join(GAME, "world.gamecraft"):
        # The game as the window opens it: the project folder, with its pack (controls, HUD,
        # menus, words). A world file with `--pack` on the command line loads the pack's
        # interface but not its controls.
        cli = Cli(ROOT, cli=cli_path, write=True)
        cli.ask("project.open", path=os.path.relpath(GAME, ROOT))
    else:
        cli = Cli(ROOT, cli=cli_path, file_=project, write=True, extra=("--pack", pack))
    rel = os.path.relpath(out, ROOT)

    def picture(name, ui=None, camera=None):
        params = {"path": os.path.join(rel, f"{name}.png"), "width": 1280, "height": 720,
                  "ui" if ui else "hud": ui or "spoilbank"}
        if camera:
            params["camera"] = camera
        r = cli.ask("view.render", **params)["result"]
        print(f"{name}: {json.dumps({k: r.get(k) for k in ('renderer', 'camera', 'problems', 'hud', 'ui')})}")
        stats = r.get("stats") or {}
        print(f"  triangles={stats.get('triangles')} draws={stats.get('draws')}")

    def chase():
        """The camera behind the loader, looking over it along its heading (it faces -z)."""
        e = cli.ask("entity.get", id="Loader")["result"]
        x, y, z = e["position"]
        yaw = math.radians(e["rotation_y_deg"])
        f = (-math.sin(yaw), -math.cos(yaw))
        r = (-f[1], f[0])
        return {"position": [x - BACK_M * f[0] + SIDE_M * r[0], y + UP_M, z - BACK_M * f[1] + SIDE_M * r[1]],
                "target": [x + AHEAD_M * f[0], y + 1.5, z + AHEAD_M * f[1]], "fov_y_deg": 55}

    try:
        picture("start", "start")
        cli.ask("ui.setting", lang="nl-BE")
        picture("start-nl-BE", "start")
        cli.ask("ui.setting", lang="en")
        picture("site", camera=SITE)
        cli.ask("sim.start")
        play = Script(cli, os.path.join(GAME, "playthrough.json"))
        legs, presses = play.drives(), play.presses("bucket")
        play.run_ticks(480)              # the yard road: the loader leaves the yard
        play.run_ticks(2600)             # halfway down the descent, its first bend
        picture("haul", camera=chase())
        play.run_to(presses[0] + 4)        # the first scoop pressed, its tick, the key let go
        cli.ask("sim.step", ticks=6)
        picture("scoop", camera=chase())
        play.run_to(presses[1] + 4)        # the first dump at the crusher, its ticks
        cli.ask("sim.step", ticks=6)
        picture("crusher", camera=chase())
        play.run_to(presses[3] + 4)        # the second load dumped: the judge pays
        cli.ask("sim.step", ticks=6)
        picture("paid", "paid")
        cli.ask("var.set", name="open_jobs", value=1)
        cli.ask("sim.step", ticks=6)
        picture("jobs", "jobs")
        play.run_all()                     # the board's back, the shop, its refusal, job 3
        cli.ask("sim.step", ticks=6)
        picture("shop", "shop")
        cli.ask("var.set", name="screen", value=0)
        cli.ask("sim.step", ticks=6)
        picture("pause", "pause")
        # The whole site done: the levelling job marked done with the count, the hollow filled
        # by hand with job 3 on hand; the judge pays the third job and the done card opens.
        cli.ask("var.set", name="screen", value=0)
        cli.ask("var.set", name="job2_done", value=1)
        cli.ask("var.set", name="jobs_done", value=2)
        cli.ask("var.set", name="filled_m3", value=20)
        cli.ask("sim.step", ticks=6)
        picture("done", "done")
    finally:
        cli.close()
    print("wrote", out)


if __name__ == "__main__":
    main()
