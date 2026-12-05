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
import os
import math
import subprocess
import sys


PATROLS = ["Patrol West", "Patrol East", "Patrol Main", "Patrol Mill", "Patrol Inn"]


def main():
    cli, world, plan = sys.argv[1], sys.argv[2], sys.argv[3]
    quiet = "--quiet-steps" in sys.argv
    steps = json.loads(open(plan, encoding="utf-8").read())
    # `--ai NAME --from S --to S`: steps inside the window go in 10-tick pieces, each followed
    # by `ai.inspect` of NAME, to see when the watch notices the courier.
    ai = None
    window = None
    for j, a in enumerate(sys.argv):
        if a == "--ai":
            ai = sys.argv[j + 1]
        if a == "--from":
            window = [float(sys.argv[j + 1]), float(sys.argv[j + 3])]
    reqs = [{"id": 0, "method": "engine.execute", "params": {"command": "sim.start", "params": {}}}]
    t = 0.0
    ai_id = 200000
    # `--ai all`: every patrol (ai.inspect takes a name or an id)
    ids = PATROLS if ai == "all" else ([int(ai)] if ai else [])
    for i, step in enumerate(steps):
        ticks = step[1].get("ticks", 1) if step[0] == "sim.step" else 0
        if ai and step[0] == "sim.step" and window and t < window[1] and t + ticks / 60 > window[0]:
            left = ticks
            while left > 0:
                n = min(10, left)
                reqs.append({"id": 10 + i, "method": "engine.execute",
                             "params": {"command": "sim.step", "params": {"ticks": n}}})
                for pid in ids:
                    reqs.append({"id": ai_id, "method": "engine.execute",
                                 "params": {"command": "ai.inspect", "params": {"entity": pid}}})
                    ai_id += 1
                left -= n
            t += ticks / 60
            continue
        reqs.append({"id": 10 + i, "method": "engine.execute",
                     "params": {"command": step[0], "params": step[1]}})
        if step[0] == "sim.step":
            t += ticks / 60
        reqs.append({"id": 100000 + i, "method": "engine.execute",
                     "params": {"command": "scenario.inspect", "params": {}}})
    ran = subprocess.run([cli, "serve", "--file", world], input="\n".join(json.dumps(r) for r in reqs),
                         capture_output=True, text=True)
    state = {}
    last_chars = []
    t = 0
    for line in ran.stdout.splitlines():
        if not line.startswith("{"):
            continue
        r = json.loads(line)
        res = r.get("result")
        chars = [c for c in (res.get("characters") or []) if isinstance(c, dict)] if isinstance(res, dict) else []
        if chars:
            last_chars = chars
        if not r.get("ok"):
            print("ERROR", r["id"], r.get("error"))
            continue
        if r["id"] >= 200000 and r["id"] < 300000:
            fed = (res.get("graph") or {}).get("fed") or {}
            st = res["state"]["state"] if isinstance(res.get("state"), dict) else res.get("state")
            if (fed.get("knows", 0) == 0 and not fed.get("heard") and not fed.get("enemy") and st == "patrol"
                    and not os.environ.get("AI_ALL_TICKS")):
                continue
            who = next((c for c in last_chars if c.get("id") == res.get("id")), {})
            at = who.get("position") or [0, 0, 0]
            print(f"      ai {res.get('name')} at [{at[0]:6.2f},{at[2]:6.2f}] yaw {who.get('rotation_y_deg', 0):4.0f}"
                  f" {res['state']['state'] if isinstance(res.get('state'), dict) else res.get('state')}"
                  f" knows={fed.get('knows')} heard={fed.get('heard')} enemy={fed.get('enemy')} d={fed.get('enemy_distance_m')}")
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
        if t is not None:
            t = t / 60
        chars = [c for c in res.get("characters", []) if isinstance(c, dict)]
        me = next((c for c in chars if c["name"] == "Player"), None)
        fired = [f.get("trigger") for f in res.get("fired", []) if f.get("trigger")]
        msgs = [m.get("text") for m in res.get("messages", [])]
        vars_ = state.get("vars", {})
        err = state.get("trigger_errors")
        pos = [round(me["position"][0], 2), round(me["position"][2], 2)] if me else None
        key = (vars_.get("stage"), vars_.get("parcel"), vars_.get("lives"), vars_.get("delivered"),
               vars_.get("lost"), vars_.get("result"))
        watch = " ".join(
            f"{c['name'].split()[-1][0]}:{(c.get('behaviour') or {}).get('state', '?')[0]}"
            f"{math.hypot(c['position'][0] - me['position'][0], c['position'][2] - me['position'][2]):.0f}"
            for c in chars if me) if quiet else ""
        if quiet and not fired and not msgs and not err:
            print(f"  t={t:6.1f}s at {pos} {key}  {watch}")
            continue
        print(f"t={t:6.1f}s step {i} {step[1]} -> at {pos} stage/parcel/lives/delivered/lost/result {key}")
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
