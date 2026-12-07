#!/usr/bin/env python3
"""Plays Mirror Garden in the engine as an agent does: it reads the state over `serve`,
waits for every level to be built, solves it with the twin's optics (trying every turn of
the pieces when a board is not the twin's) and presses on.

    python3 examples/mirror-garden/tools/play_agent.py [SEEDS] [LEVELS]
    python3 examples/mirror-garden/tools/play_agent.py 11,1234,777,20261206 24

SEEDS is a comma-separated list (default 11) and LEVELS the levels played of each seed
(default 24). One line of JSON per level says whether the board is the twin's, that it was
built and won, its presses, and the script operations its busiest phases used; a summary
line follows. Exit status 1 when a level is not the twin's, is not built, is not won, or a
script errored. Run it where the CLI can be built (it runs `cargo run -p gamecraft-cli`).
"""

import importlib.util
import itertools
import json
import pathlib
import random
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
GAME = HERE.parent
ROOT = GAME.parents[1]
SEEDS = [int(s) for s in (sys.argv[1] if len(sys.argv) > 1 else "11").split(",")]
LEVELS = int(sys.argv[2]) if len(sys.argv) > 2 else 24

spec = importlib.util.spec_from_file_location("garden", str(HERE / "garden.py"))
g = importlib.util.module_from_spec(spec)
spec.loader.exec_module(g)
CLI = ["cargo", "run", "-q", "-p", "gamecraft-cli", "--"]


class Engine:
    """A `serve` session over a world of `build.json` with its seed set; one line in, one out."""

    def __init__(self, seed):
        self.scratch = pathlib.Path(tempfile.mkdtemp(prefix="mirror-garden-play-"))
        build = json.loads((GAME / "build.json").read_text())
        for command, params in build:
            if command == "var.set" and params.get("name") == "seed":
                params["value"] = seed
        script = self.scratch / "build.json"
        script.write_text(json.dumps(build))
        world = self.scratch / "world.gamecraft"
        subprocess.run(
            [*CLI, "run", "--new", '{"name": "Mirror Garden", "seed": 11}', "--script", str(script),
             "--out", str(world)],
            cwd=ROOT, check=True, capture_output=True,
        )
        self.p = subprocess.Popen(
            [*CLI, "serve", "--file", str(world), "--automation-write-root", str(self.scratch)],
            cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            text=True,
        )
        self.n = 0
        self.max_used = 0

    def ask(self, command, params=None):
        self.n += 1
        self.p.stdin.write(json.dumps(
            {"id": self.n, "method": "engine.execute", "params": {"command": command, "params": params or {}}}
        ) + "\n")
        self.p.stdin.flush()
        for raw in self.p.stdout:
            reply = json.loads(raw)
            if reply.get("id") == self.n:
                if not reply.get("ok"):
                    raise RuntimeError(f"{command}: {reply.get('error')}")
                return reply["result"]
        raise RuntimeError(f"{command}: the session ended without an answer")

    def state(self):
        """The simulation's state; remembers the busiest tick of the phase (`max_used`)."""
        s = self.ask("sim.state", {"hash": False})
        self.max_used = max(self.max_used, s["script_budget"]["used"])
        return s

    def vars(self):
        # The board's variables come first in the document's order, within one page.
        return self.ask("world.inspect", {"limit": 1000})["vars"]

    def settle(self, limit=8):
        """Steps until the level is built: its rules ask for the ticks they still need, and a
        press brings one the budget cut short (the script that would ask was refused)."""
        for _ in range(limit):
            self.ask("sim.step", {"ticks": 1})
            self.state()
            if int(self.vars()["building"]) == 0:
                return True
            self.ask("sim.input", {"entity": "Player", "actions": {"select_next": 1}})
        return False

    def press(self, action):
        self.ask("sim.input", {"entity": "Player", "actions": {action: 1}})
        self.ask("sim.step", {"ticks": 1})
        self.state()
        return self.settle()

    def close(self):
        self.p.stdin.close()
        self.p.wait()


