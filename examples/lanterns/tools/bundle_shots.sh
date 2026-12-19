#!/usr/bin/env bash
# Renders the pictures of Lanterns from an exported bundle, with the command line inside it:
# proof that the exported game opens its own world with its pack (menus, HUD, language). Run
# on a machine with a GPU, from the root of the repository:
#
#   bash examples/lanterns/tools/bundle_shots.sh PATH/to/lanterns-0.1.0-x86_64.AppImage [OUT_DIR]
#
# (default OUT_DIR: examples/lanterns/shots-bundle). The AppImage is extracted there, beside
# the stills; `GAMECRAFT_CLI` is left alone.
set -euo pipefail
cd "$(dirname "$0")/../../.."
appimage=${1:?the AppImage}
out=${2:-examples/lanterns/shots-bundle}
rm -rf "$out"
mkdir -p "$out"
(cd "$out" && "$OLDPWD/$appimage" --appimage-extract >/dev/null)
root="$out/squashfs-root"
# The marker at the root names the game's project folder, as the window finds it.
project=$(python3 - "$root/game.gamecraft.json" <<'PY'
import json, sys
print(json.load(open(sys.argv[1]))["project"])
PY
)
GAMECRAFT_CLI="$root/AppRun" python3 examples/lanterns/tools/shots.py "$out" --file "$root/$project"
ls -la "$out"/*.png
