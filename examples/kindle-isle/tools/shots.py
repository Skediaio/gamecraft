#!/usr/bin/env python3
"""Renders the pictures of Kindle Isle over its pack (so its HUD, menus and language are used):
the start screen in English and in Flemish Dutch, the Host screen with a name typed into its
field, then in Flemish Dutch with the relay's address typed into its second field at 100 % and
at 150 % (2026-12-20), the Join screen in Flemish Dutch, the island before the first lantern is
taken, a lantern in Liese's hands with the aim arc and the charge climbing, the lantern she
drops when Senne runs into her, the island after the round with both scores, and the result
screen in both languages. Needs a built CLI and a GPU.

    python3 examples/kindle-isle/tools/shots.py [OUT_DIR] [GAMECRAFT_CLI] [--file PROJECT]

(default: examples/kindle-isle/shots, the checkout's CLI, the checkout's pack folder). With
`GAMECRAFT_CLI` the `AppRun` of an exported bundle and `--file` the game's folder in that
bundle, the pictures prove the exported game. They land in OUT_DIR as start.png,
start-nl-BE.png, host.png, host-nl-BE.png, host-nl-BE-150.png, join-nl-BE.png, island-before.png,
carrying.png, aiming.png, aiming-nl-BE.png, bump.png, island-after.png, result.png and
result-nl-BE.png.

The round is that of `playthrough.json` (tools/make_playthrough.py writes it).
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))

ISLAND = {"position": [0.0, 22.0, 26.0], "target": [0.0, 1.0, 0.0], "fov_y_deg": 55}
SHOULDER = {"position": [-5.2, 3.0, 2.6], "target": [-0.8, 1.9, 0.0], "fov_y_deg": 60}
BESIDE = {"position": [-1.2, 2.8, 5.2], "target": [-1.2, 1.6, 0.0], "fov_y_deg": 55}


class Cli:
    """A `serve` process. `ask(command, **params)` sends one line and returns the reply."""

    def __init__(self, cli, project, pre=()):
        cmd = [cli if os.path.isabs(cli) else os.path.join(ROOT, cli), *pre, "serve",
               "--file", project if os.path.isabs(project) else os.path.join(ROOT, project),
               "--automation-write-root", ROOT]
        self.proc = subprocess.Popen(cmd, cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, text=True, bufsize=1)
        self.n = 0

    def ask(self, command, **params):
        self.n += 1
        line = json.dumps({"id": self.n, "method": "engine.execute",
                           "params": {"command": command, "params": params}})
        assert "\n" not in line
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        reply = self.proc.stdout.readline()
        while reply.startswith("{") and json.loads(reply).get("id") != self.n:
            reply = self.proc.stdout.readline()  # an event the host pushed: skipped
        if not reply:
            raise RuntimeError(f"{command}: the CLI ended: {self.proc.stderr.read()[-2000:]}")
        reply = json.loads(reply)
        if not reply.get("ok"):
            raise RuntimeError(f"{command} {json.dumps(params)[:200]}: {json.dumps(reply)[:800]}")
        return {"result": reply.get("result"), "ms": reply.get("ms")}

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    project = os.path.join("examples", "kindle-isle")
    for i, a in enumerate(sys.argv):
        if a == "--file":
            project = sys.argv[i + 1]
            args.remove(sys.argv[i + 1])
    out = os.path.abspath(args[0] if args else os.path.join(HERE, "..", "shots"))
    cli_path = args[1] if len(args) > 1 else "target/debug/gamecraft-cli"
    os.makedirs(out, exist_ok=True)
    # A bundle's `AppRun` runs the command line after a first argument `cli`.
    pre = ["cli"] if os.path.basename(cli_path) == "AppRun" else []
    if not pre:
        # Built in the checkout (on a build server; a pool slot may hold another engine).
        subprocess.run(["cargo", "build", "-q", "-p", "gamecraft-cli"], cwd=ROOT, check=True)
    cli = Cli(cli_path, project, pre=pre)
    rel = os.path.relpath(out, ROOT)

    def picture(name, camera=None, ui=None, screen=None, hud=False):
        params = {"path": os.path.join(rel, f"{name}.png"), "width": 1280, "height": 720}
        if ui:
            params["ui"] = ui
        if screen:
            params["screen"] = screen
        if hud:
            params["hud"] = "kindle-isle"
        if camera:
            params["camera"] = camera
        r = cli.ask("view.render", **params)
        print(name, json.dumps(r["result"])[:260])

    def take_the_lantern():
        """Liese runs to the stone and takes the first lantern where it lies (Senne waits)."""
        cli.ask("sim.input", entity="Liese", forward=1.0, run=True, face=[0.0, 0.0])
        cli.ask("sim.step", ticks=70)
        cli.ask("sim.input", entity="Liese", forward=0.0, run=False, face=[0.0, 0.0])
        cli.ask("sim.step", ticks=110)
        cli.ask("sim.input", entity="Liese", interact=True)
        cli.ask("sim.step", ticks=1)
        cli.ask("sim.input", entity="Liese", interact=False)
        cli.ask("sim.step", ticks=1)

    try:
        picture("start", ui="start")
        cli.ask("ui.setting", lang="nl-BE")
        picture("start-nl-BE", ui="start")
        cli.ask("ui.setting", lang="en")
        # The Host screen with a name typed and its field focused (its ring and caret), and
        # the Join screen in Flemish Dutch: two screens of the start menu, drawn by name.
        cli.ask("ui.act", op="open", menu="start", screen="host")
        cli.ask("ui.act", op="type", field="name", value="Raven")
        cli.ask("ui.act", op="focus", field="name")
        picture("host", ui="start", screen="host")
        # The same screen in Flemish Dutch with the relay's address typed into its second field
        # (it asks for it too since 2026-12-20), at 100 % and at a text size of 150 %.
        cli.ask("ui.act", op="type", field="address", value="ws://192.168.1.20:7100/")
        cli.ask("ui.act", op="focus", field="address")
        cli.ask("ui.setting", lang="nl-BE")
        picture("host-nl-BE", ui="start", screen="host")
        cli.ask("ui.setting", ui_scale=1.5)
        picture("host-nl-BE-150", ui="start", screen="host")
        cli.ask("ui.setting", ui_scale=1.0)
        cli.ask("ui.act", op="open", menu="start", screen="join")
        picture("join-nl-BE", ui="start", screen="join")
        cli.ask("ui.setting", lang="en")
        cli.ask("ui.close")
        cli.ask("sim.start")
        # Eight seconds in: the round runs by its own clock, the first lantern lies on the stone.
        cli.ask("sim.step", ticks=480)
        picture("island-before", camera=ISLAND, hud=True)
        # A lantern in the hands: the aim arc, then the charge half a second up.
        take_the_lantern()
        picture("carrying", camera=SHOULDER, hud=True)
        cli.ask("sim.input", entity="Liese", fire=True)
        cli.ask("sim.step", ticks=30)
        picture("aiming", camera=SHOULDER, hud=True)
        # The same hands in Flemish Dutch: the text at the foot fits there too.
        cli.ask("ui.setting", lang="nl-BE")
        picture("aiming-nl-BE", camera=SHOULDER, hud=True)
        cli.ask("ui.setting", lang="en")
        cli.ask("sim.input", entity="Liese", fire=False)
        cli.ask("sim.step", ticks=60)
        # The fumble, from the start of a round: she holds the lantern, turned west, and Senne
        # runs into her from behind.
        cli.ask("sim.stop")
        cli.ask("sim.start")
        cli.ask("sim.step", ticks=190)
        take_the_lantern()
        cli.ask("sim.input", entity="Liese", face=[-7.0, 0.0])
        cli.ask("sim.step", ticks=6)
        cli.ask("sim.input", entity="Senne", forward=1.0, run=True, face=[-1.2, 0.0])
        held = "Lantern 3"
        for _ in range(150):
            cli.ask("sim.step", ticks=1)
            state = cli.ask("hud.state", profile="kindle-isle")["result"]
            held = next(w["value"] for w in state["widgets"] if w["bind"] == "held.body")
            if held is None:
                break
        assert held is None, "Senne ran through Liese and she kept the lantern"
        cli.ask("sim.input", entity="Senne", forward=0.0, run=False, face=[-1.2, 0.0])
        cli.ask("sim.step", ticks=36)
        picture("bump", camera=BESIDE, hud=True)
        # The agents' round: 3 to 1, the result screen, the island with both scores.
        cli.ask("sim.stop")
        cli.ask("sim.start")
        for command, params in json.load(open(os.path.join(HERE, "..", "playthrough.json"))):
            cli.ask(command, **params)
        phase = cli.ask("world.inspect", entities=False)["result"]["vars"]["phase"]
        assert phase == 3.0, f"the result menu: phase is {phase}, not 3"
        picture("result", camera=ISLAND, ui="result")
        cli.ask("ui.setting", lang="nl-BE")
        picture("result-nl-BE", camera=ISLAND, ui="result")
        cli.ask("ui.setting", lang="en")
        cli.ask("var.set", name="phase", value=1)
        picture("island-after", camera=ISLAND, hud=True)
    finally:
        cli.close()
    print("wrote", out)


if __name__ == "__main__":
    main()
