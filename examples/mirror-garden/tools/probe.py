#!/usr/bin/env python3
"""Writes the protocol lines that play `playthrough.json` (or the script named) over `serve`,
step by step, and ask for every variable at the end; `tools/show_probe.py` reads the replies.

    python3 tools/probe.py [SCRIPT] | gamecraft-cli serve --file world.gamecraft | python3 tools/show_probe.py
"""

import json
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent.parent


def main():
    named = [a for a in sys.argv[1:] if not a.startswith("--")]
    script = pathlib.Path(named[0]) if named else HERE / "playthrough.json"
    each = "--each" in sys.argv
    lines = []
    for n, step in enumerate(json.loads(script.read_text())):
        lines.append({"id": len(lines) + 1, "method": "engine.execute",
                      "params": {"command": step[0], "params": step[1]}})
        if each:
            lines.append({"id": f"s{n}", "method": "engine.execute",
                          "params": {"command": "sim.state", "params": {}}})
            for offset in (0, 1000):
                lines.append({"id": f"w{n}.{offset}", "method": "engine.execute",
                              "params": {"command": "world.inspect",
                                         "params": {"limit": 1000, "offset": offset}}})
    lines.insert(0, {"id": 0, "method": "engine.execute",
                     "params": {"command": "sim.start", "params": {}}})
    lines.append({"id": len(lines) + 1, "method": "engine.execute",
                  "params": {"command": "sim.state", "params": {}}})
    # The variables in pages of a thousand (`world.inspect` gives at most a thousand at a time).
    for offset in (0, 1000):
        lines.append({"id": len(lines) + 1, "method": "engine.execute",
                      "params": {"command": "world.inspect",
                                 "params": {"limit": 1000, "offset": offset}}})
    for line in lines:
        print(json.dumps(line))


if __name__ == "__main__":
    main()
