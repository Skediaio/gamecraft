#!/usr/bin/env python3
"""Writes the scripts of the example that need no driver: the race lost on the clock by a
player who does nothing, the race lost because the car lies on its roof, and two short runs
that show a rule each (a gate missed costs ten seconds; the reset key puts the car back on the
road before the last gate it took, at rest and on its wheels, for ten seconds).

    python3 examples/ridgeback-run/tools/plays.py

Writes, under examples/ridgeback-run: lose-clock.json, lose-rolled.json, miss-gate.json and
reset.json. The two playthroughs are tools/drive.py's. Every script is what a host sends:
`[command, params]` lines (`gamecraft-cli play world.gamecraft --script <file>`). Needs a
built CLI and the committed world: the scripts put the car on the ground, so its height there
is read from the world (`query.ground_height`). Run it on a build server.
"""

import json
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.abspath(os.path.join(HERE, ".."))
ROOT = os.path.abspath(os.path.join(GAME, "..", ".."))
sys.path.insert(0, HERE)
import course  # noqa: E402
from cli import Cli, build  # noqa: E402

TICKS_PER_SECOND = 60
ROOF_DROP_M = 1.5          # how far above its resting place the car is put on its roof


def cmd(command, **params):
    return [command, params]


def start():
    """The start menu's "Drive": the race begins, the driver is seated a second later."""
    return [cmd("var.set", name="phase", value=1), cmd("sim.step", ticks=60)]


def on_its_roof(ground):
    """The race begun, the car put on its roof beside the start (nobody presses R): it lies
    there for good, and after ten seconds the race is lost."""
    (x, z), _ = course.spawn(course.Track())
    y = round(ground(x, z) + course.SPAWN_CLEARANCE + ROOF_DROP_M, 2)
    return start() + [
        cmd("body.teleport", entity="Car", position=[round(x, 2), y, round(z, 2)], roll_deg=180),
        cmd("sim.step", ticks=int(13 * TICKS_PER_SECOND)),
    ]


def gate_two(ground):
    """The car put at rest on the second gate without having passed the first: `[x, y, z]`."""
    (x, z), _ = course.Track().at(course.gate_distances(course.Track())[1])
    return [round(x, 2), round(ground(x, z) + course.SPAWN_CLEARANCE, 2), round(z, 2)]


def miss_a_gate(ground):
    """The race begun, the car put on the second gate without passing the first: a penalty,
    and the second gate counts as taken."""
    return start() + [
        cmd("body.teleport", entity="Car", position=gate_two(ground), still=True),
        cmd("sim.step", ticks=12),
    ]


def press_reset():
    """The reset key pressed and let go, a tick apart."""
    return [cmd("sim.input", entity="Driver", actions={"reset": 1}), cmd("sim.step", ticks=1),
            cmd("sim.input", entity="Driver", actions={"reset": 0})]


def reset_the_car(ground):
    """A gate missed, then R: the car stands on the road before the second gate, at rest,
    facing the way the course runs and level with the road, with two penalties on the clock.
    Then the car lies on its side and R stands it on its wheels at the same spot: three."""
    return miss_a_gate(ground) + [
        *press_reset(),
        cmd("sim.step", ticks=30),
        # On its side, where the race goes on for ten seconds before it is lost.
        cmd("body.teleport", entity="Car", roll_deg=100),
        cmd("sim.step", ticks=5),
        *press_reset(),
        cmd("sim.step", ticks=30),
    ]


def lose_the_clock():
    """The race begun and nobody drives: the clock runs out after four minutes."""
    return start() + [cmd("sim.step", ticks=240 * TICKS_PER_SECOND + 60)]


def write(name, script):
    path = os.path.join(GAME, name)
    with open(path, "w", encoding="utf-8") as out:
        json.dump(script, out, indent=1)
        out.write("\n")
    return path


def main():
    build(ROOT)
    cli = Cli(ROOT, file_="examples/ridgeback-run/world.gamecraft")
    try:
        def ground(x, z):
            return cli.ask("query.ground_height", x=round(x, 2), z=round(z, 2))["result"]["height_m"]

        for name, script in (
                ("lose-clock.json", lose_the_clock()),
                ("lose-rolled.json", on_its_roof(ground)),
                ("miss-gate.json", miss_a_gate(ground)),
                ("reset.json", reset_the_car(ground))):
            print("wrote", write(name, script))
    finally:
        cli.close()


if __name__ == "__main__":
    main()
