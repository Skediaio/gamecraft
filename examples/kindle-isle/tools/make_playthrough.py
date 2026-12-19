#!/usr/bin/env python3
"""Writes the round two agents play in Kindle Isle, from one list of inputs:

    playthrough.json     one session: `gamecraft-cli play examples/kindle-isle/world.gamecraft
                         --script examples/kindle-isle/playthrough.json --seconds 24`
    plans/seat0.json     the records of seat 0 (Liese) and of seat 1 (Senne), each with the
    plans/seat1.json     character it plays: `gamecraft-cli join RELAY --file WORLD --peers 2
                         --seat S --script examples/kindle-isle/plans/seatS.json`

Liese (seat 0, west) wins 3 to 1: Senne (seat 1, east) takes the first lantern to his middle
brazier and then waits; Liese takes the second, third and fourth to her middle, north and
south braziers. The round ends on the result (phase 3) and the state stays there.

Every input is written for the tick it steps. A session takes an input the moment it is given,
so the playthrough gives it the tick before. A peer's record is two ticks earlier still: a
record a peer sends at frame `f` (the tick it steps next) is for tick `f + 2`, the input delay
every peer's own input has (`INPUT_DELAY_TICKS`, `docs/design/rollback.md`), so a peer's file
names the frame two ticks before the tick the input is for. The ticks come from the geometry
and the engine's run (5 m/s at 60 ticks a second: a twelfth of a metre a tick).

    python3 examples/kindle-isle/tools/make_playthrough.py [--probe FILE]
"""
import json
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
GAME = os.path.join(HERE, "..")

TICKS_PER_M = 12.0
INPUT_DELAY_TICKS = 2
ROUND_START = 120  # the judge's clock: two seconds, then the round
PICK = 300  # the first lantern lies still on the stone well before
STONE = [0.0, 0.0]
# Where each stands to take a lantern off the stone: 1.2 m from where it lies. The reach is
# 2 m from the eye (1.65 m over the feet) to the body's base less its bounding radius, so from
# farther than 1.65 m the lantern on the ground is out of reach, and a runner who comes nearer
# pushes it along instead of stopping.
LIESE_HOME = [-1.2, 0.0]
SENNE_HOME = [1.2, 0.0]
STAND_OFF = 1.2  # metres short of a brazier's centre: the lantern is set down 0.43 m from it
HOME_OFF = 1.2  # metres short of the stone: a lantern on it is within reach from there


def run_ticks(metres: float) -> int:
    return max(1, round(metres * TICKS_PER_M))


def towards(a: list, b: list, short: float = STAND_OFF) -> tuple:
    """How far to run from `a` to stop `short` metres short of `b`, and where that is."""
    (dx, dz) = (b[0] - a[0], b[1] - a[1])
    d = math.hypot(dx, dz)
    return d - short, [a[0] + dx * (d - short) / d, a[1] + dz * (d - short) / d]


class Plan:
    """The inputs of the round, and where everybody stands as they are played."""

    def __init__(self) -> None:
        self.events: list = []  # (tick, who, input)
        self.where = {"Liese": [-7.0, 0.0], "Senne": [7.0, 0.0]}

    def at(self, tick: int, who: str, **inputs) -> None:
        self.events.append((tick, who, inputs))

    def run(self, who: str, tick: int, target: list, metres: float) -> int:
        """From `tick`, `who` runs `metres` towards `target` and stops, still facing it.

        A run is a whole number of ticks at a twelfth of a metre each, so the character stops
        where those ticks bring it; that is where the next leg starts.
        """
        ticks = run_ticks(metres)
        self.at(tick, who, forward=1.0, run=True, face=target)
        self.at(tick + ticks, who, forward=0.0, run=False, face=target)
        (x, z), (tx, tz) = self.where[who], target
        d = math.hypot(tx - x, tz - z)
        f = ticks / TICKS_PER_M / d
        self.where[who] = [x + (tx - x) * f, z + (tz - z) * f]
        return tick + ticks

    def press(self, tick: int, who: str) -> None:
        self.at(tick, who, interact=True)
        self.at(tick + 1, who, interact=False)


