#!/usr/bin/env python3
"""Drives the Ridgeback round the Ridgeback Run course, as an agent would, and records the
drive as a playthrough.

    python3 examples/ridgeback-run/tools/drive.py [--probe] [--out playthrough.json] [--wet]

Run it on a build server. It builds the world of tools/course.py over `gamecraft-cli serve`,
seats the driver and follows the track's centre line with a pure-pursuit driver that slows for
the corners ahead of it. Every line it prints is a reading: the ground along the track, the
car's state every second, and why a drive ended. With `--out` the inputs it sent are written
as a playthrough (a `sim.input` and a `sim.step` per change of input), for
`gamecraft-cli play` and the tests. `--probe` only builds the world and prints the readings.
"""

import argparse
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
GAME = os.path.abspath(os.path.join(HERE, ".."))
sys.path.insert(0, HERE)
import course  # noqa: E402
from cli import Cli, build  # noqa: E402

CONTROL_TICKS = 6        # a new input ten times a second
WHEELBASE_M = 2.7        # the Ridgeback's axles, 2.7 m apart
MAX_STEER_DEG = 36.0     # and its wheels turn at most this far
V_MAX = 20.0             # m/s on the straights
A_LAT = 2.4              # the sideways acceleration the driver asks of the tyres, m/s^2
LOOK_AHEAD_M = 60.0      # how far ahead the driver reads the corners
# In the rain the driver comes at the jump before gate 5 more slowly, from its take-off to its
# landing (`Drive.slow_zones`, the default of `--wet-zones`): at the pace of the dry lap it
# leaves the road in the dip after gate 4. It does not slow for the hollow's mud between gates
# 2 and 3 any more (it did from the morning of 2026-12-21 until its afternoon: the mud of the
# hollow soaks and loses half its strength, and the car takes its corners at 9 m/s as it asks,
# its wheels 2 to 4 cm deep in it); `--wet-zones hollow` or `both` slows for it at
# WET_HOLLOW_MPS, and `none` slows nowhere. Measured on 2026-12-21: with the jump at 6 m/s
# the lap is won at every speed through the hollow from 8 to 20 m/s; from 7 m/s at the
# take-off the car lands on its side or roof in the dip, and from 12 m/s it flies over it.
WET_HOLLOW_MPS = 10.0     # m/s through the hollow
WET_JUMP_MPS = 6.0        # m/s at the take-off


def wrap(degrees):
    while degrees > 180.0:
        degrees -= 360.0
    while degrees < -180.0:
        degrees += 360.0
    return degrees


def tilt_of(pitch_deg, roll_deg):
    """How far a body leans from upright, degrees: its up vector's height over the world's up,
    from the yaw, pitch and roll `sim.state` reports (the yaw is about the world's up and
    leans nothing)."""
    p, r = math.radians(pitch_deg), math.radians(roll_deg)
    return math.degrees(math.acos(max(-1.0, min(1.0, math.cos(p) * math.cos(r)))))


