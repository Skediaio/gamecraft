#!/usr/bin/env bash
# Builds the pack's world from build.json and writes the project's world files from it.
# Run from anywhere:
#
#   bash examples/skyllop/tools/make_project.sh
#
# `world.gamecraft` is what `run --new` builds from `build.json`; `project new` then writes
# `project/worlds/climb` (world.json and one layer) and `project/prefabs/` from it. The rest of the project
# (pack.json, controls.json, hud/, menus/, lang/, assets/) is written by tools/generate.py
# and tools/make_sounds.py and is untouched here.
set -euo pipefail
cd "$(dirname "$0")/../../.."
# Run it on a build server: it builds with cargo. `GAMECRAFT_CLI=/path/to/gamecraft-cli`
# runs a binary that is built already.
here=examples/skyllop
tmp="$here/.tmp-project"
if [ -n "${GAMECRAFT_CLI:-}" ]; then gc=("$GAMECRAFT_CLI"); else
  cargo build -q -p gamecraft-cli
  gc=(target/debug/gamecraft-cli)
fi
rm -rf "$tmp"
"${gc[@]}" run --new "{\"name\": \"Skyllop\", \"seed\": 11}" --script "$here/build.json" \
  --out "$here/world.gamecraft" > "$here/.build.log"
rm -rf "$here/project/worlds" "$here/project/prefabs" "$tmp"
"${gc[@]}" project new "$tmp" --id skyllop --name Skyllop --world climb \
  --from "$here/world.gamecraft" > /dev/null
# The world's files, and the prefabs it uses (a pack keeps them as `prefabs/<id>.json`).
mkdir -p "$here/project/worlds"
cp -r "$tmp/worlds/climb" "$here/project/worlds/"
cp -r "$tmp/prefabs" "$here/project/prefabs"
rm -rf "$tmp"
ls "$here/project/worlds/climb" "$here/project/worlds/climb/layers" "$here/project/prefabs"
