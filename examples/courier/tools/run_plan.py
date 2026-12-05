#!/usr/bin/env python3
"""Runs a `play` script (a list of `sim.input` and `sim.step` steps) over the control protocol
and prints what happened after every step: the tick, where the courier and the watch stand,
what the watch does, which triggers fired, the messages and the variables. A development
probe for tuning a playthrough. Run on a build host:

    python3 tools/run_plan.py CLI WORLD PLAN.json [--quiet-steps]

With `--quiet-steps` a step that changed nothing (no trigger, no message) prints one short
line only.
"""

import json
import subprocess
import sys


def main():
    cli, world, plan = sys.argv[1], sys.argv[2], sys.argv[3]
    quiet = "--quiet-steps" in sys.argv
    steps = json.loads(open(plan, encoding="utf-8").read())
    reqs = [{"id": 0, "method": "engine.execute", "params": {"command": "sim.start", "params": {}}}]
    for i, step in enumerate(steps):
        reqs.append({"id": 10 + i, "method": "engine.execute",
                     "params": {"command": step[0], "params": step[1]}})
        reqs.append({"id": 100000 + i, "method": "engine.execute",
                     "params": {"command": "scenario.inspect", "params": {}}})
    ran = subprocess.run([cli, "serve", "--file", world], input="\n".join(json.dumps(r) for r in reqs),
                         capture_output=True, text=True)
    state = {}
    t = 0
    for line in ran.stdout.splitlines():
        if not line.startswith("{"):
            continue
        r = json.loads(line)
        res = r.get("result")
        if not r.get("ok"):
            print("ERROR", r["id"], r.get("error"))
            continue
        if r["id"] >= 100000:
            state = res
            continue
        if r["id"] == 0:
            print(f"start: tick {res.get('tick')}")
            continue
        i = r["id"] - 10
        step = steps[i]
        if step[0] != "sim.step":
            continue
        t = res.get("tick")
        chars = [c for c in res.get("characters", []) if isinstance(c, dict)]
        me = next((c for c in chars if c["name"] == "Player"), None)
        fired = [f.get("trigger") for f in res.get("fired", [])]
        msgs = [m.get("text") for m in res.get("messages", [])]
        vars_ = state.get("vars", {})
        err = state.get("trigger_errors")
        pos = [round(me["position"][0], 2), round(me["position"][2], 2)] if me else None
        key = (vars_.get("stage"), vars_.get("parcel"), vars_.get("lives"), vars_.get("delivered"),
               vars_.get("lost"), vars_.get("result"))
        if quiet and not fired and not msgs and not err:
            print(f"  t={t / 60:6.1f}s at {pos} {key}")
            continue
        print(f"t={t / 60:6.1f}s step {i} {step[1]} -> at {pos} stage/parcel/lives/delivered/lost/result {key}")
        for f in res.get("fired", []):
            print(f"      fired {f.get('trigger')} ({f.get('event')})")
        for m in msgs:
            print(f"      message: {m}")
        if err:
            print(f"      TRIGGER ERRORS: {err}")
        for c in chars:
            if c["name"] == "Player":
                continue
            b = c.get("behaviour") or {}
            print(f"      {c['name']:<12} at [{c['position'][0]:6.2f}, {c['position'][2]:6.2f}] "
                  f"yaw {c.get('rotation_y_deg', 0):5.0f} {b.get('state')} target {b.get('target')}")
        print(f"      run_left {vars_.get('run_left_s')} parcel_left {vars_.get('parcel_left_s')} "
              f"score {vars_.get('score')} hash {res.get('hash')}")


if __name__ == "__main__":
    main()
