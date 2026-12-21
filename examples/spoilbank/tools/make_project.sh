#!/usr/bin/env bash
# Writes the world from build.json: `world.gamecraft`, what `run --new` builds from it, and
# the project's world files that `project.new` makes of it: `worlds/quarry` (world.json and
# one layer). The rest of the pack (pack.json, controls.json, hud/, menus/, lang/) is
# written by tools/generate.py, the sounds by tools/make_sounds.py: both are untouched here.
#
#   bash examples/spoilbank/tools/make_project.sh
#
# Run it on a build server: it builds with cargo unless GAMECRAFT_CLI names a binary that is
# built already.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/spoilbank
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=("${CARGO_TARGET_DIR:-target}/debug/gamecraft-cli")
fi
tmp="$here/.tmp-project"
rm -rf "$tmp" "$here/worlds"
"${gc[@]}" run --new '{"name": "Spoilbank", "seed": 21}' --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$here/.build.log" 2>&1 || { tail -40 "$here/.build.log"; exit 1; }
"${gc[@]}" project new "$tmp" --id spoilbank --name Spoilbank --world quarry \
  --from "$here/world.gamecraft" > "$here/.build.log" 2>&1 || { tail -40 "$here/.build.log"; exit 1; }
[ -d "$tmp/worlds/quarry" ] || { cat "$here/.build.log"; echo "project new made no worlds/quarry" >&2; exit 1; }
rm -rf "$here/worlds"
cp -r "$tmp/worlds" "$here/worlds"
rm -rf "$tmp" "$here/.build.log"
ls "$here/worlds/quarry" "$here/worlds/quarry/layers"
