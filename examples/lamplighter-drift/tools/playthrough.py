#!/usr/bin/env python3
"""Plans the playthrough that wins Lamplighter Drift with the engine in the loop, and records it.

    python3 examples/lamplighter-drift/tools/playthrough.py              # plans, writes playthrough.json
    python3 examples/lamplighter-drift/tools/playthrough.py --check      # replays it the way the tests do

The planner drives the real game tick by tick through `gamecraft-cli serve`: every tick it
reads the glider's place and speed (`scenario.inspect`), chooses the pitch with a look ahead
of its own (a model of the flight in this file rolls a handful of first pitches a few seconds
on, each followed by a simple aiming rule, and keeps the best), and sends the input only when
the pitch changes. What it sends is the playthrough: `[command, params]` lines a script
replays without the planner, so the same engine gives the same run (the tests pin its state
hash). It needs a built CLI (`--cli`, default `target/debug/gamecraft-cli` from the root of
the checkout): run it on a build server.
"""

import argparse
import json
import math
import os
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
import generate as G  # noqa: E402
from cli import Cli, build  # noqa: E402

PACK = "examples/lamplighter-drift"
DT = 1.0 / 60.0
REACH_X, REACH_Y = 1.4, 1.8     # how near the glider passes a lamp's glass (lamps.rhai)
COLUMN_X, COLUMN_H = 2.2, 16.0  # an updraft's half-width and height (drift.rhai)
CLEAR = 0.3                     # under this over a roof is a crash (ground.rhai)
HORIZON = 150                   # ticks of look ahead, two and a half seconds
CANDIDATES = (-1.0, -0.5, 0.0, 0.5, 1.0)
HOLD = 10                       # ticks a pitch is held: a sixth of a second, and few inputs
TRACE = os.environ.get("LAMPLIGHTER_TRACE") == "1"   # every decision and every lamp missed
WIND_PERIOD = 30                # the wind script's period in ticks


class Town:
    """What the planner knows of the town: the lamps, the chimneys and the roofs."""

    def __init__(self):
        t = G.town()
        self.lamps = [(x, y + 1.0) for (x, y) in t["lamps"]]
        self.chimneys = [(x, y + 0.5) for (x, y) in t["chimneys"]]
        self.tops = t["floors"]

    def roof_top(self, x):
        c = int(math.floor(x - G.X0))
        c = max(0, min(c, len(self.tops) - 1))
        return self.tops[c]

    def lift(self, x, y):
        """The updraft over a chimney at (x, y), m/s."""
        for (cx, cy) in self.chimneys:
            if abs(x - cx) < COLUMN_X and cy < y < cy + COLUMN_H:
                return G.LIFT
        return 0.0


def wind_x(tick, t0):
    """The wind along the street at `tick`, m/s towards the east (wind.rhai). The script sets
    it every WIND_PERIOD ticks from the seconds since the start; between two of those ticks
    the one before holds, and before the first of them the world's own wind does (the evening
    breeze the world was built with, WIND_MAX from the west)."""
    if tick < WIND_PERIOD:
        return G.WIND_MAX
    done = tick - (tick % WIND_PERIOD)
    m = ((done - t0) * DT) % 48.0
    from_west = m < 12.0 or m >= 36.0
    u = G.WIND_MAX * min(1.0, abs((m + 12.0) % 24.0 - 12.0) / 6.0)
    return u if from_west else -u


def step(state, pitch, tick, t0, town):
    """One tick of the flight, as drift.rhai flies it: (x, y, s) -> (x, y, s)."""
    x, y, s = state
    theta = G.THETA0 + pitch * G.THETA_R
    if s < G.S_STALL and theta > G.THETA0:
        theta = G.THETA0 - 0.35
    s = s + (0.0 - G.G * math.sin(theta) - (s - G.S_CRUISE) * G.K) * DT
    s = max(G.S_MIN, min(G.S_MAX, s))
    # The updraft is read where the glider is before it moves, as the script reads it.
    lift = town.lift(x, y)
    x = x + (s * math.cos(theta) + wind_x(tick, t0)) * DT
    y = y + (s * math.sin(theta) + lift) * DT
    y = min(y, G.Y_CEIL)
    x = max(G.X0 + 2, min(x, G.X0 + len(town.tops) - 2))
    return (x, y, s)


