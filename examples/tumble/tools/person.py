#!/usr/bin/env python3
"""Plays Tumble as a person does, to find and check `playthrough-person.json`: the thrower
picks a ball up with `interact`, charges the throw with the primary action and lets it go,
with `sim.input` records only, as the window's keys do. On a build server, from the root of
the checkout (the CLI is built there: never where you edit, AGENTS.md):

    python3 examples/tumble/tools/person.py try -0.9,20,60:0,20,60:0.6,20,60
    python3 examples/tumble/tools/person.py beam 3
    python3 examples/tumble/tools/person.py agent
    python3 examples/tumble/tools/person.py write -0.9,20,60:0,20,60:0.6,20,60

A throw is `aim_x,pitch_deg,charge_ticks`: the thrower looks at the ball, takes it, turns to
the point `[aim_x, 0.2]` (the stack) with its look raised by `pitch_deg`, holds the primary
action for `charge_ticks` ticks and lets it go. `try` prints what each throw did; `beam` keeps
the three best games after every throw of a grid (it stops when one clears the plinth);
`agent` plays `playthrough.json` (the `body.impulse` throws) and says whether it still wins;
`write` prints the `sim.input` records of the throws as `playthrough-person.json`.
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
WORLD = os.path.join(ROOT, "examples", "tumble", "world.gamecraft")
BALLS = ["Ball 1", "Ball 2", "Ball 3"]
# The first second (the bodies settle), and how long a throw gets before the next.
SETTLE_S = 1
AFTER_S = 5
TICKS_PER_S = 60


def self_objectives(serve):
    """The objectives with their status."""
    return serve.ask("world.inspect", entities=False)["objectives"]


class Serve:
    """A `gamecraft-cli serve` process over its stdin and stdout, one JSON line each way."""

    def __init__(self, cli):
        self.proc = subprocess.Popen(
            [cli, "serve", "--file", WORLD], cwd=ROOT, stdin=subprocess.PIPE,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, bufsize=1)
        self.n = 0

    def ask(self, command, **params):
        self.n += 1
        line = json.dumps({"id": self.n, "method": "engine.execute",
                           "params": {"command": command, "params": params}})
        self.proc.stdin.write(line + "\n")
        self.proc.stdin.flush()
        reply = self.proc.stdout.readline()
        while reply.startswith("{") and json.loads(reply).get("id") != self.n:
            reply = self.proc.stdout.readline()
        if not reply:
            raise RuntimeError("the CLI ended: " + self.proc.stderr.read()[-2000:])
        reply = json.loads(reply)
        if not reply.get("ok"):
            raise RuntimeError(f"{command} {params}: {reply.get('error')}")
        return reply.get("result")

    def input(self, **params):
        return self.ask("sim.input", entity="Thrower", **params)

    def play(self, throws):
        """Plays the throws from a fresh start; returns the state after the last one."""
        self.restart()
        for k, (aim_x, pitch, ticks) in enumerate(throws):
            ball = BALLS[k]
            at = self.ask("entity.get", id=ball)["position"]
            self.input(face=[at[0], at[2]])
            self.ask("sim.step", ticks=6)
            self.input(interact=True)
            self.ask("sim.step", ticks=1)
            self.input(interact=False)
            self.ask("sim.step", ticks=1)
            held = self.ask("sim.state", hash=False)["characters"][0].get("held")
            if not held:
                raise RuntimeError(f"{ball} was not taken (is it still on its spot? {at})")
            self.input(face=[aim_x, 0.2], pitch_deg=pitch, fire=True)
            self.ask("sim.step", ticks=ticks)
            self.input(fire=False)
            events = self.ask("sim.step", ticks=2)["events"]
            thrown = [e for e in events if e["event"] == "thrown"]
            self.ask("sim.step", seconds=AFTER_S)
            vars_ = self.vars()
            print(f"throw {k + 1} {ball}: aim {aim_x} pitch {pitch} charge {ticks} -> "
                  f"{thrown[0]['speed_mps'] if thrown else 'NOT THROWN'} m/s; crates on "
                  f"{int(vars_['crates_on'])}, off {int(vars_['off'])}, used "
                  f"{int(vars_['balls_used'])}", file=sys.stderr)
        return self.ask("sim.state")

    def restart(self):
        """The world from its document, playing; a game that was running is stopped."""
        state = self.ask("sim.state", hash=False)
        if state.get("playing"):
            self.ask("sim.stop")
        self.ask("sim.start")
        self.ask("sim.step", seconds=SETTLE_S)

    def vars(self):
        """The scenario's variables, as `world.inspect` lists them."""
        return self.ask("world.inspect", entities=False)["vars"]


