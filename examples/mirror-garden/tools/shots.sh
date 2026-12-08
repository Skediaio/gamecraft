#!/usr/bin/env bash
# Renders the stills of Mirror Garden over its project (so the pack's HUD, menus and language
# are used): the start screen in English and in Flemish Dutch, a level as it opens, it after two
# presses (under the default and the deuteranopia palette), the won screen, the solved board with
# every crystal lit, the second level right after its Next level button (lit, no key pressed),
# after two of its presses, and it after a move is taken back. They need a GPU (or a software
# adapter). Run from anywhere, on a machine that may build:
#
#   bash examples/mirror-garden/tools/shots.sh [OUT_DIR]   (default: examples/mirror-garden/shots)
#
# With `GAMECRAFT_CLI=/path/to/AppRun` (an exported bundle's) the lines go through the
# bundle's `cli` over the project its marker names (`game.gamecraft.json` beside the AppRun):
# the pictures then prove the exported game (tools/from-bundle.sh does this). The host's replies
# are kept beside the pictures as shots.log; a refused line fails the script.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/mirror-garden
out="${1:-$here/shots}"
if [ -n "${GAMECRAFT_CLI:-}" ]; then
  gc=("$GAMECRAFT_CLI" cli)
  bundle="$(dirname "$(readlink -f "$GAMECRAFT_CLI")")"
  project="$(sed -n 's/.*"project": *"\([^"]*\)".*/\1/p' "$bundle/game.gamecraft.json")"
  file=(--file "$bundle/${project:-game}")
else
  gc=(cargo run -q -p gamecraft-cli --)
  file=(--file "$here/project")
fi
mkdir -p "$out"
python3 "$here/tools/shots.py" "$out" \
  | "${gc[@]}" serve "${file[@]}" --automation-write-root . > "$out/shots.log"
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
for name in ["title", "title-nl-BE", "start", "mid-game", "mid-game-deuteranopia", "won", "solved",
             "next-level", "level-2", "undo"]:
    path = out / f"mirror-garden-{name}.png"
    print(path, path.stat().st_size if path.exists() else "MISSING")
sys.exit(1 if bad else 0)
PY
