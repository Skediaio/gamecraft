#!/usr/bin/env python3
"""Plans the playthrough that wins Skyllop with the engine in the loop, and records it.

    python3 examples/skyllop/tools/playthrough.py              # plans over the world file, writes playthrough.json
    python3 examples/skyllop/tools/playthrough.py --check      # replays playthrough.json the way the tests do

The planner drives the real simulation tick by tick through `gamecraft-cli serve`: every tick
it reads the hopper's place and body, decides with a look ahead on the movers (whose motion is
a function of the tick, or the ferry's own place and speed) and sends the input only when it
changes. What it sends is the playthrough: `[command, params]` lines a script replays without
the planner, so the same engine gives the same run (the tests pin its state hash). It needs a
built CLI (`--cli`, default `target/debug/gamecraft-cli` from the root of the checkout).

The vertical motion of a jump is the engine's own (semi-implicit Euler, the rise under the
world's gravity while the button is held, slower once it is let go, the fall under its own
gravity), written again in `profile` below for the look ahead; the first jump of the run is
compared with it tick by tick.
"""

import argparse
import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
import generate as G  # noqa: E402
from cli import Cli  # noqa: E402

DT = 1.0 / 60.0
SPEED = G.PLAYER["walk_speed_mps"]
STEP = SPEED * DT
V0 = G.PLAYER["jump_speed_mps"]
RISE = G.PLAYER["jump"]["rise_gravity_mps2"]
FALL = G.PLAYER["jump"]["fall_gravity_mps2"]
WORLD_G = 9.81
RADIUS = G.PLAYER["radius_m"]
FULL_HOLD = 60
BAR_HALF = G.SWEEPER_SIZE[0] / 2
BAR_HEIGHT = G.SWEEPER_SIZE[1]
REACH = BAR_HALF + RADIUS          # the bar touches a hopper whose centre comes this close
CLEAR = BAR_HEIGHT + 0.15          # the feet must be this high over the slab while it passes
MAX_FLIGHT = 120


class Abort(Exception):
    pass


def profile(hold, dy=0.0):
    """Height over the take-off after each tick of a jump with the button held `hold` ticks,
    until the feet are back at `dy` over it (the tick it lands on a surface `dy` higher, or
    lower when `dy` is negative); the list index is the tick minus one."""
    ys = []
    vy = V0
    y = 0.0
    for _ in range(MAX_FLIGHT):
        rising = vy > 0.0
        g = RISE if rising and len(ys) + 1 > hold else (WORLD_G if rising else FALL)
        vy -= g * DT
        y += vy * DT
        ys.append(y)
        if not rising and y <= dy:
            break
    return ys


def hold_for_length(length, dy=0.0):
    """The hold whose jump, landing `dy` over the take-off, is nearest to `length` metres."""
    best = None
    for hold in range(6, FULL_HOLD + 1):
        air = len(profile(hold, dy))
        d = abs(air * STEP - length)
        if best is None or d < best[0]:
            best = (d, hold)
    return best[1]


def tri(tick, period):
    f = (tick % period) / period
    return 2.0 * abs(2.0 * f - 1.0) - 1.0


def sweeper_during(sweeper, step):
    """The bar's x while step `step` runs: the script set it at the end of the step before."""
    _name, cx, amplitude, period, _top = sweeper
    return cx + amplitude * tri(step - 1, period)


def lift_top_during(step):
    span = (G.LIFT["high"] - G.LIFT["low"]) / 2
    return G.LIFT["low"] + span * (1.0 - tri(step - 1, G.LIFT["period_ticks"]))


def ferry_during(step):
    """The ferry's centre while step `step` runs: the script set it at the end of the step
    before."""
    f = G.FERRY
    mid = (f["x_min"] + f["x_max"]) / 2
    return mid + (f["x_max"] - f["x_min"]) / 2 * tri(step - 1, f["period_ticks"])


class State:
    def __init__(self, entity):
        self.x, self.y, self.z = entity["position"]
        body = entity.get("body") or {}
        self.grounded = body.get("grounded")
        self.off_ground = body.get("off_ground_ticks")
        self.vy = body.get("velocity", [0.0, 0.0, 0.0])[1]