def main():
    cli = os.path.join(ROOT, "target", "debug", "gamecraft-cli")
    what = sys.argv[1]
    serve = Serve(cli)

    def parse(text):
        """Throws as `aim_x,pitch,ticks:aim_x,pitch,ticks` (the build tool joins its arguments
        with spaces and the shell has the usual special characters, so a quoted JSON list
        would not arrive as one argument)."""
        if text.endswith(".json"):
            return json.loads(open(text).read())
        return [[float(a), float(b), int(c)] for a, b, c in
                (t.split(",") for t in text.split(":") if t)] if text else []

    if what == "try":
        throws = parse(sys.argv[2])
        state = serve.play(throws)
        out = {"hash": state["hash"], "vars": serve.vars(),
               "objectives": self_objectives(serve), "problems": state["problems"],
               "trigger_errors": state["trigger_errors"]}
    elif what == "search":
        so_far = parse(sys.argv[2]) if len(sys.argv) > 2 else []
        grid = parse(sys.argv[3]) if len(sys.argv) > 3 and sys.argv[3] else [
            [x, p, t] for x in (-1.2, -0.9, -0.6, -0.3, 0.0, 0.3, 0.6, 0.9, 1.2)
            for p in (14, 18, 22, 26, 30) for t in (40, 50, 60)]
        best = []
        for throw in grid:
            serve.play(so_far + [throw])
            vars_ = serve.vars()
            score = (int(vars_["crates_on"]), -int(vars_["off"]))
            if len(best) < 3 or score < best[-1][0]:
                best.append((score, throw))
                best.sort()
                del best[3:]
        out = {"best": best}
    elif what == "agent":
        # The agent's playthrough (body.impulse) on the same world: still won?
        serve.restart()
        for command, params in json.loads(open(os.path.join(
                HERE, "..", "playthrough.json")).read()):
            serve.ask(command, **params)
        serve.ask("sim.step", seconds=5)
        state = serve.ask("sim.state")
        out = {"hash": state["hash"], "vars": serve.vars(),
               "objectives": self_objectives(serve), "problems": state["problems"],
               "trigger_errors": state["trigger_errors"]}
    elif what == "beam":
        # A beam search over three throws: at every throw the `width` best games so far go on.
        width = int(sys.argv[2]) if len(sys.argv) > 2 else 3
        grid = [[x, p_, t] for x in (-1.2, -0.9, -0.6, -0.3, 0.0, 0.3, 0.6, 0.9, 1.2)
                for p_ in (6, 10, 14, 18, 22, 26) for t in (45, 60)]
        beams = [((11, 0), [])]
        for k in range(3):
            games = []
            for _, so_far in beams:
                for throw in grid:
                    serve.play(so_far + [throw])
                    v = serve.vars()
                    games.append(((int(v["crates_on"]), -int(v["off"])), so_far + [throw]))
            games.sort(key=lambda g: g[0])
            beams = []
            for score, seq in games:
                if all(done != seq for _, done in beams):
                    beams.append((score, seq))
                if len(beams) >= width:
                    break
            print(f"after {k + 1} throw(s): " + "; ".join(
                f"{seq[-1]} leaves {score[0]} on, {-score[1]} off" for score, seq in beams),
                file=sys.stderr)
            if beams[0][0][0] == 0:
                break
        out = {"best": beams}
    elif what == "write":
        lines = [["sim.step", {"ticks": 60}]]
        for k, (aim_x, pitch, ticks) in enumerate(parse(sys.argv[2])):
            at = serve.ask("entity.get", id=BALLS[k])["position"]
            lines += [
                ["sim.input", {"entity": "Thrower", "face": [at[0], at[2]]}],
                ["sim.step", {"ticks": 6}],
                ["sim.input", {"entity": "Thrower", "interact": True}],
                ["sim.step", {"ticks": 1}],
                ["sim.input", {"entity": "Thrower", "interact": False}],
                ["sim.step", {"ticks": 1}],
                ["sim.input", {"entity": "Thrower", "face": [aim_x, 0.2],
                               "pitch_deg": pitch, "fire": True}],
                ["sim.step", {"ticks": ticks}],
                ["sim.input", {"entity": "Thrower", "fire": False}],
                ["sim.step", {"ticks": 2}],
                # Whole ticks, not seconds: the wasm check's scripts take `ticks` only.
                ["sim.step", {"ticks": AFTER_S * TICKS_PER_S}],
            ]
        print(json.dumps(lines, indent=1))
        return
    else:
        raise SystemExit(__doc__)
    print(json.dumps(out, indent=1))


if __name__ == "__main__":
    main()