def round_plan() -> Plan:
    p = Plan()
    # Senne: to the stone, the first lantern, and his middle brazier. Then he waits.
    home = p.run("Senne", ROUND_START, STONE, towards([7.0, 0.0], STONE, HOME_OFF)[0])
    del home
    p.press(PICK, "Senne")
    stop = p.run("Senne", PICK + 2, [11.0, 0.0], towards(p.where["Senne"], [11.0, 0.0])[0])
    p.press(stop + 2, "Senne")
    # Liese: to the stone, then three lanterns, each to her next dark brazier.
    p.run("Liese", ROUND_START, STONE, towards([-7.0, 0.0], STONE, HOME_OFF)[0])
    pick = 600
    braziers = ([-11.0, 0.0], [-11.0, -4.0], [-11.0, 4.0])
    for n, brazier in enumerate(braziers):
        p.press(pick, "Liese")
        stop = p.run("Liese", pick + 2, brazier, towards(p.where["Liese"], brazier)[0])
        p.press(stop + 2, "Liese")
        if n == len(braziers) - 1:
            break
        # Back to where the next lantern is in reach.
        home = p.run("Liese", stop + 20, STONE, towards(p.where["Liese"], STONE, HOME_OFF)[0])
        pick = home + 90
    return p


END_TICK = 1440  # 24 s: the third of Liese's braziers is lit (the round is over, phase 3) and
# the result stands; the judge makes the next round ten seconds after


def playthrough(events: list) -> list:
    out = []
    tick = 0
    for (at, who, inputs) in sorted(events, key=lambda e: (e[0], e[1])):
        if at - 1 > tick:
            out.append(["sim.step", {"ticks": at - 1 - tick}])
            tick = at - 1
        params = {"entity": who, **inputs}
        out.append(["sim.input", params])
    out.append(["sim.step", {"ticks": END_TICK - tick}])
    return out


def records(events: list, who: str) -> list:
    return [{"tick": at - INPUT_DELAY_TICKS, "input": {"entity": who, **inputs}}
            for (at, name, inputs) in sorted(events, key=lambda e: e[0]) if name == who]


def probe(events: list) -> list:
    """The same round over `serve`'s JSON lines, with what became of every input asked in between."""
    lines = []
    ident = 0

    def step(command, params):
        nonlocal ident
        ident += 1
        lines.append({"id": ident, "method": "engine.execute",
                      "params": {"command": command, "params": params}})

    step("sim.start", {})
    tick = 0
    for (at, who, inputs) in sorted(events, key=lambda e: (e[0], e[1])):
        if at - 1 > tick:
            step("sim.step", {"ticks": at - 1 - tick})
            tick = at - 1
        step("sim.input", {"entity": who, **inputs})
        step("entity.get", {"id": who})
        step("world.inspect", {"entities": False})
    step("sim.step", {"ticks": END_TICK - tick})
    step("world.inspect", {"entities": False})
    step("sim.state", {})
    return lines


def main() -> None:
    events = round_plan().events
    if len(sys.argv) > 2 and sys.argv[1] == "--probe":
        with open(sys.argv[2], "w", encoding="utf-8") as f:
            for line in probe(events):
                f.write(json.dumps(line) + "\n")
        print("wrote", sys.argv[2])
        return
    with open(os.path.join(GAME, "playthrough.json"), "w", encoding="utf-8") as f:
        json.dump(playthrough(events), f, indent=1)
        f.write("\n")
    os.makedirs(os.path.join(GAME, "plans"), exist_ok=True)
    for seat, who in ((0, "Liese"), (1, "Senne")):
        with open(os.path.join(GAME, "plans", f"seat{seat}.json"), "w", encoding="utf-8") as f:
            json.dump(records(events, who), f, indent=1)
            f.write("\n")
    print("wrote playthrough.json, plans/seat0.json, plans/seat1.json:", len(events), "inputs")


if __name__ == "__main__":
    main()
