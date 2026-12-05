#!/usr/bin/env python3
"""Summarises the trace `tools/run_plan.py --quiet-steps` wrote (the plan.log that
`tools/verify.sh` pulled back): the changes of the game's variables, every trigger that fired,
and the steps at which the watch was not simply patrolling."""

import re
import sys

path = sys.argv[1] if len(sys.argv) > 1 else ".scratch/plan.log"
prev = None
step_re = re.compile(r"^\s*t=\s*([\d.]+)s at \[([-\d.]+), ([-\d.]+)\] \(([^)]*)\)(.*)$")
bad = 0
for line in open(path, encoding="utf-8"):
    m = step_re.match(line)
    if m:
        key = m.group(4)
        if key != prev:
            print(f"t={float(m.group(1)):6.1f} at ({m.group(2)},{m.group(3)}) stage,parcel,lives,delivered,lost,result = {key}")
            prev = key
        watch = m.group(5).replace("P:?0 ", "")
        if re.search(r"\w:(?!p)\w", watch):
            bad += 1
            if bad <= 30:
                print(f"    WATCH t={float(m.group(1)):6.1f}: {watch.strip()}")
        continue
    if "fired" in line and "None (tick)" not in line or "message" in line or "ERROR" in line or "TRIGGER" in line:
        print("   ", line.rstrip())
print(f"{bad} steps with a patrol not patrolling")
