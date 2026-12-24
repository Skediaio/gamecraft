#!/usr/bin/env python3
"""Writes the playthrough of Spoilbank: its jobs done with the machines as a player does
them, and prints what every rule does, step by step.

    python3 examples/spoilbank/tools/make_playthrough.py [GAMECRAFT_CLI] [--file WORLD]

Writes examples/spoilbank/playthrough.json, what `gamecraft-cli play` runs, and
examples/spoilbank/haul.json, its first job alone (the wasm scenario `spoilbank-haul`):

1. The start menu's Play seats the player in the excavator, which the pack's rule parks;
   job 1 is taken. The excavator digs gravel out of the stockpile with its bucket, each
   bucket where the heap stands highest, and swings it over the dumper's body (its joints
   driven by `sim.input`'s `targets`, as a host's keys drive their axes); the player gets
   out, walks to the dumper, drives it up out of the pit to the crusher (`ai.drive`) and
   tips the body: the gravel lies at the crusher and job 1 is paid.
2. The shop refuses the better dumper for a lack of money; job 3 is taken. The dumper goes
   back down to the excavator and carries loads to the hollow, each tipped at a place of its
   own, until the hollow holds 20 m3 and job 3 is paid.
3. Job 2: the player walks to the dozer, drives it round to the building pad, lowers its
   blade and starts its pass into the spoil, its blade held to grade. The playthrough ends
   there: the whole pass does not get over the first heap yet (the dozer stands on it, nose
   high). `--dozer-pass` tries the whole pass up the stakes' line and reads the stakes.

`--only-haul` stops after job 1. A leg of a drive that is given up, a load the excavator
cannot make, or an excavator thrown while it digs ends the play with an error.

Every order is the command a host sends and the ticks it ran, so the playthrough is what a
host sends; where a step waits for the world (a joint at its target, a drive arrived), the
ticks it took are what is kept. Needs a built CLI and the committed world; with
CARGO_TARGET_DIR set, its CLI is used.
"""

import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import machines  # noqa: E402
import quarry  # noqa: E402
from cli import Cli, build  # noqa: E402

TICKS_PER_SECOND = 60
CHUNK = 30          # ticks stepped at a time while a drive runs
JOINT_CHUNK = 10    # ... and while a joint goes to its target
MAX_S = 90          # a leg that takes longer is reported and given up
DRIVE_MPS = 6.0     # the dumper's speed on its orders
DOWNHILL_MPS = 3.5  # ... down the descent: the driver brakes for its point as if the ground
                    # were level
LADEN_MPS = 5.0     # ... with a load
PASS_M = 5.0        # a point of a route is passed this near it, and the next one taken
WALK_REACH_M = 2.5  # the player walks until it is this near the driver's seat, on the ground
WALK_MAX_S = 60     # ... for this long at most

# The excavator's poses, degrees: the arm raised over the stockpile ready to dig (the bucket
# open, the stick out), the boom lowered into the heap until the bucket is full, the stick
# pulled in if it is not yet, the boom raised out of the heap (a full bucket that rises
# out of the ground is never held in it), the bucket curled in the air, the boom raised
# to carry it, and the bucket tipped past its 100 degrees over the body.
DIG_READY = {"bucket": 60, "stick": -30, "boom": 10}
DIG_BOOM = -35
DIG_CROWD = -75
OUT_BOOM = 15
DIG_CURL = -10
CARRY_BOOM = 30
CARRY_STICK = -60    # the stick folded in to carry: a full bucket at the stick's full reach
                     # weighed on the machine's side as much as its tracks hold
DUMP_BUCKET = -110
DUMP_AIM_M = 0.4     # the pour's reach is right to this
DUMP_AIM_TRIES = 3   # the boom sent this often at most to put the pour there
# The boom's range the aim keeps to, degrees: at 10 the bucket's pin is still 1.6 m over the
# ring's height, the pour over a body's walls; over 52 a full bucket rose so fast that the
# machine was thrown.
BOOM_LOW, BOOM_HIGH = 10.0, 52.0
# The arm, as the aim reckons with it: from the ring's middle to the boom's pin, the boom's
# and the stick's pin-to-pin lengths, metres (`machines.excavator`).
ARM_AHEAD_M = machines.EXCAVATOR_PIN_AHEAD_M
ARM_BOOM_M = machines.EXCAVATOR_BOOM_M - 2.0 * machines.EXCAVATOR_PIN_INSET_M
ARM_STICK_M = machines.EXCAVATOR_STICK_M - 2.0 * machines.EXCAVATOR_PIN_INSET_M


