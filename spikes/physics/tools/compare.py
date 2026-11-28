#!/usr/bin/env python3
"""Compares two reports of the physics spike (a native one and a wasm one).

    compare.py native.json wasm.json

Prints what each side ran, every checkpoint with whether it agrees, the first difference,
the end states and the times. Exit status 0 when every checkpoint agrees.
"""
import json
import sys


def main(native_path, wasm_path):
    native = json.load(open(native_path))
    wasm = json.load(open(wasm_path))
    for side, report in (("native", native), ("wasm", wasm)):
        if "error" in report:
            print(f"{side}: ERROR {report['error']}")
    keys = ("library", "scalar", "determinism", "substeps", "dt_hz", "bodies", "origin_m")
    same_build = all(native.get(k) == wasm.get(k) for k in keys)
    for key in keys:
        print(f"  {key:22} native {native.get(key)!r:>28}   wasm {wasm.get(key)!r}")
    if not same_build:
        print("  the two reports are not of the same build and scene")
    rows_n = {tick: (pose, full) for tick, pose, full in native["checkpoints"]}
    rows_w = {tick: (pose, full) for tick, pose, full in wasm["checkpoints"]}
    agree = 0
    first = None
    for tick in sorted(set(rows_n) | set(rows_w)):
        n, w = rows_n.get(tick), rows_w.get(tick)
        if n == w:
            agree += 1
            print(f"  tick {tick:>4}  pose {n[0]}  full {n[1]}  agree")
        else:
            print(f"  tick {tick:>4}  native {n}  wasm {w}  DIFFER")
            if first is None:
                first = tick
    print(f"checkpoints: {agree} of {len(set(rows_n) | set(rows_w))} agree" + (f"; first difference at tick {first}" if first is not None else ""))
    print(f"  end sleeping            native {native['end']['sleeping']!r:>26}   wasm {wasm['end']['sleeping']!r}")
    print(f"  end max_speed_mps       native {native['end']['max_speed_mps']!r:>26}   wasm {wasm['end']['max_speed_mps']!r}")
    print(f"  end penetration         native {native['end'].get('penetration')!r:>26}   wasm {wasm['end'].get('penetration')!r}")
    print(f"  timing native {native.get('timing')}")
    print(f"  timing wasm   {wasm.get('timing')} (Node's wall time is in the log)")
    return 1 if first is not None or not same_build else 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2]))
