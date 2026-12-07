#!/usr/bin/env python3
"""Reads the replies of `tools/probe.py`'s lines and prints what matters: every refusal and
every trigger error, the final tick and hash, and the board with its variables."""

import json
import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
import garden  # noqa: E402


def board(vars_):
    """The board with its pieces and, for each crystal, the light it receives."""
    tc = int(vars_.get("tc", 0))
    for r in range(-4, 5):
        row = []
        for q in range(-4, 5):
            i = garden.index(q, r)
            code = int(vars_.get(f"c{i}", -1))
            kind, o = garden.kind_o(code)
            lit = 0
            if kind == 3:
                raw = int(vars_.get(f"l{i}", 0))
                lit = raw % 8 if raw // 8 == tc else 0
            mark = "#" if code < 0 else "." if code == 0 else "path" if code == garden.PATH else (
                f"M{code // 100}{'0123456789'[o]}" if kind == 1 else
                f"P{code // 100 - 8}{'0123456789'[o]}" if kind == 2 else
                f"k{code // 100 - 1}{'0123456789'[o]}{'0123456789'[lit]}" if kind == 3 else
                f"E{'0123456789'[o]}"
            )
            row.append(f"{mark:>7}")
        print(" ".join(row))


def main():
    boards = set(a.split("=", 1)[1] for a in sys.argv[1:] if a.startswith("--board="))
    state = None
    world = None
    summary = "--summary" in sys.argv
    top = 0
    refused = 0
    errors = 0
    lines_iter = iter(sys.stdin.read().splitlines())
    for raw in lines_iter:
        if not raw.startswith("{"):
            print(raw)
            continue
        reply = json.loads(raw)
        if not reply.get("ok"):
            refused += 1
            if not summary:
                print("REFUSED:", json.dumps(reply)[:400])
            continue
        if summary and isinstance(reply.get("result"), dict) and "script_budget" in reply["result"]:
            top = max(top, reply["result"]["script_budget"]["used"])
        result = reply.get("result", {})
        rid = reply.get("id")
        if isinstance(rid, str) and rid.startswith("s"):
            page = reply.get("result", {})
            # The two pages that follow are read from the stream directly.
            v1 = json.loads(next(lines_iter))["result"].get("vars", {})
            v2 = json.loads(next(lines_iter))["result"].get("vars", {})
            v = {**v1, **v2}
            print(f"step {rid[1:]}: tick {page.get('tick')} level {v.get('level')} building {v.get('building')} "
                  f"solved {v.get('solved')} moves {v.get('moves')} tries {v.get('tries')} sel {v.get('sel')} "
                  f"ops {page.get('script_budget')}")
            if page.get("trigger_errors"):
                print("   ", json.dumps(page["trigger_errors"])[:300])
            if rid[1:] in boards:
                board(v)
            continue
        if isinstance(result, dict) and "tick" in result and "hash" in result:
            state = result
        if isinstance(result, dict) and isinstance(result.get("vars"), dict):
            world = world or {}
            world["vars"] = {**(world.get("vars") or {}), **result["vars"]}
    if summary and state:
        errors = len(state.get("trigger_errors") or [])
        print(
            f"tick {state.get('tick')} turns {state.get('turns')} hash {state.get('hash')} "
            f"max ops {top} errors {errors} refused {refused} "
            f"objectives {[(o['id'], o['status']) for o in state.get('objectives', [])]}"
        )
        return 1 if errors or refused else 0
    if state:
        for key in ("tick", "hash", "turns", "objectives", "trigger_errors"):
            print(f"{key}: {json.dumps(state.get(key))}")
    if world:
        vars_ = world["vars"]
        print({k: vars_.get(k) for k in (
            "level", "phase", "solved", "building", "moves", "cut", "gen", "ct", "cps", "rng", "tn", "sel", "tries",
        )})
        board(vars_)
    return 0


if __name__ == "__main__":
    sys.exit(main())