def _bucket_point(tilt_deg, up_share):
    """Where a point of the bucket is from its pin, ahead (+) along the ground, with the
    bucket tilted `tilt_deg` in the world (0 level, negative curled down): the pin is at the
    top of its back (`machines.excavator`), the point half its depth ahead of it and
    `up_share` of its height over its floor."""
    w, h, d = machines.EXCAVATOR_BUCKET
    t = math.radians(tilt_deg)
    ahead, up = (math.cos(t), math.sin(t)), (-math.sin(t), math.cos(t))
    return d / 2.0 * ahead[0] - h * (1.0 - up_share) * up[0]


# The carried bucket's centre from its pin (curled at `DIG_CURL` under a level stick), and
# its floor's middle, where the engine pours from, once opened to `DUMP_BUCKET`: the pour
# lies `POUR_BACK_M` nearer the machine than the carried bucket's centre.
BUCKET_PIN_TO_CENTRE_M = _bucket_point(DIG_CURL, 0.5)
POUR_BACK_M = BUCKET_PIN_TO_CENTRE_M - _bucket_point(DUMP_BUCKET, 0.0)
DUMP_SWING_DEG = 3.0     # the bucket is on the body's bearing to this, seen from the house
DUMP_SWING_TRIES = 2
# Where a bucket may be dug: the ring's angles across the heap's face, and the stick's
# reaches; each bucket where the heap stands highest of them (`Play.dig_spot`). Most of them
# to the right, away from the dumper: what a full bucket spills as it rises out of the heap
# falls beside it, and at 30 degrees to the left a mound of it stood in the way the dumper
# drives out.
DIG_RINGS = (0, -12, -24, 12, -36, -48)
DIG_REACHES = (-30, -15, 0)
DIG_TIE_M = 0.1  # a place of the heap is higher than another by more than this
# Buckets of 1.5 m3: five for the crusher's 6 m3 (a bucket over, for what stays in the body),
# and two loads for the hollow's 20 m3, the dumper's 12 and seven more.
HAUL_M3 = 7.4            # in the body for the crusher's 6 m3: what stays in it, or rolls off
FILL_LOAD_M3 = 11.0      # a load for the hollow, the body's 12 short of what spills
MAX_BUCKETS = 14         # the most buckets for one load
MAX_TRIPS = 4            # the most loads for the hollow
DIG_DEPTH_M = 0.6        # a bite this deep is deep enough: deeper, a bucket the heap held
                         # froze its whole arm
THROWN_M = 1.0           # the excavator moved more than this while it dug one load ...
THROWN_DEG = 5.0         # ... or turned more than this: thrown, and the play is given up
                         # (parked, it creeps a few centimetres a bucket as it digs)
STALL_TICKS = 60         # a joint that moved less than STALL_DEG in this many ticks stalled
STALL_DEG = 0.3

# The dozer's blade, metres on its slider: the edge a few centimetres over the pad (at -0.15 it rode
# 16 cm over it, more than the levelling's 12 cm leaves), and up.
BLADE_DOWN_M = -0.28
BLADE_UP_M = 0.3

DOWNHILL = [p for p in quarry.HAUL_ROAD if quarry.wall_height(math.dist(p, quarry.PIT)) < -0.01]
OUT = quarry.OUT_OF_PIT + quarry.CLIMB_ROAD[1:]
DOWN = quarry.INTO_PIT + quarry.LAYOUT["descent"] + [quarry.LOAD_AT]
# The crusher to the hollow: the yard road, then over the building site's grass into the
# hollow; on through it and round north of the pad back to the yard road.
TO_HOLLOW = [(4.0, 14.0), (20.0, 42.0), (50.0, 52.0), (quarry.HOLLOW[0] - 2.0, quarry.HOLLOW[1])]
# Out of the pit to the hollow: the climb road up to its top, then over the crusher pad
# west of its tip, where the first job's load lies (on it, the body lowered onto the heap
# lifted the driven rear wheels, and the dumper stood), and on to the yard road. Straight
# from the road's top to the yard road the way cut the pit's rim, and the laden dumper
# went down its wall and stood (2026-12-22).
OUT_TO_HOLLOW = OUT[:-1] + [(-8.0, -26.0), (-16.0, -6.0)] + TO_HOLLOW
# Each load tips at a place of its own in the hollow: the second comes in from the
# south-west, off the first's heap (driven along the first one's way, the laden dumper ran
# into that heap and stood, 2026-12-22).
HOLLOW_TIPS = [OUT_TO_HOLLOW,
               OUT_TO_HOLLOW[:-1] + [(66.0, 44.0), (quarry.HOLLOW[0] + 6.0, quarry.HOLLOW[1] - 5.0)],
               OUT_TO_HOLLOW[:-1] + [(66.0, 44.0), (quarry.HOLLOW[0] + 2.0, quarry.HOLLOW[1] - 7.0)],
               OUT_TO_HOLLOW]
