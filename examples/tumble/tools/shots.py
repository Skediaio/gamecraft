#!/usr/bin/env python3
"""Renders the pictures of Tumble over its pack (so its HUD, menus and language are used): the
start screen in English and in Flemish Dutch, a ball in the thrower's hands with the charge
two thirds up and the aim arc over it (the player's own view, and the same moment from a camera
at the side), a throw in flight, the won screen and the lost screen. Needs a built CLI and a
GPU.

    python3 examples/tumble/tools/shots.py [OUT_DIR] [GAMECRAFT_CLI] [--file PROJECT]

(default: examples/tumble/shots, the checkout's CLI, the checkout's pack folder). With
`GAMECRAFT_CLI` the `AppRun` of an exported bundle and `--file` the game's folder in that
bundle, the pictures prove the exported game. They land in OUT_DIR as start.png,
start-nl-BE.png, aiming.png, aiming-side.png, in-flight.png, won.png and lost.png.

The throws are those of `playthrough-person.json` (tools/person.py writes it): the thrower
takes each ball with `interact` and throws it with the primary action, as a person does. The
lost game is three soft lobs with `body.impulse` that land at the foot of the plinth.
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
BALLS = ["Ball 1", "Ball 2", "Ball 3"]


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

    def throw(self, ball, aim_x, pitch, ticks, charged=None, released=None):
        """What a person does with one ball: look at it, take it (`interact`), turn to the
        stack with the look raised, hold the primary action for `ticks` ticks, let go. The
        picture hooks run with the action two thirds held and right after the release."""
        at = self.ask("entity.get", id=ball)["result"]["position"]
        self.ask("sim.input", entity="Thrower", face=[at[0], at[2]])
        self.ask("sim.step", ticks=6)
        self.ask("sim.input", entity="Thrower", interact=True)
        self.ask("sim.step", ticks=1)
        self.ask("sim.input", entity="Thrower", interact=False)
        self.ask("sim.step", ticks=1)
        self.ask("sim.input", entity="Thrower", face=[aim_x, 0.2], pitch_deg=pitch, fire=True)
        if charged:
            part = ticks * 2 // 3
            self.ask("sim.step", ticks=part)
            charged()
            self.ask("sim.step", ticks=ticks - part)
        else:
            self.ask("sim.step", ticks=ticks)
        self.ask("sim.input", entity="Thrower", fire=False)
        self.ask("sim.step", ticks=2)
        if released:
            self.ask("sim.step", ticks=10)
            released()

    def close(self):
        self.proc.stdin.close()
        try:
            self.proc.wait(timeout=30)
        except subprocess.TimeoutExpired:
            self.proc.kill()


def throws_of(lines):
    """The `(aim_x, pitch, ticks)` of the throws in `playthrough-person.json`, in order."""
    out = []
    for i, (command, params) in enumerate(lines):
        if command == "sim.input" and params.get("fire") is True:
            ticks = next(p["ticks"] for c, p in lines[i:] if c == "sim.step")
            out.append((params["face"][0], params["pitch_deg"], ticks))
    return out


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    project = os.path.join("examples", "tumble")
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
    # The game's own camera recipe, to put back after the picture from the side (cleared, a
    # world has the engine's overview camera, not the player's).
    recipe = cli.ask("camera.get")["result"]["camera"]
    play = json.loads(open(os.path.join(HERE, "..", "playthrough-person.json")).read())

    def phase(menu, want):
        """The menus open by themselves: the won one when the `won` trigger set `phase` to 3,
        the lost one when `lost` set it to 2."""
        got = cli.ask("world.inspect", entities=False)["result"]["vars"]["phase"]
        assert got == want, f"the {menu} menu: phase is {got}, not {want}"

    def picture(name, ui=None):
        params = {"path": os.path.join(rel, f"{name}.png"), "width": 1280, "height": 720,
                  "ui" if ui else "hud": ui or "tumble"}
        r = cli.ask("view.render", **params)
        print(name, json.dumps(r["result"])[:260])

    try:
        picture("start", "start")
        cli.ask("ui.setting", lang="nl-BE")
        picture("start-nl-BE", "start")
        cli.ask("ui.setting", lang="en")
        cli.ask("sim.start")
        cli.ask("var.set", name="phase", value=1)
        cli.ask("sim.step", ticks=60)
        throws = throws_of(play)
        def aiming():
            picture("aiming")
            # The same moment from a camera at the side: the arc in profile.
            cli.ask("camera.set", mode="fixed", position=[7.0, 3.4, 5.5], look_at=[0.0, 2.0, 4.0])
            picture("aiming-side")
            cli.ask("camera.set", **recipe)

        cli.throw(BALLS[0], *throws[0], charged=aiming, released=lambda: picture("in-flight"))
        cli.ask("sim.step", seconds=5)
        for ball, throw in zip(BALLS[1:], throws[1:]):
            cli.throw(ball, *throw)
            cli.ask("sim.step", seconds=5)
        cli.ask("sim.step", seconds=2)
        phase("won", 3)
        picture("won", "won")
        # Lost: three soft lobs that land at the foot of the plinth, then the 5 s of settle.
        cli.ask("sim.stop")
        cli.ask("sim.start")
        for ball in BALLS:
            cli.ask("body.impulse", entity=ball, impulse_ns=[0, 60, -20])
            cli.ask("sim.step", seconds=5)
        cli.ask("sim.step", seconds=2)
        phase("lost", 2)
        picture("lost", "lost")
    finally:
        cli.close()
    print("wrote", out)


if __name__ == "__main__":
    main()