class Drive:
    def __init__(self, c, track, wet=False, zones="jump"):
        self.c, self.track, self.t = c, track, course.Track()
        self.inputs = []          # (throttle, steer, brake, ticks)
        self.fail = None
        self.reversing = 0        # control steps left of backing out of a wrong heading
        self.still_wrong = 0      # control steps stood still facing the wrong way
        self.wet = wet
        self.zones = self.slow_zones(zones) if wet else []

    def slow_zones(self, which="jump"):
        """The places the driver slows for in the rain, as (distance along from, to, speed):
        the jump from its take-off to its landing, and the hollow's mud too with `which` `both`
        or `hollow`, only the hollow with `hollow`, neither with `none`. Since run-water
        (2026-12-21) a wheel on soaked soft ground stands on weaker ground
        (`SoftGround::softened`: the hollow's mud loses half its strength; the gravel road is
        firm and loses nothing). Driven with the engine in the loop on 2026-12-21, the driver
        that slows nowhere leaves the road in the dip after gate 4 at 64.8 s; slowing for the
        jump only it wins in 122.7 s, for the hollow only in 119.5 s (the car arrives at the
        take-off at 12 m/s and flies over the dip), for both in 125.8 s. The jump is what
        fails, so the jump is what it brakes for."""
        track = self.track
        hollow = (track.waypoint(course.MUD_WAYPOINTS[0])[1], track.waypoint(course.MUD_WAYPOINTS[1])[1],
                  WET_HOLLOW_MPS)
        jump = (track.s[track.nearest(*course.JUMP_TAKEOFF)], track.s[track.nearest(*course.JUMP_LANDING)],
                WET_JUMP_MPS)
        return {"both": [hollow, jump], "hollow": [hollow], "jump": [jump], "none": []}[which]

    def ask(self, command, **params):
        return self.c.ask(command, **params)["result"]

    def build(self):
        c = self.c
        self.ask("file.new", name="Ridgeback Run", seed=12)
        for n, (command, params) in enumerate(course.all_commands(self.track)):
            try:
                self.ask(command, **params)
            except RuntimeError as refused:
                raise RuntimeError(f"command {n} of build.json: {refused}") from refused

    def car(self):
        """The car's position `[x, y, z]`, its yaw, its speed, its tilt from upright and what
        `vehicle.inspect` says of it."""
        state = self.ask("sim.state", **{"for": "Driver", "hash": False})
        body = next(b for b in state["bodies"] if b["name"] == "Car")
        v = self.ask("vehicle.inspect", entity="Car")
        tilt = tilt_of(body["pitch_deg"], body["roll_deg"])
        return body["position"], body["rotation_y_deg"], v["speed_mps"], tilt, v

    def curvature(self, index):
        """The curvature of the track at a sample, 1/m (0 on a straight)."""
        p = self.track.points
        a, b, d = p[max(index - 2, 0)], p[index], p[min(index + 2, len(p) - 1)]
        ab = math.dist(a, b)
        area = abs((b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]))
        bd, chord = math.dist(b, d), math.dist(a, d)
        if ab <= 0.0 or bd <= 0.0 or chord <= 0.0:
            return 0.0
        return 2.0 * area / (ab * bd * chord)

    def target_speed(self, index):
        """The slowest corner in the look-ahead ahead of `index`: the speed whose sideways
        acceleration is A_LAT in its curve."""
        # In the rain the tyres grip less (the engine's `rain`), so the driver asks for less.
        grip = 0.7 if self.wet else 1.0
        v = V_MAX * (0.85 if self.wet else 1.0)
        j = index
        while j < len(self.track.points) and self.track.s[j] - self.track.s[index] < LOOK_AHEAD_M:
            k = self.curvature(j)
            if k > 1e-4:
                # Braking distance from V_MAX to the corner's speed: slow down in time.
                v_corner = math.sqrt(A_LAT * grip / k)
                dist = self.track.s[j] - self.track.s[index]
                v_allow = math.sqrt(v_corner * v_corner + 2.0 * 2.0 * grip * dist)
                v = min(v, v_allow)
            j += 3
        for s0, s1, v_zone in self.zones:
            # The same braking distance to the zone's speed, from where the zone begins.
            if self.track.s[index] <= s1:
                dist = max(s0 - self.track.s[index], 0.0)
                v = min(v, math.sqrt(v_zone * v_zone + 2.0 * 2.0 * grip * dist))
        return v

    def control(self, index):
        """One pure-pursuit step from the sample `index` the car is at: throttle, steer and
        brake. The car aims at a point on the centre line ahead of it (further ahead the
        faster it goes) and turns its wheels as the bicycle model says; it brakes for the
        slowest corner it can see, lets off the throttle while it is badly turned or a wheel
        spins (a traction control of its own), and reverses out of a standstill facing wrong."""
        (x, y, z), yaw, speed, tilt, v = self.car()
        s_car = self.track.s[index]
        look = min(max(6.0 + 0.8 * speed, 6.0), 22.0)
        (tx, tz), _ = self.track.at(s_car + look)
        to_target = math.degrees(math.atan2(-(tx - x), -(tz - z)))
        alpha = wrap(to_target - yaw)
        # The bicycle model: the wheel angle that takes the car through the point ahead.
        steer = math.degrees(math.atan2(2.0 * WHEELBASE_M * math.sin(math.radians(alpha)), look))
        steer = min(max(steer / MAX_STEER_DEG, -1.0), 1.0)
        v_t = self.target_speed(index)
        if self.reversing > 0:
            # Out of a standstill facing the wrong way: back up, the wheels turned away.
            self.reversing -= 1
            return -1.0, -math.copysign(0.7, alpha), 0.0, alpha
        if abs(alpha) > 100.0 and speed < 1.0:
            self.still_wrong += 1
            if self.still_wrong > 6:
                self.reversing, self.still_wrong = 35, 0
        else:
            self.still_wrong = 0
        throttle = 1.0 if speed < v_t - 0.5 else (0.25 if speed < v_t + 1.0 else 0.0)
        if abs(alpha) > 20.0:
            throttle = min(throttle, 0.3)
        slip = max(abs(w.get("slip_ratio") or 0.0) for w in v["wheels"])
        if slip > 0.35:
            throttle = min(throttle, 0.15)
        brake = 1.0 if speed > v_t + 1.0 else 0.0
        if brake:
            throttle = 0.0
        return throttle, steer, brake, alpha

    def var(self, name):
        return self.ask("var.get", name=name)["value"] if False else self.world()["vars"][name]

    def world(self):
        return self.ask("world.inspect")

    def report(self):
        """What the rules say after a drive: the variables of the race and the errors of its
        triggers and scripts."""
        state = self.ask("sim.state", hash=False)
        w = self.world()
        names = ("phase", "next", "gate", "penalty_s", "rolled_since", "time_s", "clock_text",
                 "time_text", "best_text", "lost_reason", "wet")
        print("vars:", json.dumps({k: w["vars"].get(k) for k in names}))
        print("objectives:", json.dumps(state.get("objectives")), "| timers:",
              json.dumps(state.get("timers")))
        print("trigger_errors:", json.dumps(state.get("trigger_errors"))[:1500])
        print("problems:", json.dumps(state.get("problems"))[:600])

    def send(self, throttle, steer, brake, ticks):
        self.ask("sim.input", entity="Driver", throttle=throttle, steer=steer, brake=brake)
        self.ask("sim.step", ticks=ticks)
        self.inputs.append([throttle, steer, brake, ticks])

    def run(self, seconds=240, log=True):
        """Seats the driver (as the rules do when the race starts) and drives until the car
        passes the finish or `seconds` pass. Returns why it ended."""
        self.ask("sim.start")
        # As the start menu starts it: "Drive" turns the game on, "Drive in the rain" sets
        # `wet`, and the weather script turns it on with the rain.
        self.ask("var.set", name="wet" if self.wet else "phase", value=1)
        self.ask("sim.step", ticks=60)
        # The differentials locked: a wheel in the air takes no grip from the others.
        self.ask("sim.input", entity="Driver", diff_lock=True)
        self.ask("sim.step", ticks=1)
        self.ask("sim.input", entity="Driver", diff_lock=False)
        self.ask("sim.step", ticks=59)
        index = 0
        (x, y, z), yaw, speed, tilt, v = self.car()
        print(f"start: car at {[round(c, 2) for c in (x, y, z)]}, yaw {yaw:.1f}, "
              f"ground under it {self.ask('query.ground_height', x=x, z=z)['height_m']:.2f}")
        last_log = -10
        still_for = 0
        for step in range(seconds * 60 // CONTROL_TICKS):
            tick = step * CONTROL_TICKS + 60
            (x, y, z), yaw, speed, tilt, v = self.car()
            index = self.track.nearest(x, z, start=max(index - 3, 0))
            off = math.hypot(x - self.track.points[index][0], z - self.track.points[index][1])
            if index >= len(self.track.points) - 4:
                self.fail = "finished"
                break
            if off > 14.0:
                self.fail = f"off the track at tick {tick}: {off:.1f} m from the centre line"
                break
            if tilt > course.ROLLED_DEG:
                self.fail = f"rolled over at tick {tick} (tilt {tilt:.0f} deg) at sample {index}, s {self.track.s[index]:.0f}"
                break
            phase = self.var("phase")
            if phase == 3:
                self.fail = "finished"
                break
            if phase == 4:
                self.fail = f"lost at tick {tick}: reason {self.var('lost_reason')}, gate {self.var('gate')}, next {self.var('next')}"
                break
            if log and tick - last_log >= 60:
                last_log = tick
                w = (v.get("wheels") or [{}])[0]
                print(f"t {tick / 60:6.1f}s  s {self.track.s[index]:6.1f}  pos ({x:7.1f}, {z:7.1f}) "
                      f"y {y:6.2f}  yaw {yaw:7.1f}  speed {speed:5.1f}  gear {(v.get('drivetrain') or {}).get('gear')} "
                      f"tilt {tilt:4.1f}  surface {w.get('surface')} grip {w.get('grip')}  sink {w.get('sinkage_m', 0):.3f}")
            throttle, steer, brake, error = self.control(index)
            if speed < 0.3 and throttle > 0.5:
                still_for += CONTROL_TICKS
            else:
                still_for = 0
            if still_for >= 180:
                self.stuck(index, v)
                self.fail = f"stuck at tick {tick}, s {self.track.s[index]:.0f}: full throttle and no speed for 3 s"
                break
            self.send(throttle, steer, brake, CONTROL_TICKS)
        return self.fail or "time is up"

    def stuck(self, index, v):
        """Why the car does not move: its wheels, the ground under it and what it asked."""
        (x, y, z), yaw, speed, tilt, _ = self.car()
        g = self.ask("query.ground_height", x=round(x, 2), z=round(z, 2))
        print(f"stuck at s {self.track.s[index]:.0f}, sample {index}, "
              f"track {self.track.points[index]}, off by "
              f"{math.hypot(x - self.track.points[index][0], z - self.track.points[index][1]):.1f} m; "
              f"tilt {tilt:.1f}; ground {json.dumps(g)}")
        print("  input:", json.dumps(v.get("input")), "| drivetrain:", json.dumps(v.get("drivetrain")))
        print("  contacts:", json.dumps(self.ask("query.contacts", entity="Car"))[:1500])
        # The ground round the car, in its own frame: across (its axle, +x to its left) and
        # along (its facing, -z to its front), every metre.
        yaw_rad = math.radians(yaw)
        across, along = (math.cos(yaw_rad), math.sin(yaw_rad)), (math.sin(yaw_rad), -math.cos(yaw_rad))
        points, labels = [], []
        for fwd in range(-3, 4):
            for side in range(-1, 2):
                points.append([round(x + side * 1.0 * across[0] + fwd * 1.0 * along[0], 2),
                               round(z + side * 1.0 * across[1] + fwd * 1.0 * along[1], 2)])
                labels.append((fwd, side))
        heights = [g["height_m"] for g in self.ask("query.ground", points=points)["points"]]
        print("  ground along its facing (rows front to back, x = its left, centre, right):")
        for r in range(7):
            print("   ", "  ".join(f"{heights[r * 3 + c]:7.2f}" for c in range(3)))
        for w in v["wheels"]:
            print("  wheel", json.dumps({k: w.get(k) for k in (
                "index", "contact", "on", "surface", "grip", "compression_m", "force_n", "spin_rad_s",
                "slip_ratio", "slip_angle_deg", "longitudinal_force_n", "lateral_force_n", "skid",
                "sinkage_m", "compaction_n", "ground_pressure_pa", "on_rim", "point", "normal")}))
        body = next(b for b in self.ask("sim.state", **{"for": "Driver", "hash": False})["bodies"]
                    if b["name"] == "Car")
        print("  body:", json.dumps(body))


def probe(c):
    """Builds the world and prints what the track is like: the ground every 10 m and where
    the water and the mud are."""
    track = course.Track()
    drive = Drive(c, track)
    drive.build()
    print(f"track: {len(track.points)} samples, {track.length:.0f} m, "
          f"gates at {[round(d) for d in course.gate_distances(track)]}")
    points = [[round(p[0], 1), round(p[1], 1)] for p in track.points[::4]]
    ground = c.ask("query.ground", points=points)["result"]["points"]
    lowest = None
    for p, g in zip(track.points[::4], ground):
        s = track.s[track.points.index(p)] if p in track.points else 0
        if lowest is None or g["height_m"] < lowest[1]:
            lowest = (s, g["height_m"])
    for i in range(0, len(ground), 10):
        p, g = track.points[::4][i], ground[i]
        s = track.s[i * 4]
        print(f"  s {s:6.1f}  ({p[0]:7.1f}, {p[1]:7.1f})  h {g['height_m']:7.2f}  slope {g['slope_deg']:4.1f} "
              f" material {g['material']}  water {g['water_depth_m']}  rut {g['rut_depth_m']}")
    print(f"lowest point of the track: s {lowest[0]:.1f}, {lowest[1]:.2f} m")
    # The jump: the ground every 2 m from the take-off to the landing.
    print("the jump, ground every 4 m from s(take-off) - 20 m:")
    i0 = track.nearest(*course.JUMP_TAKEOFF)
    for j in range(max(i0 - 6, 0), min(i0 + 40, len(track.points)), 2):
        p = track.points[j]
        g = c.ask("query.ground_height", x=round(p[0], 2), z=round(p[1], 2))["result"]
        print(f"  s {track.s[j]:6.1f}  ({p[0]:7.1f}, {p[1]:7.1f})  h {g['height_m']:7.2f}  slope {g['slope_deg']:4.1f}")
    drive.ask("sim.start")
    drive.ask("var.set", name="phase", value=1)
    drive.ask("vehicle.enter", entity="Driver", vehicle="Car")
    drive.ask("sim.step", ticks=90)
    state = drive.ask("sim.state", **{"for": "Driver", "hash": False})
    body = next(b for b in state["bodies"] if b["name"] == "Car")
    print("body:", json.dumps(body)[:1500])
    print("vehicle:", json.dumps({k: v for k, v in drive.ask("vehicle.inspect", entity="Car").items()
                                  if k != "wheels"})[:900])
    (x, y, z), yaw, speed, tilt, v = drive.car()
    print(f"settled: car at {[round(q, 2) for q in (x, y, z)]}, yaw {yaw:.1f}; entity says "
          f"{json.dumps(drive.ask('entity.get', id='Car')['position'])}")
    print("wheel 0:", json.dumps(v["wheels"][0])[:900])
    print("problems:", json.dumps(drive.ask("sim.state", hash=False).get("problems")))


def jump_shapes(c):
    """Builds the world without the dip of the jump, then lowers the ground beyond the
    take-off in several shapes and prints the ground along the track beside where a car
    would fly that left the road's end at 15, 20 and 25 m/s."""
    track = course.Track()
    drive = Drive(c, track)
    c.ask("file.new", name="Ridgeback Run", seed=12)
    for command, params in course.world_commands(track, dip=False):
        drive.ask(command, **params)
    takeoff = track.nearest(*course.JUMP_TAKEOFF)
    landing = track.nearest(*course.JUMP_LANDING)
    samples = list(range(takeoff - 8, landing + 12, 2))
    points = [[round(track.points[i][0], 2), round(track.points[i][1], 2)] for i in samples]
    speeds = (15.0, 20.0, 25.0)
    shapes = [
        ((204.0, -128.0), 34.0, 4.0, 0.5),
        ((204.0, -124.0), 30.0, 3.5, 0.1),
        ((204.0, -126.0), 32.0, 4.0, 0.2),
        ((204.0, -132.0), 36.0, 4.5, 0.3),
    ]
    for centre, radius, depth, falloff in shapes:
        edit = drive.ask("terrain.sculpt", op="lower", center=list(centre), radius_m=radius,
                         strength_m=depth, falloff=falloff)
        ground = drive.ask("query.ground", points=points)["points"]
        print(f"dip at {centre}, radius {radius}, depth {depth}, falloff {falloff}: "
              f"{edit['min_height_m']:.2f} to {edit['max_height_m']:.2f} m")
        s_end = track.s[takeoff]
        h_end = drive.ask("query.ground_height", x=points[8][0], z=points[8][1])["result"]["height_m"]
        for i, g in zip(samples, ground):
            dt = (track.s[i] - s_end) / 20.0
            flight = "".join(f" {h_end - 4.905 * ((track.s[i] - s_end) / v) ** 2:6.2f}" for v in speeds)
            print(f"  s {track.s[i]:6.1f}  ({track.points[i][0]:6.1f},{track.points[i][1]:7.1f})  ground {g['height_m']:6.2f}"
                  f"   a car at 15/20/25 m/s: {flight}")
        drive.ask("terrain.remove_edit", index=edit["index"])


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cli", default="target/debug/gamecraft-cli")
    ap.add_argument("--probe", action="store_true")
    ap.add_argument("--check", action="store_true", help="build everything and start a race")
    ap.add_argument("--jump", action="store_true", help="try shapes of the jump's dip")
    ap.add_argument("--species", action="store_true", help="list the plant library's trees")
    ap.add_argument("--out")
    ap.add_argument("--wet", action="store_true")
    ap.add_argument("--wet-zones", choices=("jump", "both", "hollow", "none"), default="jump",
                    help="where the driver slows in the rain beyond the corners (see `Drive.slow_zones`)")
    ap.add_argument("--seconds", type=int, default=240)
    args = ap.parse_args()
    build(ROOT)
    c = Cli(ROOT, cli=args.cli)
    if args.species:
        trees = c.ask("species.list", category="tree", limit=200)["result"]
        print("trees:", [(t["id"], t["common_name"], t["mature_height_m"]) for t in trees["species"]][:40])
        c.close()
        return 0
    track = course.Track()
    drive = Drive(c, track, wet=args.wet, zones=args.wet_zones)
    if args.jump:
        jump_shapes(c)
        c.close()
        return 0
    if args.check:
        # The whole build and the first seconds of a race: every refusal names the command.
        drive.build()
        print(f"built: {len(course.all_commands(track))} commands")
        # What the ground is made of off the track: the terrain's own material.
        points = [[-64.0, 60.0], [0.0, 150.0], [150.0, 100.0]]
        for p, g in zip(points, drive.ask("query.ground", points=points)["points"]):
            print(f"  ground at {p}: {g['height_m']:.2f} m, material {g['material']}")
        # The ground along the whole road: dirt (or mud in the hollow) across its width.
        points, where = [], []
        for j in range(0, len(track.points), 3):
            (px, pz), heading = track.at(track.s[j])
            lx, lz = math.cos(math.radians(heading)), -math.sin(math.radians(heading))
            for side in (-3.5, 0.0, 3.5):
                points.append([round(px + side * lx, 1), round(pz + side * lz, 1)])
                where.append((round(track.s[j]), side))
        found = drive.ask("query.ground", points=points)["points"]
        off = [(w, g["material"]) for w, g in zip(where, found)
               if g["material"] != ("mud" if 170 <= w[0] <= 330 else "gravel")]
        print(f"  road samples off the dirt: {len(off)} of {len(points)}", off[:12])
        edits = drive.ask("terrain.edits")
        print("terrain.edits:", json.dumps({k: v for k, v in edits.items() if k != "edits"})[:700])
        drive.ask("sim.start")
        print("start:", json.dumps(drive.ask("var.set", name="wet" if args.wet else "phase", value=1))[:300])
        drive.ask("sim.step", ticks=2)
        print("  after 2 ticks: wet", drive.var("wet"), "phase", drive.var("phase"), "rain",
              drive.world()["environment"]["rain"])
        drive.ask("sim.step", ticks=118)
        drive.report()
        print("script budget:", json.dumps(drive.ask("sim.state", hash=False).get("script_budget")))
        c.close()
        return 0
    if args.probe:
        probe(c)
        c.close()
        return 0
    drive.build()
    why = drive.run(args.seconds)
    print(f"ended: {why}; {len(drive.inputs)} inputs")
    drive.report()
    if args.out:
        script = [["var.set", {"name": "wet" if args.wet else "phase", "value": 1}],
                  ["sim.step", {"ticks": 60}],
                  ["sim.input", {"entity": "Driver", "diff_lock": True}], ["sim.step", {"ticks": 1}],
                  ["sim.input", {"entity": "Driver", "diff_lock": False}], ["sim.step", {"ticks": 59}]]
        for throttle, steer, brake, ticks in drive.inputs:
            # Written as they were sent, every bit: a steering rounded to a thousandth is
            # another line through a corner, and another race.
            script.append(["sim.input", {"entity": "Driver", "throttle": throttle,
                                         "steer": steer, "brake": brake}])
            script.append(["sim.step", {"ticks": ticks}])
        script.append(["sim.input", {"entity": "Driver", "throttle": 0.0, "steer": 0.0, "brake": 1.0}])
        # `--out` with a folder in it is a path from the checkout's root
        # (`examples/ridgeback-run/playthrough.json`); a bare file name lands in the example's
        # folder. It was joined onto the example's folder before (2026-12-07), so a path from
        # the root landed in a folder of that name inside the example's, and the old file stayed
        # where the tests read it.
        if os.path.isabs(args.out):
            path = args.out
        elif "/" in args.out or os.sep in args.out:
            path = os.path.join(ROOT, args.out)
        else:
            path = os.path.join(GAME, args.out)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            json.dump(script, f, indent=1)
            f.write("\n")
        print("wrote", path)
    c.close()
    return 0 if why == "finished" else 1


if __name__ == "__main__":
    sys.exit(main())