class Run:
    """One tick at a time over the served host, recording what is sent."""

    def __init__(self, cli, verbose):
        self.cli = cli
        self.tick = 0
        self.forward = None
        self.jump = None
        self.lines = []
        self.verbose = verbose
        self.state = State(cli.ask("entity.get", id="Player")["result"])
        self.phase = "start"
        self.since = 0

    def progress(self, phase):
        """Names the phase: a phase that runs for more than a bar's two sweeps and a lift's
        whole rise together is stuck."""
        self.phase = phase
        self.since = 0
        print(f"{self.tick:5d} ticks, x={self.state.x:6.2f}: {phase}")

    def input(self, forward, jump):
        if (forward, jump) != (self.forward, self.jump):
            self.forward, self.jump = forward, jump
            self.cli.ask("sim.input", entity="Player", yaw_deg=-90.0, forward=float(forward),
                         jump=bool(jump))
            self.lines.append(["sim.input", {"entity": "Player", "yaw_deg": -90.0,
                                             "forward": float(forward), "jump": bool(jump)}])

    def step(self, forward, jump):
        self.input(forward, jump)
        self.cli.ask("sim.step", ticks=1)
        self.lines.append(["sim.step", {"ticks": 1}])
        self.tick += 1
        self.since += 1
        if self.since > 2400:
            raise Abort(f"stuck for {self.since} ticks in: {self.phase}")
        self.state = State(self.cli.ask("entity.get", id="Player")["result"])
        if self.verbose and self.tick % 60 == 0:
            st = self.state
            print(f"  tick {self.tick:5d} x={st.x:7.2f} y={st.y:6.2f} grounded={st.grounded}")
        return self.state

    def entity(self, name):
        return self.cli.ask("entity.get", id=name)["result"]

    def ferry(self):
        return self.cli.ask("entity.get", id="Ferry")["result"]["position"][0]

    def scenario(self):
        return self.cli.ask("scenario.inspect")["result"]

    def compressed(self):
        """The lines with consecutive steps merged, as the file has them."""
        out = []
        for command, params in self.lines:
            if command == "sim.step" and out and out[-1][0] == "sim.step":
                out[-1][1]["ticks"] += params["ticks"]
            else:
                out.append([command, dict(params)])
        return out


def jump(run, hold, first_profile=None):
    """Press now, hold `hold` ticks, and step until the feet are back on something; answers
    the state of the landing tick and the tick of it counted from the press."""
    k = 0
    while True:
        st = run.step(1, k < hold)
        k += 1
        if first_profile is not None and k <= len(first_profile) and not st.grounded:
            want = first_profile[k - 1]
            if abs(st.y - want) > 0.002:
                print(f"  the engine's jump is {st.y:.3f} over the take-off at tick {k}, "
                      f"the profile says {want:.3f}")
        if k > 6 and st.grounded:
            return st, k
        if k > MAX_FLIGHT + 40:
            raise Abort(f"a jump that does not land within {k} ticks")


def run_to(run, x):
    while run.step(1, False).x < x:
        pass


def stand(run, ticks=1):
    for _ in range(ticks):
        run.step(0, False)


def landed_on(st, target, where):
    x0, x1, top = target
    if not (x0 <= st.x <= x1) or abs(st.y - top) > 0.25:
        raise Abort(f"{where}: landed at x={st.x:.2f} y={st.y:.2f}, wanted "
                    f"x in [{x0}, {x1}] at {top}")


def bar_hits(sweeper, x, t, hold, slab_top, until=None):
    """Whether a jump pressed before step `t` from `x` (running east) meets the bar: the feet
    under `CLEAR` while the bar passes, on to `until` ticks after the landing."""
    _name, _cx, _amplitude, _period, top = sweeper
    ys = profile(hold, top - slab_top)
    air = len(ys)
    for k in range(1, (until or air + 16) + 1):
        xp = x + STEP * k
        xb = sweeper_during(sweeper, t + k - 1)
        feet = ys[k - 1] if k <= air else (top - slab_top)
        if abs(xp - xb) < REACH + 0.1 and feet < CLEAR:
            return k
    return None


