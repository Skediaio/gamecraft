#!/usr/bin/env bash
# Renders the stills of an exported game from its bundle: `GAMECRAFT_APPIMAGE` is the AppImage
# of the export (it is unpacked beside itself) or `GAMECRAFT_APPDIR` a folder with `AppRun` in
# it. The bundle's `AppRun cli` opens the game the bundle holds and draws the pictures, so they
# prove the exported game, not the checkout.
#
#   GAMECRAFT_APPIMAGE=dist/skyllop/skyllop-0.1.0-x86_64.AppImage bash examples/skyllop/tools/shots.sh [OUT_DIR]
#
# They land in OUT_DIR (default examples/skyllop/shots-bundle): start.png, start-nl-BE.png,
# mid-game-<tick>.png, won.png, gameover.png.
set -euo pipefail
cd "$(dirname "$0")/../../.."
if [ -z "${GAMECRAFT_APPDIR:-}" ] && [ -n "${GAMECRAFT_APPIMAGE:-}" ]; then
  (cd "$(dirname "$GAMECRAFT_APPIMAGE")" && "./$(basename "$GAMECRAFT_APPIMAGE")" --appimage-extract > /dev/null)
  appdir="$(dirname "$GAMECRAFT_APPIMAGE")/squashfs-root"
else
  appdir="${GAMECRAFT_APPDIR:?set GAMECRAFT_APPIMAGE or GAMECRAFT_APPDIR to the export}"
fi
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