ROUND_THE_PAD = [(100.0, 56.0), (104.0, 44.0), (60.0, 42.0)]
HOLLOW_BACK = ROUND_THE_PAD + [(20.0, 42.0)] + DOWN
# The dozer's pass: round to the south of the pad, then north along the stakes' line. The way
# round turns a little at each point: sent from south of the line straight onto it, the
# dozer could not turn so short and went round in circles (2026-12-22).
LINE_X = quarry.BUILD_PAD[0]
DOZER_IN = [(62.0, 8.0), (66.0, -4.0), (73.0, -12.0), (LINE_X, -10.0), (LINE_X + 1.0, -4.0),
            (LINE_X, 2.0)]
DOZER_IN_MPS = 2.5
DOZER_PASS_MPS = 1.0   # the pass with the blade down
GRADE_OVER_M = 0.05    # the blade's edge held this far over the pad's level in the pass ...
GRADE_STEP_M = 0.01    # ... set again when it is this far off
BLADE_LOW_M = -0.6     # the blade's slider at its lowest
DOZER_START_TO = (LINE_X, 8.0)   # where the committed playthrough's pass ends
DOZER_PASS = [(LINE_X, quarry.BUILD_PAD[1] + 22.0)]

WATCH = ("phase", "job", "cash", "hauled_m3", "filled_m3", "level_ok", "jobs_done",
         "machine", "kind", "load_m3", "fill_pct", "tip_deg", "blade_cm", "hint",
         "shop_refused", "owned_hd")


def cmd(command, **params):
    return [command, params]


def wrap(deg):
    return (deg + 180.0) % 360.0 - 180.0


