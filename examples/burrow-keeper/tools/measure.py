#!/usr/bin/env python3
"""Measures a big colony, as a report of the engine's work needs it (AGENTS.md rule 18): 240
workers over a flat field of 200 m, half of them with work to go to. The same workers are
stepped twice, once idle (they stand) and once with 188 tasks to see to, and the work is
counted where the engine counts it: ticks a second, tiles the navigation built, ways it
planned, tasks the workers looked at to find work, tasks taken and finished. Halfway, the busy colony is saved and loaded again, and
the run must end on the hash of the run that was never interrupted.

    python3 examples/burrow-keeper/tools/measure.py [WORKERS] [TICKS] [GAMECRAFT_CLI]

Needs a built CLI (a debug build: the same for a before and an after). Prints one JSON line.
"""

import json
import os
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.abspath(os.path.join(HERE, "..", "..", ".."))
sys.path.insert(0, HERE)
from cli import Cli, build  # noqa: E402

# The field: flat, in cells of 2 m. The workers start in a block on the west side, the tasks
# are in three bands to the east of it, so that a worker walks before it works.
FIELD_M = 200
WALK_SPEED = 4.0
CHUNK_TICKS = 600
EARTH = [0.48, 0.35, 0.23]
TEAL = [0.23, 0.54, 0.48]
STRAW = [0.85, 0.75, 0.44]


def commands(workers, with_tasks):
    """The commands of the measuring world."""
    out = [
        ["terrain.set", {"kind": "flat", "size_m": FIELD_M, "cell_m": 2}],
        ["environment.set", {"time_of_day_h": 12.5, "day_of_year": 172, "cloud_cover": 0.25,
                             "wind_speed_mps": 1.0}],
    ]
    side = int(workers ** 0.5) + 1
    # The workers, a block with a metre between them.
    for k in range(workers):
        x = -60.0 + (k % side) * 2.0
        z = -40.0 + (k // side) * 2.0
        out.append(["entity.add", {"name": f"Worker {k}", "position": [x, 0.0, z], "components": [
            {"type": "character", "height_m": 0.9, "radius_m": 0.3, "eye_height_m": 0.7,
             "walk_speed_mps": WALK_SPEED, "run_speed_mps": WALK_SPEED, "max_slope_deg": 45.0},
            {"type": "behaviour", "path": "nav"},
            {"type": "worker", "jobs": ["dig", "haul", "rest"], "reach_m": 2.0},
            {"type": "tags", "tags": ["worker"]}]}])
    if not with_tasks:
        return out
    # Three bands of tasks east of the workers: 120 that are done once (far), 60 that repeat
    # with four places (nearer), and eight nests where all may rest (near).
    for k in range(workers // 2):
        x = 60.0 + (k % 12) * 4.0
        z = -80.0 + (k // 12) * 4.0
        out.append(["entity.add", {"name": f"Dig {k}", "position": [x, 0.0, z], "components": [
            {"type": "shape", "kind": "box", "size": [1.0, 0.5, 1.0], "color": EARTH},
            {"type": "task", "kind": "dig", "duration_s": 2.0, "repeat": False, "slots": 1},
            {"type": "tags", "tags": ["work"]}]}])
    for k in range(workers // 4):
        x = 20.0 + (k % 10) * 3.0
        z = -40.0 + (k // 10) * 3.0
        out.append(["entity.add", {"name": f"Haul {k}", "position": [x, 0.0, z], "components": [
            {"type": "shape", "kind": "box", "size": [1.0, 0.5, 1.0], "color": TEAL},
            {"type": "task", "kind": "haul", "duration_s": 1.0, "repeat": True, "slots": 4},
            {"type": "tags", "tags": ["work"]}]}])
    # ... and eight nests (a task has at most 32 places) where the others rest.
    for k in range(8):
        out.append(["entity.add", {"name": f"Nest {k}", "position": [-60.0 + k * 4.0, 0.0, 20.0],
                                   "components": [
            {"type": "shape", "kind": "cylinder", "size": [2.0, 0.2, 2.0], "color": STRAW},
            {"type": "task", "kind": "rest", "duration_s": 3.0, "repeat": True, "slots": 32},
            {"type": "tags", "tags": ["work"]}]}])
    return out


def make_world(workers, with_tasks, folder):
    """Builds a measuring world with the CLI's `run` and returns its path."""
    path = os.path.join(folder, "busy.gamecraft" if with_tasks else "idle.gamecraft")
    script = os.path.join(folder, "busy.json" if with_tasks else "idle.json")
    with open(script, "w") as f:
        json.dump(commands(workers, with_tasks), f)
    subprocess.run([os.path.join(ROOT, "target/debug/gamecraft-cli"), "run", "--new",
                    json.dumps({"name": "Measure", "seed": 3}), "--script", script,
                    "--out", path], cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
    return path


def run(world, ticks, save_at=None):
    """Steps `world` for `ticks` in chunks, and returns ticks a second and the last state."""
    cli = Cli(ROOT, file_=world)
    try:
        cli.ask("sim.start")
        begin = time.perf_counter()
        saved_hash = resumed_hash = None
        tick = 0
        looks = []
        while tick < ticks:
            if save_at is not None and tick >= save_at and saved_hash is None:
                checkpoint = cli.ask("sim.save")["result"]
                saved_hash = cli.ask("sim.state")["result"]["hash"]
                cli.ask("sim.stop")
                cli.ask("sim.load", save=checkpoint)
                resumed_hash = cli.ask("sim.state")["result"]["hash"]
            n = min(CHUNK_TICKS, ticks - tick)
            cli.ask("sim.step", ticks=n)
            tick += n
            # The work of the tick that just ended: how many tasks the workers looked at.
            looks.append(cli.ask("sim.state")["result"]["work"]["task_looks"])
        seconds = time.perf_counter() - begin
        state = cli.ask("sim.state")["result"]
        characters = len(state.get("characters", []))
        nav = cli.ask("nav.info")["result"]
        tasks = cli.ask("task.inspect")["result"]["tasks"]
        taken = sum(len(t["held_by"]) for t in tasks)
        finished = sum(1 for t in tasks if t["done"])
        working = sum(1 for t in tasks for h in t["held_by"] if h["working"])
        return {
            "world": os.path.basename(world),
            "ticks": tick,
            "seconds": round(seconds, 2),
            "ticks_per_s": round(tick / seconds, 1),
            "characters": characters,
            "hash": state["hash"],
            "saved_hash": saved_hash,
            "resumed_hash": resumed_hash,
            "nav_tiles_built": nav.get("built_tiles"),
            "nav_ways": nav.get("ways"),
            "task_looks_a_tick": (sum(looks) // len(looks)) if looks else 0,
            "task_looks_tick_last": looks[-1] if looks else 0,
            "tasks": len(tasks),
            "tasks_done": finished,
            "held": taken,
            "working": working,
        }
    finally:
        cli.close()


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    workers = int(args[0]) if args else 240
    ticks = int(args[1]) if len(args) > 1 else 20_000
    # A pool slot may hold a CLI built from another checkout's engine.
    build(ROOT)
    with tempfile.TemporaryDirectory(prefix="burrow-measure-") as folder:
        idle = run(make_world(workers, False, folder), ticks)
        busy = run(make_world(workers, True, folder), ticks, save_at=ticks // 2)
    print(json.dumps({"workers": workers, "ticks": ticks, "idle": idle, "busy": busy}))


if __name__ == "__main__":
    main()
