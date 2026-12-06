#!/usr/bin/env bash
# Renders the stills of the game from an exported bundle, or from the checkout: with
# `GAMECRAFT_APPIMAGE` the AppImage of the export (it is unpacked beside itself) or
# `GAMECRAFT_APPDIR` a folder with `AppRun` in it, the bundle's `AppRun cli` opens the game the
# bundle holds and draws the pictures, so they prove the exported game, not the checkout.
#
#   GAMECRAFT_APPIMAGE=dist/burrow-keeper/burrow-keeper-0.1.0-x86_64.AppImage \
#     bash examples/burrow-keeper/tools/shots.sh [OUT_DIR]
#   bash examples/burrow-keeper/tools/shots.sh [OUT_DIR]        (the checkout's CLI and project)
#
# They land in OUT_DIR (default examples/burrow-keeper/shots, or shots-bundle for a bundle):
# start.png, start-nl-BE.png, burrow-keeper-early-dig.png, burrow-keeper-mid-summer.png,
# burrow-keeper-winter-stores.png, won.png and gameover.png.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/burrow-keeper
if [ -n "${GAMECRAFT_APPDIR:-}" ] || [ -n "${GAMECRAFT_APPIMAGE:-}" ]; then
  if [ -z "${GAMECRAFT_APPDIR:-}" ]; then
    (cd "$(dirname "$GAMECRAFT_APPIMAGE")" && "./$(basename "$GAMECRAFT_APPIMAGE")" --appimage-extract > /dev/null)
    GAMECRAFT_APPDIR="$(dirname "$GAMECRAFT_APPIMAGE")/squashfs-root"
  fi
  out="${1:-$here/shots-bundle}"
  # The marker names the game's folder in the bundle.
  project=$(python3 - "$GAMECRAFT_APPDIR" <<'PY'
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
  exec python3 "$here/tools/shots.py" "$out" "$GAMECRAFT_APPDIR/AppRun" --file "$GAMECRAFT_APPDIR/$project"
fi
out="${1:-$here/shots}"
exec python3 "$here/tools/shots.py" "$out"
