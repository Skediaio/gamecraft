#!/usr/bin/env python3
"""Writes the playthrough of Spoilbank: the three jobs done with the machines as a player
does them, and prints what every rule does, step by step.

    python3 examples/spoilbank/tools/make_playthrough.py [GAMECRAFT_CLI] [--file WORLD]

Writes examples/spoilbank/playthrough.json, what `gamecraft-cli play` runs, and
examples/spoilbank/haul.json, its first job alone (the wasm scenario `spoilbank-haul`):

1. The start menu's Play seats the player in the excavator; job 1 is taken. The excavator
   digs gravel out of the stockpile with its bucket and swings it over the dumper's body
   (its joints driven by `sim.input`'s `targets`, as a host's keys drive their axes); the
   player gets out, walks to the dumper, drives it up out of the pit to the crusher
   (`ai.drive`) and tips the body: the gravel lies at the crusher and job 1 is paid.
2. The shop refuses the better dumper for a lack of money; job 3 is taken. The dumper goes
   back down to the excavator, is loaded twice more and tips each load into the hollow at
   the building site: job 3 is paid.
3. Job 2: the player drives the dumper to the dozer, gets in, lowers the blade and pushes
   the three heaps of spoil off the line of stakes: the pad is level, job 2 is paid and the
   site is done.

Every order is the command a host sends and the ticks it ran, so the playthrough is what a
host sends; where a step waits for the world (a joint at its target, a drive arrived), the
ticks it took are what is kept. Needs a built CLI and the committed world. Run it on a build
server (the pool slot's CARGO_TARGET_DIR is found). `--only-haul` stops after job 1.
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
WALK_REACH_M = 2.5  # the player walks until it is this near a machine's middle
TRACE = bool(os.environ.get("SPOILBANK_TRACE"))  # every joint's way, ten ticks at a time

# The excavator's poses, degrees: the arm over the stockpile ready to dig, the boom lowered
# into the heap, the curl, the boom raised (the bucket fills on its way up through the
# heap) to carry it, and the bucket tipped past its 100 degrees over the body.
DIG_READY = {"bucket": 60, "stick": -30, "boom": 0}
DIG_BOOM = -20
DIG_CURL = -10
CARRY_BOOM = 30
DUMP_BUCKET = -110
DIG_RINGS = (0, -6, 6)   # the ring's angles the buckets are dug at in turn

# The dozer's blade, metres on its slider: the edge a few centimetres over the pad, and up.
BLADE_DOWN_M = -0.22
BLADE_UP_M = 0.3

DOWNHILL = [p for p in quarry.HAUL_ROAD if quarry.wall_height(math.dist(p, quarry.PIT)) < -0.01]
OUT = quarry.OUT_OF_PIT + quarry.CLIMB_ROAD[1:]
DOWN = quarry.INTO_PIT + quarry.LAYOUT["descent"] + [quarry.LOAD_AT]
# The crusher to the hollow: the yard road, then over the building site's grass into the
# hollow; on through it and round north of the pad back to the yard road.
TO_HOLLOW = [(4.0, 14.0), (20.0, 42.0), (50.0, 52.0), (quarry.HOLLOW[0] - 2.0, quarry.HOLLOW[1])]
ROUND_THE_PAD = [(100.0, 56.0), (104.0, 44.0), (60.0, 42.0)]
HOLLOW_BACK = ROUND_THE_PAD + [(20.0, 42.0)] + DOWN
TO_DOZER = ROUND_THE_PAD + [(54.0, 26.0)]
# The dozer's pass: round to the south of the pad, then north along the stakes' line.
LINE_X = quarry.BUILD_PAD[0]
DOZER_IN = [(68.0, -6.0), (LINE_X - 1.0, -8.0), (LINE_X, 0.0)]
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

    def report(self, what):
        state = self.ask("scenario.inspect")
        picked = {k: state["vars"].get(k) for k in WATCH}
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

    def move(self, machine, targets, within=1.5, max_ticks=600, until=None):
        """The machine's joints to `targets` (`{part: degrees or metres}`, each part named
        after the machine), stepping until every one is within `within` of its target. With
        `until` (a test of the play), the joints stop where they are as soon as it holds: the
        key let go."""
        named = {f"{machine} {k}": v for k, v in targets.items()}
        self.run("sim.input", entity=machine, targets=named)
        used = 0
        while used < max_ticks:
            if until is not None and until():
                held = {p: round(self.joint(p), 1) for p in named}
                self.run("sim.input", entity=machine, targets=held)
                break
            self.wait(JOINT_CHUNK)
            used += JOINT_CHUNK
            if TRACE:
                e = self.ask("entity.get", id=machine)
                at = e["position"] + [e["rotation_y_deg"]]
                last = getattr(self, "_last", at)
                if max(abs(a - b) for a, b in zip(at, last)) > 0.1:
                    joints = {}
                    for part in ("house", "boom", "stick", "bucket", "body", "blade"):
                        try:
                            joints[part[:2]] = round(self.joint(f"{machine} {part}"), 1)
                        except RuntimeError:
                            pass
                    print("      moved:", machine, targets, [round(c, 2) for c in at], joints,
                          flush=True)
                self._last = at
            if all(abs(self.joint(p) - v) <= within for p, v in named.items()):
                break
        self.kept(used)
        if used >= max_ticks:
            print(f"    {targets}: not there after {used} ticks:",
                  {p: round(self.joint(p), 2) for p in named}, flush=True)
        return used

    def drive(self, to, speed):
        """One leg of the seated player's drive: the order, then stepping until it arrives
        or gives up."""
        self.run("ai.drive", entity="Player", to=[to[0], to[1]], speed_mps=speed)
        used = 0
        drive = None
        while used <= MAX_S * TICKS_PER_SECOND:
            self.wait(CHUNK)
            used += CHUNK
            drive = self.ask("ai.inspect", entity="Player")["drive"]
            if drive is None or drive.get("arrived") or drive.get("gave_up"):
                break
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
        return drive

    def route(self, points, speed):
        for to in points:
            self.drive(to, DOWNHILL_MPS if to in DOWNHILL else speed)
        # At the end the brake holds the machine still for a moment.
        self.run("sim.input", entity="Player", brake=1.0)
        self.step(30)
        self.run("sim.input", entity="Player", brake=0.0)

    def walk_to(self, entity):
        """Out of the machine the player sits in, on foot to `entity`, and into it."""
        self.run("vehicle.exit", entity="Player")
        self.step(10)
        used = 0
        while used < 30 * TICKS_PER_SECOND:
            me, it = self.where("Player"), self.where(entity)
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
        if entity == "Excavator":
            # The operator holds the tracks still while the arm works.
            self.run("sim.input", entity="Player", handbrake=1.0)

    def bucket_full(self):
        tool = self.ask("tool.inspect", entity="Excavator bucket")
        return tool["load_m3"] >= tool["capacity_m3"] - 0.01

    def dig_and_load(self, body, buckets):
        """`buckets` bucketfuls out of the stockpile into the body: dig, lift, swing over the
        body, open, and back."""
        for n in range(buckets):
            # Back over the stockpile with the arm high, then down to dig.
            # Each bucket a little beside the last, so the heap is dug across its face.
            ring = DIG_RINGS[n % len(DIG_RINGS)]
            self.move("Excavator", {"house": ring, "bucket": DIG_READY["bucket"]})
            self.move("Excavator", DIG_READY)
            self.move("Excavator", {"boom": DIG_BOOM}, until=self.bucket_full)
            # The curl stops once the bucket is full: curled on, it would push the heap
            # before it as a ridge.
            self.move("Excavator", {"bucket": DIG_CURL}, until=self.bucket_full)
            # The bucket comes up out of the heap, filling on its way if it is not yet full.
            self.move("Excavator", {"bucket": DIG_CURL})
            self.move("Excavator", {"boom": CARRY_BOOM})
            load = self.ask("tool.inspect", entity="Excavator bucket")["load_m3"]
            # Over the body: the ring turned to where it stands.
            e = self.ask("entity.get", id="Excavator")
            b = self.where(body)
            dx, dz = b[0] - e["position"][0], b[2] - e["position"][2]
            house = wrap(math.degrees(math.atan2(-dx, -dz)) - e["rotation_y_deg"])
            self.move("Excavator", {"house": round(house, 1)}, within=1.0)
            self.move("Excavator", {"bucket": DUMP_BUCKET})
            self.step(40)
            got = self.ask("tool.inspect", entity=body)["load_m3"]
            print(f"    bucket {n + 1}: {load:.2f} m3 dug, the body holds {got:.2f} "
                  f"(ring {house:.1f}, {math.hypot(dx, dz):.2f} m away; excavator at "
                  f"{[round(v, 2) for v in e['position']]} yaw {e['rotation_y_deg']:.1f}, "
                  f"body at {[round(v, 2) for v in b]})", flush=True)
        self.move("Excavator", {"house": 0, "bucket": 0})
        self.move("Excavator", {"boom": 0, "stick": 0})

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
    if cli_path == "target/debug/gamecraft-cli" and not os.path.exists(
            os.path.join(ROOT, cli_path)) and not os.environ.get("CARGO_TARGET_DIR"):
        build(ROOT)
    elif os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    p = Play(Cli(ROOT, cli=cli_path, file_=world, extra=("--pack", pack)))
    try:
        p.ask("sim.start")
        # The start menu's Play: the player is seated in the excavator.
        p.run("var.set", name="phase", value=1)
        p.step(60)
        p.run("sim.input", entity="Player", handbrake=1.0)
        p.report("after the start")
        p.run("var.set", name="pick", value=1)
        p.step(6)
        p.report("after taking job 1")

        print("job 1: four buckets into the dumper", flush=True)
        p.dig_and_load("Dumper body", int(os.environ.get("SPOILBANK_BUCKETS", "4")))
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

        for trip in (1, 2):
            print(f"job 3, load {trip}: back into the pit", flush=True)
            p.route(INTO if trip == 1 else HOLLOW_BACK, DRIVE_MPS)
            p.walk_to("Excavator")
            p.dig_and_load("Dumper body", 6)
            p.walk_to("Dumper")
            print(f"job 3, load {trip}: to the hollow", flush=True)
            p.route(OUT + TO_HOLLOW, LADEN_MPS)
            p.tip("Dumper")
            p.step(12)
            p.report(f"after tip {trip} in the hollow")
        p.run("var.set", name="phase", value=1)
        p.run("var.set", name="open_jobs", value=1)
        p.step(6)
        p.run("var.set", name="pick", value=2)
        p.step(6)
        p.report("after taking job 2")

        print("job 2: the dozer", flush=True)
        p.route(TO_DOZER, DRIVE_MPS)
        p.walk_to("Dozer")
        p.report("in the dozer")
        p.route(DOZER_IN, 3.0)
        p.move("Dozer", {"blade": BLADE_DOWN_M}, within=0.02)
        p.route(DOZER_PASS, 2.0)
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