def lit(state, lit_before, town):
    """The lamps the glider has passed after this step (lamps.rhai)."""
    x, y, _ = state
    out = list(lit_before)
    for i, (lx, ly) in enumerate(town.lamps):
        if not out[i] and abs(x - lx) < REACH_X and abs(y - ly) < REACH_Y:
            out[i] = True
    return out


def next_lamp(state, lit, town):
    """The first lamp ahead that is still dark, or None."""
    x = state[0]
    for i, (lx, ly) in enumerate(town.lamps):
        if not lit[i] and lx + REACH_X > x:
            return (lx, ly)
    return None


def roof_ahead(town, x, x1):
    """The highest roof between x and x1 (a wall a few metres on counts now)."""
    a = max(0, int(math.floor(x - G.X0)))
    b = min(len(town.tops) - 1, int(math.floor(x1 - G.X0)))
    return max(town.tops[a:b + 1]) if b >= a else town.roof_top(x)


def target(lamp, town):
    """Where the glider aims for: the next lamp's glass, or higher when a roof about the lamp
    stands over it (a lamp on a parapet: the pass must clear the parapet)."""
    if lamp is None:
        return None
    lx, ly = lamp
    return (lx, max(ly, roof_ahead(town, lx - 1.5, lx + 1.5) + 1.3))


def path_height(x, x0, y0, aim, town):
    """The height the glider should have at `x`: on the straight line from where it is (x0, y0)
    to where it aims, but never under the roofs up to a metre beyond, and a margin."""
    want = y0
    if aim is not None and aim[0] > x0 + 0.3:
        t = min(1.0, max(0.0, (x - x0) / (aim[0] - x0)))
        want = y0 + (aim[1] - y0) * t
    return max(want, roof_ahead(town, x, x + 1.0) + 1.3)


def aiming(state, town, lamp, tick, t0):
    """The aiming rule: the pitch that brings the glider to the height of its path a short way
    ahead, in the air it is. Over a chimney whose smoke it needs (the lamp ahead is higher) it
    holds level and lets the updraft lift it; with a climb ahead and too little speed to make
    it, it dives first while the roofs leave room; and it never pulls under the speed a wing
    stalls at."""
    x, y, s = state
    vx = s + wind_x(tick, t0)
    look = max(0.25, 2.0 / max(abs(vx), 2.5))
    aim = target(lamp, town)
    lift = town.lift(x, y)
    climbing = aim is not None and aim[1] > y + 1.5
    if lift > 0.0 and climbing:
        # Soar: level in the updraft, losing no speed.
        return 0.0
    want = path_height(x + vx * look, x, y, aim, town)
    vy = max(-6.0, min(0.5 * s, (want - y) / look))
    sine = max(-0.6, min(0.52, (vy - lift) / max(s, G.S_MIN)))
    pitch = max(-1.0, min(1.0, math.asin(sine) / G.THETA_R))
    dx = aim[0] - x if aim is not None else 99.0
    if climbing and s < 10.5 and dx > 6.0 and y - roof_ahead(town, x, x + dx) > 3.0:
        # Too slow for the climb, room to lose height: dive for speed.
        pitch = min(pitch, -0.6)
    if s < 5.0 and pitch > 0.0:
        pitch = 0.0
    return pitch


def score(state, lit_now, town):
    """What the end of a rollout is worth: how close it lies to the next lamp, and how fast."""
    value = 0.0
    lamp = next_lamp(state, lit_now, town)
    if lamp is not None:
        value -= 0.5 * abs(lamp[0] - state[0]) + 3.0 * abs(lamp[1] - state[1])
        value -= 2.0 * max(0.0, 6.0 - state[2])
    return value


def best_pitch(state, lit_before, tick, t0, town):
    """The pitch of the best rollout: each candidate held HOLD ticks, then the aiming rule."""
    best, best_value = 0.0, None
    for first in CANDIDATES:
        now, now_lit, crashed = state, lit_before, False
        value = 0.0
        for k in range(HORIZON):
            pitch = (first if k < HOLD
                     else aiming(now, town, next_lamp(now, now_lit, town), tick + k, t0))
            now = step(now, pitch, tick + k, t0, town)
            if now[1] < town.roof_top(now[0]) + CLEAR:
                crashed = True
                break
            before = sum(now_lit)
            now_lit = lit(now, now_lit, town)
            if sum(now_lit) > before:
                value += 1000.0 - 0.5 * k
        if crashed:
            value -= 5000.0
        value += score(now, now_lit, town)
        if best_value is None or value > best_value:
            best, best_value = first, value
    return best


