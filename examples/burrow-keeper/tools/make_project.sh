#!/usr/bin/env bash
# Builds the pack's world from build.json and writes the project's world files from it.
# Run it on a build server (it builds with cargo); from anywhere:
#
#   bash examples/burrow-keeper/tools/make_project.sh
#
# `world.gamecraft` is what `run --new` builds from `build.json`; `project new` then writes
# `project/worlds/hill` (world.json and one layer) from it. The rest of the project
# (pack.json, controls.json, hud/, menus/, lang/) is written by tools/generate.py and is
# untouched here. `GAMECRAFT_CLI=/path/to/gamecraft-cli` runs a binary that is built already.
set -euo pipefail
cd "$(dirname "$0")/../../.."
here=examples/burrow-keeper
tmp="$here/.tmp-project"
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
rm -rf "$tmp"
"${gc[@]}" run --new '{"name": "Burrow Keeper", "seed": 10}' --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$here/.build.log"
rm -rf "$here/project/worlds" "$here/project/prefabs" "$tmp"
"${gc[@]}" project new "$tmp" --id burrow-keeper --name "Burrow Keeper" --world hill \
  --from "$here/world.gamecraft" > /dev/null
mkdir -p "$here/project/worlds"
cp -r "$tmp/worlds/hill" "$here/project/worlds/"
if [ -d "$tmp/prefabs" ]; then cp -r "$tmp/prefabs" "$here/project/prefabs"; fi
rm -rf "$tmp"
ls "$here/project/worlds/hill" "$here/project/worlds/hill/layers"
