#!/usr/bin/env python3
"""Checks, in the engine itself, what its Rhai allows that the rules rely on.

A script queues its commands until it ends (it never sees its own writes), whole-number
arithmetic is exact (`|`, `>>`, `&`, `%` on integers), and the rules keep their board in
arrays of numbers with indices computed at run time, not in a map with keys built at run
time. Each snippet of `SNIPPETS` runs on the world's start; the variables it leaves are
printed, next to what is expected. Run it where the CLI can be built (it runs
`cargo run -p gamecraft-cli`):

    python3 examples/mirror-garden/tools/rhai_probe.py

Exit status 1 when a snippet errors or leaves other values than expected.
"""

import json
import pathlib
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[2]

SNIPPETS = {
    # A local copy of what the script writes, combined in whole numbers.
    "locals": (
        'let r = whole(variable("n")); let a = r * 3 % 1000; let b = a * 3 % 1000; '
        'emit("var.set", #{name: "t0", value: a * 1000 + b});',
        {"t0": 21 * 1000 + 63},
    ),
    # An array of numbers with indices computed at run time, and the bit operations of the
    # rules (a map with keys built at run time is not what they use).
    "array": (
        'let a = [0,0,0,0,0,0,0,0]; a[3] = 5; a[3] = a[3] | 2; '
        'let k = 1 * 4 + 2; a[k] = (a[3] >> 1) & 1; '
        'emit("var.set", #{name: "t1", value: a[3] * 10 + a[k]});',
        {"t1": 71},
    ),
    # A script never sees its own writes: its commands run once it ends.
    "deferred": (
        'emit("var.set", #{name: "t2", value: 5}); '
        'emit("var.set", #{name: "t3", value: whole(variable("t2"))});',
        {"t2": 5, "t3": 0},
    ),
}


def main():
    scratch = pathlib.Path(tempfile.mkdtemp(prefix="mirror-garden-rhai-"))
    world = scratch / "probe.gamecraft"
    empty = scratch / "empty.json"
    empty.write_text("[]\n")
    cli = ["cargo", "run", "-q", "-p", "gamecraft-cli", "--"]
    subprocess.run(
        [*cli, "run", "--new", '{"name": "RhaiProbe"}', "--script", str(empty), "--out", str(world)],
        cwd=ROOT, check=True,
    )
    expected = {k: float(v) for _, (_, want) in SNIPPETS.items() for k, v in want.items()}
    lines = [("var.set", {"name": "n", "value": 7})]
    lines += [("var.set", {"name": k, "value": 0}) for k in expected]
    for name, (source, _) in SNIPPETS.items():
        lines.append(("script.add", {"id": name, "when": {"event": "start"}, "source": source}))
    lines.append(("sim.start", {}))
    lines.append(("world.inspect", {"limit": 100}))
    feed = "".join(
        json.dumps({"id": n, "method": "engine.execute", "params": {"command": c, "params": p}}) + "\n"
        for n, (c, p) in enumerate(lines)
    )
    out = subprocess.run(
        [*cli, "serve", "--file", str(world)], cwd=ROOT, input=feed, capture_output=True,
        text=True, check=True,
    )
    failed = False
    errors = []
    got = {}
    for raw in out.stdout.splitlines():
        if not raw.startswith("{"):
            print(raw)
            continue
        reply = json.loads(raw)
        if not reply.get("ok"):
            print("refused:", reply.get("error"))
            failed = True
            continue
        result = reply.get("result")
        if not isinstance(result, dict):
            continue
        errors += [e for e in result.get("trigger_errors", []) if isinstance(e, str)]
        errors += [
            f"{f.get('script')}: {f.get('error')}"
            for f in result.get("fired", [])
            if f.get("script") and not f.get("ok")
        ]
        got.update(result.get("vars", {}))
    for name, (_, want) in SNIPPETS.items():
        ok = all(got.get(k) == float(v) for k, v in want.items())
        print(f"{name}: {'ok' if ok else 'FAILED'} {json.dumps({k: got.get(k) for k in want})}")
        failed = failed or not ok
    for error in errors:
        print("script error:", error)
        failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
