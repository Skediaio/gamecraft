#!/usr/bin/env bash
# Builds the world and plays the committed playthrough on the world file and on the project
# folder, for `PLAY_SECONDS` (default 290): each hash must be the same on every run (the project
# numbers its entities by layer, so its hash is its own: a project's entities have string ids).
# Also plays the losing script. Run from the repository root, on a build machine with a built
# CLI (it builds the CLI unless SKIP_BUILD=1 and it is there):
#
#   bash examples/courier/tools/play.sh
set -euo pipefail
export GAMECRAFT_CLI="${GAMECRAFT_CLI:-target/debug/gamecraft-cli}"
if [ -z "${SKIP_BUILD:-}" ] || [ ! -x "$GAMECRAFT_CLI" ]; then
  if [ "$GAMECRAFT_CLI" = target/debug/gamecraft-cli ]; then cargo build -p gamecraft-cli; fi
fi
bash examples/courier/tools/make_world.sh > /dev/null
seconds="${PLAY_SECONDS:-290}"
for target in examples/courier/world.gamecraft examples/courier/project; do
  echo "== $target, ${seconds} s"
  "$GAMECRAFT_CLI" play "$target" --script examples/courier/playthrough.json --seconds "$seconds" \
    | python3 -c '
import json, sys
for r in sys.stdin:
    if not r.startswith("{"):
        print(r.rstrip())
        continue
    r = json.loads(r)
    print("hash", r["hash"], "tick", r["tick"], "trigger_errors", r["trigger_errors"],
          "problems", r["problems"], [(o["id"], o["status"]) for o in r["objectives"]])
    for m in r["messages"][:4]:
        print("  message:", m.get("text") or m)
'
done
echo "== losing script, 120 s"
"$GAMECRAFT_CLI" play examples/courier/world.gamecraft --script examples/courier/lose.json --seconds 120 \
  | python3 -c '
import json, sys
for r in sys.stdin:
    if r.startswith("{"):
        r = json.loads(r)
        print("hash", r["hash"], "tick", r["tick"], [(o["id"], o["status"]) for o in r["objectives"]])
'
