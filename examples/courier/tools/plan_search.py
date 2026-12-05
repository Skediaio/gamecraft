#!/usr/bin/env python3
"""Searches the quickest playthrough of `tools/generate.py` that the watch never sees, hears or
catches: Dijkstra over (way-point, second, parcels done), with the patrols where the idle
timetable (`tools/timetable.py`) has them. A development tool for tuning the game and its
playthrough; the engine decides in the end (`tools/verify.sh` plays what this writes).

    python3 tools/plan_search.py [.scratch/timetable.json] [--write [playthrough.json]]
                                  [--parcel-s S] [--max-wait S] [--order pickup:door,...]

The route follows the generator's parcel order, a parcel at a time: to the pick-up, where the
click must not be heard, then to its door before the parcel's timer runs out. A door is knocked
at the moment the courier enters its doorstep, so that leg is only taken when nothing hears the
knock there. On a leg the courier walks, or crouches when walking would be heard or seen; it
never turns straight back the way it came. It stands still where it is hidden (a point named
`hide_*`, a courtyard, a deep passage, a pick-up) for as long as needed, and anywhere else for
a few seconds while nobody looks. Every second is checked against the timetable, with line of
sight through houses (`plan_check.py` has the rules and the margins).
"""

import argparse
import heapq
import importlib.util
import json
import math
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("generate", HERE / "generate.py")
generate = importlib.util.module_from_spec(spec)
sys.modules["generate"] = generate
spec.loader.exec_module(generate)
spec = importlib.util.spec_from_file_location("plan_check", HERE / "plan_check.py")
plan_check = importlib.util.module_from_spec(spec)
sys.modules["plan_check"] = plan_check
spec.loader.exec_module(plan_check)

WALK = generate.WALK
CROUCH = generate.WALK * generate.CROUCH_SHARE
STANCES = (("walk", WALK, False), ("crouch", CROUCH, True))


def build_graph():
    """Nodes: every named point and every door; edges: straight legs through open ground."""
    nodes = dict(generate.POINTS)
    nodes.update(generate.DOORS)
    edges = {name: [] for name in nodes}
    names = sorted(nodes)
    for i, a in enumerate(names):
        for b in names[i + 1:]:
            ax, az = nodes[a]
            bx, bz = nodes[b]
            d = math.hypot(bx - ax, bz - az)
            if d < 0.3 or d > 45.0:
                continue
            if plan_check.blocked(ax, az, bx, bz):
                continue
            # The leg must stay inside the town and not graze a house: sample the line.
            ok = True
            for k in range(1, 8):
                px, pz = ax + (bx - ax) * k / 8, az + (bz - az) * k / 8
                if abs(px) > 38.0 or abs(pz) > 28.0:
                    ok = False
                    break
                if near_house(px, pz, 0.5):
                    ok = False
                    break
            if ok:
                edges[a].append((b, d))
                edges[b].append((a, d))
    return nodes, edges


def near_house(px, pz, margin):
    for (x0, z0, x1, z1) in plan_check.SOLID:
        if x0 - margin <= px <= x1 + margin and z0 - margin <= pz <= z1 + margin:
            return True
    return False


class Watch:
    def __init__(self, table):
        self.table = table
        self.horizon = len(table) - 2

    def leg(self, x, z, t, bx, bz, speed, crouch):
        flags, _, arrival, _ = plan_check.leg(self.table, x, z, t, bx, bz, speed, crouch)
        return (not flags), arrival

    def standing(self, x, z, t, seconds):
        return not plan_check.standing(self.table, x, z, t, seconds)


def noise_heard(watch, nodes, name, t, level_db):
    """Whether a patrol is near enough to hear a sound of `level_db` at `name` at time t."""
    reach = 2.0 ** ((level_db - plan_check.THRESHOLD_DB) / 6.0)
    x, z = nodes[name]
    sec = min(int(t), len(watch.table) - 1)
    return any(math.hypot(c["x"] - x, c["z"] - z) <= reach
               for c in watch.table[sec]["characters"] if c["name"] != "Player")