def plan(cli):
    """Drives the game from its start to its end; returns what it sent and the final state."""
    town = Town()
    lines = [["var.set", {"name": "phase", "value": 1}]]
    cli.ask("sim.start")
    cli.ask("var.set", name="phase", value=1)
    # The clock of the night starts with the first tick (the `phases` script, on the event of
    # the variable): the wind model takes it as tick 0.
    v = cli.ask("scenario.inspect")["result"]["vars"]
    assert v["phase"] == 1, v
    tick, last, run = 0, None, 0
    while True:
        if v["phase"] != 1 or tick > 60 * (G.NIGHT_S + 5):
            break
        flags = [v[f"l{i}"] == 1 for i in range(len(town.lamps))]
        assert v["lit"] == sum(flags), v
        pitch = best_pitch((v["x"], v["y"], v["s"]), flags, tick, 0, town)
        if TRACE:
            lamp = next_lamp((v["x"], v["y"], v["s"]), flags, town)
            print(f"t {tick:5d} x {v['x']:7.2f} y {v['y']:6.2f} s {v['s']:5.2f} wind "
                  f"{wind_x(tick, 0):5.2f} pitch {pitch:5.2f} next "
                  f"{None if lamp is None else (round(lamp[0], 1), lamp[1])}", flush=True)
            for i, (lx, ly) in enumerate(town.lamps):
                if not flags[i] and v["x"] > lx + REACH_X:
                    print(f"    MISSED lamp {i + 1} at ({lx}, {ly})", flush=True)
        if pitch != last:
            if run:
                lines.append(["sim.step", {"ticks": run}])
                run = 0
            lines.append(["sim.input", {"entity": "Pilot", "actions": {"pitch": pitch}}])
            cli.ask("sim.input", entity="Pilot", actions={"pitch": pitch})
            last = pitch
        cli.ask("sim.step", ticks=HOLD)
        run += HOLD
        tick += HOLD
        v = cli.ask("scenario.inspect")["result"]["vars"]
    if run:
        lines.append(["sim.step", {"ticks": run}])
    return lines, cli.ask("scenario.inspect")["result"]


def replay(cli_path, lines, seconds):
    """Plays the committed world with the lines for `seconds`, as the tests do: the state."""
    fd, path = tempfile.mkstemp(suffix=".json", prefix="lamplighter-play-")
    with os.fdopen(fd, "w", encoding="utf-8") as out:
        out.write("[\n" + ",\n".join(" " + json.dumps(line) for line in lines) + "\n]\n")
    try:
        ran = subprocess.run(
            [cli_path, "play", f"{PACK}/world.gamecraft", "--script", path, "--seconds", str(seconds)],
            cwd=ROOT, capture_output=True, text=True)
    finally:
        os.unlink(path)
    if ran.returncode != 0:
        raise SystemExit(f"play: {ran.stderr[-1500:]}")
    t = ran.stdout
    return json.loads(t[t.find("{"):t.rfind("}") + 1])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--check", action="store_true", help="replay playthrough.json, plan nothing")
    args = ap.parse_args()
    if not args.no_build:
        build(ROOT)
    cli = os.path.join(ROOT, args.cli)
    if args.check:
        lines = json.load(open(os.path.join(ROOT, PACK, "playthrough.json")))
    else:
        c = Cli(ROOT, cli=cli, file_=f"{PACK}/world.gamecraft")
        lines, end = plan(c)
        c.close()
        v = end["vars"]
        print(f"tick {end['tick']} phase {v['phase']:.0f} lit {v['lit']:.0f} lives {v['lives']:.0f} "
              f"x {v['x']:.1f} score {v['score']:.0f} errors {end['trigger_errors'][:2]}")
        with open(os.path.join(ROOT, PACK, "playthrough.json"), "w", encoding="utf-8") as out:
            out.write("[\n" + ",\n".join(" " + json.dumps(line) for line in lines) + "\n]\n")
        print(f"wrote {PACK}/playthrough.json, {len(lines)} lines")
    # Long enough for the night to fall in a playthrough that never ends the game.
    first = replay(cli, lines, "200")
    second = replay(cli, lines, "200")
    print(f"replay: hash {first['hash']} tick {first['tick']} objective "
          f"{first['objectives'][0]['status']} in error {first['trigger_errors'][:1]}")
    if first["hash"] != second["hash"]:
        raise SystemExit(f"two replays gave two hashes: {first['hash']} != {second['hash']}")


if __name__ == "__main__":
    main()
