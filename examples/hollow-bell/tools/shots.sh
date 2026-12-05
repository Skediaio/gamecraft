#!/usr/bin/env bash
# Renders the pictures of the example with the control protocol (docs/control-protocol.md),
# over its project (so the pack's HUD is drawn): the dark hub and the same view just after
# the bell rang. Run from the root of the repository:
#
#   bash examples/hollow-bell/tools/shots.sh [OUT_DIR]      (default: examples/hollow-bell/shots)
#
# The two pictures land in OUT_DIR as hub-dark.png and hub-ring.png; the replies of the host
# are kept beside them as shots.log.
set -euo pipefail
cd "$(dirname "$0")/../../.."
out="${1:-examples/hollow-bell/shots}"
mkdir -p "$out"
# The protocol lines, with their picture paths under OUT_DIR (relative to the write root).
sed "s#\"shots/#\"$out/#g" examples/hollow-bell/tools/shots.jsonl \
  | cargo run -q -p gamecraft-cli -- serve \
    --file examples/hollow-bell/project \
    --automation-write-root . \
    > "$out/shots.log"
python3 - "$out" <<'PY'
import json, pathlib, sys

out = pathlib.Path(sys.argv[1])
for line in (out / "shots.log").read_text().splitlines():
    if not line.startswith("{"):
        if line.strip():
            print(line)
        continue
    reply = json.loads(line)
    if not reply.get("ok"):
        print(f"id {reply['id']}: {reply.get('error')}")
        continue
    result = reply["result"]
    if "path" in result:
        print(
            f"id {reply['id']}: {result['path']} {result['width']}x{result['height']}, "
            f"{result['renderer']}, draws {result['stats']['draws']}, problems {result['problems']}"
        )
    elif "tick" in result:
        heard = [
            e for e in result.get("events", []) if e.get("event") == "heard"
        ]
        echoes = sum(1 for e in heard if e.get("kind") == "echo")
        print(
            f"id {reply['id']}: tick {result['tick']}, {len(heard)} sounds heard "
            f"({echoes} echoes), hash {result.get('hash', '-')}"
        )
PY