def may_stand(name):
    # Not at a door: the doorstep zone fires the knock the moment the courier enters it, so
    # a door is knocked at on arrival or not reached at all (see search_leg).
    return plan_check.is_safe(name)


def search_leg(watch, nodes, edges, start, t0, goals, max_wait, horizon, noises, timer=None):
    """The earliest route from `start` at t0 through `goals` in order, each a node the courier
    reaches (and interacts at unheard: `noises` gives the level that must not be heard there,
    per goal: a pick-up's click, a door's knock). With `timer`, every goal after the first must
    be reached within `timer` seconds of the first goal's interact (the parcel's timer).
    Returns (time, steps) or None; a step is (kind, name, from_t, to_t, stance, distance).
    The search is in time over (node, second, goals reached), so a door reached at a moment
    it cannot be left again is not taken."""
    reached = [0] * (len(goals) + 1)
    heap = [(t0, 0, start, ())]
    best = {}
    while heap:
        t, k, name, path = heapq.heappop(heap)
        slot = int(t)
        key = (k, name, slot)
        if key in best and best[key] <= t:
            continue
        best[key] = t
        if k > 0 and timer is not None:
            picked = next((s[2] for s in path if s[0] == "interact" and s[1] == goals[0]), None)
            if picked is not None and t > picked + timer:
                continue
        if k == len(goals):
            reached[k] += 1
            return t, path
        # Reaching the next goal: at once, when nothing hears its noise.
        if name == goals[k] and (noises[k] is None or not noise_heard(watch, nodes, name, t, noises[k])):
            done = list(path)
            done.append(("interact", name, t, t + INTERACT_S, "", 0.0))
            heapq.heappush(heap, (t + INTERACT_S, k + 1, name, tuple(done)))
            continue
        if t >= horizon:
            continue
        x, z = nodes[name]
        # Standing still one second more where nobody sees it: at a hiding place for as long
        # as needed, anywhere else for a few seconds (WAIT_OPEN_S) while the street is empty.
        cap = max_wait if (may_stand(name) or not path) else WAIT_OPEN_S
        if watched(path) < cap and watch.standing(x, z, t, 1.0):
            heapq.heappush(heap, (t + 1.0, k, name, path + (("wait", name, t, t + 1.0, "", 0.0),)))
        for other, d in edges[name]:
            bx, bz = nodes[other]
            for stance, speed, crouch in STANCES:
                # No turning back the way it came without a wait in between (the shuffle of a
                # search that has nowhere to stand is not a move a courier makes).
                back = len(path) > 1 and path[-1][0] == "go" and path[-2][0] == "go" \
                    and path[-2][1] == other
                if back:
                    break
                clear, arrival = watch.leg(x, z, t, bx, bz, speed, crouch)
                if not clear:
                    continue
                # The leg that enters the goal's doorstep is the knock: only when nothing
                # hears it there at that moment (the zone fires on entry, not on interact).
                if other == goals[k] and other in generate.DOORS \
                        and noises[k] is not None and noise_heard(watch, nodes, other, arrival, noises[k]):
                    break
                heapq.heappush(heap, (arrival, k, other, path + (("go", other, t, arrival, stance, d),)))
                break
    return None


INTERACT_S = 2.0 / generate.TICK_HZ
WAIT_OPEN_S = 6.0


