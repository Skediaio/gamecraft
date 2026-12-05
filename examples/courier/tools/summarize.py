#!/usr/bin/env python3
"""Summarises a `gamecraft-cli play` state (its JSON) for tuning: the tick and hash, the
variables, the objectives, the trigger errors, the script budget and every character with its
position and its behaviour. A development tool of the example.

    python3 tools/summarize.py STATE.json [--characters] [--behaviours]
"""

import argparse
import json
import sys


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("state")
    parser.add_argument("--characters", action="store_true")
    parser.add_argument("--behaviours", action="store_true")
    args = parser.parse_args()
    s = json.load(open(args.state, encoding="utf-8"))
    out = {
        "tick": s.get("tick"),
        "time_s": s.get("time_s"),
        "hash": s.get("hash"),
        "vars": s.get("vars") or s.get("variables"),
        "objectives": [(o.get("id"), o.get("status")) for o in s.get("objectives", [])],
        "trigger_errors": s.get("trigger_errors"),
        "script_budget": s.get("script_budget"),
        "messages": [m.get("text") for m in s.get("messages", [])],
    }
    print(json.dumps(out, indent=1))
    if args.characters:
        for c in s.get("characters", []):
            b = c.get("behaviour") or {}
            print(f"{c.get('id'):>3} {str(c.get('name')):<14} at {[round(v, 2) for v in c.get('position', [])]}"
                  f" yaw {round(c.get('rotation_y_deg', 0), 1)} state {b.get('state')} target {b.get('target')}")
    if args.behaviours:
        print(json.dumps(s.get("behaviours"), indent=1)[:4000])


if __name__ == "__main__":
    main()
