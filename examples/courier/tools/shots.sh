#!/usr/bin/env bash
# Renders the pictures of the example with the control protocol (docs/control-protocol.md),
# over its project (so the pack's HUD and menus are drawn): the start menu over the town, the
# courier hidden in an alley while the watch passes, the won shift with its score, and the
# four screens a shift can end on (won, caught, lost, time up). Run from the root of the
# repository:
#
#   bash examples/courier/tools/shots.sh [OUT_DIR]      (default: examples/courier/shots)
#
# The pictures land in OUT_DIR (start.png, hiding.png, won.png, won-menu.png, caught-menu.png,
# lost-menu.png, time-up-menu.png); the replies of the host are kept beside them as shots.log. The CLI: `GAMECRAFT_CLI="/path/to/gamecraft-cli"`
# to run a built binary, else `cargo run`. A machine without a GPU answers "no GPU was found".
set -euo pipefail
cd "$(dirname "$0")/../../.."
out="${1:-examples/courier/shots}"
mkdir -p "$out"
# The protocol lines, with their picture paths under OUT_DIR (relative to the write root).
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else gc=(cargo run -q -p gamecraft-cli --); fi
sed "s#\"shots/#\"$out/#g" examples/courier/tools/shots.jsonl \
  | "${gc[@]}" serve \
    --file examples/courier/project \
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
    if "path" in result and "width" in result:
        print(
            f"id {reply['id']}: {result['path']} {result['width']}x{result['height']}, "
            f"{result['renderer']}, draws {result['stats']['draws']}, ui {result.get('ui')}, "
            f"problems {result['problems']}"
        )
    elif "menu" in result and "open" in result:
        print(f"id {reply['id']}: menu {result['menu']} open {result['open']}, screen {result['screen']}")
    elif "tick" in result:
        print(f"id {reply['id']}: tick {result['tick']}, hash {result.get('hash', '-')}")
PY