def watched(path):
    """How long the courier has been standing at the current spot."""
    total = 0.0
    for step in reversed(path):
        if step[0] != "wait":
            break
        total += step[3] - step[2]
    return total


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("timetable", nargs="?", default=str(HERE.parent / ".scratch/timetable.json"))
    parser.add_argument("--max-wait", type=float, default=90.0)
    parser.add_argument("--parcel-s", type=float, default=generate.PARCEL_S)
    parser.add_argument("--horizon", type=float, default=None)
    parser.add_argument("--write", nargs="?", const=str(HERE.parent / "playthrough.json"),
                        help="write the plan as the play script the engine plays (default: "
                             "examples/courier/playthrough.json)")
    parser.add_argument("--lose", action="store_true")
    parser.add_argument("--order", help="another parcel order, as pickup:door,pickup:door,...")
    parser.add_argument("--quiet", action="store_true", help="only the summary lines")
    args = parser.parse_args()
    if args.order:
        generate.ORDER = [tuple(item.split(":")) for item in args.order.split(",")]
    table = json.load(open(args.timetable, encoding="utf-8"))
    script, doors = generate.build(5)
    generate.DOORS = doors
    nodes, edges = build_graph()
    watch = Watch(table)
    horizon = args.horizon or watch.horizon
    print(f"{len(nodes)} nodes, {sum(len(v) for v in edges.values()) // 2} edges, horizon {horizon:.0f} s")
    deliveries = generate.order()
    here, t = "depot", 0.0
    plan = []
    pickup_t = 0.0

    def show():
        distance = sum(s[5] for s in plan)
        print(f"plan so far: t={t:.1f}s, {distance:.0f} m, {len(plan)} steps; shift {generate.RUN_S} s")
        run = []
        for kind, name, a, b, stance, d in plan:
            if kind == "interact":
                print(f"t={a:6.1f} {kind} {name}")
            elif kind == "wait":
                if run and run[-1][0] == name and abs(run[-1][2] - a) < 1e-6:
                    run[-1][2] = b
                else:
                    run.append([name, a, b])
            else:
                print(f"t={a:6.1f}->{b:6.1f} {kind:<6} {name:<13} {stance:<6} {d:5.1f} m")
        for name, a, b in run:
            print(f"   waited {b - a:.0f} s at {name} from t={a:.0f}")

    for i, (pickup, door) in enumerate(deliveries):
        # To the pick-up (when its click is unheard), then the knock at the door before the
        # parcel's timer runs out.
        goals = [pickup, door]
        noises = [generate.PICK_DB, generate.DROP_DB]
        found = search_leg(watch, nodes, edges, here, t, goals, args.max_wait, horizon, noises,
                           timer=args.parcel_s)
        if not found:
            print(f"NO ROUTE from {here} at t={t:.1f}s through {goals} within the parcel's "
                  f"{args.parcel_s:.0f} s timer")
            show()
            return 1
        t, steps = found
        plan += list(steps)
        if args.quiet:
            picked = next(s[2] for s in steps if s[0] == "interact" and s[1] == pickup)
            door_t = next(s[3] for s in steps if s[0] == "interact" and s[1] == door)
            print(f"parcel {i + 1}: {pickup} -> {door} in {door_t - picked:.1f} s, at t={door_t:.1f}s")
            pickup_t = t
            here = door
            continue
        picked = next(s[2] for s in steps if s[0] == "interact" and s[1] == pickup)
        door_t = next(s[3] for s in steps if s[0] == "interact" and s[1] == door)
        took = door_t - picked
        print(f"parcel {i + 1}: {pickup} -> {door} in {took:.1f} s (timer {args.parcel_s:.0f} s)"
              + ("  TOO SLOW" if took > args.parcel_s else "") + f", at t={door_t:.1f}s")
        pickup_t = t
        here = door
    if args.quiet:
        waited = sum(s[3] - s[2] for s in plan if s[0] == "wait")
        print(f"ORDER {','.join(f'{p}:{d}' for p, d in deliveries)}: done at t={t:.1f} s, "
              f"{sum(s[5] for s in plan):.0f} m, {waited:.0f} s waited, {len(plan)} steps")
    else:
        show()
    if args.write:
        route = generate.Route()
        for idx, (kind, name, a, b, stance, d) in enumerate(plan):
            if kind == "interact":
                route.interact()
            elif kind == "wait":
                if plan[idx - 1][:2] == ("wait", name) and idx:
                    continue
                total = 0.0
                j = idx
                while j < len(plan) and plan[j][0] == "wait":
                    total += plan[j][3] - plan[j][2]
                    j += 1
                route.wait(round(total))
            else:
                route.go(nodes[name], crouch=(stance == "crouch"), name=name)
        Path(args.write).write_text(json.dumps(route.steps, indent=1) + "\n", encoding="utf-8")
        print(f"wrote {args.write}: {len(route.steps)} steps")
    return 0


if __name__ == "__main__":
    sys.exit(main())