def jump_to(run, takeoff, hold, target, where, clear=None, first_profile=None):
    """Runs east, presses at `takeoff`, and must land on `target` (x0, x1, top). With `clear`
    (a function of the step of the press and the place it starts from) it waits at the
    take-off until the flight is clear."""
    run_to(run, takeoff)
    if clear is not None:
        while not clear(run.tick + 1, run.state.x):
            run.step(0, False)
    st, air = jump(run, hold, first_profile)
    landed_on(st, target, where)
    return st, air


def safe_ends(sweeper):
    """Where the bar cannot reach on its slab: the west end up to this x, the east end from
    that x (the bar touches a hopper whose centre comes within `REACH`)."""
    _name, cx, amplitude, _period, _top = sweeper
    return cx - amplitude - REACH - 0.3, cx + amplitude + REACH + 0.3


def cross_sweeper(run, sweeper, slab, where):
    """Crosses a slab over which a bar sweeps. The hopper is in the safe west end: it waits
    for the bar to come at it and jumps over it, a whole jump, into the safe east end. When
    it is caught inside the bar's reach it jumps over the bar with the longest jump that
    stays on the slab. Ends in the safe east end."""
    name, cx, amplitude, period, top = sweeper
    x0, x1, _ = slab
    west, east = safe_ends(sweeper)
    jumped = 0
    while True:
        x = run.state.x
        if x >= east:
            return jumped
        t = run.tick + 1
        xb = sweeper_during(sweeper, t)
        hit = any(abs(x + STEP * (k + 1) - sweeper_during(sweeper, t + k)) < REACH
                  for k in range(0, 17))
        if x <= west:
            # Waiting in the west end: as far east as is safe, and over the bar as it comes,
            # a whole jump into the east end.
            ready = x + len(profile(FULL_HOLD)) * STEP >= east - 0.05
            near = any(abs(x + STEP * (k + 1) - sweeper_during(sweeper, t + k)) < REACH
                       for k in range(0, 30))
            if ready and hit and bar_hits(sweeper, x, t, FULL_HOLD, top) is None:
                st, _air = jump(run, FULL_HOLD)
                jumped += 1
                if not (x0 <= st.x <= x1 - 0.2) or abs(st.y - top) > 0.25:
                    raise Abort(f"{where}: the jump over {name} landed at x={st.x:.2f} "
                                f"y={st.y:.2f}")
                continue
            if not ready and not near and x < west - 0.1:
                run.step(1, False)
                continue
            run.step(0, False)
            continue
        # Inside the bar's reach: the longest jump that stays on the slab and clears it.
        if hit:
            chosen = None
            for hold in range(FULL_HOLD, 5, -1):
                if x + len(profile(hold)) * STEP > x1 - 0.3:
                    continue
                if bar_hits(sweeper, x, t, hold, top) is None:
                    chosen = hold
                    break
            if chosen is not None:
                st, _air = jump(run, chosen)
                jumped += 1
                if not st.grounded or abs(st.y - top) > 0.25 or not (x0 <= st.x <= x1):
                    raise Abort(f"{where}: the jump over {name} landed at x={st.x:.2f} "
                                f"y={st.y:.2f}")
                continue
        run.step(1, False)


def lift_ride(run, where):
    """Waits at the east end of the fourth slab for the lift to be low, jumps onto it, rides
    it up from its east half and jumps to the checkpoint slab near the top."""
    lift = G.LIFT
    x0, x1 = lift["x0"], lift["x1"]
    run_to(run, 42.5)
    target5 = (55.5, 63.0, 4.0)
    full = profile(FULL_HOLD)
    while True:
        x = run.state.x
        t = run.tick + 1
        ok = True
        over = landed = False
        for k, dy in enumerate(full, start=1):
            xp = x + STEP * k
            feet = 1.2 + dy
            top = lift_top_during(t + k - 1)
            if xp >= x0 - RADIUS:
                if feet < top - 0.03:
                    if over:
                        landed = True
                    else:
                        ok = False
                    break
                over = True
                if xp > x1 + RADIUS:
                    break
        if ok and landed and over:
            st, _air = jump(run, FULL_HOLD)
            if not (x0 <= st.x <= x1) or abs(st.y - lift_top_during(run.tick)) > 0.3:
                raise Abort(f"{where}: landed at x={st.x:.2f} y={st.y:.2f}, not on the lift")
            break
        run.step(0, False)
    # Ride up from its east half and jump to the fifth slab near the top.
    while run.state.x < 49.7 and run.state.grounded:
        run.step(1, False)
    while True:
        t = run.tick + 1
        top = lift_top_during(t)
        if top >= lift["high"] - 0.2 and lift_top_during(t + 1) >= top:
            st, _air = jump(run, FULL_HOLD)
            landed_on(st, target5, where)
            return st
        run.step(0, False)


