#!/usr/bin/env python3
"""Renders the pictures of the example over its project (so the pack's HUD, menus and language
are used): the start screen in English and in Flemish Dutch, the site from above, the first
job's work along the playthrough (the excavator digging with its bucket in the stockpile, seen
from beside it and from its cab, a bucket let go over the dumper, the dumper laden, on the
haul road and tipping its load at the crusher), the paid card, the shop's refusal, the job
board with the first job done, the dumper tipping into the hollow (job 3), the dozer in its
pass over the building pad (job 2) and the card of the finished site; then, on a new site, the
warning of an arm out to the side and a dumper on its back before and after the crane. Needs a
built CLI and something that draws.

    python3 examples/spoilbank/tools/shots.py [OUT_DIR] [GAMECRAFT_CLI] [--file PROJECT]

(default: the checkout's CLI and project). The pictures land in OUT_DIR as start.png,
start-nl-BE.png, site.png, dig.png, seat.png, cab.png, load.png, laden.png, road.png, tip.png, paid.png,
shop.png, jobs.png, fill.png, dozer.png, done.png, arm-out.png, over.png and righted.png. `tools/bundle_shots.sh` runs it with an
exported bundle's `AppRun` and the project folder inside it.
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

# Over the yard, along the haul road into the pit: the depth of the cut shows from here.
SITE = {"position": [34.0, 21.0, 46.0], "target": [-58.0, -6.0, -42.0], "fov_y_deg": 55}
# A machine at work, seen from beside it: this far from what it works on, this high, at this
# angle off its line.
SIDE_M, UP_M, OFF_DEG = 11.0, 4.5, 60.0


class Script:
    """A `[command, params]` file sent to the host, command by command."""

    def __init__(self, cli, path):
        self.cli = cli
        self.lines = json.loads(open(path).read())
        self.i = 0

    def advance(self):
        """Sends the next command."""
        command, params = self.lines[self.i]
        self.cli.ask(command, **params)
        self.i += 1

    def run_all(self):
        while self.i < len(self.lines):
            self.advance()

    def until(self, test, piece=10):
        """Plays on until the world's variables pass `test`, looked at every `piece` ticks
        (a step is played in pieces: the same ticks in the same order); answers them."""
        while self.i < len(self.lines):
            command, params = self.lines[self.i]
            if command != "sim.step":
                self.advance()
                continue
            n = min(piece, params["ticks"])
            self.cli.ask("sim.step", ticks=n)
            if n < params["ticks"]:
                self.lines[self.i] = [command, dict(params, ticks=params["ticks"] - n)]
            else:
                self.i += 1
            v = self.cli.ask("scenario.inspect")["result"]["vars"]
            if test(v):
                return v
        raise RuntimeError("the playthrough ended before what was asked for")


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    project = os.path.join(GAME, "world.gamecraft")
    for i, a in enumerate(sys.argv):
        if a == "--file":
            project = sys.argv[i + 1]
            args.remove(sys.argv[i + 1])
    out = os.path.abspath(args[0] if args else os.path.join(GAME, "shots"))
    cli_path = args[1] if len(args) > 1 else ""
    if not cli_path and os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    cli_path = cli_path or "target/debug/gamecraft-cli"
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
    elif os.path.isdir(project):
        # A project folder, as an exported bundle holds it: opened with its own pack, by the
        # bundle's `AppRun` (whose command line follows a first word `cli`) or by any CLI.
        pre = ("cli",) if os.path.basename(cli_path) == "AppRun" else ()
        cli = Cli(ROOT, cli=cli_path, file_=project, write=True, pre=pre)
    else:
        cli = Cli(ROOT, cli=cli_path, file_=project, write=True, extra=("--pack", pack))
    rel = os.path.relpath(out, ROOT)

    def picture(name, ui=None, camera=None, follow=None):
        params = {"path": os.path.join(rel, f"{name}.png"), "width": 1280, "height": 720,
                  "ui" if ui else "hud": ui or "spoilbank"}
        if camera:
            params["camera"] = camera
        if follow:
            params["follow"] = follow
        r = cli.ask("view.render", **params)["result"]
        print(f"{name}: {json.dumps({k: r.get(k) for k in ('renderer', 'camera', 'problems', 'hud', 'ui')})}")
        stats = r.get("stats") or {}
        print(f"  triangles={stats.get('triangles')} draws={stats.get('draws')}")

    def where(name):
        """Where a machine or a part of one is now: its centre of mass in the running world
        (a jointed part's document position is where it was built, not where it is)."""
        r = cli.ask("body.assembly", entity=name)["result"]["assembly"]
        return r["centre_of_mass"]

    def beside(at, of, off_deg=OFF_DEG, side_m=SIDE_M, up_m=UP_M):
        """A camera on `at` (a point), from `side_m` away along the line from `of` (another
        point: the machine that works there) turned `off_deg` round, `up_m` up."""
        a = math.atan2(at[0] - of[0], at[2] - of[2]) + math.radians(off_deg)
        return {"position": [at[0] + side_m * math.sin(a), at[1] + up_m,
                             at[2] + side_m * math.cos(a)],
                "target": [at[0], at[1] + 0.5, at[2]], "fov_y_deg": 50}

    def edge():
        a, b = cli.ask("tool.inspect", entity="Excavator bucket")["result"]["edge"]
        return [(a[k] + b[k]) / 2.0 for k in range(3)]

    def in_body():
        parts = cli.ask("entity.get", id="Dumper body")["result"]["components"]
        return sum(c["volume_m3"] for c in parts if c["type"] == "load")

    try:
        picture("start", "start")
        cli.ask("ui.setting", lang="nl-BE")
        picture("start-nl-BE", "start")
        cli.ask("ui.setting", lang="en")
        picture("site", camera=SITE)
        cli.ask("sim.start")
        play = Script(cli, os.path.join(GAME, "playthrough.json"))
        # The first bucket: half full, its teeth still in the stockpile.
        play.until(lambda v: v.get("kind") == 1 and v.get("load_m3", 0) >= 0.7)
        picture("dig", camera=beside(edge(), where("Excavator")))
        # What the player sees: from the seat's camera, and from the cab.
        picture("seat", follow={"entity": "Player"})
        picture("cab", follow={"entity": "Player", "view": "first_person"})
        # A bucket let go over the dumper's body, that holds two already.
        play.until(lambda v: v.get("load_m3", 0) >= 1.2 and in_body() >= 2.5)
        play.until(lambda v: v.get("load_m3", 0) <= 0.9, piece=2)
        picture("load", camera=beside(where("Dumper body"), where("Excavator"), off_deg=120.0,
                                      up_m=6.0))
        # The dumper laden, the player in its cab: from behind its body, over it.
        play.until(lambda v: v.get("kind") == 2 and v.get("load_m3", 0) >= 6.0)
        body = where("Dumper body")
        picture("laden", camera=beside(body, where("Dumper"), off_deg=150.0, side_m=9.0,
                                       up_m=5.0))
        # The haul road, out of the pit.
        play.until(lambda v: where("Dumper")[0] > -48.0)
        picture("road", camera=beside(where("Dumper body"), where("Dumper"), off_deg=30.0,
                                      side_m=14.0, up_m=5.0))
        # Tipping at the crusher: the body up, the load leaving through its tail.
        # (before the judge pays: the load leaves the body on its way up, and the readings
        # stop with the paid card).
        play.until(lambda v: v.get("tip_deg", 0) >= 30 or v.get("phase") == 2)
        picture("tip", camera=beside(where("Dumper body"), where("Dumper"), off_deg=110.0,
                                     side_m=12.0, up_m=3.0))
        # The judge pays: the card opens by itself. No command of the stills' own changes the
        # play (a tick or a variable more, and the walk to the dozer later on missed it): the
        # screens are drawn by name.
        play.until(lambda v: v.get("phase") == 2)
        picture("paid", "paid")
        # The board: the first job done. The shop with 1200: refused.
        play.until(lambda v: v.get("shop_refused") == 1)
        picture("shop", "shop")
        play.until(lambda v: v.get("job") == 3)
        picture("jobs", "jobs")
        # Job 3: the dumper tips its load into the hollow, the soil seen leaving its body.
        play.until(lambda v: v.get("job") == 3 and v.get("tip_deg", 0) >= 40)
        picture("fill", camera=beside(where("Dumper body"), where("Dumper"), off_deg=100.0,
                                      side_m=13.0, up_m=4.0))
        # Job 2: the dozer in its pass over the building pad, half its heaps pushed flat, and
        # the site done as the pass ends.
        play.until(lambda v: v.get("kind") == 3 and where("Dozer")[0] > 76.0 and where("Dozer")[2] > 15.0,
                   piece=30)
        blade = where("Dozer blade")
        picture("dozer", camera=beside(blade, where("Dozer"), off_deg=60.0, side_m=12.0,
                                       up_m=5.0))
        play.run_all()
        cli.ask("sim.step", ticks=6)
        picture("done", "done")

        # A new site, for what no job shows: the excavator driven with its arm out to the
        # side, and the dumper on its back, set up again by the crane.
        cli.ask("sim.stop")
        cli.ask("sim.start")
        cli.ask("var.set", name="phase", value=1)
        cli.ask("sim.step", ticks=60)
        cli.ask("sim.input", entity="Excavator", targets={"Excavator house": -70.0})
        cli.ask("sim.step", ticks=300)
        cli.ask("sim.input", entity="Player", throttle=-0.6)
        cli.ask("sim.step", ticks=120)
        at = where("Excavator")
        picture("arm-out", camera={"position": [at[0] + 12.0, at[1] + 7.0, at[2] + 6.0],
                                   "target": at, "fov_y_deg": 50})
        cli.ask("vehicle.exit", entity="Player")
        x, z = 52.0, 48.0
        for name, y in (("Dumper", 4.0), ("Dumper body", 2.6)):
            cli.ask("body.teleport", entity=name, position=[x, y, z], roll_deg=180.0, still=True)
        cli.ask("sim.step", ticks=300)
        cli.ask("entity.set", id="Player", position=[x + 5.0, 0.0, z])
        cli.ask("sim.step", ticks=12)
        over = {"position": [x + 13.0, 5.0, z + 9.0], "target": [x, 1.0, z], "fov_y_deg": 50}
        picture("over", camera=over)
        for on in (1, 0):
            cli.ask("sim.input", entity="Player", actions={"crane": on})
            cli.ask("sim.step", ticks=6)
        cli.ask("sim.step", ticks=480)
        picture("righted", camera=over)
    finally:
        cli.close()
    print("wrote", out)


if __name__ == "__main__":
    main()