def solve_plan(cells, v, seed, n):
    pieces = [i for i in g.VALID if g.kind_o(cells[i])[0] in (1, 2)]
    twin = g.Level(seed, n)
    if all(cells[i] == twin.cells[i] for i in g.VALID):
        return {i: twin.solution[i] for i in pieces}
    lv = g.Level.__new__(g.Level); lv.cells = dict(cells)
    lv.emitters = [(int(v[f"ec{e}"]), int(v[f"ed{e}"]), int(v[f"ek{e}"])) for e in range(3) if int(v.get(f"ek{e}", 0)) > 0]
    lv.crystals = [i for i in g.VALID if g.kind_o(cells[i])[0] == 3]; lv.want = {i: cells[i] % 10 for i in lv.crystals}
    total = 6 ** len(pieces)
    combos = itertools.product(range(6), repeat=len(pieces)) if total <= 20000 else (tuple(random.Random(1).randrange(6) for _ in pieces) for _ in range(20000))
    for orient in combos:
        c = dict(cells)
        for i, o in zip(pieces, orient): c[i] = cells[i] - cells[i] % 10 + o
        if lv.won(c): return dict(zip(pieces, orient))
    return None

def play_level(e, n, cells, v, seed):
    """Turns the pieces to the plan's orientations, in the order of the plan; the presses."""
    plan = solve_plan(cells, v, seed, n)
    presses = 0
    for k, i in enumerate(sorted(plan)):
        if not e.settle():
            break
        v = e.vars()
        sel, tn = int(v["sel"]), int(v["tn"])
        if int(v[f"c{i}"]) % 100 // 10 not in (1, 2):
            continue
        for _ in range((k - sel) % max(tn, 1)):
            e.press("select_next")
            presses += 1
        for _ in range(40):
            v = e.vars()
            if int(v["building"]) == 1:
                e.settle()
                v = e.vars()
            if int(v[f"c{i}"]) % 10 == plan[i]:
                break
            e.press("turn_cw")
            presses += 1
    e.settle()
    return presses, int(e.vars()["solved"]) == 1


def main():
    report = []
    for seed in SEEDS:
        e = Engine(seed)
        e.ask("var.set", {"name": "phase", "value": 1})
        e.ask("sim.start", {})
        for n in range(1, LEVELS + 1):
            # The step after a level starts grows it; the rules ask for the ticks that light it.
            e.ask("sim.step", {"ticks": 1})
            e.max_used = 0
            e.state()
            gen_used = e.max_used
            e.max_used = 0
            built = e.settle()
            v = e.vars()
            s = e.state()
            light_used = e.max_used
            e.max_used = 0
            cells = {i: int(v.get(f"c{i}", -9)) for i in range(121)}
            twin = g.Level(seed, n)
            same = all(cells[i] == twin.cells[i] for i in g.VALID)
            won, presses = False, 0
            if built:
                presses, won = play_level(e, n, cells, v, seed)
            row = {
                "seed": seed, "level": n, "same": same, "built": built, "won": won, "presses": presses,
                "errors": len(s.get("trigger_errors", [])), "regen": int(v["regen"]), "tries": int(v["tries"]),
                "gen_used": gen_used, "light_used": light_used, "turn_used": e.max_used,
                "pieces": sum(1 for i in g.VALID if g.kind_o(cells[i])[0] in (1, 2)),
                "crystals": sum(1 for i in g.VALID if g.kind_o(cells[i])[0] == 3),
            }
            report.append(row)
            print(json.dumps(row), flush=True)
            if n < LEVELS:
                e.ask("var.set", {"name": "next", "value": 1})
        e.close()
    bad = [r for r in report if not (r["same"] and r["built"] and r["won"]) or r["errors"]]
    busiest = {name: max(r[name] for r in report) for name in ("gen_used", "light_used", "turn_used")}
    print(f"{len(report)} levels of seeds {SEEDS}: {len(report) - len(bad)} grown as the twin, built and won "
          f"with no script error; {sum(r['presses'] for r in report)} presses; busiest phase in operations "
          f"of the 40000 a tick allows: {busiest}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
