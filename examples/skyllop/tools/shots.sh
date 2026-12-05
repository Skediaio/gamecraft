#!/usr/bin/env bash
# Renders the stills of an exported game from its bundle: `GAMECRAFT_APPDIR` is the AppDir of
# the export (or a folder with `AppRun` in it). The bundle's `AppRun cli` opens the game the
# bundle holds and draws the pictures, so they prove the exported game, not the checkout.
#
#   GAMECRAFT_APPDIR=/path/to/skyllop.AppDir bash examples/skyllop/tools/shots.sh [OUT_DIR]
#
# They land in OUT_DIR (default examples/skyllop/shots-bundle): start.png, start-nl-BE.png,
# mid-game-<tick>.png, won.png, gameover.png.
set -euo pipefail
cd "$(dirname "$0")/../../.."
appdir="${GAMECRAFT_APPDIR:?set GAMECRAFT_APPDIR to the exported AppDir}"
out="${1:-examples/skyllop/shots-bundle}"
mkdir -p "$out"
# The marker names the game's folder in the bundle.
project=$(python3 - "$appdir" <<'PY'
import json, pathlib, sys
appdir = pathlib.Path(sys.argv[1])
markers = sorted(appdir.glob("*.gamecraft.json"))
assert len(markers) == 1, f"one marker expected in {appdir}: {markers}"
m = json.loads(markers[0].read_text())
for key in ("project", "project_dir", "folder", "dir"):
    if key in m:
        print(m[key]); break
else:
    print(sorted(p.name for p in appdir.iterdir()), m)
PY
)
python3 examples/skyllop/tools/shots.py "$out" "$appdir/AppRun" --file "$appdir/$project"
