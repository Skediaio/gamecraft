#!/usr/bin/env python3
"""Writes the playthrough of Spoilbank by driving the first job with the engine's own driver
(`ai.drive`), and prints what every rule does, leg by leg.

    python3 examples/spoilbank/tools/make_playthrough.py [GAMECRAFT_CLI] [--file WORLD]

Writes examples/spoilbank/playthrough.json, what `gamecraft-cli play` runs: the start menu's
Play seats the player in the loader; job 1 is taken; two buckets of gravel are scooped at the
stockpile in the pit and dumped at the crusher (the first job is done and paid: the paid card
stands); back at work the shop refuses the better dumper for a lack of money, and the third
job is taken from the board. Every leg is an order to drive and the ticks it took to arrive,
so the playthrough is what a host sends. Needs a built CLI and the committed world. Run it on
a build server (the pool slot's CARGO_TARGET_DIR is found).
"""

import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import quarry  # noqa: E402
from cli import Cli, build  # noqa: E402

TICKS_PER_SECOND = 60
CHUNK = 30          # ticks stepped at a time while an order runs
MAX_S = 90          # a leg that takes longer is reported and the trace stops
DRIVE_MPS = 6.0     # the loader's speed on its orders (8 makes it swing on the slopes)
DOWNHILL_MPS = 3.5  # ... down the haul road: the driver brakes for its point as if the ground
                    # were level, so on a descent of a twelfth it stops two metres past it, does
                    # not count itself arrived, turns back off the road and lifts a wheel

# Down the haul road to the scoop point; back round the stockpile (the driver never
# reverses) and out to the crusher.
DOWN = [(4.0, 14.0), (-22.0, 2.0)] + quarry.HAUL_ROAD
UP = quarry.CLIMB_ROAD[1:]
DOWNHILL = [p for p in quarry.HAUL_ROAD if quarry.wall_height(math.dist(p, quarry.PIT)) < -0.01]
WATCH = ("phase", "screen", "job", "cash", "hauled_m3", "filled_m3", "level_ok", "jobs_done",
         "machine", "capacity", "load_m3", "load_loader", "hint", "shop_refused", "owned_hd")


def cmd(command, **params):
    return [command, params]


def drive_to(cli, to, speed, ticks):
    """One leg: the order, then stepping until it arrives or gives up. Returns the ticks."""
    cli.ask("ai.drive", entity="Player", to=[to[0], to[1]], speed_mps=speed)
    used = 0
    while True:
        cli.ask("sim.step", ticks=CHUNK)
        used += CHUNK
        drive = cli.ask("ai.inspect", entity="Player")["result"]["drive"]
        if drive is None or drive.get("arrived") or drive.get("gave_up"):
            break
        if used > MAX_S * TICKS_PER_SECOND:
            break
    print(f"  leg to {to}: {used} ticks, arrived={drive and drive.get('arrived')} "
          f"gave_up={drive and drive.get('gave_up')} distance={drive and drive.get('distance_m')}")
    return used


def press(cli, action):
    """A tap of a declared action: on for a tick, off for a tick."""
    cli.ask("sim.input", entity="Player", actions={action: True})
    cli.ask("sim.step", ticks=1)
    cli.ask("sim.input", entity="Player", actions={})
    cli.ask("sim.step", ticks=1)


