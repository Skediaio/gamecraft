#!/usr/bin/env python3
"""Prints what matters of a `gamecraft-cli play` answer (its final state) read from stdin, and
the board it played, as a picture in text:

    gamecraft-cli play world.gamecraft --script playthrough.json --ticks 0 | python3 tools/show_state.py
"""

import json
import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import garden  # noqa: E402


def main():
    raw = sys.stdin.read()
    try:
        state = json.loads(raw)
    except ValueError:
        print(raw[:2000])
        return 1
    for key in ("error", "tick", "hash", "turns", "objectives", "trigger_errors"):
        if key in state:
            print(f"{key}: {json.dumps(state[key])}")
    world = state if isinstance(state.get("vars"), dict) else state.get("world", {})
    if isinstance(world.get("vars"), dict):
        vars_ = world["vars"]
        print({k: vars_.get(k) for k in (
            "level", "phase", "solved", "building", "moves", "cut", "gen", "ct", "cps", "rng", "tn", "sel", "tries",
        )})
        cells = {i: int(vars_.get(f"c{i}", -1)) for i in range(121)}
        for r in range(-4, 5):
            row = []
            for q in range(-4, 5):
                i = garden.index(q, r)
                code = cells[i]
                kind, o = garden.kind_o(code)
                mark = "#" if code < 0 else "." if code == 0 else "path" if code == garden.PATH else (
                    "M%d%s" % (code // 100, "0123456789"[o]) if kind == 1 else
                    "P%d%s" % (code // 100 - 8, "0123456789"[o]) if kind == 2 else
                    "k%d%s" % (code // 100 - 1, "0123456789"[o]) if kind == 3 else
                    "E%s" % "0123456789"[o])
                row.append("%6s" % mark)
            print(" ".join(row))
    print("keys:", sorted(state.keys()))
    return 0


if __name__ == "__main__":
    sys.exit(main())