class Play:
    """The host: sends commands, keeps them for the playthrough, and waits on the world."""

    def __init__(self, cli):
        self.cli = cli
        self.steps = []
        self.dug = 0          # the buckets dug so far
        self.reaches = {}     # the stick's angle: how far out the bucket is at the ready pose
        self.stood = None     # the excavator as it stood at the load's first bucket

    def ask(self, command, **params):
        return self.cli.ask(command, **params)["result"]

    def run(self, command, **params):
        """Sent to the host and kept for the playthrough."""
        out = self.ask(command, **params)
        self.steps.append(cmd(command, **params))
        return out

    def step(self, ticks):
        self.run("sim.step", ticks=ticks)

    def wait(self, ticks):
        """Stepped while the host waited on the world: sent now, kept once at the end."""
        self.ask("sim.step", ticks=ticks)

    def kept(self, ticks):
        if ticks:
            self.steps.append(cmd("sim.step", ticks=ticks))

    def vars(self):
        return self.ask("scenario.inspect")["vars"]

    def report(self, what):
        state = self.ask("scenario.inspect")
        picked = {k: state["vars"].get(k) for k in WATCH}
        picked["excavator_yaw"] = round(self.ask("entity.get", id="Excavator")["rotation_y_deg"], 1)
        picked["excavator_parked"] = self.ask("vehicle.inspect", entity="Excavator").get(
            "parking_brake")
        print(f"  {what}: {json.dumps(picked)}", flush=True)
        errors = state.get("trigger_errors")
        if errors:
            print("  TRIGGER ERRORS:", json.dumps(errors)[:1500])
        return state["vars"]

    def where(self, entity):
        return self.ask("entity.get", id=entity)["position"]

    def joint(self, part):
        a = self.ask("joint.inspect", entity=part)["actuator"]
        return a["position_deg"] if "position_deg" in a else a["position_m"]

    def move(self, machine, targets, within=1.5, max_ticks=600, until=None, report_stall=True):
        """The machine's joints to `targets` (`{part: degrees or metres}`, each part named
        after the machine), stepping until every one is within `within` of its target. With
        `until` (a test of the play), the joints stop where they are as soon as it holds: the
        key let go. Joints the ground stalls (none moved for `STALL_TICKS`) are let go too."""
        named = {f"{machine} {k}": v for k, v in targets.items()}
        self.run("sim.input", entity=machine, targets=named)
        used = 0
        seen = []
        stalled = False
        while used < max_ticks:
            if until is not None and until():
                break
            self.wait(JOINT_CHUNK)
            used += JOINT_CHUNK
            at = {p: self.joint(p) for p in named}
            if all(abs(at[p] - v) <= within for p, v in named.items()):
                break
            seen.append(at)
            back = STALL_TICKS // JOINT_CHUNK
            if len(seen) > back and all(abs(at[p] - seen[-1 - back][p]) < STALL_DEG
                                        for p in named):
                stalled = True
                break
        # The ticks waited are kept before the hold that follows them: kept after it, the
        # playthrough held the joints that many ticks early and did not play as it was made.
        self.kept(used)
        if (until is not None and used < max_ticks) or stalled:
            held = {p: round(self.joint(p), 1) for p in named}
            self.run("sim.input", entity=machine, targets=held)
        if (used >= max_ticks or stalled) and report_stall:
            print(f"    {targets}: {'stalled' if stalled else 'not there'} after {used} ticks:",
                  {p: round(self.joint(p), 2) for p in named}, flush=True)
        return -used if stalled else used

    def drive(self, to, speed, last=True):
        """One leg of the seated player's drive: the order, then stepping until it arrives
        or gives up; a leg that is not the `last` of a route goes on to the next point once
        within `PASS_M` of its own, as a driver does, rather than stopping at it (a laden
        dumper stopped on the ramp out of the pit stood there)."""
        self.run("ai.drive", entity="Player", to=[to[0], to[1]], speed_mps=speed)
        used = 0
        drive = None
        while used <= MAX_S * TICKS_PER_SECOND:
            self.wait(CHUNK)
            used += CHUNK
            drive = self.ask("ai.inspect", entity="Player")["drive"]
            if drive is None or drive.get("arrived") or drive.get("gave_up"):
                break
            if not last and drive.get("distance_m", PASS_M + 1.0) <= PASS_M:
                self.kept(used)
                print(f"    leg to {to}: {used} ticks, passed", flush=True)
                return drive
        self.kept(used)
        print(f"    leg to {to}: {used} ticks, arrived={drive and drive.get('arrived')} "
              f"gave_up={drive and drive.get('gave_up')} "
              f"distance={drive and round(drive.get('distance_m'), 2)}", flush=True)
        if not (drive and drive.get("arrived")) and drive:
            v = self.ask("vehicle.inspect", entity=drive["vehicle"])
            print("      stuck:", [round(c, 2) for c in self.where(drive["vehicle"])],
                  json.dumps({k: v.get(k) for k in ("speed_mps", "gear", "rpm", "problem")}),
                  [(w.get("on"), round(w.get("compression_m", 0), 3), w.get("sinkage_m"))
                   for w in v.get("wheels", [])], flush=True)
            if drive["vehicle"] == self.ask("entity.get", id="Dozer")["id"]:
                t = self.ask("tool.inspect", entity="Dozer blade")
                print("      blade:", json.dumps({k: t.get(k) for k in t if k not in ("edge",)})[:900],
                      [round(c, 2) for c in t["edge"][0]], flush=True)
        return drive

    def route(self, points, speed):
        for k, to in enumerate(points):
            drive = self.drive(to, DOWNHILL_MPS if to in DOWNHILL else speed,
                               last=k == len(points) - 1)
            if drive and drive.get("gave_up"):
                raise RuntimeError(f"the drive to {to} was given up")
        # At the end the brake holds the machine still for a moment.
        self.run("sim.input", entity="Player", brake=1.0)
        self.step(30)
        self.run("sim.input", entity="Player", brake=0.0)

    def seat_at(self, entity):
        """Where the driver's seat of `entity` is in the world: its place on the vehicle
        turned by the chassis's heading. Walked to the machine's middle, the player stood
        within a hair of the seat's reach (4.5 m) and a replay could miss it."""
        e = self.ask("entity.get", id=entity)
        vehicle = next(c for c in e["components"] if c.get("type") == "vehicle")
        sx, _, sz = vehicle["seats"][0]["position"]
        yaw = math.radians(e["rotation_y_deg"])
        x, y, z = e["position"]
        return [x + sx * math.cos(yaw) + sz * math.sin(yaw), y,
                z - sx * math.sin(yaw) + sz * math.cos(yaw)]

    def walk_to(self, entity):
        """Out of the machine the player sits in, on foot to `entity`, and into it."""
        self.run("vehicle.exit", entity="Player")
        self.step(10)
        used = 0
        while used < WALK_MAX_S * TICKS_PER_SECOND:
            me, it = self.where("Player"), self.seat_at(entity)
            dx, dz = it[0] - me[0], it[2] - me[2]
            if math.hypot(dx, dz) <= WALK_REACH_M:
                break
            yaw = math.degrees(math.atan2(-dx, -dz))
            self.run("sim.input", entity="Player", forward=1.0, yaw_deg=round(yaw, 1))
            self.step(15)
            used += 15
        self.run("sim.input", entity="Player", forward=0.0)
        self.step(10)
        self.run("vehicle.enter", entity="Player", vehicle=entity)
        self.step(10)

    def bucket_full(self):
        tool = self.ask("tool.inspect", entity="Excavator bucket")
        return tool["load_m3"] >= tool["capacity_m3"] - 0.01

    def bucket_full_or_held(self):
        tool = self.ask("tool.inspect", entity="Excavator bucket")
        return tool["load_m3"] >= tool["capacity_m3"] - 0.01 or tool.get("held")

    def edge(self):
        """The middle of the bucket's cutting edge, in the world: where it bites and where
        its load leaves it (the bucket entity's own position is its hinge's, a metre and
        more from either)."""
        a, b = self.ask("tool.inspect", entity="Excavator bucket")["edge"]
        return [(a[i] + b[i]) / 2.0 for i in range(3)]

    def reach_m(self, stick):
        """How far out from the house's pivot the bucket is at the ready pose with the stick
        at `stick`: measured once, with the arm, on the machine."""
        if stick not in self.reaches:
            self.move("Excavator", dict(DIG_READY, stick=stick))
            e = self.where("Excavator")
            b = self.bucket_at()
            self.reaches[stick] = math.hypot(b[0] - e[0], b[2] - e[2])
        return self.reaches[stick]

    def dig_spot(self):
        """Where the next bucket bites, as an operator digs where the heap stands highest: of
        the ring's angles and the stick's reaches, the one whose ground is highest (the first
        of them on a tie, by `DIG_TIE_M`). Dug at a fixed round of places, the heap went down
        to the pit's floor at some of them while gravel stood beside them."""
        reaches = [(stick, self.reach_m(stick)) for stick in DIG_REACHES]
        e = self.ask("entity.get", id="Excavator")
        x0, _, z0 = e["position"]
        yaw = e["rotation_y_deg"]
        best, best_h = (DIG_RINGS[0], DIG_REACHES[0]), -math.inf
        for stick, r in reaches:
            for ring in DIG_RINGS:
                a = math.radians(yaw + ring)
                h = self.ask("query.ground_height", x=round(x0 - r * math.sin(a), 3),
                             z=round(z0 - r * math.cos(a), 3))["height_m"]
                if h > best_h + DIG_TIE_M:
                    best, best_h = (ring, stick), h
        return best

    def centre(self, part):
        """Where a jointed part is in the world: its body's centre (`entity.get` gives such a
        part's place as its parent left it, not where it is: a dumper back from the crusher
        facing another way had its body metres from where that said)."""
        return self.ask("body.assembly", entity=part)["assembly"]["centre_of_mass"]

    def bucket_at(self):
        return self.centre("Excavator bucket")

    def over(self, body):
        """The bucket over the body, as an operator aims it: a load falls into a body when the
        bucket (where the engine pours from) is over the body's footprint as it opens. The
        swing first: the boom stands off the house's middle, so the house turned to the body's
        bearing left the bucket to its side. Then the reach, by the boom with the stick kept
        level (the stick at minus the boom): so the bucket opened to `DUMP_BUCKET` tilts past
        the 100 degrees it lets its load go at, wherever the boom is (with the stick held while
        the boom rose 27 degrees past it, the bucket opened to 83 and kept its load). Where it
        pours is the carried bucket's centre less `POUR_BACK_M`; the boom's first angle is the
        arm's own geometry's, and each further one corrects it by what the bucket's place was
        off (`DUMP_AIM_TRIES`). The dumper does not park twice in the same place, and a fixed
        pose was beside its body as often as over it."""
        def out():
            e, k = self.where("Excavator"), self.bucket_at()
            return math.hypot(k[0] - e[0], k[2] - e[2]) - POUR_BACK_M
        e, b = self.where("Excavator"), self.centre(body)
        for _ in range(DUMP_SWING_TRIES):
            k = self.bucket_at()
            off = wrap(math.degrees(math.atan2(-(b[0] - e[0]), -(b[2] - e[2]))
                                    - math.atan2(-(k[0] - e[0]), -(k[2] - e[2]))))
            if abs(off) <= DUMP_SWING_DEG:
                break
            self.move("Excavator", {"house": round(wrap(self.joint("Excavator house") + off), 1)},
                      within=0.5)
        want = math.hypot(b[0] - e[0], b[2] - e[2])
        first = out()
        # The boom's angle whose pin-to-pin reach, the level stick's and the pour's back
        # give `want` (`ARM_*`): cos(boom) = (want - the rest) / the boom's.
        level = (want + POUR_BACK_M - BUCKET_PIN_TO_CENTRE_M - ARM_AHEAD_M - ARM_STICK_M)
        boom = math.degrees(math.acos(min(max(level / ARM_BOOM_M, -1.0), 1.0)))
        for _ in range(DUMP_AIM_TRIES):
            boom = min(max(boom, BOOM_LOW), BOOM_HIGH)
            self.move("Excavator", {"boom": round(boom, 1), "stick": round(-boom, 1)})
            have = out()
            if abs(want - have) <= DUMP_AIM_M:
                break
            at = self.joint("Excavator boom")
            # Raising the boom by a radian brings the pin in by the boom's length times its
            # sine; never less than a tenth of it, so a boom near level is not sent far.
            rate = ARM_BOOM_M * max(math.sin(math.radians(at)), 0.1)
            boom = at + math.degrees((have - want) / rate)
        print(f"      aimed: the pour to {want:.2f} m out, {first:.2f} carried, "
              f"{out():.2f} with the boom at {self.joint('Excavator boom'):.1f}", flush=True)

    def in_body(self, body):
        return self.ask("tool.inspect", entity=body)["load_m3"]

    def deep_or_full(self):
        tool = self.ask("tool.inspect", entity="Excavator bucket")
        return (tool["load_m3"] >= tool["capacity_m3"] - 0.01 or tool.get("held")
                or tool["depth_m"] >= DIG_DEPTH_M)

    def dig_and_load(self, body, want_m3):
        """Bucketfuls out of the stockpile into the body until it holds `want_m3`: dig, lift,
        swing over the body, open, and back. A bucket that comes up part full, or lets some
        of its load fall beside the body, is made up by the next."""
        self.stood = None
        for _ in range(MAX_BUCKETS):
            if self.in_body(body) >= want_m3:
                break
            # Back over the stockpile with the arm high, then down to dig, each bucket at the
            # next place of the heap's face.
            n = self.dug
            self.dug += 1
            ring, reach = self.dig_spot()
            self.move("Excavator", {"house": ring, "bucket": DIG_READY["bucket"]})
            self.move("Excavator", dict(DIG_READY, stick=reach))
            # Down into the heap until the bucket is full, or until the teeth meet ground it
            # cannot cut (the pit's own floor under the heap): driven on into it, the arm
            # jammed there and stood still for good.
            self.move("Excavator", {"boom": DIG_BOOM}, until=self.deep_or_full)
            if not self.bucket_full():
                # Not full at the boom's depth: the stick pulls the bucket in through the
                # heap, until it is full or the ground holds it.
                self.move("Excavator", {"stick": DIG_CROWD}, until=self.bucket_full_or_held)
            # Out of the heap with the bucket open, then curled in the air: curled in the
            # heap, a full bucket is held by the gravel before it.
            if self.move("Excavator", {"boom": OUT_BOOM}, report_stall=False) < 0:
                # Held in the heap: the bucket curled first, its edge rising out of the
                # gravel before it, then the boom.
                self.move("Excavator", {"bucket": DIG_CURL})
                self.move("Excavator", {"boom": OUT_BOOM})
            self.move("Excavator", {"bucket": DIG_CURL, "stick": CARRY_STICK})
            self.move("Excavator", {"boom": CARRY_BOOM})
            load = self.ask("tool.inspect", entity="Excavator bucket")["load_m3"]
            # Over the body: the ring turned to where it stands.
            e = self.ask("entity.get", id="Excavator")
            b = self.centre(body)
            dx, dz = b[0] - e["position"][0], b[2] - e["position"][2]
            house = wrap(math.degrees(math.atan2(-dx, -dz)) - e["rotation_y_deg"])
            self.move("Excavator", {"house": round(house, 1)}, within=1.0)
            self.over(body)
            self.move("Excavator", {"bucket": DUMP_BUCKET})
            self.step(40)
            got = self.ask("tool.inspect", entity=body)["load_m3"]
            now = self.ask("entity.get", id="Excavator")
            if self.stood is None:
                self.stood = now
            moved = math.dist(now["position"], self.stood["position"])
            turned = abs(wrap(now["rotation_y_deg"] - self.stood["rotation_y_deg"]))
            if moved > THROWN_M or turned > THROWN_DEG:
                raise RuntimeError(f"the excavator was thrown: {moved:.2f} m, {turned:.1f} degrees")
            print(f"    bucket {n + 1}: {load:.2f} m3 dug, the body holds {got:.2f} "
                  f"(ring {house:.1f}, {math.hypot(dx, dz):.2f} m away; excavator at "
                  f"{[round(v, 2) for v in e['position']]} yaw {e['rotation_y_deg']:.1f}, "
                  f"body at {[round(v, 2) for v in b]})", flush=True)
        if self.in_body(body) < want_m3:
            raise RuntimeError(f"{body} holds {self.in_body(body):.2f} m3 after "
                               f"{MAX_BUCKETS} buckets, not {want_m3}")
        self.move("Excavator", {"house": 0, "bucket": 0})
        self.move("Excavator", {"boom": 0, "stick": 0})

    def blade_edge(self):
        a, b = self.ask("tool.inspect", entity="Dozer blade")["edge"]
        return [(a[i] + b[i]) / 2.0 for i in range(3)]

    def push(self, to, speed):
        """The dozer's pass with its blade held to grade, as its operator holds it: driven to
        `to`, the blade's slider set every `JOINT_CHUNK` ticks so that its edge stays
        `GRADE_OVER_M` over the pad's level. With the blade fixed on the machine, the dozer
        that climbed a heap of spoil tipped its edge half a metre into the pad, and stood on
        the ridge it cut (2026-12-22)."""
        self.run("ai.drive", entity="Player", to=[to[0], to[1]], speed_mps=speed)
        used, drive = 0, None
        while used <= MAX_S * TICKS_PER_SECOND:
            edge = self.blade_edge()
            slider = self.joint("Dozer blade")
            want = min(max(slider + quarry.PAD_H + GRADE_OVER_M - edge[1], BLADE_LOW_M),
                       BLADE_UP_M)
            if abs(want - slider) > GRADE_STEP_M:
                self.kept(used)
                used = 0
                self.run("sim.input", entity="Dozer", targets={"Dozer blade": round(want, 3)})
            self.wait(JOINT_CHUNK)
            used += JOINT_CHUNK
            drive = self.ask("ai.inspect", entity="Player")["drive"]
            if drive is None or drive.get("arrived") or drive.get("gave_up"):
                break
        self.kept(used)
        print(f"    the pass to {to}: arrived={drive and drive.get('arrived')} "
              f"distance={drive and round(drive.get('distance_m'), 2)}", flush=True)
        if not (drive and drive.get("arrived")):
            raise RuntimeError(f"the dozer's pass to {to} did not arrive")

    def tip(self, machine):
        """The body tipped and lowered again."""
        self.move(machine, {"body": machines.BODY_TIP_DEG}, max_ticks=360)
        self.step(90)
        self.move(machine, {"body": 0}, max_ticks=360)


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    cli_path = args[0] if args else "target/debug/gamecraft-cli"
    world = os.path.join("examples", "spoilbank", "world.gamecraft")
    for i, a in enumerate(sys.argv):
        if a == "--file":
            world = sys.argv[i + 1]
    only_haul = "--only-haul" in sys.argv
    dozer_pass = "--dozer-pass" in sys.argv
    if cli_path == "target/debug/gamecraft-cli" and not os.path.exists(
            os.path.join(ROOT, cli_path)) and not os.environ.get("CARGO_TARGET_DIR"):
        build(ROOT)
    elif os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    p = Play(Cli(ROOT, cli=cli_path, file_=world, extra=("--pack", pack)))
    try:
        started = p.ask("sim.start")
        if started.get("problems"):
            raise RuntimeError(f"the world does not start cleanly: {started['problems']}")
        # The start menu's Play: the player is seated in the excavator.
        p.run("var.set", name="phase", value=1)
        p.step(60)
        p.report("after the start")
        p.run("var.set", name="pick", value=1)
        p.step(6)
        p.report("after taking job 1")

        print(f"job 1: {HAUL_M3} m3 into the dumper", flush=True)
        p.dig_and_load("Dumper body", HAUL_M3)
        p.report("the dumper loaded")
        p.walk_to("Dumper")
        p.report("in the dumper")
        print("job 1: up to the crusher", flush=True)
        p.route(OUT, LADEN_MPS)
        p.tip("Dumper")
        p.step(12)
        p.report("after the tip at the crusher")
        # The first job hauled and paid: the scenario of `gamecraft-wasmcheck`.
        ticks = sum(q["ticks"] for c, q in p.steps if c == "sim.step")
        with open(os.path.join(GAME, "haul.json"), "w", encoding="utf-8") as out:
            json.dump(p.steps, out, indent=1)
            out.write("\n")
        print(f"  the first job hauled: {ticks} ticks = {ticks / TICKS_PER_SECOND:.1f} s")
        if only_haul:
            return

        # The paid card stands (phase 2): back to work, the shop (1200 is not enough), the
        # board: the third job.
        p.run("var.set", name="phase", value=1)
        p.run("var.set", name="open_shop", value=1)
        p.step(6)
        p.run("var.set", name="buy", value=1)
        p.step(6)
        p.report("after trying to buy with 1200")
        p.run("var.set", name="open_jobs", value=1)
        p.step(6)
        p.run("var.set", name="pick", value=3)
        p.step(6)
        p.report("after taking job 3")
        # Loads to the hollow until it is filled and the job paid.
        for trip in range(1, MAX_TRIPS + 1):
            if p.vars().get("job3_done", 0) == 1:
                break
            print(f"job 3, load {trip}: back into the pit", flush=True)
            p.route(INTO if trip == 1 else HOLLOW_BACK, DRIVE_MPS)
            p.walk_to("Excavator")
            p.dig_and_load("Dumper body", FILL_LOAD_M3)
            p.walk_to("Dumper")
            print(f"job 3, load {trip}: to the hollow", flush=True)
            p.route(HOLLOW_TIPS[trip - 1], LADEN_MPS)
            p.tip("Dumper")
            p.step(12)
            p.report(f"after tip {trip} in the hollow")
        p.run("var.set", name="phase", value=1)
        p.run("var.set", name="open_jobs", value=1)
        p.step(6)
        p.run("var.set", name="pick", value=2)
        p.step(6)
        p.report("after taking job 2")

        # The dumper stays where it tipped, in the hollow; the player walks to the dozer.
        print("job 2: the dozer", flush=True)
        p.walk_to("Dozer")
        p.report("in the dozer")
        p.route(DOZER_IN, DOZER_IN_MPS)
        p.move("Dozer", {"blade": BLADE_DOWN_M}, within=0.02)
        a, b = p.ask("tool.inspect", entity="Dozer blade")["edge"]
        mid = [(a[i] + b[i]) / 2.0 for i in range(3)]
        under = p.ask("query.ground_height", x=round(mid[0], 3), z=round(mid[2], 3))["height_m"]
        print(f"    the blade's edge {mid[1] - under:.3f} m over the ground at "
              f"{[round(c, 2) for c in mid]}", flush=True)
        if not dozer_pass:
            # The start of the pass: the blade into the first heap of spoil. The whole pass
            # does not get over that heap yet: the dozer rides up its own cut, nose high, the
            # blade's back on the ground, and stands (2026-12-22).
            p.push(DOZER_START_TO, DOZER_PASS_MPS)
            p.run("sim.input", entity="Player", brake=1.0)
            p.step(30)
            p.report("at the start of the pass")
            return
        p.push(DOZER_PASS[-1], DOZER_PASS_MPS)
        p.run("sim.input", entity="Player", brake=1.0)
        p.step(30)
        p.run("sim.input", entity="Player", brake=0.0)
        p.move("Dozer", {"blade": BLADE_UP_M}, within=0.02)
        p.step(12)
        p.report("after the pass")
        for x, z in quarry.stake_points():
            g = p.ask("query.ground_height", x=x, z=z)
            print(f"    stake [{x}, {z}]: {json.dumps(g)[:120]}")
        print("end:", json.dumps(p.ask("sim.state"))[:300])
    finally:
        p.cli.close()
        path = os.path.join(GAME, "playthrough.json")
        with open(path, "w", encoding="utf-8") as out:
            json.dump(p.steps, out, indent=1)
            out.write("\n")
        ticks = sum(q["ticks"] for c, q in p.steps if c == "sim.step")
        print(f"wrote {path}: {len(p.steps)} commands, {ticks} ticks = "
              f"{ticks / TICKS_PER_SECOND:.1f} s")


INTO = DOWN

if __name__ == "__main__":
    main()