def report(cli, what):
    state = cli.ask("scenario.inspect")["result"]
    picked = {k: state["vars"].get(k) for k in WATCH}
    print(f"  {what}: {json.dumps(picked)}")
    errors = state.get("trigger_errors")
    if errors:
        print("  TRIGGER ERRORS:", json.dumps(errors)[:1500])
    return state


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    cli_path = args[0] if args else "target/debug/gamecraft-cli"
    world = os.path.join("examples", "spoilbank", "world.gamecraft")
    for i, a in enumerate(sys.argv):
        if a == "--file":
            world = sys.argv[i + 1]
    if cli_path == "target/debug/gamecraft-cli" and not os.path.exists(
            os.path.join(ROOT, cli_path)) and not os.environ.get("CARGO_TARGET_DIR"):
        build(ROOT)
    elif os.environ.get("CARGO_TARGET_DIR"):
        cli_path = os.path.join(os.environ["CARGO_TARGET_DIR"], "debug", "gamecraft-cli")
    pack = os.path.abspath(os.path.join(ROOT, "examples", "spoilbank"))
    cli = Cli(ROOT, cli=cli_path, file_=world, extra=("--pack", pack))
    steps = []

    def run(command, **params):
        """Sent to the host and kept for the playthrough."""
        cli.ask(command, **params)
        steps.append(cmd(command, **params))

    def leg(to):
        # The order and its ticks were sent by `drive_to`; they are kept, not sent again.
        speed = DOWNHILL_MPS if to in DOWNHILL else DRIVE_MPS
        used = drive_to(cli, to, speed, None)
        steps.append(cmd("ai.drive", entity="Player", to=[to[0], to[1]], speed_mps=speed))
        steps.append(cmd("sim.step", ticks=used))

    def tap(action):
        run("sim.input", entity="Player", actions={action: True})
        run("sim.step", ticks=1)
        run("sim.input", entity="Player", actions={})
        run("sim.step", ticks=1)

    try:
        cli.ask("sim.start")
        # The start menu's Play: the player is seated in the loader a second later.
        run("var.set", name="phase", value=1)
        run("sim.step", ticks=60)
        report(cli, "after the start")
        # The job board's first job: haul 6 m3 of gravel to the crusher.
        run("var.set", name="pick", value=1)
        run("sim.step", ticks=6)
        report(cli, "after taking job 1")
        for load in (1, 2):
            print(f"load {load}: down to the stockpile")
            for to in DOWN:
                leg(to)
            run("sim.step", ticks=6)
            tap("bucket")
            report(cli, "after the scoop")
            print(f"load {load}: up to the crusher")
            for to in UP:
                leg(to)
            run("sim.step", ticks=6)
            tap("bucket")
            report(cli, "after the dump")
            if load == 2:
                # The first job hauled and paid: the scenario of `gamecraft-wasmcheck` (the
                # same two hauls natively and as wasm) and its end in whole seconds.
                # ... and the judge's six ticks after the dump, so the job is paid at the end.
                haul = steps + [cmd("sim.step", ticks=12)]
                ticks = sum(p["ticks"] for c, p in haul if c == "sim.step")
                with open(os.path.join(GAME, "haul.json"), "w", encoding="utf-8") as out:
                    json.dump(haul, out, indent=1)
                    out.write("\n")
                print(f"  the first job hauled: {ticks} ticks = {ticks / TICKS_PER_SECOND:.1f} s")
        for at in (quarry.SCOOP_AT, quarry.CRUSHER):
            ground = cli.ask("query.ground_height", x=at[0], z=at[1])
            print(f"  ground after the work at {at}:", json.dumps(ground["result"])[:200])
        # The paid card stands (phase 2): back to work, to the shop, where 1200 is not
        # enough for the better dumper, then to the board, where the first job is done and
        # the third is taken.
        run("var.set", name="phase", value=1)
        run("var.set", name="open_shop", value=1)
        run("sim.step", ticks=6)
        run("var.set", name="buy", value=1)
        run("sim.step", ticks=6)
        report(cli, "after trying to buy with 1200")
        run("var.set", name="open_jobs", value=1)
        run("sim.step", ticks=6)
        run("var.set", name="pick", value=3)
        run("sim.step", ticks=60)
        state = report(cli, "at the end")
        state = cli.ask("sim.state")["result"]
        print("end:", json.dumps(state)[:300])
    finally:
        cli.close()
    path = os.path.join(GAME, "playthrough.json")
    with open(path, "w", encoding="utf-8") as out:
        json.dump(steps, out, indent=1)
        out.write("\n")
    print(f"wrote {path}: {len(steps)} commands")


if __name__ == "__main__":
    main()
