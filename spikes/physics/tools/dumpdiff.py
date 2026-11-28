#!/usr/bin/env python3
"""Finds the first difference between two dumps of the physics spike.

    dumpdiff.py native.jsonl wasm.jsonl

Names the checkpoint, the body and the component where the two stops being the same, and
how many components differ from there on.
"""
import json
import sys


def main(native_path, wasm_path):
    with open(native_path) as handle:
        native = [json.loads(line) for line in handle if line.strip()]
    with open(wasm_path) as handle:
        wasm = [json.loads(line) for line in handle if line.strip()]
    names = ["x", "y", "z", "qx", "qy", "qz", "qw"]
    for n_line, w_line in zip(native, wasm):
        if n_line["tick"] != w_line["tick"]:
            print(f"checkpoints part: native tick {n_line['tick']}, wasm tick {w_line['tick']}")
            return 1
        n_bodies = {body[0]: body[1:] for body in n_line["bodies"]}
        w_bodies = {body[0]: body[1:] for body in w_line["bodies"]}
        differing = 0
        first = None
        for index in sorted(set(n_bodies) | set(w_bodies)):
            for k, (a, b) in enumerate(zip(n_bodies.get(index, []), w_bodies.get(index, []))):
                if a != b:
                    differing += 1
                    if first is None:
                        first = (index, names[k] if k < len(names) else k, a, b)
        if first is None:
            print(f"tick {n_line['tick']}: same, {len(n_bodies)} bodies")
        else:
            index, name, a, b = first
            print(f"tick {n_line['tick']}: first difference body {index} {name}: native 0x{a} wasm 0x{b}; {differing} components differ")
            return 1
    print(f"every checkpoint of the {len(native)} dumps is the same")
    return 0


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1], sys.argv[2]))