def ferry_cross(run, sweeper_b, where):
    """Waits at the west end of the gap for the ferry to come west, jumps on it, walks to its
    east half while it carries the hopper east, and jumps to the ninth slab when it is near
    the east end, clear of that slab's bar."""
    f = G.FERRY
    half = f["size"][0] / 2
    run_to(run, 84.0)
    run_ticks = 14
    takeoff = 84.0 + run_ticks * STEP
    air = len(profile(FULL_HOLD))
    while True:
        t = run.tick + 1
        # Where the ferry's west side will be when the jump lands, against where the hopper
        # comes down.
        if ferry_during(t + run_ticks + air - 1) - half <= takeoff + air * STEP - 0.4:
            break
        run.step(0, False)
    for _ in range(run_ticks):
        run.step(1, False)
    st, _air = jump(run, FULL_HOLD)
    c = run.ferry()
    if not (c - half <= st.x <= c + half) or abs(st.y - f["top"]) > 0.3:
        raise Abort(f"{where}: landed at x={st.x:.2f} y={st.y:.2f}, not on the ferry "
                    f"(centre {c:.2f})")
    west_b, _east_b = safe_ends(sweeper_b)
    target9 = (105.0, west_b - 0.3, 7.6)
    while True:
        st = run.state
        c = run.ferry()
        t = run.tick + 1
        if c >= f["x_max"] - 1.2 and st.x >= c + 1.0:
            if bar_hits(sweeper_b, st.x, t, FULL_HOLD, 7.6) is None:
                st2, _air = jump(run, FULL_HOLD)
                landed_on(st2, target9, where)
                return st2
            run.step(0, False)
        elif st.x < c + 1.2:
            run.step(1, False)
        else:
            run.step(0, False)

