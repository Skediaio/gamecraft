#!/usr/bin/env bash
# Renders the pictures of the example over its project (so the pack's HUD, menus and language
# are used): the start screen in English and in Flemish Dutch, a game in play with its HUD, the
# won screen and the game-over screen. Run from the root of the repository:
#
#   bash examples/stackfall/tools/shots.sh [OUT_DIR]      (default: examples/stackfall/shots)
#
# With `GAMECRAFT_CLI=/path/to/AppRun` (an exported bundle's) the lines go through the
# bundle's `cli`: the pictures then prove the exported game. They land in OUT_DIR as
# start.png, start-nl-BE.png, mid-game.png, won.png and gameover.png; the host's replies are
# kept beside them as shots.log.
set -euo pipefail
cd "$(dirname "$0")/../../.."
out="${1:-examples/stackfall/shots}"
# `GAMECRAFT_CLI=/path/to/AppRun` is an exported game's bundle: its `cli` runs the same commands.
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI" cli); else gc=(cargo run -q -p gamecraft-cli --); fi
mkdir -p "$out"
python3 examples/stackfall/tools/shots.py "$out" \
  | "${gc[@]}" serve --file examples/stackfall/project --automation-write-root . > "$out/shots.log"
python3 - "$out" <<'PY'
import json, pathlib, sys
out = pathlib.Path(sys.argv[1])
bad = 0
for line in (out / "shots.log").read_text().splitlines():
    if not line.startswith("{"):
        if line.strip():
            print(line)
        continue
    reply = json.loads(line)
    if not reply.get("ok"):
        bad += 1
        print("FAILED:", json.dumps(reply)[:300])
for name in ["start", "start-nl-BE", "mid-game", "won", "gameover"]:
    path = out / f"{name}.png"
    print(path, path.stat().st_size if path.exists() else "MISSING")
sys.exit(1 if bad else 0)
PY