def plan(cli, verbose):
    run = Run(cli, verbose)
    cli.ask("var.set", name="phase", value=1)
    run.lines.append(["var.set", {"name": "phase", "value": 1}])
    sweeper_a, sweeper_b = G.SWEEPERS
    full = profile(FULL_HOLD)
    run.progress("the first gap")
    st, air = jump_to(run, 9.7, FULL_HOLD, (13.8, 18.7, 0.0), "the first gap",
                      first_profile=full)
    print(f"the first jump: {air} ticks in the air, landed at x={st.x:.2f} "
          f"(the profile says {air * STEP:.2f} m)")
    for sw in G.SWEEPERS:
        name = sw[0]
        actual = run.entity(name)["position"][0]
        want = sweeper_during(sw, run.tick + 1)
        if abs(actual - want) > 1e-6:
            raise Abort(f"{name} is at {actual:.4f}, the look-ahead says {want:.4f}")
    actual = run.entity("Lift")["position"][1]
    if abs(actual - (lift_top_during(run.tick + 1) - G.BASE - G.CAP)) > 1e-6:
        raise Abort(f"the lift is at {actual:.4f}, the look-ahead says "
                    f"{lift_top_during(run.tick + 1) - G.BASE - G.CAP:.4f}")
    run.progress("the second gap")
    jump_to(run, 18.6, FULL_HOLD, (22.8, 26.7, 1.2), "the second gap")
    run.progress("the third gap")
    west_a, _east = safe_ends(sweeper_a)
    jump_to(run, 26.6, hold_for_length(32.0 - 26.6), (31.4, west_a - 0.4, 1.2),
            "the third gap",
            clear=lambda t, x: bar_hits(sweeper_a, x, t, hold_for_length(32.0 - 26.6), 1.2) is None)
    run.progress("sweeper A")
    n = cross_sweeper(run, sweeper_a, (31.0, 43.0, 1.2), "sweeper A")
    print(f"  sweeper A: {n} jump(s) over it, at tick {run.tick}")
    run.progress("the lift")
    lift_ride(run, "the lift")
    print(f"  the lift is behind at tick {run.tick}, x={run.state.x:.2f}")
    run.progress("the stairs")
    jump_to(run, 62.3, FULL_HOLD, (66.8, 69.7, 5.2), "the sixth gap")
    jump_to(run, 69.6, FULL_HOLD, (73.8, 76.7, 6.4), "the seventh gap")
    jump_to(run, 76.6, FULL_HOLD, (80.8, 84.6, 7.6), "the eighth gap")
    run.progress("the ferry")
    ferry_cross(run, sweeper_b, "the ferry")
    print(f"  the ferry is behind at tick {run.tick}, x={run.state.x:.2f}")
    run.progress("sweeper B")
    n = cross_sweeper(run, sweeper_b, (105.0, 117.0, 7.6), "sweeper B")
    print(f"  sweeper B: {n} jump(s) over it, at tick {run.tick}")
    run.progress("the small slabs")
    jump_to(run, 116.2, hold_for_length(5.6, 1.2), (120.6, 122.4, 8.8), "the tenth gap")
    jump_to(run, 122.2, FULL_HOLD, (126.5, 128.9, 10.0), "the eleventh gap")
    jump_to(run, 128.3, FULL_HOLD, (132.6, 136.05, 9.0), "the twelfth gap")
    jump_to(run, 135.8, FULL_HOLD, (140.6, 151.9, 9.0), "the last gap")
    run.progress("the beacon")
    while True:
        st = run.step(1, False)
        s = run.scenario()
        if s["objectives"][0]["status"] == "done":
            break
        if st.x > G.BEACON_X + 2.5:
            raise Abort("ran through the beacon without winning")
    for _ in range(30):
        run.step(0, False)
    s = run.scenario()
    if s["trigger_errors"]:
        raise Abort(f"rule errors: {s['trigger_errors'][:3]}")
    v = s["vars"]
    print(f"  won at tick {run.tick} in {run.tick / 60:.1f} s: tokens={v['tokens']:.0f} "
          f"lives={v['lives']:.0f} score={v['score']:.0f}; {len(run.compressed())} lines")
    return run.compressed()


def check(cli, lines):
    """Replays the file as the tests do and tells what came of it."""
    cli.ask("var.set", name="phase", value=1)
    for command, params in lines:
        if command == "var.set":
            continue
        cli.ask(command, **params)
    s = cli.ask("scenario.inspect")["result"]
    print(json.dumps({"tick": s["tick"], "objectives": s["objectives"],
                      "variables": s["vars"], "errors": s["trigger_errors"]})[:900])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    ap.add_argument("--world", default="examples/skyllop/world.gamecraft")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--verbose", action="store_true")
    ap.add_argument("--no-build", action="store_true",
                    help="do not build the CLI in this checkout first")
    args = ap.parse_args()
    if not args.no_build:
        subprocess.run(["cargo", "build", "-q", "-p", "gamecraft-cli"], cwd=ROOT, check=True)
    cli = Cli(ROOT, cli=args.cli, file_=args.world)
    try:
        cli.ask("sim.start")
        if args.check:
            check(cli, json.load(open(os.path.join(HERE, "..", "playthrough.json"))))
            return
        lines = plan(cli, args.verbose)
    except Abort as e:
        print(f"planner stopped: {e}")
        raise SystemExit(1)
    finally:
        cli.close()
    path = os.path.join(HERE, "..", "playthrough.json")
    with open(path, "w", encoding="utf-8") as f:
        f.write("[\n")
        for i, line in enumerate(lines):
            f.write(" " + json.dumps(line) + ("," if i + 1 < len(lines) else "") + "\n")
        f.write("]\n")
    print(f"wrote {os.path.relpath(path, ROOT)}")


if __name__ == "__main__":
    main()
